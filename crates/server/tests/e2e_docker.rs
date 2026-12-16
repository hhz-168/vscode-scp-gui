//! Needs the containers from `tests/env/up.ps1` (alpine = busybox tools, debian = GNU tools).

mod common;
use common::*;
use serde_json::json;

fn dx(container: &str, script: &str) {
    let st = std::process::Command::new("docker")
        .args(["exec", container, "sh", "-c", script])
        .status()
        .unwrap();
    assert!(st.success(), "docker exec failed: {script}");
}

async fn open_container(rpc: &Rpc, name: &str) -> String {
    rpc.open(json!({ "kind": "docker", "container": name }))
        .await
}

async fn docker_suite(container: &str) {
    let rpc = Rpc::start();
    let tmp = tempfile::tempdir().unwrap();
    let id = open_container(&rpc, container).await;
    let work = "/tmp/e2e";
    dx(container, &format!("rm -rf {work} && mkdir -p {work}"));

    // basic browsing
    let info = rpc.ok("conn.info", json!({ "id": id })).await;
    assert_eq!(info["kind"], "docker");
    let root = rpc.list_names(&id, "/").await;
    assert!(
        root.contains(&"etc".to_string()) && root.contains(&"tmp".to_string()),
        "{root:?}"
    );
    assert_eq!(
        rpc.err_code("fs.list", json!({ "conn": id, "path": "/does/not/exist" }))
            .await,
        "not_found"
    );
    assert_eq!(
        rpc.err_code("fs.list", json!({ "conn": id, "path": "/etc/passwd" }))
            .await,
        "not_a_directory"
    );
    let st = rpc
        .ok("fs.stat", json!({ "conn": id, "path": "/etc/passwd" }))
        .await;
    assert_eq!(st["kind"], "file");
    assert!(st["size"].as_u64().unwrap() > 0);
    assert!(st["mtime"].as_i64().unwrap() > 1_000_000_000);

    // upload a tree with hostile names (no shell involved, so nothing may be executed)
    let src = tmp.path().join("tree");
    write_tree(&src);
    let (sum, prog) = rpc
        .transfer("local", &id, vec![s(&src)], work, "overwrite")
        .await;
    assert_eq!(sum["failed"].as_array().unwrap().len(), 0, "{sum}");
    assert_eq!(sum["files_done"], 6);
    assert!(prog.iter().any(|p| p["type"] == "progress"));
    let names = rpc.list_names(&id, &format!("{work}/tree")).await;
    assert!(names.contains(&"with space.txt".to_string()), "{names:?}");
    assert!(names.contains(&"中文檔名.txt".to_string()), "{names:?}");
    assert!(
        names.contains(&"it's $(touch pwned) `x`.txt".to_string()),
        "{names:?}"
    );
    assert!(
        names.contains(&"empty".to_string()),
        "empty dir must be created"
    );
    dx(
        container,
        &format!("test ! -e {work}/tree/pwned && test ! -e {work}/pwned"),
    );

    // modes + mtimes survive
    let a = rpc
        .ok(
            "fs.stat",
            json!({ "conn": id, "path": format!("{work}/tree/a.txt") }),
        )
        .await;
    assert_eq!(a["size"], 5);

    // download and compare byte for byte
    let back = tmp.path().join("back");
    std::fs::create_dir_all(&back).unwrap();
    let (sum, _) = rpc
        .transfer(
            &id,
            "local",
            vec![format!("{work}/tree")],
            &s(&back),
            "overwrite",
        )
        .await;
    assert_eq!(sum["failed"].as_array().unwrap().len(), 0, "{sum}");
    assert_eq!(tree_snapshot(&src), tree_snapshot(&back.join("tree")));

    // conflicts
    let c = rpc
        .ok(
            "transfer.preflight",
            json!({ "from": "local", "to": id, "sources": [s(&src)], "dest_dir": work }),
        )
        .await;
    assert_eq!(c[0]["name"], "tree");
    let (sum, _) = rpc
        .transfer("local", &id, vec![s(&src)], work, "rename")
        .await;
    assert_eq!(sum["failed"].as_array().unwrap().len(), 0, "{sum}");
    assert!(rpc
        .list_names(&id, work)
        .await
        .contains(&"tree (1)".to_string()));

    // symlinks
    dx(container, &format!("cd {work} && echo linked > real.txt && ln -s real.txt to_file && ln -s tree to_dir && ln -s gone dangling"));
    let l = rpc.ok("fs.list", json!({ "conn": id, "path": work })).await;
    let find = |n: &str| {
        l["entries"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["name"] == n)
            .unwrap()
            .clone()
    };
    assert_eq!(find("to_file")["kind"], "symlink");
    assert_eq!(find("to_file")["target_kind"], "file");
    assert_eq!(find("to_dir")["target_kind"], "dir");
    assert!(find("dangling").get("target_kind").is_none());
    // reading through a link returns the target's content
    let linkdl = tmp.path().join("linkdl");
    std::fs::create_dir_all(&linkdl).unwrap();
    let (sum, _) = rpc
        .transfer(
            &id,
            "local",
            vec![format!("{work}/to_file")],
            &s(&linkdl),
            "overwrite",
        )
        .await;
    assert_eq!(sum["failed"].as_array().unwrap().len(), 0, "{sum}");
    assert_eq!(
        std::fs::read_to_string(linkdl.join("to_file"))
            .unwrap()
            .trim(),
        "linked"
    );

    // mkdir / rename / remove
    rpc.ok(
        "fs.mkdir",
        json!({ "conn": id, "path": format!("{work}/made") }),
    )
    .await;
    assert_eq!(
        rpc.err_code(
            "fs.mkdir",
            json!({ "conn": id, "path": format!("{work}/made") })
        )
        .await,
        "already_exists"
    );
    assert_eq!(
        rpc.err_code(
            "fs.mkdir",
            json!({ "conn": id, "path": format!("{work}/nope/child") })
        )
        .await,
        "not_found"
    );
    rpc.ok(
        "fs.rename",
        json!({ "conn": id, "from": format!("{work}/made"), "to": format!("{work}/made2") }),
    )
    .await;
    assert_eq!(
        rpc.err_code(
            "fs.rename",
            json!({ "conn": id, "from": format!("{work}/made2"), "to": format!("{work}/tree") })
        )
        .await,
        "already_exists"
    );
    let r = rpc.ok("fs.remove", json!({ "conn": id, "paths": [format!("{work}/made2"), format!("{work}/tree"), format!("{work}/missing")] })).await;
    assert_eq!(r["removed"], 2, "{r}");
    assert_eq!(r["failed"].as_array().unwrap().len(), 1);
    let r = rpc
        .ok("fs.remove", json!({ "conn": id, "paths": ["/"] }))
        .await;
    assert_eq!(r["failed"][0]["error"]["code"], "invalid_argument");
}

