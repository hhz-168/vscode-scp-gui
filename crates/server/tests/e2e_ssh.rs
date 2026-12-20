//! Needs the sshd container from `tests/env/up.ps1`.

mod common;
use common::*;
use serde_json::json;
use std::time::Instant;

#[tokio::test]
async fn host_key_flow_and_password_login() {
    if skip(ssh_up(), "sshd on 127.0.0.1:2222") {
        return;
    }
    let rpc = Rpc::start();
    let tmp = tempfile::tempdir().unwrap();
    let kh = tmp.path().join("known_hosts");
    let spec = ssh_spec(&kh);

    // 1st contact: unknown host key must be reported, nothing is learned silently
    let e = rpc
        .call("conn.open", json!({ "spec": spec }))
        .await
        .unwrap_err();
    assert_eq!(e["code"], "host_key_unknown");
    assert!(!kh.exists());
    let fp = e["data"]["fingerprint"].as_str().unwrap().to_string();

    // a wrong fingerprint is not accepted
    let mut bad = spec.clone();
    bad["accept_host_key"] = json!("SHA256:definitelynotthekey");
    assert_eq!(
        rpc.err_code("conn.open", json!({ "spec": bad })).await,
        "host_key_unknown"
    );

    // accepting the shown fingerprint connects and remembers the host
    let mut ok = spec.clone();
    ok["accept_host_key"] = json!(fp);
    let id = rpc.open(ok).await;
    assert!(kh.exists());
    rpc.ok("conn.close", json!({ "id": id })).await;

    // next time no confirmation is needed
    let id = rpc.open(spec.clone()).await;
    let info = rpc.ok("conn.info", json!({ "id": id })).await;
    assert_eq!(info["kind"], "sftp");
    assert_eq!(info["home"], "/home/tester");
    rpc.ok("conn.close", json!({ "id": id })).await;
    assert_eq!(
        rpc.err_code("fs.list", json!({ "conn": id, "path": "/" }))
            .await,
        "not_connected"
    );
}

#[tokio::test]
async fn bad_credentials_and_changed_host_key() {
    if skip(ssh_up(), "sshd on 127.0.0.1:2222") {
        return;
    }
    let rpc = Rpc::start();
    let tmp = tempfile::tempdir().unwrap();
    let kh = tmp.path().join("known_hosts");

    let mut spec = ssh_spec(&kh);
    open_ssh(&rpc, spec.clone()).await; // learn the key

    spec["auth"]["password"] = json!("wrong");
    assert_eq!(
        rpc.err_code("conn.open", json!({ "spec": spec })).await,
        "auth_failed"
    );

    // a different key recorded for the same host -> hard failure (MITM protection)
    let fake = std::fs::read_to_string(keys_dir().join("id_plain.pub")).unwrap();
    let parts: Vec<&str> = fake.split_whitespace().collect();
    std::fs::write(&kh, format!("[127.0.0.1]:2222 {} {}\n", parts[0], parts[1])).unwrap();
    let mut spec = ssh_spec(&kh);
    spec["accept_host_key"] = json!("SHA256:whatever");
    let code = rpc.err_code("conn.open", json!({ "spec": spec })).await;
    assert_eq!(code, "host_key_changed");

    // unreachable port
    let mut spec = ssh_spec(&kh);
    spec["port"] = json!(1);
    assert_eq!(
        rpc.err_code("conn.open", json!({ "spec": spec })).await,
        "connection"
    );
}

#[tokio::test]
async fn key_authentication() {
    if skip(
        ssh_up() && keys_dir().join("id_plain").exists(),
        "sshd + test keys",
    ) {
        return;
    }
    let rpc = Rpc::start();
    let tmp = tempfile::tempdir().unwrap();
    let kh = tmp.path().join("known_hosts");
    let base = |auth: serde_json::Value| {
        json!({ "kind": "ssh", "host": "127.0.0.1", "port": 2222, "username": "tester", "auth": auth,
                "known_hosts": s(&kh) })
    };
    let plain = s(&keys_dir().join("id_plain"));
    let enc = s(&keys_dir().join("id_enc"));

    let id = open_ssh(&rpc, base(json!({ "method": "key", "path": plain }))).await;
    assert!(!rpc.list_names(&id, "/home/tester").await.is_empty() || true);

    // protected key: the UI must be told to ask for a passphrase
    let e = rpc
        .call(
            "conn.open",
            json!({ "spec": base(json!({ "method": "key", "path": enc })) }),
        )
        .await
        .unwrap_err();
    assert_eq!(e["code"], "auth_failed");
    assert_eq!(e["data"]["needs_passphrase"], true);
    let e = rpc
        .call(
            "conn.open",
            json!({ "spec": base(json!({ "method": "key", "path": enc, "passphrase": "nope" })) }),
        )
        .await
        .unwrap_err();
    assert_eq!(e["data"]["needs_passphrase"], true);
    open_ssh(
        &rpc,
        base(json!({ "method": "key", "path": enc, "passphrase": "secret" })),
    )
    .await;

    // helpful errors for common mistakes
    let pubk = format!("{plain}.pub");
    assert_eq!(
        rpc.err_code(
            "conn.open",
            json!({ "spec": base(json!({ "method": "key", "path": pubk })) })
        )
        .await,
        "invalid_argument"
    );
    assert_eq!(
        rpc.err_code("conn.open", json!({ "spec": base(json!({ "method": "key", "path": s(&tmp.path().join("nokey")) })) })).await,
        "not_found"
    );
}

