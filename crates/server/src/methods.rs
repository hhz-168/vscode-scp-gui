use crate::{Server, LOCAL};
use scpgui_core::error::{Error, ErrorCode, Result};
use scpgui_core::spec::ConnSpec;
use scpgui_core::transfer::{self, ConflictPolicy, TransferRequest};
use scpgui_core::{Backend, BackendInfo, BackendKind};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

fn parse<T: DeserializeOwned>(params: Value) -> Result<T> {
    serde_json::from_value(params).map_err(|e| Error::invalid(format!("Bad parameters: {e}")))
}

fn to_value<T: Serialize>(v: T) -> Result<Value> {
    serde_json::to_value(v).map_err(|e| Error::internal(e.to_string()))
}

#[derive(Deserialize)]
struct ConnPath {
    conn: String,
    path: String,
}

#[derive(Deserialize)]
struct OpenParams {
    spec: ConnSpec,
}

#[derive(Deserialize)]
struct CloseParams {
    id: String,
}

#[derive(Deserialize)]
struct RemoveParams {
    conn: String,
    paths: Vec<String>,
    #[serde(default = "yes")]
    recursive: bool,
}

fn yes() -> bool {
    true
}

#[derive(Deserialize)]
struct RenameParams {
    conn: String,
    from: String,
    to: String,
}

#[derive(Deserialize)]
struct ChmodParams {
    conn: String,
    paths: Vec<String>,
    mode: u32,
    #[serde(default)]
    recursive: bool,
}

#[derive(Deserialize)]
struct PreflightParams {
    from: String,
    to: String,
    sources: Vec<String>,
    dest_dir: String,
}

#[derive(Deserialize)]
struct StartParams {
    from: String,
    to: String,
    sources: Vec<String>,
    dest_dir: String,
    #[serde(default)]
    conflict: ConflictPolicy,
    #[serde(default)]
    concurrency: Option<usize>,
}

#[derive(Deserialize)]
struct CancelParams {
    job: String,
}

#[derive(Deserialize, Default)]
struct ContainersParams {
    #[serde(default)]
    host: Option<String>,
}

async fn info_of(b: &Arc<dyn Backend>, label: String) -> Result<BackendInfo> {
    Ok(BackendInfo {
        kind: b.kind(),
        sep: b.sep(),
        home: b.home().await?,
        label,
    })
}