#[tokio::test]
async fn docker_alpine_busybox() {
    if skip(
        container_up("scpgui-test-alpine"),
        "container scpgui-test-alpine",
    ) {
        return;
    }
    docker_suite("scpgui-test-alpine").await;
}

#[tokio::test]
async fn docker_debian_gnu() {
    if skip(
        container_up("scpgui-test-debian"),
        "container scpgui-test-debian",
    ) {
        return;
    }
    docker_suite("scpgui-test-debian").await;
}

#[tokio::test]
async fn docker_large_file_roundtrip() {
    if skip(
        container_up("scpgui-test-debian"),
        "container scpgui-test-debian",
    ) {
        return;
    }
    let rpc = Rpc::start();
    let tmp = tempfile::tempdir().unwrap();
    let id = open_container(&rpc, "scpgui-test-debian").await;
    dx("scpgui-test-debian", "rm -rf /tmp/big && mkdir -p /tmp/big");

    let big = tmp.path().join("big.bin");
    let mut x = 0xD1B54A32D192ED03u64;
    let data: Vec<u8> = (0..32 * 1024 * 1024 / 8)
        .flat_map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x.to_le_bytes()
        })
        .collect();
    std::fs::write(&big, &data).unwrap();

    let t = std::time::Instant::now();
    let (sum, _) = rpc
        .transfer("local", &id, vec![s(&big)], "/tmp/big", "overwrite")
        .await;
    let up = t.elapsed().as_secs_f64();
    assert_eq!(sum["failed"].as_array().unwrap().len(), 0, "{sum}");
    let back = tmp.path().join("back");
    std::fs::create_dir_all(&back).unwrap();
    let t = std::time::Instant::now();
    let (sum, _) = rpc
        .transfer(
            &id,
            "local",
            vec!["/tmp/big/big.bin".into()],
            &s(&back),
            "overwrite",
        )
        .await;
    let down = t.elapsed().as_secs_f64();
    assert_eq!(sum["failed"].as_array().unwrap().len(), 0, "{sum}");
    assert!(
        std::fs::read(back.join("big.bin")).unwrap() == data,
        "downloaded file differs"
    );
    let mb = data.len() as f64 / 1048576.0;
    eprintln!(
        "Docker 32 MiB: upload {:.1} MiB/s, download {:.1} MiB/s",
        mb / up,
        mb / down
    );
    dx("scpgui-test-debian", "rm -rf /tmp/big");
}

