use crate::{Event, Server};
use serde_json::{json, Value};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::mpsc;

/// Run the line protocol on any reader/writer pair until the reader hits EOF.
pub async fn serve<R, W>(reader: R, mut writer: W)
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin + Send + 'static,
{
    let (ev_tx, mut ev_rx) = mpsc::unbounded_channel::<Event>();
    let (out_tx, mut out_rx) = mpsc::unbounded_channel::<String>();
    let server = Server::new(ev_tx);

    // events -> output lines
    let fwd = out_tx.clone();
    let ev_task = tokio::spawn(async move {
        while let Some(ev) = ev_rx.recv().await {
            if let Ok(line) = serde_json::to_string(&ev) {
                if fwd.send(line).is_err() {
                    break;
                }
            }
        }
    });

    // single writer so lines never interleave
    let writer_task = tokio::spawn(async move {
        while let Some(line) = out_rx.recv().await {
            if writer.write_all(line.as_bytes()).await.is_err()
                || writer.write_all(b"\n").await.is_err()
            {
                break;
            }
            let _ = writer.flush().await;
        }
    });

    let mut lines = reader.lines();
    while let Ok(Some(line)) = lines.next_line().await {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let msg: Value = match serde_json::from_str(line) {
            Ok(v) => v,
            Err(e) => {
                tracing::warn!("bad json from client: {e}");
                continue;
            }
        };
        let id = msg.get("id").cloned().unwrap_or(Value::Null);
        let method = msg
            .get("method")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let params = msg.get("params").cloned().unwrap_or(Value::Null);
        let (server, out) = (server.clone(), out_tx.clone());
        tokio::spawn(async move {
            let reply = match server.handle(&method, params).await {
                Ok(result) => json!({ "id": id, "result": result }),
                Err(error) => json!({ "id": id, "error": error }),
            };
            let _ = out.send(reply.to_string());
        });
    }

    server.shutdown().await;
    drop(server);
    drop(out_tx);
    ev_task.abort();
    let _ = writer_task.await;
}