pub(crate) async fn dispatch(s: &Server, method: &str, params: Value) -> Result<Value> {
    match method {
        "ping" => Ok(json!({ "pong": true, "version": env!("CARGO_PKG_VERSION") })),

        "conn.info" => {
            let p: CloseParams = parse(params)?;
            let b = s.backend(&p.id)?;
            to_value(info_of(&b, p.id.clone()).await?)
        }

        "conn.open" => {
            let p: OpenParams = parse(params)?;
            let (backend, label): (Arc<dyn Backend>, String) = match &p.spec {
                ConnSpec::Ssh(spec) => {
                    let b = scpgui_sftp::connect_ssh(spec).await?;
                    let l = b.label().to_string();
                    (Arc::new(b), l)
                }
                ConnSpec::Docker(spec) => {
                    let b = scpgui_docker::connect(spec).await?;
                    let l = b.label().to_string();
                    (Arc::new(b), l)
                }
            };
            let info = info_of(&backend, label).await?;
            let id = s.next_id("c");
            s.inner.conns.write().unwrap().insert(id.clone(), backend);
            Ok(json!({ "id": id, "info": info }))
        }

        "conn.close" => {
            let p: CloseParams = parse(params)?;
            if p.id == LOCAL {
                return Err(Error::invalid("The local file system cannot be closed"));
            }
            let b = s.inner.conns.write().unwrap().remove(&p.id);
            if let Some(b) = b {
                b.close().await;
            }
            Ok(Value::Null)
        }

        "fs.list" => {
            let p: ConnPath = parse(params)?;
            let b = s.backend(&p.conn)?;
            let listing = b.list(&p.path).await?;
            let parent = b.parent(&listing.path);
            Ok(json!({ "path": listing.path, "parent": parent, "entries": listing.entries }))
        }

        "fs.stat" => {
            let p: ConnPath = parse(params)?;
            to_value(s.backend(&p.conn)?.stat(&p.path).await?)
        }

        "fs.mkdir" => {
            let p: ConnPath = parse(params)?;
            let b = s.backend(&p.conn)?;
            let path = b.normalize(&p.path);
            b.mkdir(&path).await?;
            Ok(json!({ "path": path }))
        }

        "fs.remove" => {
            let p: RemoveParams = parse(params)?;
            let b = s.backend(&p.conn)?;
            let mut failed = Vec::new();
            let mut removed = 0u64;
            for path in &p.paths {
                match b.remove(path, p.recursive).await {
                    Ok(()) => removed += 1,
                    Err(e) => failed.push(json!({ "path": path, "error": e })),
                }
            }
            Ok(json!({ "removed": removed, "failed": failed }))
        }

        "fs.rename" => {
            let p: RenameParams = parse(params)?;
            s.backend(&p.conn)?.rename(&p.from, &p.to).await?;
            Ok(Value::Null)
        }

        "fs.chmod" => {
            let p: ChmodParams = parse(params)?;
            let b = s.backend(&p.conn)?;
            let mut failed = Vec::new();
            let mut updated = 0u64;
            for path in &p.paths {
                match b.chmod(path, p.mode, p.recursive).await {
                    Ok(()) => updated += 1,
                    Err(e) => failed.push(json!({ "path": path, "error": e })),
                }
            }
            Ok(json!({ "updated": updated, "failed": failed }))
        }

        "transfer.preflight" => {
            let p: PreflightParams = parse(params)?;
            let (src, dst) = (s.backend(&p.from)?, s.backend(&p.to)?);
            to_value(
                transfer::preflight(src.as_ref(), dst.as_ref(), &p.sources, &p.dest_dir).await?,
            )
        }

        "transfer.start" => {
            let p: StartParams = parse(params)?;
            let (src, dst) = (s.backend(&p.from)?, s.backend(&p.to)?);
            // Docker uses one HTTP request per file, SCP opens one SSH channel per file; keep default modest.
            let default_conc = match (src.kind(), dst.kind()) {
                (BackendKind::Docker, _)
                | (_, BackendKind::Docker)
                | (BackendKind::Scp, _)
                | (_, BackendKind::Scp) => 4,
                _ => 6,
            };
            let req = TransferRequest {
                sources: p.sources,
                dest_dir: p.dest_dir,
                conflict: p.conflict,
                concurrency: p.concurrency.unwrap_or(default_conc),
            };
            let job = s.next_id("j");
            let cancel = CancellationToken::new();
            s.inner
                .jobs
                .lock()
                .unwrap()
                .insert(job.clone(), cancel.clone());
            let server = s.clone();
            let job2 = job.clone();
            tokio::spawn(async move {
                let emitter = server.clone();
                let jid = job2.clone();
                let summary = transfer::run(src, dst, req, cancel, move |ev| {
                    let mut data = serde_json::to_value(&ev).unwrap_or(Value::Null);
                    if let Value::Object(m) = &mut data {
                        m.insert("job".into(), Value::String(jid.clone()));
                    }
                    emitter.emit("transfer.progress", data);
                })
                .await;
                server.inner.jobs.lock().unwrap().remove(&job2);
                server.emit("transfer.done", json!({ "job": job2, "summary": summary }));
            });
            Ok(json!({ "job": job }))
        }

        "transfer.cancel" => {
            let p: CancelParams = parse(params)?;
            if let Some(t) = s.inner.jobs.lock().unwrap().get(&p.job) {
                t.cancel();
            }
            Ok(Value::Null)
        }

        "docker.containers" => {
            let p: ContainersParams = if params.is_null() {
                Default::default()
            } else {
                parse(params)?
            };
            to_value(scpgui_docker::list_containers(p.host.as_deref()).await?)
        }

        "ssh.config_hosts" => to_value(scpgui_core::ssh_config::load_default()),

        _ => Err(Error::new(
            ErrorCode::Unsupported,
            format!("Unknown method: {method}"),
        )),
    }
}
