use crate::error::Result;
use crate::types::{BackendKind, Entry, Listing, WriteMeta};
use async_trait::async_trait;
use tokio::io::AsyncRead;

pub type BoxRead = Box<dyn AsyncRead + Send + Unpin + 'static>;

/// An opened file ready to be streamed.
pub struct ReadHandle {
    pub size: u64,
    pub reader: BoxRead,
}

/// A file system that can be browsed and transferred to/from: the local disk,
/// an SFTP server or a Docker container. The transfer engine only talks to this trait.
#[async_trait]
pub trait Backend: Send + Sync {
    fn kind(&self) -> BackendKind;
    /// Path separator used by this backend.
    fn sep(&self) -> char;
    async fn home(&self) -> Result<String>;

    fn join(&self, base: &str, name: &str) -> String;
    fn parent(&self, path: &str) -> Option<String>;
    /// Make a user supplied path absolute and canonical-looking (no `.`/`..`).
    fn normalize(&self, path: &str) -> String;

    async fn list(&self, path: &str) -> Result<Listing>;
    /// Metadata of one path (symlinks are not followed, `target_kind` is filled in).
    async fn stat(&self, path: &str) -> Result<Entry>;
    /// Create a single directory; the parent must exist.
    async fn mkdir(&self, path: &str) -> Result<()>;
    async fn remove(&self, path: &str, recursive: bool) -> Result<()>;
    /// Rename; fails with `AlreadyExists` if `to` exists.
    async fn rename(&self, from: &str, to: &str) -> Result<()>;
    /// Change POSIX permission bits (e.g. `0o755`).
    async fn chmod(&self, _path: &str, _mode: u32, _recursive: bool) -> Result<()> {
        Err(crate::error::Error::new(
            crate::error::ErrorCode::Unsupported,
            "Changing permissions is not supported on this backend",
        ))
    }

    async fn read(&self, path: &str) -> Result<ReadHandle>;
    /// Create/truncate `path` and fill it with exactly `meta.size` bytes from `reader`.
    async fn write(&self, path: &str, meta: &WriteMeta, reader: BoxRead) -> Result<()>;

    async fn close(&self) {}
}

/// Helpers for POSIX style paths used by SFTP and Docker backends.
pub mod posix {
    pub fn join(base: &str, name: &str) -> String {
        if name.starts_with('/') {
            return name.to_string();
        }
        if base.is_empty() {
            name.to_string()
        } else if base.ends_with('/') {
            format!("{base}{name}")
        } else {
            format!("{base}/{name}")
        }
    }

    /// Resolve `.`/`..`/duplicate slashes. Relative input is resolved against `cwd`.
    pub fn normalize(path: &str, cwd: &str) -> String {
        let full = if path.starts_with('/') {
            path.replace('\\', "/")
        } else {
            join(cwd, &path.replace('\\', "/"))
        };
        let mut parts: Vec<&str> = Vec::new();
        for seg in full.split('/') {
            match seg {
                "" | "." => {}
                ".." => {
                    parts.pop();
                }
                s => parts.push(s),
            }
        }
        format!("/{}", parts.join("/"))
    }

    pub fn parent(path: &str) -> Option<String> {
        let p = path.trim_end_matches('/');
        if p.is_empty() {
            return None;
        }
        match p.rfind('/') {
            Some(0) => Some("/".to_string()),
            Some(i) => Some(p[..i].to_string()),
            None => None,
        }
    }

    pub fn file_name(path: &str) -> &str {
        let p = path.trim_end_matches('/');
        p.rsplit('/').next().unwrap_or(p)
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn join_variants() {
            assert_eq!(join("/a", "b"), "/a/b");
            assert_eq!(join("/a/", "b"), "/a/b");
            assert_eq!(join("/", "b"), "/b");
            assert_eq!(join("/a", "/abs"), "/abs");
        }

        #[test]
        fn normalize_variants() {
            assert_eq!(normalize("/a/./b/../c//d/", "/"), "/a/c/d");
            assert_eq!(normalize("x/y", "/home/u"), "/home/u/x/y");
            assert_eq!(normalize("..", "/"), "/");
            assert_eq!(normalize("C:\\a", "/"), "/C:/a");
        }

        #[test]
        fn parent_and_name() {
            assert_eq!(parent("/a/b"), Some("/a".into()));
            assert_eq!(parent("/a"), Some("/".into()));
            assert_eq!(parent("/"), None);
            assert_eq!(file_name("/a/b/"), "b");
        }
    }
}
