#![allow(dead_code)]
//! Test client that talks to the server over the real line protocol (in-process duplex pipes).

use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::{broadcast, oneshot};

pub struct Rpc {
    writer: tokio::sync::Mutex<tokio::io::DuplexStream>,
    pending: Arc<Mutex<HashMap<u64, oneshot::Sender<Value>>>>,
    pub events: broadcast::Sender<Value>,
    log: Arc<Mutex<Vec<Value>>>,
    seq: AtomicU64,
}

impl Rpc {
    pub fn start() -> Arc<Rpc> {
        let (c2s_w, c2s_r) = tokio::io::duplex(1 << 20);
        let (s2c_w, s2c_r) = tokio::io::duplex(1 << 20);
        tokio::spawn(scpgui_server::serve(BufReader::new(c2s_r), s2c_w));

        let pending: Arc<Mutex<HashMap<u64, oneshot::Sender<Value>>>> = Default::default();
        let (events, _) = broadcast::channel(4096);
        let log: Arc<Mutex<Vec<Value>>> = Default::default();
        let (p2, e2, l2) = (pending.clone(), events.clone(), log.clone());
        tokio::spawn(async move {
            let mut lines = BufReader::new(s2c_r).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let v: Value = serde_json::from_str(&line).expect("server sent invalid json");
                if let Some(id) = v.get("id").and_then(Value::as_u64) {
                    if let Some(tx) = p2.lock().unwrap().remove(&id) {
                        let _ = tx.send(v);
                    }
                } else {
                    l2.lock().unwrap().push(v.clone());
                    let _ = e2.send(v);
                }
            }
        });
        Arc::new(Rpc {
            writer: tokio::sync::Mutex::new(c2s_w),
            pending,
            events,
            log,
            seq: AtomicU64::new(1),
        })
    }

    /// Returns `Ok(result)` or `Err(error object)`.
    pub async fn call(&self, method: &str, params: Value) -> Result<Value, Value> {
        let id = self.seq.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        self.pending.lock().unwrap().insert(id, tx);
        let line = json!({ "id": id, "method": method, "params": params }).to_string() + "\n";
        self.writer
            .lock()
            .await
            .write_all(line.as_bytes())
            .await
            .unwrap();
        let reply = tokio::time::timeout(Duration::from_secs(120), rx)
            .await
            .unwrap_or_else(|_| panic!("timeout waiting for {method}"))
            .unwrap();
        match reply.get("error") {
            Some(e) => Err(e.clone()),
            None => Ok(reply["result"].clone()),
        }
    }

    pub async fn ok(&self, method: &str, params: Value) -> Value {
        self.call(method, params.clone())
            .await
            .unwrap_or_else(|e| panic!("{method} {params} failed: {e}"))
    }

    pub async fn err_code(&self, method: &str, params: Value) -> String {
        match self.call(method, params).await {
            Ok(v) => panic!("{method} unexpectedly succeeded: {v}"),
            Err(e) => e["code"].as_str().unwrap_or("").to_string(),
        }
    }

    pub async fn open(&self, spec: Value) -> String {
        self.ok("conn.open", json!({ "spec": spec })).await["id"]
            .as_str()
            .unwrap()
            .to_string()
    }

    pub async fn list_names(&self, conn: &str, path: &str) -> Vec<String> {
        let mut v: Vec<String> = self
            .ok("fs.list", json!({ "conn": conn, "path": path }))
            .await["entries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["name"].as_str().unwrap().to_string())
            .collect();
        v.sort();
        v
    }

    /// Run a transfer to completion, returns (summary, progress events of that job).
    pub async fn transfer(
        &self,
        from: &str,
        to: &str,
        sources: Vec<String>,
        dest_dir: &str,
        conflict: &str,
    ) -> (Value, Vec<Value>) {
        let mut rx = self.events.subscribe();
        let r = self
            .ok(
                "transfer.start",
                json!({ "from": from, "to": to, "sources": sources, "dest_dir": dest_dir, "conflict": conflict }),
            )
            .await;
        let job = r["job"].as_str().unwrap().to_string();
        let mut progress = Vec::new();
        loop {
            let ev = tokio::time::timeout(Duration::from_secs(300), rx.recv())
                .await
                .expect("transfer timed out")
                .expect("event channel closed");
            if ev["data"]["job"] != job {
                continue;
            }
            match ev["event"].as_str().unwrap() {
                "transfer.progress" => progress.push(ev["data"].clone()),
                "transfer.done" => return (ev["data"]["summary"].clone(), progress),
                _ => {}
            }
        }
    }

    pub fn saw_event(&self, name: &str) -> bool {
        self.log.lock().unwrap().iter().any(|e| e["event"] == name)
    }
}

