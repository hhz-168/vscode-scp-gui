//! SCP + SSH-exec fallback backend for Linux servers without an SFTP subsystem.

use crate::SshHandle;
use async_trait::async_trait;
use russh::ChannelMsg;
use scpgui_core::backend::{posix, Backend, BoxRead, ReadHandle};
use scpgui_core::error::{Error, ErrorCode, Result};
use scpgui_core::types::{BackendKind, Entry, Kind, Listing, WriteMeta};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// POSIX single-quote escaping: safe for every filename (spaces, quotes, `$()`, backticks, etc.).
pub(crate) fn shell_quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('\'');
    for ch in s.chars() {
        if ch == '\'' {
            out.push_str("'\\''");
        } else {
            out.push(ch);
        }
    }
    out.push('\'');
    out
}

fn kind_from_posix_mode(mode: u32) -> Kind {
    match mode & 0o170000 {
        0o040000 => Kind::Dir,
        0o120000 => Kind::Symlink,
        0o100000 => Kind::File,
        _ => Kind::Other,
    }
}

fn map_ssh_err(e: russh::Error, context: &str) -> Error {
    let text = e.to_string();
    let low = text.to_lowercase();
    let code = if low.contains("closed")
        || low.contains("disconnect")
        || low.contains("broken pipe")
        || low.contains("eof")
    {
        ErrorCode::Connection
    } else {
        ErrorCode::Io
    };
    Error::new(code, format!("{text} ({context})"))
}

fn map_remote_err(stderr: &str, path: &str) -> Error {
    let low = stderr.to_lowercase();
    if low.contains("no such file") || low.contains("not found") {
        Error::not_found(path)
    } else if low.contains("permission denied") {
        Error::new(
            ErrorCode::PermissionDenied,
            format!("Permission denied: {path}"),
        )
    } else if low.contains("not a directory") {
        Error::new(ErrorCode::NotADirectory, format!("Not a directory: {path}"))
    } else if low.contains("is a directory") {
        Error::new(ErrorCode::IsADirectory, format!("Is a directory: {path}"))
    } else if low.contains("file exists") {
        Error::new(ErrorCode::AlreadyExists, format!("Already exists: {path}"))
    } else {
        let msg = stderr.trim();
        Error::new(
            ErrorCode::Io,
            if msg.is_empty() {
                format!("Remote command failed ({path})")
            } else {
                format!("{msg} ({path})")
            },
        )
    }
}

struct ExecOut {
    code: u32,
    stdout: String,
    stderr: String,
}

pub struct ScpBackend {
    handle: Arc<tokio::sync::Mutex<Option<SshHandle>>>,
    home: String,
    label: String,
}

impl ScpBackend {
    pub(crate) async fn connect(handle: SshHandle, label: String) -> Result<Self> {
        let backend = Self {
            handle: Arc::new(tokio::sync::Mutex::new(Some(handle))),
            home: "/".to_string(),
            label,
        };
        // Verify that `scp` exists on the remote host before accepting the fallback.
        let check = backend.exec("command -v scp >/dev/null 2>&1").await?;
        if check.code != 0 {
            backend.close().await;
            return Err(Error::new(
                ErrorCode::Unsupported,
                "The server has neither SFTP subsystem nor `scp` installed",
            ));
        }
        let home = match backend.exec("pwd").await {
            Ok(o) if o.code == 0 && !o.stdout.trim().is_empty() => o.stdout.trim().to_string(),
            _ => "/".to_string(),
        };
        Ok(Self {
            handle: backend.handle,
            home,
            label: backend.label,
        })
    }

    pub fn label(&self) -> &str {
        &self.label
    }

    async fn open_channel(&self, context: &str) -> Result<russh::Channel<russh::client::Msg>> {
        let guard = self.handle.lock().await;
        let h = guard
            .as_ref()
            .ok_or_else(|| Error::connection("SSH connection is closed"))?;
        h.channel_open_session()
            .await
            .map_err(|e| map_ssh_err(e, context))
    }