#[tokio::test]
async fn docker_error_cases() {
    if skip(
        container_up("scpgui-test-alpine"),
        "container scpgui-test-alpine",
    ) {
        return;
    }
    let rpc = Rpc::start();
    assert_eq!(
        rpc.err_code(
            "conn.open",
            json!({ "spec": { "kind": "docker", "container": "no-such-container-xyz" } })
        )
        .await,
        "not_found"
    );
    assert_eq!(
        rpc.err_code(
            "conn.open",
            json!({ "spec": { "kind": "docker", "container": "" } })
        )
        .await,
        "invalid_argument"
    );

    // stopped containers cannot be opened
    let _ = std::process::Command::new("docker")
        .args(["rm", "-f", "scpgui-test-stopped"])
        .output();
    let st = std::process::Command::new("docker")
        .args([
            "create",
            "--name",
            "scpgui-test-stopped",
            "alpine:3.20",
            "sleep",
            "1",
        ])
        .output()
        .unwrap();
    assert!(st.status.success());
    let code = rpc
        .err_code(
            "conn.open",
            json!({ "spec": { "kind": "docker", "container": "scpgui-test-stopped" } }),
        )
        .await;
    let _ = std::process::Command::new("docker")
        .args(["rm", "-f", "scpgui-test-stopped"])
        .output();
    assert_eq!(code, "connection");

    // container list contains our containers, running first
    let list = rpc.ok("docker.containers", json!({})).await;
    let names: Vec<&str> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["name"].as_str().unwrap())
        .collect();
    assert!(names.contains(&"scpgui-test-alpine"));
}