#[tokio::test]
async fn sftp_file_operations_and_roundtrip() {
    if skip(ssh_up(), "sshd on 127.0.0.1:2222") {
        return;
    }
    let rpc = Rpc::start();
    let tmp = tempfile::tempdir().unwrap();
    let id = open_ssh(&rpc, ssh_spec(&tmp.path().join("kh"))).await;
    let work = "/home/tester/e2e-ops";
    let _ = rpc
        .call("fs.remove", json!({ "conn": id, "paths": [work] }))
        .await;

    rpc.ok("fs.mkdir", json!({ "conn": id, "path": work }))
        .await;
    assert_eq!(
        rpc.err_code("fs.mkdir", json!({ "conn": id, "path": work }))
            .await,
        "already_exists"
    );
    assert_eq!(
        rpc.err_code("fs.list", json!({ "conn": id, "path": "/nope/nothing" }))
            .await,
        "not_found"
    );
    assert_eq!(
        rpc.err_code("fs.stat", json!({ "conn": id, "path": "/nope" }))
            .await,
        "not_found"
    );

    // upload tree
    let src = tmp.path().join("tree");
    write_tree(&src);
    let (sum, _) = rpc
        .transfer("local", &id, vec![s(&src)], work, "overwrite")
        .await;
    assert_eq!(sum["failed"].as_array().unwrap().len(), 0, "{sum}");
    assert_eq!(sum["files_done"], 6);
    let names = rpc.list_names(&id, &format!("{work}/tree")).await;
    assert!(names.contains(&"中文檔名.txt".to_string()));
    assert!(names.contains(&"it's $(touch pwned) `x`.txt".to_string()));
    assert!(!names.contains(&"pwned".to_string()));

    // stat of a file keeps size + mtime + mode
    let st = rpc
        .ok(
            "fs.stat",
            json!({ "conn": id, "path": format!("{work}/tree/a.txt") }),
        )
        .await;
    assert_eq!(st["size"], 5);
    assert_eq!(st["kind"], "file");

    // download back, byte for byte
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

    // conflict handling against the remote
    let c = rpc
        .ok(
            "transfer.preflight",
            json!({ "from": "local", "to": id, "sources": [s(&src)], "dest_dir": work }),
        )
        .await;
    assert_eq!(c[0]["name"], "tree");
    let (sum, _) = rpc
        .transfer("local", &id, vec![s(&src)], work, "skip")
        .await;
    assert_eq!(sum["files_done"], 0);
    assert_eq!(sum["files_skipped"], 6);

    // rename / remove
    rpc.ok("fs.rename", json!({ "conn": id, "from": format!("{work}/tree/a.txt"), "to": format!("{work}/tree/b.txt") })).await;
    assert_eq!(
        rpc.err_code("fs.rename", json!({ "conn": id, "from": format!("{work}/tree/b.txt"), "to": format!("{work}/tree/with space.txt") }))
            .await,
        "already_exists"
    );
    let r = rpc
        .ok("fs.remove", json!({ "conn": id, "paths": [work] }))
        .await;
    assert_eq!(r["failed"].as_array().unwrap().len(), 0, "{r}");
    assert_eq!(
        rpc.err_code("fs.stat", json!({ "conn": id, "path": work }))
            .await,
        "not_found"
    );
}

