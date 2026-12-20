use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    File,
    Dir,
    Symlink,
    Other,
}

/// One item of a directory listing.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Entry {
    pub name: String,
    /// Kind of the entry itself (not following symlinks).
    pub kind: Kind,
    /// For symlinks: kind of what the link points to (`None` if dangling).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_kind: Option<Kind>,
    pub size: u64,
    /// Modification time, unix seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mtime: Option<i64>,
    /// Unix permission bits (`0o755`), when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<u32>,
}

impl Entry {
    /// Kind after following symlinks.
    pub fn effective_kind(&self) -> Kind {
        match self.kind {
            Kind::Symlink => self.target_kind.unwrap_or(Kind::Symlink),
            k => k,
        }
    }
    pub fn is_dir(&self) -> bool {
        self.effective_kind() == Kind::Dir
    }
    pub fn is_file(&self) -> bool {
        self.effective_kind() == Kind::File
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Listing {
    /// Normalized absolute path that was listed.
    pub path: String,
    pub entries: Vec<Entry>,
}

/// Metadata applied to a file when it is written.
#[derive(Debug, Clone, Default)]
pub struct WriteMeta {
    pub size: u64,
    pub mode: Option<u32>,
    pub mtime: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackendKind {
    Local,
    Sftp,
    Scp,
    Docker,
}

/// What a freshly opened backend looks like to the UI.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackendInfo {
    pub kind: BackendKind,
    pub sep: char,
    pub home: String,
    /// Free-form label ("user@host", container name ...).
    pub label: String,
}
