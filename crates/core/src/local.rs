#[cfg(not(windows))]
use crate::backend::posix;
use crate::backend::{Backend, BoxRead, ReadHandle};
use crate::error::{Error, ErrorCode, Result};
use crate::io::copy;
use crate::types::{BackendKind, Entry, Kind, Listing, WriteMeta};
use async_trait::async_trait;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;
use tokio::io::AsyncWriteExt;

/// The local disk. On Windows the empty path `""` lists the drives.
#[derive(Default)]
pub struct LocalFs;

impl LocalFs {
    pub fn new() -> Self {
        Self
    }
}

#[cfg(windows)]
mod win {
    pub fn has_drive(p: &str) -> bool {
        let b = p.as_bytes();
        b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':'
    }

    pub fn normalize(input: &str) -> String {
        let mut p = input.trim().replace('/', "\\");
        if p.is_empty() {
            return String::new();
        }
        // "/C:/x" -> "C:\x"
        if p.starts_with('\\') && has_drive(&p[1..]) {
            p.remove(0);
        }
        // UNC paths are kept as they are (only collapse nothing).
        if p.starts_with("\\\\") {
            return p.trim_end_matches('\\').to_string();
        }
        if !has_drive(&p) {
            // relative or rooted without drive: not supported, treat as drive list
            return p;
        }
        let drive = p[..2].to_ascii_uppercase();
        let mut parts: Vec<&str> = Vec::new();
        for seg in p[2..].split('\\') {
            match seg {
                "" | "." => {}
                ".." => {
                    parts.pop();
                }
                s => parts.push(s),
            }
        }
        if parts.is_empty() {
            format!("{drive}\\")
        } else {
            format!("{drive}\\{}", parts.join("\\"))
        }
    }

    pub fn drives() -> Vec<String> {
        use windows_sys::Win32::Storage::FileSystem::GetLogicalDrives;
        let mask = unsafe { GetLogicalDrives() };
        (0..26u8)
            .filter(|i| mask & (1 << i) != 0)
            .map(|i| format!("{}:\\", (b'A' + i) as char))
            .collect()
    }
}

fn to_unix_secs(t: std::io::Result<std::time::SystemTime>) -> Option<i64> {
    let t = t.ok()?;
    match t.duration_since(UNIX_EPOCH) {
        Ok(d) => Some(d.as_secs() as i64),
        Err(e) => Some(-(e.duration().as_secs() as i64)),
    }
}

fn kind_of(ft: &fs::FileType) -> Kind {
    if ft.is_symlink() {
        Kind::Symlink
    } else if ft.is_dir() {
        Kind::Dir
    } else if ft.is_file() {
        Kind::File
    } else {
        Kind::Other
    }
}

#[cfg(unix)]
fn mode_of(md: &fs::Metadata) -> Option<u32> {
    use std::os::unix::fs::PermissionsExt;
    Some(md.permissions().mode() & 0o7777)
}
#[cfg(not(unix))]
fn mode_of(_md: &fs::Metadata) -> Option<u32> {
    None
}

fn entry_from(path: &Path, name: String, md: &fs::Metadata) -> Entry {
    let kind = kind_of(&md.file_type());
    let target_kind = if kind == Kind::Symlink {
        fs::metadata(path).ok().map(|m| kind_of(&m.file_type()))
    } else {
        None
    };
    Entry {
        name,
        kind,
        target_kind,
        size: if md.is_dir() { 0 } else { md.len() },
        mtime: to_unix_secs(md.modified()),
        mode: mode_of(md),
    }
}

fn list_blocking(path: String) -> Result<Listing> {
    #[cfg(windows)]
    if path.is_empty() {
        let entries = win::drives()
            .into_iter()
            .map(|d| Entry {
                name: d.clone(),
                kind: Kind::Dir,
                target_kind: None,
                size: 0,
                mtime: None,
                mode: None,
            })
            .collect();
        return Ok(Listing { path, entries });
    }
    let dir = PathBuf::from(&path);
    let rd = fs::read_dir(&dir).map_err(|e| Error::io_at(e, &path))?;
    let mut entries = Vec::new();
    for item in rd {
        let Ok(item) = item else { continue };
        let name = item.file_name().to_string_lossy().into_owned();
        let full = item.path();
        // `DirEntry::metadata` does not follow symlinks; on Windows it is free.
        match item.metadata() {
            Ok(md) => entries.push(entry_from(&full, name, &md)),
            Err(e) => {
                // Locked / protected system files (pagefile.sys ...) are skipped silently.
                tracing::debug!("skip {}: {e}", full.display());
            }
        }
    }
    Ok(Listing { path, entries })
}

