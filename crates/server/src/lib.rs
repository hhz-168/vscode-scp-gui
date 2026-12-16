//! JSON-RPC style server that exposes the backends and the transfer engine to a UI.
//!
//! Wire format: newline delimited JSON.
//! * request  `{"id":1,"method":"fs.list","params":{...}}`
//! * response `{"id":1,"result":...}` or `{"id":1,"error":{"code":"not_found","message":"..."}}`
//! * event    `{"event":"transfer.progress","data":{...}}`

mod methods;
mod stdio;

pub use stdio::serve;

use scpgui_core::backend::Backend;
use scpgui_core::error::{Error, Result};
use scpgui_core::local::LocalFs;
use serde::Serialize;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

/// Id of the always present local file system backend.
pub const LOCAL: &str = "local";

#[derive(Debug, Clone, Serialize)]
pub struct Event {
    pub event: String,
    pub data: Value,
}

pub(crate) struct Inner {
    pub conns: RwLock<HashMap<String, Arc<dyn Backend>>>,
    pub jobs: Mutex<HashMap<String, CancellationToken>>,
    pub seq: AtomicU64,
    pub events: mpsc::UnboundedSender<Event>,
}

#[derive(Clone)]
pub struct Server {
    pub(crate) inner: Arc<Inner>,
}

impl Server {
    pub fn new(events: mpsc::UnboundedSender<Event>) -> Self {
        let mut conns: HashMap<String, Arc<dyn Backend>> = HashMap::new();
        conns.insert(LOCAL.to_string(), Arc::new(LocalFs::new()));
        Self {
            inner: Arc::new(Inner {
                conns: RwLock::new(conns),
                jobs: Mutex::new(HashMap::new()),
                seq: AtomicU64::new(1),
                events,
            }),
        }
    }

    pub(crate) fn next_id(&self, prefix: &str) -> String {
        format!("{prefix}{}", self.inner.seq.fetch_add(1, Ordering::Relaxed))
    }

    pub(crate) fn emit(&self, event: &str, data: Value) {
        let _ = self.inner.events.send(Event {
            event: event.to_string(),
            data,
        });
    }

    pub(crate) fn backend(&self, id: &str) -> Result<Arc<dyn Backend>> {
        self.inner
            .conns
            .read()
            .unwrap()
            .get(id)
            .cloned()
            .ok_or_else(|| {
                Error::new(
                    scpgui_core::ErrorCode::NotConnected,
                    format!("Connection {id} is not open"),
                )
            })
    }

    /// Dispatch one request. Connection level failures additionally raise a `conn.lost` event.
    pub async fn handle(&self, method: &str, params: Value) -> Result<Value> {
        let conn_hint = params
            .get("conn")
            .and_then(Value::as_str)
            .map(str::to_string);
        let res = methods::dispatch(self, method, params).await;
        if let (Err(e), Some(conn)) = (&res, conn_hint) {
            if e.code == scpgui_core::ErrorCode::Connection && conn != LOCAL {
                self.emit(
                    "conn.lost",
                    serde_json::json!({ "id": conn, "message": e.message }),
                );
            }
        }
        res
    }

    /// Cancel running transfers and close all connections.
    pub async fn shutdown(&self) {
        for (_, t) in self.inner.jobs.lock().unwrap().drain() {
            t.cancel();
        }
        let conns: Vec<_> = self
            .inner
            .conns
            .write()
            .unwrap()
            .drain()
            .map(|(_, b)| b)
            .collect();
        for c in conns {
            c.close().await;
        }
    }
}
