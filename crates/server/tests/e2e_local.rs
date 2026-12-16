//! Protocol level tests that need no external services.

mod common;
use common::*;
use serde_json::json;

#[tokio::test]
async fn ping_and_unknown_method() {
    let rpc = Rpc::start();
    let r = rpc.ok("ping", json!({})).await;
    assert_eq!(r["pong"], true);
    assert_eq!(rpc.err_code("nope.nothing", json!({})).await, "unsupported");
    assert_eq!(
        rpc.err_code("fs.list", json!({ "conn": "c99", "path": "/" }))
            .await,
        "not_connected"
    );
    assert_eq!(
        rpc.err_code("fs.list", json!({ "wrong": 1 })).await,
        "invalid_argument"
    );
}

#[tokio::test]
async fn local_fs_operations() {
    let rpc = Rpc::start();
    let tmp = tempfile::tempdir().unwrap();
    let root = s(tmp.path());

    let made = rpc
        .ok(
            "fs.mkdir",
            json!({ "conn": "local", "path": format!("{root}/new folder") }),
        )
        .await;
    assert!(made["path"].as_str().unwrap().ends_with("new folder"));
    assert_eq!(rpc.list_names("local", &root).await, vec!["new folder"]);
    assert_eq!(
        rpc.err_code(
            "fs.mkdir",
            json!({ "conn": "local", "path": format!("{root}/new folder") })
        )
        .await,
        "already_exists"
    );

    rpc.ok("fs.rename", json!({ "conn": "local", "from": format!("{root}/new folder"), "to": format!("{root}/renamed") })).await;
    assert_eq!(rpc.list_names("local", &root).await, vec!["renamed"]);

    let r = rpc.ok("fs.remove", json!({ "conn": "local", "paths": [format!("{root}/renamed"), format!("{root}/ghost")] })).await;
    assert_eq!(r["removed"], 1);
    assert_eq!(r["failed"].as_array().unwrap().len(), 1);
    assert_eq!(r["failed"][0]["error"]["code"], "not_found");

    let l = rpc
        .ok("fs.list", json!({ "conn": "local", "path": root }))
        .await;
    assert!(l["parent"].is_string());
    assert_eq!(
        rpc.err_code(
            "fs.list",
            json!({ "conn": "local", "path": format!("{root}/missing") })
        )
        .await,
        "not_found"
    );
}

#[tokio::test]
async fn local_to_local_transfer_with_progress_events() {
    let rpc = Rpc::start();
    let tmp = tempfile::tempdir().unwrap();
    let (src, dst) = (tmp.path().join("src"), tmp.path().join("dst"));
    write_tree(&src);
    std::fs::create_dir_all(&dst).unwrap();

    let (summary, progress) = rpc
        .transfer("local", "local", vec![s(&src)], &s(&dst), "overwrite")
        .await;
    assert_eq!(summary["failed"].as_array().unwrap().len(), 0, "{summary}");
    assert_eq!(summary["cancelled"], false);
    assert_eq!(summary["files_done"], 6);
    assert!(progress.iter().any(|p| p["type"] == "started"));
    let last = progress
        .iter()
        .rev()
        .find(|p| p["type"] == "progress")
        .expect("progress event");
    assert_eq!(last["bytes_done"], last["bytes_total"]);
    assert_eq!(tree_snapshot(&src), tree_snapshot(&dst.join("src")));
    assert!(!dst.join("src").join("pwned").exists());

    // preflight sees the collision, rename policy keeps both
    let c = rpc
        .ok(
            "transfer.preflight",
            json!({ "from": "local", "to": "local", "sources": [s(&src)], "dest_dir": s(&dst) }),
        )
        .await;
    assert_eq!(c.as_array().unwrap().len(), 1);
    let (summary, _) = rpc
        .transfer("local", "local", vec![s(&src)], &s(&dst), "rename")
        .await;
    assert_eq!(summary["failed"].as_array().unwrap().len(), 0);
    assert_eq!(tree_snapshot(&src), tree_snapshot(&dst.join("src (1)")));
}

#[tokio::test]
async fn cancel_running_transfer() {
    let rpc = Rpc::start();
    let tmp = tempfile::tempdir().unwrap();
    let (src, dst) = (tmp.path().join("src"), tmp.path().join("dst"));
    std::fs::create_dir_all(&src).unwrap();
    std::fs::create_dir_all(&dst).unwrap();
    for i in 0..300 {
        std::fs::write(src.join(format!("f{i}.bin")), vec![7u8; 64 * 1024]).unwrap();
    }
    let mut rx = rpc.events.subscribe();
    let r = rpc
        .ok("transfer.start", json!({ "from": "local", "to": "local", "sources": [s(&src)], "dest_dir": s(&dst), "concurrency": 1 }))
        .await;
    let job = r["job"].as_str().unwrap().to_string();
    rpc.ok("transfer.cancel", json!({ "job": job })).await;
    let summary = loop {
        let ev = rx.recv().await.unwrap();
        if ev["event"] == "transfer.done" && ev["data"]["job"] == job {
            break ev["data"]["summary"].clone();
        }
    };
    // either it was cancelled in flight, or (very fast disk) it had already finished
    assert!(
        summary["cancelled"] == true || summary["files_done"] == 300,
        "{summary}"
    );
}

#[tokio::test]
async fn ssh_config_hosts_and_containers_do_not_crash() {
    let rpc = Rpc::start();
    assert!(rpc.ok("ssh.config_hosts", json!({})).await.is_array());
    // Docker may not run on every dev machine: only the error shape matters.
    match rpc.call("docker.containers", json!({})).await {
        Ok(v) => assert!(v.is_array()),
        Err(e) => assert!(e["code"].is_string()),
    }
}