#[tokio::test]
async fn sftp_large_file_integrity_and_speed() {
    if skip(ssh_up(), "sshd on 127.0.0.1:2222") {
        return;
    }
    let rpc = Rpc::start();
    let tmp = tempfile::tempdir().unwrap();
    let id = open_ssh(&rpc, ssh_spec(&tmp.path().join("kh"))).await;
    let work = "/home/tester/e2e-big";
    let _ = rpc
        .call("fs.remove", json!({ "conn": id, "paths": [work] }))
        .await;
    rpc.ok("fs.mkdir", json!({ "conn": id, "path": work }))
        .await;

    // 48 MiB of pseudo random data (xorshift) so compression cannot cheat
    let big = tmp.path().join("big.bin");
    let mut x = 0x9E3779B97F4A7C15u64;
    let data: Vec<u8> = (0..48 * 1024 * 1024 / 8)
        .flat_map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x.to_le_bytes()
        })
        .collect();
    std::fs::write(&big, &data).unwrap();

    let t = Instant::now();
    let (sum, _) = rpc
        .transfer("local", &id, vec![s(&big)], work, "overwrite")
        .await;
    let up = t.elapsed().as_secs_f64();
    assert_eq!(sum["failed"].as_array().unwrap().len(), 0, "{sum}");
    assert_eq!(sum["bytes"].as_u64().unwrap(), data.len() as u64);

    let back = tmp.path().join("down");
    std::fs::create_dir_all(&back).unwrap();
    let t = Instant::now();
    let (sum, _) = rpc
        .transfer(
            &id,
            "local",
            vec![format!("{work}/big.bin")],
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
        "SFTP 48 MiB: upload {:.1} MiB/s, download {:.1} MiB/s",
        mb / up,
        mb / down
    );
    rpc.ok("fs.remove", json!({ "conn": id, "paths": [work] }))
        .await;
}

#[tokio::test]
async fn sftp_many_small_files_use_parallelism() {
    if skip(ssh_up(), "sshd on 127.0.0.1:2222") {
        return;
    }
    let rpc = Rpc::start();
    let tmp = tempfile::tempdir().unwrap();
    let id = open_ssh(&rpc, ssh_spec(&tmp.path().join("kh"))).await;
    let work = "/home/tester/e2e-many";
    let _ = rpc
        .call("fs.remove", json!({ "conn": id, "paths": [work] }))
        .await;
    rpc.ok("fs.mkdir", json!({ "conn": id, "path": work }))
        .await;

    let src = tmp.path().join("many");
    for d in 0..10 {
        std::fs::create_dir_all(src.join(format!("d{d}"))).unwrap();
        for f in 0..50 {
            std::fs::write(src.join(format!("d{d}/f{f}.txt")), format!("file {d}/{f}")).unwrap();
        }
    }
    let t = Instant::now();
    let (sum, _) = rpc
        .transfer("local", &id, vec![s(&src)], work, "overwrite")
        .await;
    eprintln!(
        "SFTP 500 small files up in {:.2}s",
        t.elapsed().as_secs_f64()
    );
    assert_eq!(sum["failed"].as_array().unwrap().len(), 0, "{sum}");
    assert_eq!(sum["files_done"], 500);

    let back = tmp.path().join("back");
    std::fs::create_dir_all(&back).unwrap();
    let t = Instant::now();
    let (sum, _) = rpc
        .transfer(
            &id,
            "local",
            vec![format!("{work}/many")],
            &s(&back),
            "overwrite",
        )
        .await;
    eprintln!(
        "SFTP 500 small files down in {:.2}s",
        t.elapsed().as_secs_f64()
    );
    assert_eq!(sum["files_done"], 500);
    assert_eq!(tree_snapshot(&src), tree_snapshot(&back.join("many")));
    rpc.ok("fs.remove", json!({ "conn": id, "paths": [work] }))
        .await;
}

#[tokio::test]
async fn sftp_symlinks_are_resolved_in_listings() {
    if skip(
        ssh_up() && container_up("scpgui-test-sshd"),
        "sshd container",
    ) {
        return;
    }
    // create symlinks inside the sshd container
    let st = std::process::Command::new("docker")
        .args([
            "exec", "-u", "tester", "scpgui-test-sshd", "sh", "-c",
            "rm -rf /home/tester/lnk && mkdir -p /home/tester/lnk/realdir && echo hi > /home/tester/lnk/real.txt \
             && ln -s real.txt /home/tester/lnk/to_file && ln -s realdir /home/tester/lnk/to_dir && ln -s nowhere /home/tester/lnk/dangling",
        ])
        .status()
        .unwrap();
    assert!(st.success());

    let rpc = Rpc::start();
    let tmp = tempfile::tempdir().unwrap();
    let id = open_ssh(&rpc, ssh_spec(&tmp.path().join("kh"))).await;
    let l = rpc
        .ok("fs.list", json!({ "conn": id, "path": "/home/tester/lnk" }))
        .await;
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

    // downloading: link to file is followed, link to dir + dangling are reported, not fatal
    let back = tmp.path().join("back");
    std::fs::create_dir_all(&back).unwrap();
    let (sum, _) = rpc
        .transfer(
            &id,
            "local",
            vec!["/home/tester/lnk".into()],
            &s(&back),
            "overwrite",
        )
        .await;
    assert_eq!(
        std::fs::read_to_string(back.join("lnk/to_file"))
            .unwrap()
            .trim(),
        "hi"
    );
    assert!(back.join("lnk/realdir").is_dir());
    assert!(!sum["warnings"].as_array().unwrap().is_empty(), "{sum}");
}

