//! Docker container backend.
//!
//! * file transfer uses the Engine archive API (tar streams, no temp files, no `docker cp` process)
//! * `stat` uses the archive HEAD request, so it works even in distroless containers
//! * listing / removing / renaming run `find`/`stat`/`rm`/`mv` inside the container with an argv
//!   array (no shell, therefore no quoting problems)

mod exec;
mod tario;
mod time;

use async_trait::async_trait;
use bollard::errors::Error as BollardError;
use bollard::query_parameters::{
    ContainerArchiveInfoOptionsBuilder, InspectContainerOptions, ListContainersOptionsBuilder,
};
use bollard::Docker;
use scpgui_core::backend::{posix, Backend, BoxRead, ReadHandle};
use scpgui_core::error::{Error, ErrorCode, Result};
use scpgui_core::spec::{ContainerInfo, DockerSpec};
use scpgui_core::types::{BackendKind, Entry, Kind, Listing, WriteMeta};
use std::collections::HashMap;

pub use exec::ExecOutput;

pub struct DockerBackend {
    docker: Docker,
    container: String,
    user: Option<String>,
    home: String,
    label: String,
}

pub(crate) fn map_err(e: BollardError, what: &str) -> Error {
    match e {
        BollardError::DockerResponseServerError {
            status_code,
            message,
        } => {
            let code = match status_code {
                404 => ErrorCode::NotFound,
                403 | 401 => ErrorCode::PermissionDenied,
                409 => ErrorCode::AlreadyExists,
                _ => ErrorCode::Io,
            };
            let msg = match code {
                ErrorCode::NotFound if what.is_empty() => message,
                ErrorCode::NotFound => format!("No such file or directory: {what}"),
                _ => format!("Docker: {message}"),
            };
            Error::new(code, msg)
        }
        other => {
            let s = other.to_string();
            Error::connection(format!("Cannot talk to the Docker daemon: {s}"))
        }
    }
}

/// Go `os.FileMode` (as returned by the archive API) -> (kind, unix permission bits)
fn decode_go_mode(mode: u32) -> (Kind, u32) {
    const DIR: u32 = 1 << 31;
    const SYMLINK: u32 = 1 << 27;
    const OTHER: u32 = (1 << 26) | (1 << 25) | (1 << 24) | (1 << 21);
    let kind = if mode & DIR != 0 {
        Kind::Dir
    } else if mode & SYMLINK != 0 {
        Kind::Symlink
    } else if mode & OTHER != 0 {
        Kind::Other
    } else {
        Kind::File
    };
    (kind, mode & 0o777)
}

fn kind_from_posix_mode(m: u32) -> Kind {
    match m & 0o170000 {
        0o040000 => Kind::Dir,
        0o120000 => Kind::Symlink,
        0o100000 => Kind::File,
        _ => Kind::Other,
    }
}

fn connect_docker(host: Option<&str>) -> Result<Docker> {
    let r = match host.filter(|h| !h.is_empty()) {
        Some(h) => Docker::connect_with_host(h),
        None => Docker::connect_with_defaults(),
    };
    r.map_err(|e| map_err(e, ""))
}

/// List all containers of a daemon (running ones first).
pub async fn list_containers(host: Option<&str>) -> Result<Vec<ContainerInfo>> {
    let docker = connect_docker(host)?;
    let opts = ListContainersOptionsBuilder::default().all(true).build();
    let list = docker
        .list_containers(Some(opts))
        .await
        .map_err(|e| map_err(e, ""))?;
    let mut out: Vec<ContainerInfo> = list
        .into_iter()
        .map(|c| ContainerInfo {
            id: c.id.unwrap_or_default(),
            name: c
                .names
                .and_then(|n| n.into_iter().next())
                .unwrap_or_default()
                .trim_start_matches('/')
                .to_string(),
            image: c.image.unwrap_or_default(),
            state: c.state.map(|s| s.to_string()).unwrap_or_default(),
            status: c.status.unwrap_or_default(),
        })
        .collect();
    out.sort_by(|a, b| (a.state != "running", &a.name).cmp(&(b.state != "running", &b.name)));
    Ok(out)
}

pub async fn connect(spec: &DockerSpec) -> Result<DockerBackend> {
    if spec.container.trim().is_empty() {
        return Err(Error::invalid("A container name or id is required"));
    }
    let docker = connect_docker(spec.host.as_deref())?;
    let info = docker
        .inspect_container(&spec.container, None::<InspectContainerOptions>)
        .await
        .map_err(|e| match e {
            BollardError::DockerResponseServerError {
                status_code: 404, ..
            } => Error::new(
                ErrorCode::NotFound,
                format!("No such container: {}", spec.container),
            ),
            other => map_err(other, ""),
        })?;
    let running = info.state.as_ref().and_then(|s| s.running).unwrap_or(false);
    let name = info
        .name
        .clone()
        .unwrap_or_default()
        .trim_start_matches('/')
        .to_string();
    if !running {
        return Err(Error::new(
            ErrorCode::Connection,
            format!("Container {name} is not running"),
        ));
    }
    let home = info
        .config
        .and_then(|c| c.working_dir)
        .filter(|w| w.starts_with('/'))
        .unwrap_or_else(|| "/".to_string());
    Ok(DockerBackend {
        docker,
        container: info.id.unwrap_or_else(|| spec.container.clone()),
        user: spec.user.clone().filter(|u| !u.is_empty()),
        home,
        label: format!("docker:{name}"),
    })
}

