//! SFTP backend on top of the pure Rust `russh` / `russh-sftp` stack.

mod connect;
mod scp;

pub use connect::connect_ssh;
pub use scp::ScpBackend;

use async_trait::async_trait;
use russh::client::Handle;
use russh_sftp::client::fs::Metadata;
use russh_sftp::client::{error::Error as SftpError, SftpSession};
use russh_sftp::protocol::{FileAttributes, FileType, StatusCode};
use scpgui_core::backend::{posix, Backend, BoxRead, ReadHandle};
use scpgui_core::error::{Error, ErrorCode, Result};
use scpgui_core::io::copy;
use scpgui_core::types::{BackendKind, Entry, Kind, Listing, WriteMeta};
use tokio::io::AsyncWriteExt;

pub(crate) type SshHandle = Handle<connect::Client>;

pub struct SftpBackend {
    sftp: SftpSession,
    handle: tokio::sync::Mutex<Option<SshHandle>>,
    home: String,
    label: String,
}

pub(crate) fn map_err(e: SftpError, path: &str) -> Error {
    match e {
        SftpError::Status(s) => {
            let code = match s.status_code {
                StatusCode::NoSuchFile => ErrorCode::NotFound,
                StatusCode::PermissionDenied => ErrorCode::PermissionDenied,
                StatusCode::ConnectionLost | StatusCode::NoConnection => ErrorCode::Connection,
                StatusCode::OpUnsupported => ErrorCode::Unsupported,
                _ => ErrorCode::Io,
            };
            let msg = match code {
                ErrorCode::NotFound => format!("No such file or directory: {path}"),
                ErrorCode::PermissionDenied => format!("Permission denied: {path}"),
                _ if s.error_message.is_empty() => format!("{}: {path}", s.status_code),
                _ => format!("{}: {path}", s.error_message),
            };
            Error::new(code, msg)
        }
        SftpError::Timeout => Error::connection(format!("Timeout talking to server ({path})")),
        SftpError::IO(m) => Error::connection(format!("{m} ({path})")),
        other => {
            let text = other.to_string();
            let low = text.to_lowercase();
            // a dead SSH session surfaces as "session closed" / "channel closed" ...
            let code = if low.contains("closed")
                || low.contains("disconnect")
                || low.contains("broken pipe")
            {
                ErrorCode::Connection
            } else {
                ErrorCode::Io
            };
            Error::new(code, format!("{text} ({path})"))
        }
    }
}

fn kind_of(t: FileType) -> Kind {
    if t.is_dir() {
        Kind::Dir
    } else if t.is_symlink() {
        Kind::Symlink
    } else if t.is_file() {
        Kind::File
    } else {
        Kind::Other
    }
}

fn entry_from(name: String, a: &FileAttributes) -> Entry {
    Entry {
        name,
        kind: kind_of(a.file_type()),
        target_kind: None,
        size: if a.is_dir() { 0 } else { a.size.unwrap_or(0) },
        mtime: a.mtime.map(i64::from),
        mode: a.permissions.map(|p| p & 0o7777),
    }
}

impl SftpBackend {
    pub(crate) fn new(sftp: SftpSession, handle: SshHandle, home: String, label: String) -> Self {
        Self {
            sftp,
            handle: tokio::sync::Mutex::new(Some(handle)),
            home,
            label,
        }
    }

    pub fn label(&self) -> &str {
        &self.label
    }

    async fn resolve_target(&self, path: &str) -> Option<Kind> {
        self.sftp
            .metadata(path.to_string())
            .await
            .ok()
            .map(|m| kind_of(m.file_type()))
    }

    async fn dir_exists(&self, path: &str) -> bool {
        matches!(self.sftp.metadata(path.to_string()).await, Ok(m) if m.is_dir())
    }
}

#[async_trait]
impl Backend for SftpBackend {
    fn kind(&self) -> BackendKind {
        BackendKind::Sftp
    }

    fn sep(&self) -> char {
        '/'
    }

    async fn home(&self) -> Result<String> {
        Ok(self.home.clone())
    }

    fn join(&self, base: &str, name: &str) -> String {
        posix::join(base, name)
    }

    fn parent(&self, path: &str) -> Option<String> {
        posix::parent(path)
    }

    fn normalize(&self, path: &str) -> String {
        let p = path.trim();
        if p == "~" {
            return self.home.clone();
        }
        if let Some(rest) = p.strip_prefix("~/") {
            return posix::normalize(rest, &self.home);
        }
        posix::normalize(p, &self.home)
    }

    async fn list(&self, path: &str) -> Result<Listing> {
        let path = self.normalize(path);
        let rd = self
            .sftp
            .read_dir(path.clone())
            .await
            .map_err(|e| map_err(e, &path))?;
        let mut entries: Vec<Entry> = rd
            .map(|d| entry_from(d.file_name(), &d.metadata()))
            .collect();

        // Resolve what symlinks point to (so the UI can open linked folders).
        let links: Vec<usize> = entries
            .iter()
            .enumerate()
            .filter(|(_, e)| e.kind == Kind::Symlink)
            .map(|(i, _)| i)
            .collect();
        if !links.is_empty() {
            let futs = links.iter().map(|&i| {
                let p = posix::join(&path, &entries[i].name);
                async move { self.resolve_target(&p).await }
            });
            let kinds = futures::future::join_all(futs).await;
            for (i, k) in links.into_iter().zip(kinds) {
                entries[i].target_kind = k;
            }
        }
        Ok(Listing { path, entries })
    }