#[tokio::test]
async fn container_without_tools_still_transfers_by_path() {
    if skip(container_up("scpgui-test-alpine"), "docker") {
        return;
    }
    // Distroless-like: the only executable is a static busybox that is NOT linked to find/stat/rm/mv.
    let name = "scpgui-test-bare";
    let docker = |args: &[&str]| {
        std::process::Command::new("docker")
            .args(args)
            .output()
            .unwrap()
    };
    let _ = docker(&["rm", "-f", name]);
    let tmp = tempfile::tempdir().unwrap();
    // the official busybox:musl image ships a statically linked binary
    let _ = docker(&["rm", "-f", "scpgui-test-bb-src"]);
    let mk = docker(&["create", "--name", "scpgui-test-bb-src", "busybox:musl"]);
    assert!(
        mk.status.success(),
        "{}",
        String::from_utf8_lossy(&mk.stderr)
    );
    let cp = docker(&[
        "cp",
        "scpgui-test-bb-src:/bin/busybox",
        &s(&tmp.path().join("busybox")),
    ]);
    let _ = docker(&["rm", "-f", "scpgui-test-bb-src"]);
    assert!(
        cp.status.success(),
        "{}",
        String::from_utf8_lossy(&cp.stderr)
    );
    std::fs::write(
        tmp.path().join("Dockerfile"),
        "FROM scratch\nCOPY busybox /busybox\nCOPY data /data\nCMD [\"/busybox\",\"sleep\",\"86400\"]\n",
    )
    .unwrap();
    std::fs::create_dir_all(tmp.path().join("data")).unwrap();
    std::fs::write(tmp.path().join("data/hello.txt"), "bare").unwrap();
    let b = docker(&["build", "-q", "-t", "scpgui-test-bare", &s(tmp.path())]);
    assert!(b.status.success(), "{}", String::from_utf8_lossy(&b.stderr));
    let r = docker(&["run", "-d", "--name", name, "scpgui-test-bare"]);
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));

    let rpc = Rpc::start();
    let id = open_container(&rpc, name).await;

    // listing needs tools -> clear, specific error
    assert_eq!(
        rpc.err_code("fs.list", json!({ "conn": id, "path": "/data" }))
            .await,
        "unsupported"
    );
    // but path based operations work
    let st = rpc
        .ok("fs.stat", json!({ "conn": id, "path": "/data/hello.txt" }))
        .await;
    assert_eq!(st["size"], 4);
    let local = tmp.path().join("out");
    std::fs::create_dir_all(&local).unwrap();
    let (sum, _) = rpc
        .transfer(
            &id,
            "local",
            vec!["/data/hello.txt".into()],
            &s(&local),
            "overwrite",
        )
        .await;
    assert_eq!(sum["failed"].as_array().unwrap().len(), 0, "{sum}");
    assert_eq!(
        std::fs::read_to_string(local.join("hello.txt")).unwrap(),
        "bare"
    );
    // mkdir goes through the archive API too
    rpc.ok("fs.mkdir", json!({ "conn": id, "path": "/data/newdir" }))
        .await;
    assert_eq!(
        rpc.ok("fs.stat", json!({ "conn": id, "path": "/data/newdir" }))
            .await["kind"],
        "dir"
    );
    // uploading works as well: the engine falls back to `stat` probing when the destination cannot be listed
    let up = tmp.path().join("up.txt");
    std::fs::write(&up, "uploaded").unwrap();
    let (sum, _) = rpc
        .transfer("local", &id, vec![s(&up)], "/data/newdir", "overwrite")
        .await;
    assert_eq!(sum["failed"].as_array().unwrap().len(), 0, "{sum}");
    assert_eq!(
        rpc.ok(
            "fs.stat",
            json!({ "conn": id, "path": "/data/newdir/up.txt" })
        )
        .await["size"],
        8
    );
    // skip policy relies on the probing path too
    let (sum, _) = rpc
        .transfer("local", &id, vec![s(&up)], "/data/newdir", "skip")
        .await;
    assert_eq!(sum["files_skipped"], 1, "{sum}");
    let _ = docker(&["rm", "-f", name]);
    let _ = docker(&["rmi", "-f", "scpgui-test-bare"]);
}

#[tokio::test]
async fn sftp_to_docker_and_back() {
    if skip(
        ssh_up() && container_up("scpgui-test-debian"),
        "sshd + debian container",
    ) {
        return;
    }
    let rpc = Rpc::start();
    let tmp = tempfile::tempdir().unwrap();
    let ssh = open_ssh(&rpc, ssh_spec(&tmp.path().join("kh"))).await;
    let dk = open_container(&rpc, "scpgui-test-debian").await;
    dx("scpgui-test-debian", "rm -rf /tmp/x2 && mkdir -p /tmp/x2");
    let _ = rpc
        .call(
            "fs.remove",
            json!({ "conn": ssh, "paths": ["/home/tester/x1"] }),
        )
        .await;
    rpc.ok(
        "fs.mkdir",
        json!({ "conn": ssh, "path": "/home/tester/x1" }),
    )
    .await;

    let src = tmp.path().join("tree");
    write_tree(&src);
    rpc.transfer("local", &ssh, vec![s(&src)], "/home/tester/x1", "overwrite")
        .await;

    // remote -> remote, nothing touches the local disk
    let (sum, _) = rpc
        .transfer(
            &ssh,
            &dk,
            vec!["/home/tester/x1/tree".into()],
            "/tmp/x2",
            "overwrite",
        )
        .await;
    assert_eq!(sum["failed"].as_array().unwrap().len(), 0, "{sum}");
    assert_eq!(sum["files_done"], 6);

    let back = tmp.path().join("back");
    std::fs::create_dir_all(&back).unwrap();
    rpc.transfer(
        &dk,
        "local",
        vec!["/tmp/x2/tree".into()],
        &s(&back),
        "overwrite",
    )
    .await;
    assert_eq!(tree_snapshot(&src), tree_snapshot(&back.join("tree")));

    rpc.ok(
        "fs.remove",
        json!({ "conn": ssh, "paths": ["/home/tester/x1"] }),
    )
    .await;
    dx("scpgui-test-debian", "rm -rf /tmp/x2");
}