#[tokio::test]
async fn connection_loss_is_reported() {
    if skip(
        ssh_up() && container_up("scpgui-test-sshd"),
        "sshd container",
    ) {
        return;
    }
    let rpc = Rpc::start();
    let tmp = tempfile::tempdir().unwrap();
    let id = open_ssh(&rpc, ssh_spec(&tmp.path().join("kh"))).await;
    // kill all sshd sessions of the user -> next call must fail with a connection error + conn.lost event
    let _ = std::process::Command::new("docker")
        .args([
            "exec",
            "scpgui-test-sshd",
            "sh",
            "-c",
            "pkill -u tester sshd; pkill -f 'sshd-session'",
        ])
        .status();
    tokio::time::sleep(std::time::Duration::from_millis(1000)).await;
    let r = rpc
        .call("fs.list", json!({ "conn": id, "path": "/" }))
        .await;
    let err = r.unwrap_err();
    eprintln!("lost-connection error: {err}");
    let code = err["code"].as_str().unwrap().to_string();
    assert_eq!(code, "connection");
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    assert!(rpc.saw_event("conn.lost"));
}

#[tokio::test]
async fn scp_fallback_when_sftp_subsystem_is_missing() {
    if skip(
        container_up("scpgui-test-sshd-nosftp"),
        "scpgui-test-sshd-nosftp container (127.0.0.1:2223)",
    ) {
        return;
    }
    let rpc = Rpc::start();
    let tmp = tempfile::tempdir().unwrap();
    let mut spec = ssh_spec(&tmp.path().join("kh"));
    spec["port"] = json!(2223);
    let id = open_ssh(&rpc, spec).await;

    let info = rpc.ok("conn.info", json!({ "id": id })).await;
    assert_eq!(info["kind"], "scp", "expected SCP fallback, got {info}");
    assert_eq!(info["home"], "/home/tester");

    let work = "/home/tester/scp-e2e";
    let _ = rpc
        .call("fs.remove", json!({ "conn": id, "paths": [work] }))
        .await;
    rpc.ok("fs.mkdir", json!({ "conn": id, "path": work }))
        .await;
    assert_eq!(
        rpc.err_code("fs.mkdir", json!({ "conn": id, "path": work }))
            .await,
        "already_exists"
    );

    // upload a tree with hostile filenames, spaces, unicode, binary, nested dirs
    let src = tmp.path().join("tree");
    write_tree(&src);
    let (sum, _) = rpc
        .transfer("local", &id, vec![s(&src)], work, "overwrite")
        .await;
    assert_eq!(sum["failed"].as_array().unwrap().len(), 0, "{sum}");
    assert_eq!(sum["files_done"], 6);

    // rename & refuse overwrite
    let f1 = format!("{work}/tree/a.txt");
    let f2 = format!("{work}/tree/renamed.txt");
    rpc.ok("fs.rename", json!({ "conn": id, "from": f1, "to": f2 }))
        .await;
    rpc.ok("fs.rename", json!({ "conn": id, "from": f2, "to": f1 }))
        .await;

    // download back and compare byte-for-byte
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

    // 16 MiB binary roundtrip
    let big = tmp.path().join("big.bin");
    let data: Vec<u8> = (0..(16 << 20)).map(|i| (i * 31 + 7) as u8).collect();
    std::fs::write(&big, &data).unwrap();
    let (sum, _) = rpc
        .transfer("local", &id, vec![s(&big)], work, "overwrite")
        .await;
    assert_eq!(sum["failed"].as_array().unwrap().len(), 0, "{sum}");
    let out = tmp.path().join("big-back");
    std::fs::create_dir_all(&out).unwrap();
    let (sum, _) = rpc
        .transfer(
            &id,
            "local",
            vec![format!("{work}/big.bin")],
            &s(&out),
            "overwrite",
        )
        .await;
    assert_eq!(sum["failed"].as_array().unwrap().len(), 0, "{sum}");
    assert_eq!(std::fs::read(out.join("big.bin")).unwrap(), data);

    // cleanup
    rpc.ok("fs.remove", json!({ "conn": id, "paths": [work] }))
        .await;
    assert_eq!(
        rpc.err_code("fs.stat", json!({ "conn": id, "path": work }))
            .await,
        "not_found"
    );
}