// ---------- environment detection ----------

pub fn required() -> bool {
    std::env::var("SCPGUI_E2E_REQUIRED").is_ok()
}

pub fn ssh_up() -> bool {
    std::net::TcpStream::connect_timeout(
        &"127.0.0.1:2222".parse().unwrap(),
        Duration::from_millis(500),
    )
    .is_ok()
}

pub fn container_up(name: &str) -> bool {
    std::process::Command::new("docker")
        .args(["inspect", "-f", "{{.State.Running}}", name])
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim() == "true")
        .unwrap_or(false)
}

/// `true` when the test must be skipped.
pub fn skip(reason_ok: bool, what: &str) -> bool {
    if reason_ok {
        return false;
    }
    if required() {
        panic!("required test environment missing: {what} (run tests/env/up.ps1)");
    }
    eprintln!("SKIP: {what} not available (run tests/env/up.ps1)");
    true
}

pub fn keys_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/env/keys")
}

pub fn ssh_spec(tmp_known_hosts: &Path) -> Value {
    json!({
        "kind": "ssh", "host": "127.0.0.1", "port": 2222, "username": "tester",
        "auth": { "method": "password", "password": "pass123" },
        "known_hosts": tmp_known_hosts.to_string_lossy(),
    })
}

/// Connect with the unknown-host-key confirmation dance the UI performs.
pub async fn open_ssh(rpc: &Rpc, mut spec: Value) -> String {
    match rpc.call("conn.open", json!({ "spec": spec.clone() })).await {
        Ok(v) => v["id"].as_str().unwrap().to_string(),
        Err(e) => {
            assert_eq!(e["code"], "host_key_unknown", "unexpected error: {e}");
            let fp = e["data"]["fingerprint"]
                .as_str()
                .expect("fingerprint")
                .to_string();
            assert!(fp.starts_with("SHA256:"));
            spec["accept_host_key"] = json!(fp);
            rpc.open(spec).await
        }
    }
}

// ---------- tree helpers ----------

pub fn write_tree(root: &Path) {
    use std::fs;
    fs::create_dir_all(root.join("sub/deep")).unwrap();
    fs::create_dir_all(root.join("empty")).unwrap();
    fs::write(root.join("a.txt"), "hello").unwrap();
    fs::write(
        root.join("sub/b.bin"),
        (0..100_000u32).map(|i| (i % 251) as u8).collect::<Vec<_>>(),
    )
    .unwrap();
    fs::write(root.join("sub/deep/zero.txt"), "").unwrap();
    // awkward names
    fs::write(root.join("with space.txt"), "s").unwrap();
    fs::write(root.join("中文檔名.txt"), "unicode").unwrap();
    fs::write(root.join("it's $(touch pwned) `x`.txt"), "quote").unwrap();
}

pub fn tree_snapshot(root: &Path) -> Vec<(String, Option<Vec<u8>>)> {
    fn walk(base: &Path, dir: &Path, out: &mut Vec<(String, Option<Vec<u8>>)>) {
        let mut items: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap())
            .collect();
        items.sort_by_key(|e| e.file_name());
        for e in items {
            let rel = e
                .path()
                .strip_prefix(base)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            if e.file_type().unwrap().is_dir() {
                out.push((rel, None));
                walk(base, &e.path(), out);
            } else {
                out.push((rel, Some(std::fs::read(e.path()).unwrap())));
            }
        }
    }
    let mut v = Vec::new();
    walk(root, root, &mut v);
    v
}

pub fn s(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}