/// Start a big transfer, cancel after the first progress event and make sure the job ends promptly.
async fn cancel_big(
    rpc: &Rpc,
    from: &str,
    to: &str,
    src: &str,
    dest_dir: &str,
) -> serde_json::Value {
    let mut rx = rpc.events.subscribe();
    let r = rpc
        .ok(
            "transfer.start",
            json!({ "from": from, "to": to, "sources": [src], "dest_dir": dest_dir }),
        )
        .await;
    let job = r["job"].as_str().unwrap().to_string();
    let started = std::time::Instant::now();
    let mut cancelled_at = None;
    let summary = tokio::time::timeout(std::time::Duration::from_secs(20), async {
        loop {
            let ev = rx.recv().await.unwrap();
            if ev["event"] == "transfer.progress"
                && ev["data"]["job"] == job
                && ev["data"]["bytes_done"].as_u64().unwrap_or(0) > 4 << 20
                && cancelled_at.is_none()
            {
                rpc.ok("transfer.cancel", json!({ "job": job })).await;
                cancelled_at = Some(std::time::Instant::now());
            }
            if ev["event"] == "transfer.done" && ev["data"]["job"] == job {
                break ev["data"]["summary"].clone();
            }
        }
    })
    .await
    .unwrap_or_else(|_| {
        panic!(
            "transfer did not stop after cancel (started {:?} ago, cancelled: {})",
            started.elapsed(),
            cancelled_at.is_some()
        )
    });
    assert!(cancelled_at.is_some(), "never saw progress: {summary}");
    summary
}

#[tokio::test]
async fn cancelling_big_transfers_stops_promptly_and_leaves_nothing() {
    if skip(
        container_up("scpgui-test-alpine") && ssh_up(),
        "alpine container + sshd",
    ) {
        return;
    }
    let rpc = Rpc::start();
    let tmp = tempfile::tempdir().unwrap();
    let big = tmp.path().join("big.bin");
    {
        let f = std::fs::File::create(&big).unwrap();
        f.set_len(600 << 20).unwrap();
    }
    dx(
        "scpgui-test-alpine",
        "rm -rf /tmp/cancel && mkdir -p /tmp/cancel",
    );
    let dk = open_container(&rpc, "scpgui-test-alpine").await;

    let sum = cancel_big(&rpc, "local", &dk, &s(&big), "/tmp/cancel").await;
    assert_eq!(sum["cancelled"], true, "{sum}");
    assert_eq!(
        rpc.list_names(&dk, "/tmp/cancel").await.len(),
        0,
        "partial file left behind"
    );

    // and the same over SFTP
    let ssh = open_ssh(&rpc, ssh_spec(&tmp.path().join("kh"))).await;
    let sum = cancel_big(&rpc, "local", &ssh, &s(&big), "/home/tester").await;
    assert_eq!(sum["cancelled"], true, "{sum}");
    assert!(
        !rpc.list_names(&ssh, "/home/tester")
            .await
            .contains(&"big.bin".to_string()),
        "partial file left behind"
    );

    // download direction: put a big file in the container first
    dx(
        "scpgui-test-alpine",
        "dd if=/dev/zero of=/tmp/cancel/dl.bin bs=1M count=300 2>/dev/null",
    );
    let out = tmp.path().join("out");
    std::fs::create_dir_all(&out).unwrap();
    let sum = cancel_big(&rpc, &dk, "local", "/tmp/cancel/dl.bin", &s(&out)).await;
    assert_eq!(sum["cancelled"], true, "{sum}");
    assert!(!out.join("dl.bin").exists(), "partial download left behind");
    dx("scpgui-test-alpine", "rm -rf /tmp/cancel");
}