#[async_trait]
impl Backend for LocalFs {
    fn kind(&self) -> BackendKind {
        BackendKind::Local
    }

    fn sep(&self) -> char {
        std::path::MAIN_SEPARATOR
    }

    async fn home(&self) -> Result<String> {
        let h = dirs::home_dir().ok_or_else(|| Error::internal("home directory not found"))?;
        Ok(h.to_string_lossy().into_owned())
    }

    fn join(&self, base: &str, name: &str) -> String {
        #[cfg(windows)]
        {
            if base.is_empty() {
                return win::normalize(name);
            }
            if base.ends_with('\\') {
                format!("{base}{name}")
            } else {
                format!("{base}\\{name}")
            }
        }
        #[cfg(not(windows))]
        {
            posix::join(base, name)
        }
    }

    fn parent(&self, path: &str) -> Option<String> {
        #[cfg(windows)]
        {
            if path.is_empty() {
                return None;
            }
            let p = win::normalize(path);
            if p.starts_with("\\\\") {
                return p.rfind('\\').filter(|i| *i > 1).map(|i| p[..i].to_string());
            }
            // "C:\" -> drive list
            if p.len() <= 3 {
                return Some(String::new());
            }
            let trimmed = p.trim_end_matches('\\');
            let i = trimmed.rfind('\\')?;
            let par = &trimmed[..i];
            Some(if par.len() == 2 {
                format!("{par}\\")
            } else {
                par.to_string()
            })
        }
        #[cfg(not(windows))]
        {
            posix::parent(path)
        }
    }

    fn normalize(&self, path: &str) -> String {
        #[cfg(windows)]
        {
            win::normalize(path)
        }
        #[cfg(not(windows))]
        {
            posix::normalize(path, "/")
        }
    }

    async fn list(&self, path: &str) -> Result<Listing> {
        let p = self.normalize(path);
        tokio::task::spawn_blocking(move || list_blocking(p))
            .await
            .map_err(|e| Error::internal(e.to_string()))?
    }