impl DockerBackend {
    pub fn label(&self) -> &str {
        &self.label
    }

    async fn path_stat(&self, path: &str) -> Result<(Kind, u32, u64, Option<i64>, String)> {
        let opts = ContainerArchiveInfoOptionsBuilder::default()
            .path(path)
            .build();
        let st = self
            .docker
            .get_container_archive_info(&self.container, Some(opts))
            .await
            .map_err(|e| map_err(e, path))?;
        let (kind, perm) = decode_go_mode(st.file_mode);
        let mtime = st
            .modification_time
            .as_deref()
            .and_then(time::parse_rfc3339);
        Ok((kind, perm, st.size.max(0) as u64, mtime, st.link_target))
    }

    /// Follow symlinks (bounded) and return the kind of the final target.
    async fn resolve(&self, path: &str, link_target: &str) -> Option<Kind> {
        let mut cur = path.to_string();
        let mut target = link_target.to_string();
        for _ in 0..8 {
            let base = posix::parent(&cur).unwrap_or_else(|| "/".into());
            cur = posix::normalize(&target, &base);
            match self.path_stat(&cur).await {
                Ok((Kind::Symlink, _, _, _, t)) if !t.is_empty() => target = t,
                Ok((k, ..)) => return Some(k),
                Err(_) => return None,
            }
        }
        None
    }

    /// Final non-symlink path of `path`.
    async fn real_path(&self, path: &str) -> Result<String> {
        let mut cur = path.to_string();
        for _ in 0..8 {
            let (kind, _, _, _, target) = self.path_stat(&cur).await?;
            if kind != Kind::Symlink || target.is_empty() {
                return Ok(cur);
            }
            let base = posix::parent(&cur).unwrap_or_else(|| "/".into());
            cur = posix::normalize(&target, &base);
        }
        Err(Error::new(
            ErrorCode::Io,
            format!("Too many levels of symbolic links: {path}"),
        ))
    }

    async fn run(&self, cmd: &[&str]) -> Result<ExecOutput> {
        exec::run(&self.docker, &self.container, self.user.as_deref(), cmd).await
    }

    fn cmd_failed(what: &str, out: &ExecOutput) -> Error {
        let msg = out.stderr_text();
        let msg = msg.trim();
        let lower = msg.to_lowercase();
        let code = if lower.contains("permission denied") || lower.contains("not permitted") {
            ErrorCode::PermissionDenied
        } else if lower.contains("no such file") {
            ErrorCode::NotFound
        } else {
            ErrorCode::Io
        };
        Error::new(
            code,
            if msg.is_empty() {
                format!("{what} failed (exit {})", out.code)
            } else {
                msg.to_string()
            },
        )
    }
}

#[async_trait]
impl Backend for DockerBackend {
    fn kind(&self) -> BackendKind {
        BackendKind::Docker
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
        posix::normalize(path.trim(), &self.home)
    }

    async fn list(&self, path: &str) -> Result<Listing> {
        let path = self.normalize(path);
        let real = self.real_path(&path).await?;
        let (kind, ..) = self.path_stat(&real).await?;
        if kind != Kind::Dir {
            return Err(Error::new(
                ErrorCode::NotADirectory,
                format!("Not a directory: {path}"),
            ));
        }
        // `%f` raw mode in hex, size, mtime, then the path (last, so it may contain anything but a newline)
        let out = self
            .run(&[
                "find",
                &real,
                "-mindepth",
                "1",
                "-maxdepth",
                "1",
                "-exec",
                "stat",
                "-c",
                "%f\t%s\t%Y\t%n",
                "{}",
                "+",
            ])
            .await?;
        let text = out.stdout_text();
        let mut entries = Vec::new();
        for line in text.lines() {
            let mut it = line.splitn(4, '\t');
            let (Some(m), Some(s), Some(t), Some(n)) = (it.next(), it.next(), it.next(), it.next())
            else {
                continue;
            };
            let Ok(mode) = u32::from_str_radix(m.trim(), 16) else {
                continue;
            };
            let kind = kind_from_posix_mode(mode);
            entries.push(Entry {
                name: posix::file_name(n).to_string(),
                kind,
                target_kind: None,
                size: if kind == Kind::Dir {
                    0
                } else {
                    s.trim().parse().unwrap_or(0)
                },
                mtime: t.trim().parse().ok(),
                mode: Some(mode & 0o7777),
            });
        }

        // what do the symlinks point to?
        let links: Vec<String> = entries
            .iter()
            .filter(|e| e.kind == Kind::Symlink)
            .map(|e| posix::join(&real, &e.name))
            .collect();
        if !links.is_empty() {
            let mut kinds: HashMap<String, Kind> = HashMap::new();
            for chunk in links.chunks(100) {
                let mut cmd = vec!["stat", "-L", "-c", "%f\t%n", "--"];
                cmd.extend(chunk.iter().map(String::as_str));
                if let Ok(o) = self.run(&cmd).await {
                    for line in o.stdout_text().lines() {
                        if let Some((m, n)) = line.split_once('\t') {
                            if let Ok(mode) = u32::from_str_radix(m.trim(), 16) {
                                kinds.insert(n.to_string(), kind_from_posix_mode(mode));
                            }
                        }
                    }
                }
            }
            for e in entries.iter_mut().filter(|e| e.kind == Kind::Symlink) {
                e.target_kind = kinds.get(&posix::join(&real, &e.name)).copied();
            }
        }
        Ok(Listing { path, entries })
    }