    async fn stat(&self, path: &str) -> Result<Entry> {
        let path = self.normalize(path);
        let a = self
            .sftp
            .symlink_metadata(path.clone())
            .await
            .map_err(|e| map_err(e, &path))?;
        let mut e = entry_from(posix::file_name(&path).to_string(), &a);
        if e.kind == Kind::Symlink {
            e.target_kind = self.resolve_target(&path).await;
            if let Ok(m) = self.sftp.metadata(path.clone()).await {
                e.size = m.size.unwrap_or(0);
            }
        }
        Ok(e)
    }

    async fn mkdir(&self, path: &str) -> Result<()> {
        let path = self.normalize(path);
        match self.sftp.create_dir(path.clone()).await {
            Ok(()) => Ok(()),
            Err(e) => {
                // OpenSSH answers "Failure" for an existing directory.
                if self.sftp.try_exists(path.clone()).await.unwrap_or(false) {
                    Err(Error::new(
                        ErrorCode::AlreadyExists,
                        format!("Already exists: {path}"),
                    ))
                } else {
                    Err(map_err(e, &path))
                }
            }
        }
    }

    async fn remove(&self, path: &str, recursive: bool) -> Result<()> {
        let path = self.normalize(path);
        let st = self
            .sftp
            .symlink_metadata(path.clone())
            .await
            .map_err(|e| map_err(e, &path))?;
        if !st.is_dir() {
            return self
                .sftp
                .remove_file(path.clone())
                .await
                .map_err(|e| map_err(e, &path));
        }
        if !recursive {
            return self
                .sftp
                .remove_dir(path.clone())
                .await
                .map_err(|e| map_err(e, &path));
        }
        // post-order walk: collect dirs, delete files on the way
        let mut dirs = vec![path.clone()];
        let mut i = 0;
        while i < dirs.len() {
            let cur = dirs[i].clone();
            i += 1;
            let rd = self
                .sftp
                .read_dir(cur.clone())
                .await
                .map_err(|e| map_err(e, &cur))?;
            for d in rd {
                let full = posix::join(&cur, &d.file_name());
                if d.metadata().is_dir() {
                    dirs.push(full);
                } else {
                    self.sftp
                        .remove_file(full.clone())
                        .await
                        .map_err(|e| map_err(e, &full))?;
                }
            }
        }
        for d in dirs.iter().rev() {
            self.sftp
                .remove_dir(d.clone())
                .await
                .map_err(|e| map_err(e, d))?;
        }
        Ok(())
    }

    async fn rename(&self, from: &str, to: &str) -> Result<()> {
        let (f, t) = (self.normalize(from), self.normalize(to));
        if self.sftp.try_exists(t.clone()).await.unwrap_or(false) {
            return Err(Error::new(
                ErrorCode::AlreadyExists,
                format!("Already exists: {t}"),
            ));
        }
        self.sftp
            .rename(f.clone(), t)
            .await
            .map_err(|e| map_err(e, &f))
    }

    async fn chmod(&self, path: &str, mode: u32, recursive: bool) -> Result<()> {
        let path = self.normalize(path);
        let mut attrs: Metadata = FileAttributes::empty();
        attrs.permissions = Some(mode & 0o7777);
        self.sftp
            .set_metadata(path.clone(), attrs.clone())
            .await
            .map_err(|e| map_err(e, &path))?;
        if !recursive {
            return Ok(());
        }
        let st = self
            .sftp
            .symlink_metadata(path.clone())
            .await
            .map_err(|e| map_err(e, &path))?;
        if !st.is_dir() {
            return Ok(());
        }
        let mut dirs = vec![path];
        while let Some(cur) = dirs.pop() {
            let rd = self
                .sftp
                .read_dir(cur.clone())
                .await
                .map_err(|e| map_err(e, &cur))?;
            for d in rd {
                let full = posix::join(&cur, &d.file_name());
                let md = d.metadata();
                if md.is_symlink() {
                    continue;
                }
                self.sftp
                    .set_metadata(full.clone(), attrs.clone())
                    .await
                    .map_err(|e| map_err(e, &full))?;
                if md.is_dir() {
                    dirs.push(full);
                }
            }
        }
        Ok(())
    }

    async fn read(&self, path: &str) -> Result<ReadHandle> {
        let path = self.normalize(path);
        let file = self
            .sftp
            .open(path.clone())
            .await
            .map_err(|e| map_err(e, &path))?;
        let md = file.metadata().await.map_err(|e| map_err(e, &path))?;
        if md.is_dir() {
            return Err(Error::new(
                ErrorCode::IsADirectory,
                format!("Is a directory: {path}"),
            ));
        }
        Ok(ReadHandle {
            size: md.size.unwrap_or(0),
            reader: Box::new(file),
        })
    }