    async fn stat(&self, path: &str) -> Result<Entry> {
        let p = self.normalize(path);
        let name = Path::new(&p)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| p.clone());
        let md = tokio::fs::symlink_metadata(&p)
            .await
            .map_err(|e| Error::io_at(e, &p))?;
        let path2 = PathBuf::from(&p);
        tokio::task::spawn_blocking(move || entry_from(&path2, name, &md))
            .await
            .map_err(|e| Error::internal(e.to_string()))
    }

    async fn mkdir(&self, path: &str) -> Result<()> {
        let p = self.normalize(path);
        tokio::fs::create_dir(&p)
            .await
            .map_err(|e| Error::io_at(e, &p))
    }

    async fn remove(&self, path: &str, recursive: bool) -> Result<()> {
        let p = self.normalize(path);
        let md = tokio::fs::symlink_metadata(&p)
            .await
            .map_err(|e| Error::io_at(e, &p))?;
        let res = if md.is_dir() {
            if recursive {
                tokio::fs::remove_dir_all(&p).await
            } else {
                tokio::fs::remove_dir(&p).await
            }
        } else {
            match tokio::fs::remove_file(&p).await {
                Ok(()) => Ok(()),
                // symlinks to directories on Windows must be removed with remove_dir
                Err(_) if md.file_type().is_symlink() => tokio::fs::remove_dir(&p).await,
                Err(e) => Err(e),
            }
        };
        res.map_err(|e| Error::io_at(e, &p))
    }

    async fn rename(&self, from: &str, to: &str) -> Result<()> {
        let (f, t) = (self.normalize(from), self.normalize(to));
        if tokio::fs::symlink_metadata(&t).await.is_ok() {
            return Err(Error::new(
                ErrorCode::AlreadyExists,
                format!("Already exists: {t}"),
            ));
        }
        tokio::fs::rename(&f, &t)
            .await
            .map_err(|e| Error::io_at(e, &f))
    }

    async fn read(&self, path: &str) -> Result<ReadHandle> {
        let p = self.normalize(path);
        let file = tokio::fs::File::open(&p)
            .await
            .map_err(|e| Error::io_at(e, &p))?;
        let md = file.metadata().await.map_err(|e| Error::io_at(e, &p))?;
        if md.is_dir() {
            return Err(Error::new(
                ErrorCode::IsADirectory,
                format!("Is a directory: {p}"),
            ));
        }
        Ok(ReadHandle {
            size: md.len(),
            reader: Box::new(file),
        })
    }

    async fn write(&self, path: &str, meta: &WriteMeta, mut reader: BoxRead) -> Result<()> {
        let p = self.normalize(path);
        let mut file = tokio::fs::File::create(&p)
            .await
            .map_err(|e| Error::io_at(e, &p))?;
        copy(&mut reader, &mut file)
            .await
            .map_err(|e| Error::io_at(e, &p))?;
        file.flush().await.map_err(|e| Error::io_at(e, &p))?;
        drop(file);
        let mtime = meta.mtime;
        let mode = meta.mode;
        let p2 = p.clone();
        // best effort: preserving times / permissions must never fail a transfer
        let _ = tokio::task::spawn_blocking(move || {
            if let Some(t) = mtime {
                if let Ok(f) = fs::OpenOptions::new().write(true).open(&p2) {
                    let when = if t >= 0 {
                        UNIX_EPOCH + std::time::Duration::from_secs(t as u64)
                    } else {
                        UNIX_EPOCH
                    };
                    let _ = f.set_modified(when);
                }
            }
            #[cfg(unix)]
            if let Some(m) = mode {
                use std::os::unix::fs::PermissionsExt;
                let _ = fs::set_permissions(&p2, fs::Permissions::from_mode(m & 0o7777));
            }
            #[cfg(not(unix))]
            let _ = mode;
        })
        .await;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn list_stat_rw_remove() {
        let dir = tempfile::tempdir().unwrap();
        let fs_ = LocalFs::new();
        let root = dir.path().to_string_lossy().into_owned();

        let sub = fs_.join(&root, "sub");
        fs_.mkdir(&sub).await.unwrap();
        let file = fs_.join(&sub, "a.txt");
        let data = b"hello world".to_vec();
        let meta = WriteMeta {
            size: data.len() as u64,
            mode: Some(0o640),
            mtime: Some(1_600_000_000),
        };
        fs_.write(&file, &meta, Box::new(std::io::Cursor::new(data.clone())))
            .await
            .unwrap();

        let l = fs_.list(&root).await.unwrap();
        assert_eq!(l.entries.len(), 1);
        assert!(l.entries[0].is_dir());

        let st = fs_.stat(&file).await.unwrap();
        assert_eq!(st.size, 11);
        assert_eq!(st.mtime, Some(1_600_000_000));

        let mut h = fs_.read(&file).await.unwrap();
        let mut got = Vec::new();
        tokio::io::AsyncReadExt::read_to_end(&mut h.reader, &mut got)
            .await
            .unwrap();
        assert_eq!(got, data);

        let moved = fs_.join(&sub, "b.txt");
        fs_.rename(&file, &moved).await.unwrap();
        assert_eq!(fs_.stat(&file).await.unwrap_err().code, ErrorCode::NotFound);
        // rename must not clobber
        fs_.write(&file, &meta, Box::new(std::io::Cursor::new(vec![0u8; 11])))
            .await
            .unwrap();
        assert_eq!(
            fs_.rename(&file, &moved).await.unwrap_err().code,
            ErrorCode::AlreadyExists
        );

        fs_.remove(&sub, true).await.unwrap();
        assert!(fs_.list(&root).await.unwrap().entries.is_empty());
    }

    #[cfg(windows)]
    #[test]
    fn windows_paths() {
        let l = LocalFs::new();
        assert_eq!(l.normalize("c:/a/./b/../c"), "C:\\a\\c");
        assert_eq!(l.normalize("/C:/x"), "C:\\x");
        assert_eq!(l.normalize("C:"), "C:\\");
        assert_eq!(l.parent("C:\\a"), Some("C:\\".into()));
        assert_eq!(l.parent("C:\\"), Some(String::new()));
        assert_eq!(l.parent(""), None);
        assert_eq!(l.join("C:\\", "x"), "C:\\x");
        assert_eq!(l.join("", "D:"), "D:\\");
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn windows_drive_list() {
        let l = LocalFs::new().list("").await.unwrap();
        assert!(l.entries.iter().any(|e| e.name == "C:\\"));
    }
}