    async fn exec(&self, cmd: &str) -> Result<ExecOut> {
        let mut ch = self.open_channel("exec").await?;
        ch.exec(true, cmd)
            .await
            .map_err(|e| map_ssh_err(e, "exec"))?;
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let mut code = 0u32;
        while let Some(msg) = ch.wait().await {
            match msg {
                ChannelMsg::Data { data } => stdout.extend_from_slice(&data),
                ChannelMsg::ExtendedData { data, ext: 1 } => stderr.extend_from_slice(&data),
                ChannelMsg::ExitStatus { exit_status } => code = exit_status,
                _ => {}
            }
        }
        Ok(ExecOut {
            code,
            stdout: String::from_utf8_lossy(&stdout).into_owned(),
            stderr: String::from_utf8_lossy(&stderr).into_owned(),
        })
    }

    async fn exists(&self, path: &str) -> Result<bool> {
        let o = self
            .exec(&format!(
                "test -e {} || test -L {}",
                shell_quote(path),
                shell_quote(path)
            ))
            .await?;
        Ok(o.code == 0)
    }

    async fn stat_one(&self, path: &str, follow: bool) -> Result<(Kind, u32, u64, Option<i64>)> {
        let flag = if follow { "-L " } else { "" };
        let o = self
            .exec(&format!(
                "stat {flag}-c '%f\t%s\t%Y' -- {}",
                shell_quote(path)
            ))
            .await?;
        if o.code != 0 {
            return Err(map_remote_err(&o.stderr, path));
        }
        let line = o.stdout.lines().next().unwrap_or("");
        let mut parts = line.split('\t');
        let mode_hex = parts.next().unwrap_or("");
        let size_s = parts.next().unwrap_or("0");
        let mtime_s = parts.next().unwrap_or("");
        let raw_mode = u32::from_str_radix(mode_hex.trim(), 16)
            .map_err(|_| Error::new(ErrorCode::Io, format!("Unexpected stat output: {line}")))?;
        let kind = kind_from_posix_mode(raw_mode);
        let size = size_s.trim().parse::<u64>().unwrap_or(0);
        let mtime = mtime_s.trim().parse::<i64>().ok();
        Ok((kind, raw_mode & 0o7777, size, mtime))
    }
}

/// Read one SCP protocol ack byte (`\0` = ok, `\x01`/`\x02` = error line).
async fn read_ack<R: tokio::io::AsyncRead + Unpin>(r: &mut R, path: &str) -> Result<()> {
    let mut b = [0u8; 1];
    r.read_exact(&mut b)
        .await
        .map_err(|e| Error::io_at(e, path))?;
    match b[0] {
        0 => Ok(()),
        1 | 2 => {
            let msg = read_line_raw(r, path).await?;
            Err(map_remote_err(&msg, path))
        }
        other => Err(Error::new(
            ErrorCode::Io,
            format!("Unexpected SCP response byte 0x{other:02x} ({path})"),
        )),
    }
}