    async fn write(&self, path: &str, meta: &WriteMeta, mut reader: BoxRead) -> Result<()> {
        let path = self.normalize(path);
        let mut file = self
            .sftp
            .create(path.clone())
            .await
            .map_err(|e| map_err(e, &path))?;
        copy(&mut reader, &mut file)
            .await
            .map_err(|e| Error::io_at(e, &path))?;
        // best effort: keep times / permissions
        if meta.mtime.is_some() || meta.mode.is_some() {
            let mut attrs: Metadata = FileAttributes::empty();
            attrs.permissions = meta.mode;
            if let Some(t) = meta.mtime.filter(|t| *t >= 0 && *t <= u32::MAX as i64) {
                attrs.mtime = Some(t as u32);
                attrs.atime = Some(t as u32);
            }
            let _ = file.set_metadata(attrs).await;
        }
        file.shutdown().await.map_err(|e| Error::io_at(e, &path))?;
        Ok(())
    }

    async fn close(&self) {
        let _ = self.sftp.close().await;
        if let Some(h) = self.handle.lock().await.take() {
            let _ = h
                .disconnect(russh::Disconnect::ByApplication, "bye", "en")
                .await;
        }
    }
}

impl SftpBackend {
    #[doc(hidden)]
    pub async fn is_dir(&self, path: &str) -> bool {
        self.dir_exists(path).await
    }
}

/// An SSH connection using SFTP, or SCP when the server has no SFTP subsystem.
pub enum SshBackend {
    Sftp(Box<SftpBackend>),
    Scp(ScpBackend),
}

impl SshBackend {
    pub fn label(&self) -> &str {
        match self {
            Self::Sftp(b) => b.label(),
            Self::Scp(b) => b.label(),
        }
    }
}

#[async_trait]
impl Backend for SshBackend {
    fn kind(&self) -> BackendKind {
        match self {
            Self::Sftp(b) => b.kind(),
            Self::Scp(b) => b.kind(),
        }
    }
    fn sep(&self) -> char {
        match self {
            Self::Sftp(b) => b.sep(),
            Self::Scp(b) => b.sep(),
        }
    }
    async fn home(&self) -> Result<String> {
        match self {
            Self::Sftp(b) => b.home().await,
            Self::Scp(b) => b.home().await,
        }
    }
    fn join(&self, base: &str, name: &str) -> String {
        match self {
            Self::Sftp(b) => b.join(base, name),
            Self::Scp(b) => b.join(base, name),
        }
    }
    fn parent(&self, path: &str) -> Option<String> {
        match self {
            Self::Sftp(b) => b.parent(path),
            Self::Scp(b) => b.parent(path),
        }
    }
    fn normalize(&self, path: &str) -> String {
        match self {
            Self::Sftp(b) => b.normalize(path),
            Self::Scp(b) => b.normalize(path),
        }
    }
    async fn list(&self, path: &str) -> Result<Listing> {
        match self {
            Self::Sftp(b) => b.list(path).await,
            Self::Scp(b) => b.list(path).await,
        }
    }
    async fn stat(&self, path: &str) -> Result<Entry> {
        match self {
            Self::Sftp(b) => b.stat(path).await,
            Self::Scp(b) => b.stat(path).await,
        }
    }
    async fn mkdir(&self, path: &str) -> Result<()> {
        match self {
            Self::Sftp(b) => b.mkdir(path).await,
            Self::Scp(b) => b.mkdir(path).await,
        }
    }
    async fn remove(&self, path: &str, recursive: bool) -> Result<()> {
        match self {
            Self::Sftp(b) => b.remove(path, recursive).await,
            Self::Scp(b) => b.remove(path, recursive).await,
        }
    }
    async fn rename(&self, from: &str, to: &str) -> Result<()> {
        match self {
            Self::Sftp(b) => b.rename(from, to).await,
            Self::Scp(b) => b.rename(from, to).await,
        }
    }
    async fn chmod(&self, path: &str, mode: u32, recursive: bool) -> Result<()> {
        match self {
            Self::Sftp(b) => b.chmod(path, mode, recursive).await,
            Self::Scp(b) => b.chmod(path, mode, recursive).await,
        }
    }
    async fn read(&self, path: &str) -> Result<ReadHandle> {
        match self {
            Self::Sftp(b) => b.read(path).await,
            Self::Scp(b) => b.read(path).await,
        }
    }
    async fn write(&self, path: &str, meta: &WriteMeta, reader: BoxRead) -> Result<()> {
        match self {
            Self::Sftp(b) => b.write(path, meta, reader).await,
            Self::Scp(b) => b.write(path, meta, reader).await,
        }
    }
    async fn close(&self) {
        match self {
            Self::Sftp(b) => b.close().await,
            Self::Scp(b) => b.close().await,
        }
    }
}
