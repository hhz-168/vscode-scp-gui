//! Backend agnostic transfer engine: scan -> create directories -> copy files concurrently.

use crate::backend::Backend;
use crate::error::{Error, ErrorCode, Result};
use crate::io::ProgressReader;
use crate::types::{Entry, Kind, WriteMeta};
use futures::stream::{self, StreamExt};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ConflictPolicy {
    /// Replace existing files (directories are merged).
    #[default]
    Overwrite,
    /// Keep existing files, only transfer what is missing.
    Skip,
    /// Put colliding top level items next to the old ones as `name (1)`.
    Rename,
}

fn default_concurrency() -> usize {
    4
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TransferRequest {
    /// Absolute paths on the source backend.
    pub sources: Vec<String>,
    /// Existing directory on the destination backend.
    pub dest_dir: String,
    #[serde(default)]
    pub conflict: ConflictPolicy,
    #[serde(default = "default_concurrency")]
    pub concurrency: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum TransferEvent {
    Scanning {
        files: u64,
        dirs: u64,
        bytes: u64,
    },
    Started {
        files_total: u64,
        bytes_total: u64,
    },
    Progress {
        bytes_done: u64,
        bytes_total: u64,
        files_done: u64,
        files_total: u64,
        speed: f64,
        current: Vec<String>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Failure {
    pub path: String,
    pub error: Error,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Summary {
    pub files_done: u64,
    pub files_skipped: u64,
    pub files_total: u64,
    pub bytes: u64,
    pub failed: Vec<Failure>,
    pub warnings: Vec<String>,
    pub cancelled: bool,
    pub elapsed_ms: u64,
}

impl Summary {
    pub fn ok(&self) -> bool {
        self.failed.is_empty() && !self.cancelled
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConflictInfo {
    pub name: String,
    pub src_kind: Kind,
    pub dst_kind: Kind,
}

/// Which of the top level `sources` already exist in `dest_dir`.
pub async fn preflight(
    src: &dyn Backend,
    dst: &dyn Backend,
    sources: &[String],
    dest_dir: &str,
) -> Result<Vec<ConflictInfo>> {
    let existing = Existing::of(dst, dest_dir).await?;
    let mut out = Vec::new();
    for s in sources {
        let e = src.stat(s).await?;
        if let Some(d) = existing.get(dst, dest_dir, &e.name).await {
            out.push(ConflictInfo {
                name: e.name.clone(),
                src_kind: e.effective_kind(),
                dst_kind: d.effective_kind(),
            });
        }
    }
    Ok(out)
}

/// `name (1).ext`, `name (2).ext` ... that is not in `taken`.
pub fn unique_name(name: &str, taken: impl Fn(&str) -> bool) -> String {
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    };
    (1u32..)
        .map(|n| format!("{stem} ({n}){ext}"))
        .find(|c| !taken(c))
        .expect("unbounded iterator")
}

fn unique_name_n(name: &str, n: u32) -> String {
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    };
    format!("{stem} ({n}){ext}")
}

struct FileTask {
    src: String,
    dst: String,
    size: u64,
    mode: Option<u32>,
    mtime: Option<i64>,
    display: String,
}

#[derive(Default)]
struct Plan {
    dirs: Vec<String>,
    files: Vec<FileTask>,
    bytes: u64,
    skipped: u64,
    failures: Vec<Failure>,
    warnings: Vec<String>,
}

type EventFn = Arc<dyn Fn(TransferEvent) + Send + Sync>;

struct ScanTicker {
    last: Instant,
    emit: EventFn,
}

impl ScanTicker {
    fn tick(&mut self, plan: &Plan) {
        if self.last.elapsed() >= Duration::from_millis(200) {
            self.last = Instant::now();
            (self.emit)(TransferEvent::Scanning {
                files: plan.files.len() as u64,
                dirs: plan.dirs.len() as u64,
                bytes: plan.bytes,
            });
        }
    }
}

fn check_cancel(cancel: &CancellationToken) -> Result<()> {
    if cancel.is_cancelled() {
        Err(Error::cancelled())
    } else {
        Ok(())
    }
}

/// What already exists inside a destination directory.
enum Existing {
    /// The directory itself is new, nothing can exist in it.
    Nothing,
    Map(HashMap<String, Entry>),
    /// Listing is impossible (container without `find`): probe every name with `stat`.
    Probe,
}

impl Existing {
    async fn of(b: &dyn Backend, dir: &str) -> Result<Existing> {
        match b.list(dir).await {
            Ok(l) => Ok(Existing::Map(
                l.entries.into_iter().map(|e| (e.name.clone(), e)).collect(),
            )),
            Err(e) if e.code == ErrorCode::Unsupported => {
                // still must be an existing directory
                let st = b.stat(dir).await?;
                if st.is_dir() {
                    Ok(Existing::Probe)
                } else {
                    Err(Error::new(
                        ErrorCode::NotADirectory,
                        format!("Not a directory: {dir}"),
                    ))
                }
            }
            Err(e) => Err(e),
        }
    }

    async fn get(&self, b: &dyn Backend, dir: &str, name: &str) -> Option<Entry> {
        match self {
            Existing::Nothing => None,
            Existing::Map(m) => m.get(name).cloned(),
            Existing::Probe => b.stat(&b.join(dir, name)).await.ok(),
        }
    }
}

async fn build_plan(
    src: &dyn Backend,
    dst: &dyn Backend,
    req: &TransferRequest,
    cancel: &CancellationToken,
    emit: &EventFn,
) -> Result<Plan> {
    let mut plan = Plan::default();
    let mut ticker = ScanTicker {
        last: Instant::now(),
        emit: emit.clone(),
    };
    let top_existing = Existing::of(dst, &req.dest_dir).await?;

    for spath in &req.sources {
        check_cancel(cancel)?;
        let entry = match src.stat(spath).await {
            Ok(e) => e,
            Err(e) => {
                plan.failures.push(Failure {
                    path: spath.clone(),
                    error: e,
                });
                continue;
            }
        };
        let kind = entry.effective_kind();
        if !matches!(kind, Kind::File | Kind::Dir) {
            plan.warnings
                .push(format!("Skipped {} (unsupported file type)", entry.name));
            continue;
        }
        let mut name = entry.name.clone();
        let mut existing = top_existing.get(dst, &req.dest_dir, &name).await;
        if existing.is_some() && req.conflict == ConflictPolicy::Rename {
            // find a free name (async, so no closure helper here)
            let mut n = 1u32;
            loop {
                let cand = unique_name_n(&entry.name, n);
                if top_existing.get(dst, &req.dest_dir, &cand).await.is_none() {
                    name = cand;
                    break;
                }
                n += 1;
            }
            existing = None;
        }
        let dpath = dst.join(&req.dest_dir, &name);

        match (kind, existing.as_ref().map(|e| e.effective_kind())) {
            (Kind::File, None) => push_file(&mut plan, &entry, spath, &dpath, &name),
            (Kind::File, Some(Kind::File)) => {
                if req.conflict == ConflictPolicy::Skip {
                    plan.skipped += 1;
                } else {
                    push_file(&mut plan, &entry, spath, &dpath, &name);
                }
            }
            (Kind::Dir, None) => {
                plan.dirs.push(dpath.clone());
                walk(
                    src,
                    dst,
                    req,
                    cancel,
                    &mut plan,
                    &mut ticker,
                    spath,
                    &dpath,
                    Existing::Nothing,
                )
                .await?;
            }
            (Kind::Dir, Some(Kind::Dir)) => {
                let ex = Existing::of(dst, &dpath).await?;
                walk(
                    src,
                    dst,
                    req,
                    cancel,
                    &mut plan,
                    &mut ticker,
                    spath,
                    &dpath,
                    ex,
                )
                .await?;
            }
            (_, None) => {}
            (k, Some(dk)) => {
                plan.failures.push(Failure {
                    path: spath.clone(),
                    error: Error::new(
                        ErrorCode::AlreadyExists,
                        format!(
                            "Cannot replace a {} with a {}: {name}",
                            kind_word(dk),
                            kind_word(k)
                        ),
                    ),
                });
            }
        }
        ticker.tick(&plan);
    }
    Ok(plan)
}

fn kind_word(k: Kind) -> &'static str {
    match k {
        Kind::Dir => "folder",
        _ => "file",
    }
}

fn push_file(plan: &mut Plan, e: &Entry, src: &str, dst: &str, display: &str) {
    plan.bytes += e.size;
    plan.files.push(FileTask {
        src: src.to_string(),
        dst: dst.to_string(),
        size: e.size,
        mode: e.mode,
        mtime: e.mtime,
        display: display.to_string(),
    });
}

#[allow(clippy::too_many_arguments)]
async fn walk(
    src: &dyn Backend,
    dst: &dyn Backend,
    req: &TransferRequest,
    cancel: &CancellationToken,
    plan: &mut Plan,
    ticker: &mut ScanTicker,
    src_root: &str,
    dst_root: &str,
    dst_root_existing: Existing,
) -> Result<()> {
    let mut stack: Vec<(String, String, Existing)> = vec![(
        src_root.to_string(),
        dst_root.to_string(),
        dst_root_existing,
    )];
    while let Some((sdir, ddir, existing)) = stack.pop() {
        check_cancel(cancel)?;
        let listing = match src.list(&sdir).await {
            Ok(l) => l,
            Err(e) => {
                plan.failures.push(Failure {
                    path: sdir.clone(),
                    error: e,
                });
                continue;
            }
        };
        let mut children = listing.entries;
        children.sort_by(|a, b| a.name.cmp(&b.name));
        for child in children {
            let spath = src.join(&sdir, &child.name);
            let dpath = dst.join(&ddir, &child.name);
            let ex = existing.get(dst, &ddir, &child.name).await;
            match child.effective_kind() {
                Kind::File => match ex.as_ref().map(|e| e.effective_kind()) {
                    None => push_file(
                        plan,
                        &child,
                        &spath,
                        &dpath,
                        &display_rel(src_root, &spath, src),
                    ),
                    Some(Kind::File) => {
                        if req.conflict == ConflictPolicy::Skip {
                            plan.skipped += 1;
                        } else {
                            push_file(
                                plan,
                                &child,
                                &spath,
                                &dpath,
                                &display_rel(src_root, &spath, src),
                            );
                        }
                    }
                    Some(_) => plan.failures.push(Failure {
                        path: spath,
                        error: Error::new(
                            ErrorCode::AlreadyExists,
                            format!("A folder named {} exists", child.name),
                        ),
                    }),
                },
                Kind::Dir if child.kind == Kind::Symlink => {
                    plan.warnings
                        .push(format!("Skipped symlinked folder {spath}"));
                }
                Kind::Dir => match ex.as_ref().map(|e| e.effective_kind()) {
                    None => {
                        plan.dirs.push(dpath.clone());
                        stack.push((spath, dpath, Existing::Nothing));
                    }
                    Some(Kind::Dir) => match Existing::of(dst, &dpath).await {
                        Ok(m) => stack.push((spath, dpath, m)),
                        Err(e) => plan.failures.push(Failure {
                            path: spath,
                            error: e,
                        }),
                    },
                    Some(_) => plan.failures.push(Failure {
                        path: spath,
                        error: Error::new(
                            ErrorCode::AlreadyExists,
                            format!("A file named {} exists", child.name),
                        ),
                    }),
                },
                _ => plan
                    .warnings
                    .push(format!("Skipped {spath} (unsupported file type)")),
            }
        }
        ticker.tick(plan);
    }
    Ok(())
}

fn display_rel(root: &str, full: &str, b: &dyn Backend) -> String {
    let base = b.parent(root).unwrap_or_default();
    full.strip_prefix(&base)
        .unwrap_or(full)
        .trim_start_matches(['/', '\\'])
        .to_string()
}

struct Shared {
    bytes: Arc<AtomicU64>,
    files_done: AtomicU64,
    current: Mutex<Vec<String>>,
}

async fn copy_one(
    src: &dyn Backend,
    dst: &dyn Backend,
    t: &FileTask,
    shared: &Shared,
    cancel: &CancellationToken,
) -> Result<()> {
    check_cancel(cancel)?;
    let h = src.read(&t.src).await?;
    let meta = WriteMeta {
        size: h.size,
        mode: t.mode,
        mtime: t.mtime,
    };
    let reader = ProgressReader::new(h.reader, shared.bytes.clone(), cancel.clone());
    let res = dst.write(&t.dst, &meta, Box::new(reader)).await;
    if res.is_err() {
        // never leave half written files behind
        let _ = dst.remove(&t.dst, false).await;
    }
    res
}

/// Run a transfer. Never fails as a whole: problems are reported in the [`Summary`].
pub async fn run(
    src: Arc<dyn Backend>,
    dst: Arc<dyn Backend>,
    req: TransferRequest,
    cancel: CancellationToken,
    emit: impl Fn(TransferEvent) + Send + Sync + 'static,
) -> Summary {
    let started = Instant::now();
    let emit: EventFn = Arc::new(emit);
    let mut summary = Summary::default();

    let plan = match build_plan(src.as_ref(), dst.as_ref(), &req, &cancel, &emit).await {
        Ok(p) => p,
        Err(e) => {
            if e.is_cancelled() {
                summary.cancelled = true;
            } else {
                summary.failed.push(Failure {
                    path: req.dest_dir.clone(),
                    error: e,
                });
            }
            summary.elapsed_ms = started.elapsed().as_millis() as u64;
            return summary;
        }
    };
    let Plan {
        dirs,
        files,
        bytes,
        skipped,
        failures,
        warnings,
    } = plan;
    summary.files_skipped = skipped;
    summary.failed = failures;
    summary.warnings = warnings;
    summary.files_total = files.len() as u64;
    let files_total = files.len() as u64;
    emit(TransferEvent::Started {
        files_total,
        bytes_total: bytes,
    });

    // directories first (parents are always listed before their children)
    for d in &dirs {
        if cancel.is_cancelled() {
            break;
        }
        if let Err(e) = dst.mkdir(d).await {
            if e.code != ErrorCode::AlreadyExists {
                summary.failed.push(Failure {
                    path: d.clone(),
                    error: e,
                });
            }
        }
    }

    let shared = Arc::new(Shared {
        bytes: Arc::new(AtomicU64::new(0)),
        files_done: AtomicU64::new(0),
        current: Mutex::new(Vec::new()),
    });

    let stop = CancellationToken::new();
    let ticker = {
        let shared = shared.clone();
        let emit = emit.clone();
        let stop = stop.clone();
        tokio::spawn(async move {
            let mut iv = tokio::time::interval(Duration::from_millis(150));
            let mut last = (Instant::now(), 0u64);
            let mut speed = 0f64;
            loop {
                tokio::select! {
                    _ = iv.tick() => {}
                    _ = stop.cancelled() => break,
                }
                let now = Instant::now();
                let done = shared.bytes.load(Ordering::Relaxed);
                let dt = now.duration_since(last.0).as_secs_f64();
                if dt > 0.0 {
                    let inst = (done.saturating_sub(last.1)) as f64 / dt;
                    speed = if speed == 0.0 {
                        inst
                    } else {
                        speed * 0.7 + inst * 0.3
                    };
                }
                last = (now, done);
                let current = shared
                    .current
                    .lock()
                    .unwrap()
                    .iter()
                    .take(3)
                    .cloned()
                    .collect();
                emit(TransferEvent::Progress {
                    bytes_done: done,
                    bytes_total: bytes,
                    files_done: shared.files_done.load(Ordering::Relaxed),
                    files_total,
                    speed,
                    current,
                });
            }
        })
    };

    let failures: Arc<Mutex<Vec<Failure>>> = Arc::new(Mutex::new(Vec::new()));
    let conc = req.concurrency.clamp(1, 32);
    stream::iter(files)
        .for_each_concurrent(conc, |t| {
            let (src, dst, shared, cancel, failures) = (
                src.clone(),
                dst.clone(),
                shared.clone(),
                cancel.clone(),
                failures.clone(),
            );
            async move {
                if cancel.is_cancelled() {
                    return;
                }
                shared.current.lock().unwrap().push(t.display.clone());
                let r = copy_one(src.as_ref(), dst.as_ref(), &t, &shared, &cancel).await;
                {
                    let mut cur = shared.current.lock().unwrap();
                    if let Some(i) = cur.iter().position(|x| *x == t.display) {
                        cur.swap_remove(i);
                    }
                }
                match r {
                    Ok(()) => {
                        shared.files_done.fetch_add(1, Ordering::Relaxed);
                    }
                    Err(e) if e.is_cancelled() => {}
                    Err(e) => failures.lock().unwrap().push(Failure {
                        path: t.src.clone(),
                        error: e,
                    }),
                }
                let _ = t.size;
            }
        })
        .await;

    stop.cancel();
    let _ = ticker.await;

    summary.failed.extend(failures.lock().unwrap().drain(..));
    summary.files_done = shared.files_done.load(Ordering::Relaxed);
    summary.bytes = shared.bytes.load(Ordering::Relaxed);
    summary.cancelled = cancel.is_cancelled();
    summary.elapsed_ms = started.elapsed().as_millis() as u64;
    // final 100% tick so the UI never freezes at 97%
    emit(TransferEvent::Progress {
        bytes_done: summary.bytes,
        bytes_total: bytes,
        files_done: summary.files_done,
        files_total,
        speed: 0.0,
        current: vec![],
    });
    summary
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::local::LocalFs;
    use std::fs;

    fn write(p: &std::path::Path, content: &str) {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, content).unwrap();
    }

    fn req(
        src: &std::path::Path,
        dst: &std::path::Path,
        policy: ConflictPolicy,
    ) -> TransferRequest {
        TransferRequest {
            sources: vec![src.to_string_lossy().into_owned()],
            dest_dir: dst.to_string_lossy().into_owned(),
            conflict: policy,
            concurrency: 4,
        }
    }

    async fn go(r: TransferRequest) -> Summary {
        let l: Arc<dyn Backend> = Arc::new(LocalFs::new());
        run(l.clone(), l, r, CancellationToken::new(), |_| {}).await
    }

    #[test]
    fn unique_names() {
        assert_eq!(unique_name("a.txt", |_| false), "a (1).txt");
        assert_eq!(unique_name("a.txt", |c| c == "a (1).txt"), "a (2).txt");
        assert_eq!(unique_name(".bashrc", |_| false), ".bashrc (1)");
        assert_eq!(unique_name("dir", |_| false), "dir (1)");
    }

    #[tokio::test]
    async fn copies_tree() {
        let t = tempfile::tempdir().unwrap();
        let (s, d) = (t.path().join("src"), t.path().join("dst"));
        write(&s.join("proj/a.txt"), "aaa");
        write(&s.join("proj/sub/b.txt"), "bbbb");
        write(&s.join("proj/sub/deep/c.txt"), "");
        fs::create_dir_all(s.join("proj/empty")).unwrap();
        fs::create_dir_all(&d).unwrap();

        let sum = go(req(&s.join("proj"), &d, ConflictPolicy::Overwrite)).await;
        assert!(sum.ok(), "{:?}", sum.failed);
        assert_eq!(sum.files_done, 3);
        assert_eq!(sum.bytes, 7);
        assert_eq!(
            fs::read_to_string(d.join("proj/sub/b.txt")).unwrap(),
            "bbbb"
        );
        assert!(d.join("proj/empty").is_dir());
        assert!(d.join("proj/sub/deep/c.txt").is_file());
    }

    #[tokio::test]
    async fn conflict_policies() {
        let t = tempfile::tempdir().unwrap();
        let (s, d) = (t.path().join("src"), t.path().join("dst"));
        write(&s.join("p/a.txt"), "NEW");
        write(&s.join("p/new.txt"), "N");
        write(&d.join("p/a.txt"), "OLD");

        let sum = go(req(&s.join("p"), &d, ConflictPolicy::Skip)).await;
        assert!(sum.ok());
        assert_eq!(sum.files_skipped, 1);
        assert_eq!(fs::read_to_string(d.join("p/a.txt")).unwrap(), "OLD");
        assert_eq!(fs::read_to_string(d.join("p/new.txt")).unwrap(), "N");

        let sum = go(req(&s.join("p"), &d, ConflictPolicy::Overwrite)).await;
        assert!(sum.ok());
        assert_eq!(fs::read_to_string(d.join("p/a.txt")).unwrap(), "NEW");

        let sum = go(req(&s.join("p"), &d, ConflictPolicy::Rename)).await;
        assert!(sum.ok());
        assert_eq!(fs::read_to_string(d.join("p (1)/a.txt")).unwrap(), "NEW");
    }

    #[tokio::test]
    async fn type_mismatch_is_reported_not_fatal() {
        let t = tempfile::tempdir().unwrap();
        let (s, d) = (t.path().join("src"), t.path().join("dst"));
        write(&s.join("x"), "file");
        write(&s.join("ok.txt"), "ok");
        fs::create_dir_all(d.join("x")).unwrap();
        let mut r = req(&s.join("x"), &d, ConflictPolicy::Overwrite);
        r.sources
            .push(s.join("ok.txt").to_string_lossy().into_owned());
        let sum = go(r).await;
        assert_eq!(sum.failed.len(), 1);
        assert_eq!(sum.files_done, 1);
    }

    #[tokio::test]
    async fn cancel_stops_and_cleans_partial() {
        let t = tempfile::tempdir().unwrap();
        let (s, d) = (t.path().join("src"), t.path().join("dst"));
        for i in 0..50 {
            write(&s.join(format!("d/{i}.bin")), &"x".repeat(1000));
        }
        fs::create_dir_all(&d).unwrap();
        let cancel = CancellationToken::new();
        cancel.cancel();
        let l: Arc<dyn Backend> = Arc::new(LocalFs::new());
        let sum = run(
            l.clone(),
            l,
            req(&s.join("d"), &d, ConflictPolicy::Overwrite),
            cancel,
            |_| {},
        )
        .await;
        assert!(sum.cancelled);
        assert_eq!(sum.files_done, 0);
    }

    #[tokio::test]
    async fn preflight_detects_collisions() {
        let t = tempfile::tempdir().unwrap();
        let (s, d) = (t.path().join("src"), t.path().join("dst"));
        write(&s.join("a.txt"), "1");
        write(&s.join("b.txt"), "2");
        write(&d.join("a.txt"), "old");
        let l = LocalFs::new();
        let c = preflight(
            &l,
            &l,
            &[
                s.join("a.txt").to_string_lossy().into_owned(),
                s.join("b.txt").to_string_lossy().into_owned(),
            ],
            &d.to_string_lossy(),
        )
        .await
        .unwrap();
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].name, "a.txt");
    }
}