async fn read_line_raw<R: tokio::io::AsyncRead + Unpin>(r: &mut R, path: &str) -> Result<String> {
    let mut buf = Vec::new();
    let mut b = [0u8; 1];
    loop {
        let n = r.read(&mut b).await.map_err(|e| Error::io_at(e, path))?;
        if n == 0 || b[0] == b'\n' {
            break;
        }
        buf.push(b[0]);
        if buf.len() > 8192 {
            break;
        }
    }
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

#[async_trait]
impl Backend for ScpBackend {
    fn kind(&self) -> BackendKind {
        BackendKind::Scp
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
        let (k, _, _, _) = self.stat_one(&path, true).await?;
        if k != Kind::Dir {
            return Err(Error::new(
                ErrorCode::NotADirectory,
                format!("Not a directory: {path}"),
            ));
        }
        let q = shell_quote(&path);
        let o = self
            .exec(&format!(
                "find {q} -mindepth 1 -maxdepth 1 -exec stat -c '%f\t%s\t%Y\t%n' {{}} +"
            ))
            .await?;
        if o.code != 0 && o.stdout.is_empty() {
            return Err(map_remote_err(&o.stderr, &path));
        }

        let mut entries = Vec::new();
        let mut symlinks = Vec::new();
        for line in o.stdout.lines() {
            if line.is_empty() {
                continue;
            }
            let mut parts = line.splitn(4, '\t');
            let (Some(mode_hex), Some(size_s), Some(mtime_s), Some(full)) =
                (parts.next(), parts.next(), parts.next(), parts.next())
            else {
                continue;
            };
            let Ok(raw_mode) = u32::from_str_radix(mode_hex.trim(), 16) else {
                continue;
            };
            let kind = kind_from_posix_mode(raw_mode);
            let name = posix::file_name(full).to_string();
            if name.is_empty() || name == "." || name == ".." {
                continue;
            }
            let size = if kind == Kind::Dir {
                0
            } else {
                size_s.trim().parse::<u64>().unwrap_or(0)
            };
            let mtime = mtime_s.trim().parse::<i64>().ok();
            if kind == Kind::Symlink {
                symlinks.push((entries.len(), full.to_string()));
            }
            entries.push(Entry {
                name,
                kind,
                target_kind: None,
                size,
                mtime,
                mode: Some(raw_mode & 0o7777),
            });
        }

        if !symlinks.is_empty() {
            let args: Vec<String> = symlinks.iter().map(|(_, p)| shell_quote(p)).collect();
            if let Ok(lo) = self
                .exec(&format!("stat -L -c '%f\t%n' -- {}", args.join(" ")))
                .await
            {
                let mut resolved = HashMap::new();
                for line in lo.stdout.lines() {
                    if let Some((mh, p)) = line.split_once('\t') {
                        if let Ok(m) = u32::from_str_radix(mh.trim(), 16) {
                            resolved.insert(p.to_string(), kind_from_posix_mode(m));
                        }
                    }
                }
                for (idx, full) in symlinks {
                    entries[idx].target_kind = resolved.get(&full).copied();
                }
            }
        }

        Ok(Listing { path, entries })
    }

    async fn stat(&self, path: &str) -> Result<Entry> {
        let path = self.normalize(path);
        let (kind, mode, mut size, mtime) = self.stat_one(&path, false).await?;
        let mut target_kind = None;
        if kind == Kind::Symlink {
            if let Ok((tk, _, tsize, _)) = self.stat_one(&path, true).await {
                target_kind = Some(tk);
                size = if tk == Kind::Dir { 0 } else { tsize };
            }
        } else if kind == Kind::Dir {
            size = 0;
        }
        Ok(Entry {
            name: posix::file_name(&path).to_string(),
            kind,
            target_kind,
            size,
            mtime,
            mode: Some(mode),
        })
    }

    async fn mkdir(&self, path: &str) -> Result<()> {
        let path = self.normalize(path);
        if self.exists(&path).await? {
            return Err(Error::new(
                ErrorCode::AlreadyExists,
                format!("Already exists: {path}"),
            ));
        }
        let o = self
            .exec(&format!("mkdir -- {}", shell_quote(&path)))
            .await?;
        if o.code != 0 {
            return Err(map_remote_err(&o.stderr, &path));
        }
        Ok(())
    }

    async fn remove(&self, path: &str, recursive: bool) -> Result<()> {
        let path = self.normalize(path);
        let (kind, _, _, _) = self.stat_one(&path, false).await?;
        let cmd = if kind == Kind::Dir {
            if recursive {
                format!("rm -rf -- {}", shell_quote(&path))
            } else {
                format!("rmdir -- {}", shell_quote(&path))
            }
        } else {
            format!("rm -f -- {}", shell_quote(&path))
        };
        let o = self.exec(&cmd).await?;
        if o.code != 0 {
            return Err(map_remote_err(&o.stderr, &path));
        }
        Ok(())
    }

    async fn rename(&self, from: &str, to: &str) -> Result<()> {
        let (f, t) = (self.normalize(from), self.normalize(to));
        if self.exists(&t).await? {
            return Err(Error::new(
                ErrorCode::AlreadyExists,
                format!("Already exists: {t}"),
            ));
        }
        let o = self
            .exec(&format!("mv -- {} {}", shell_quote(&f), shell_quote(&t)))
            .await?;
        if o.code != 0 {
            return Err(map_remote_err(&o.stderr, &f));
        }
        Ok(())
    }

    async fn chmod(&self, path: &str, mode: u32, recursive: bool) -> Result<()> {
        let path = self.normalize(path);
        let flag = if recursive { "-R " } else { "" };
        let o = self
            .exec(&format!(
                "chmod {flag}{:o} -- {}",
                mode & 0o7777,
                shell_quote(&path)
            ))
            .await?;
        if o.code != 0 {
            return Err(map_remote_err(&o.stderr, &path));
        }
        Ok(())
    }

    async fn read(&self, path: &str) -> Result<ReadHandle> {
        let path = self.normalize(path);
        let ch = self.open_channel(&path).await?;
        ch.exec(true, format!("scp -f -- {}", shell_quote(&path)))
            .await
            .map_err(|e| map_ssh_err(e, &path))?;
        let mut stream = ch.into_stream();

        // Initiate SCP source transfer.
        stream
            .write_all(&[0])
            .await
            .map_err(|e| Error::io_at(e, &path))?;
        let mut first = [0u8; 1];
        stream
            .read_exact(&mut first)
            .await
            .map_err(|e| Error::io_at(e, &path))?;
        let header = match first[0] {
            b'C' => read_line_raw(&mut stream, &path).await?,
            1 | 2 => {
                let msg = read_line_raw(&mut stream, &path).await?;
                return Err(map_remote_err(&msg, &path));
            }
            other => {
                return Err(Error::new(
                    ErrorCode::Io,
                    format!("Unexpected SCP header 0x{other:02x} ({path})"),
                ))
            }
        };
        let mut parts = header.splitn(3, ' ');
        let _mode = parts.next();
        let size = parts
            .next()
            .and_then(|s| s.parse::<u64>().ok())
            .ok_or_else(|| {
                Error::new(
                    ErrorCode::Io,
                    format!("Malformed SCP header: C{header} ({path})"),
                )
            })?;

        // Tell the remote `scp -f` we are ready for the file bytes.
        stream
            .write_all(&[0])
            .await
            .map_err(|e| Error::io_at(e, &path))?;

        let (rd, mut wr) = tokio::io::duplex(256 * 1024);
        tokio::spawn(async move {
            let mut rem = size;
            let mut buf = vec![0u8; 64 * 1024];
            while rem > 0 {
                let want = (rem as usize).min(buf.len());
                match stream.read(&mut buf[..want]).await {
                    Ok(0) => return,
                    Ok(n) => {
                        if wr.write_all(&buf[..n]).await.is_err() {
                            return;
                        }
                        rem -= n as u64;
                    }
                    Err(_) => return,
                }
            }
            let _ = wr.shutdown().await;
            // Read trailing EOF ack and acknowledge it so remote `scp` exits cleanly.
            let mut ack = [0u8; 1];
            if stream.read_exact(&mut ack).await.is_ok() {
                let _ = stream.write_all(&[0]).await;
            }
            let _ = stream.shutdown().await;
        });

        Ok(ReadHandle {
            size,
            reader: Box::new(rd),
        })
    }

    async fn write(&self, path: &str, meta: &WriteMeta, mut reader: BoxRead) -> Result<()> {
        let path = self.normalize(path);
        let ch = self.open_channel(&path).await?;
        ch.exec(true, format!("scp -t -- {}", shell_quote(&path)))
            .await
            .map_err(|e| map_ssh_err(e, &path))?;
        let mut stream = ch.into_stream();

        read_ack(&mut stream, &path).await?;

        let mode = meta.mode.unwrap_or(0o644) & 0o7777;
        let name = posix::file_name(&path);
        let header = format!("C{mode:04o} {} {name}\n", meta.size);
        stream
            .write_all(header.as_bytes())
            .await
            .map_err(|e| Error::io_at(e, &path))?;
        read_ack(&mut stream, &path).await?;

        // Stream exact `meta.size` bytes from `reader` into the SCP channel.
        let mut rem = meta.size;
        let mut buf = vec![0u8; 64 * 1024];
        while rem > 0 {
            let want = (rem as usize).min(buf.len());
            let n = reader.read(&mut buf[..want]).await.map_err(Error::from)?;
            if n == 0 {
                return Err(Error::new(
                    ErrorCode::Io,
                    format!("Unexpected EOF while reading source for {path}"),
                ));
            }
            stream
                .write_all(&buf[..n])
                .await
                .map_err(|e| Error::io_at(e, &path))?;
            rem -= n as u64;
        }

        // Send EOF ack and wait for remote confirmation.
        stream
            .write_all(&[0])
            .await
            .map_err(|e| Error::io_at(e, &path))?;
        read_ack(&mut stream, &path).await?;
        let _ = stream.shutdown().await;
        Ok(())
    }

    async fn close(&self) {
        if let Some(h) = self.handle.lock().await.take() {
            let _ = h
                .disconnect(russh::Disconnect::ByApplication, "bye", "en")
                .await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_quoting() {
        assert_eq!(shell_quote("simple.txt"), "'simple.txt'");
        assert_eq!(
            shell_quote("it's $(touch pwned) `x`.txt"),
            "'it'\\''s $(touch pwned) `x`.txt'"
        );
    }
}
