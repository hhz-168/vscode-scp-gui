//! Streaming tar helpers on top of the Docker archive API.

use crate::map_err;
use bollard::body_try_stream;
use bollard::query_parameters::{
    DownloadFromContainerOptionsBuilder, UploadToContainerOptionsBuilder,
};
use bollard::Docker;
use futures::{StreamExt, TryStreamExt};
use scpgui_core::backend::{BoxRead, ReadHandle};
use scpgui_core::error::{Error, ErrorCode, Result};
use scpgui_core::types::WriteMeta;
use std::io;
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_tar::{Archive, Builder, EntryType, Header};
use tokio_util::io::{ReaderStream, StreamReader};

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Stream one file out of the container.
pub async fn download_file(docker: &Docker, container: &str, path: &str) -> Result<ReadHandle> {
    let opts = DownloadFromContainerOptionsBuilder::default()
        .path(path)
        .build();
    let stream = docker
        .download_from_container(container, Some(opts))
        .map_err(|e| match e {
            bollard::errors::Error::DockerResponseServerError {
                status_code: 404, ..
            } => io::Error::new(io::ErrorKind::NotFound, "not found"),
            other => io::Error::other(other.to_string()),
        });
    let reader = StreamReader::new(Box::pin(stream));
    let mut archive = Archive::new(reader);
    let mut entries = archive.entries().map_err(Error::from)?;
    let entry = match entries.next().await {
        Some(Ok(e)) => e,
        Some(Err(e)) => return Err(Error::io_at(e, path)),
        None => return Err(Error::not_found(path)),
    };
    let ty = entry.header().entry_type();
    if ty == EntryType::Directory {
        return Err(Error::new(
            ErrorCode::IsADirectory,
            format!("Is a directory: {path}"),
        ));
    }
    if !(ty == EntryType::Regular || ty == EntryType::Continuous || ty == EntryType::GNUSparse) {
        return Err(Error::new(
            ErrorCode::Unsupported,
            format!("Not a regular file: {path}"),
        ));
    }
    let size = entry.effective_size();
    Ok(ReadHandle {
        size,
        reader: Box::new(entry),
    })
}

async fn upload_stream(
    docker: &Docker,
    container: &str,
    dest_dir: &str,
    rd: tokio::io::DuplexStream,
) -> std::result::Result<(), bollard::errors::Error> {
    let opts = UploadToContainerOptionsBuilder::default()
        .path(dest_dir)
        .build();
    docker
        .upload_to_container(
            container,
            Some(opts),
            body_try_stream(ReaderStream::with_capacity(rd, 256 * 1024)),
        )
        .await
}

/// Upload exactly `meta.size` bytes from `reader` as `dest_dir/name`.
pub async fn upload_file(
    docker: &Docker,
    container: &str,
    dest_dir: &str,
    name: &str,
    meta: &WriteMeta,
    reader: BoxRead,
) -> Result<()> {
    let (rd, wr) = tokio::io::duplex(4 << 20);
    let size = meta.size;
    let mode = meta.mode.unwrap_or(0o644) & 0o7777;
    let mtime = meta
        .mtime
        .filter(|t| *t >= 0)
        .map(|t| t as u64)
        .unwrap_or_else(now_secs);
    let name = name.to_string();

    let producer = async move {
        let mut b = Builder::new(wr);
        let mut h = Header::new_gnu();
        h.set_entry_type(EntryType::Regular);
        h.set_size(size);
        h.set_mode(mode);
        h.set_mtime(mtime);
        b.append_data(&mut h, &name, reader.take(size)).await?;
        let mut w = b.into_inner().await?;
        w.shutdown().await?;
        io::Result::Ok(())
    };
    let upload = upload_stream(docker, container, dest_dir, rd);
    let (p, u) = tokio::join!(producer, upload);
    // The producer error (source read failure, cancellation) is the real cause.
    p.map_err(Error::from)?;
    u.map_err(|e| map_err(e, dest_dir))
}

/// Create the directory `dest_dir/name`.
pub async fn upload_dir(
    docker: &Docker,
    container: &str,
    dest_dir: &str,
    name: &str,
) -> Result<()> {
    let (rd, wr) = tokio::io::duplex(64 * 1024);
    let name = name.to_string();
    let producer = async move {
        let mut b = Builder::new(wr);
        let mut h = Header::new_gnu();
        h.set_entry_type(EntryType::Directory);
        h.set_size(0);
        h.set_mode(0o755);
        h.set_mtime(now_secs());
        b.append_data(&mut h, format!("{name}/"), tokio::io::empty())
            .await?;
        let mut w = b.into_inner().await?;
        w.shutdown().await?;
        io::Result::Ok(())
    };
    let upload = upload_stream(docker, container, dest_dir, rd);
    let (p, u) = tokio::join!(producer, upload);
    p.map_err(Error::from)?;
    u.map_err(|e| map_err(e, dest_dir))
}