    async fn stat(&self, path: &str) -> Result<Entry> {
        let path = self.normalize(path);
        let (kind, perm, size, mtime, link) = self.path_stat(&path).await?;
        let target_kind = if kind == Kind::Symlink && !link.is_empty() {
            self.resolve(&path, &link).await
        } else {
            None
        };
        Ok(Entry {
            name: if path == "/" {
                "/".into()
            } else {
                posix::file_name(&path).to_string()
            },
            kind,
            target_kind,
            size: if kind == Kind::Dir { 0 } else { size },
            mtime,
            mode: Some(perm),
        })
    }

    async fn mkdir(&self, path: &str) -> Result<()> {
        let path = self.normalize(path);
        if self.path_stat(&path).await.is_ok() {
            return Err(Error::new(
                ErrorCode::AlreadyExists,
                format!("Already exists: {path}"),
            ));
        }
        let parent = posix::parent(&path).unwrap_or_else(|| "/".into());
        let name = posix::file_name(&path);
        tario::upload_dir(&self.docker, &self.container, &parent, name)
            .await
            .map_err(|e| {
                if e.code == ErrorCode::NotFound {
                    Error::new(
                        ErrorCode::NotFound,
                        format!("No such file or directory: {parent}"),
                    )
                } else {
                    e
                }
            })
    }

    async fn remove(&self, path: &str, recursive: bool) -> Result<()> {
        let path = self.normalize(path);
        if path == "/" {
            return Err(Error::invalid("Refusing to remove the container root"));
        }
        let (kind, ..) = self.path_stat(&path).await?;
        let out = if kind == Kind::Dir {
            if recursive {
                self.run(&["rm", "-rf", "--", &path]).await?
            } else {
                self.run(&["rmdir", "--", &path]).await?
            }
        } else {
            self.run(&["rm", "-f", "--", &path]).await?
        };
        if out.code != 0 {
            return Err(Self::cmd_failed("remove", &out));
        }
        Ok(())
    }

    async fn chmod(&self, path: &str, mode: u32, recursive: bool) -> Result<()> {
        let path = self.normalize(path);
        let mode_str = format!("{:o}", mode & 0o7777);
        let out = if recursive {
            self.run(&["chmod", "-R", &mode_str, "--", &path]).await?
        } else {
            self.run(&["chmod", &mode_str, "--", &path]).await?
        };
        if out.code != 0 {
            return Err(Self::cmd_failed("chmod", &out));
        }
        Ok(())
    }

    async fn rename(&self, from: &str, to: &str) -> Result<()> {
        let (f, t) = (self.normalize(from), self.normalize(to));
        if self.path_stat(&t).await.is_ok() {
            return Err(Error::new(
                ErrorCode::AlreadyExists,
                format!("Already exists: {t}"),
            ));
        }
        let out = self.run(&["mv", "--", &f, &t]).await?;
        if out.code != 0 {
            return Err(Self::cmd_failed("rename", &out));
        }
        Ok(())
    }

    async fn read(&self, path: &str) -> Result<ReadHandle> {
        let path = self.normalize(path);
        // follow symlinks: the archive API returns the link itself
        let real = self.real_path(&path).await?;
        tario::download_file(&self.docker, &self.container, &real).await
    }

    async fn write(&self, path: &str, meta: &WriteMeta, reader: BoxRead) -> Result<()> {
        let path = self.normalize(path);
        let parent = posix::parent(&path).unwrap_or_else(|| "/".into());
        let name = posix::file_name(&path);
        tario::upload_file(&self.docker, &self.container, &parent, name, meta, reader).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn go_modes() {
        assert_eq!(decode_go_mode((1 << 31) | 0o755), (Kind::Dir, 0o755));
        assert_eq!(decode_go_mode((1 << 27) | 0o777), (Kind::Symlink, 0o777));
        assert_eq!(decode_go_mode(0o644), (Kind::File, 0o644));
        assert_eq!(decode_go_mode((1 << 24) | 0o600).0, Kind::Other);
    }

    #[test]
    fn posix_modes() {
        assert_eq!(kind_from_posix_mode(0o040755), Kind::Dir);
        assert_eq!(kind_from_posix_mode(0o120777), Kind::Symlink);
        assert_eq!(kind_from_posix_mode(0o100644), Kind::File);
        assert_eq!(kind_from_posix_mode(0o010644), Kind::Other);
    }
}
