use serde::{Deserialize, Serialize};
use std::fmt;
use std::io;

/// Machine readable error classification. The UI maps these to friendly messages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    NotFound,
    PermissionDenied,
    AlreadyExists,
    NotADirectory,
    IsADirectory,
    /// Auth rejected by the server.
    AuthFailed,
    /// Server key not in known_hosts yet. `data` carries `{ fingerprint, algorithm, host, port }`.
    HostKeyUnknown,
    /// Server key differs from the recorded one (possible MITM).
    HostKeyChanged,
    /// Network / protocol level failure.
    Connection,
    /// Operation is not available on this backend.
    Unsupported,
    Cancelled,
    InvalidArgument,
    NotConnected,
    Io,
    Internal,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Error {
    pub code: ErrorCode,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<serde_json::Value>,
}

pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            data: None,
        }
    }
    pub fn with_data(mut self, data: serde_json::Value) -> Self {
        self.data = Some(data);
        self
    }
    pub fn not_found(path: impl fmt::Display) -> Self {
        Self::new(
            ErrorCode::NotFound,
            format!("No such file or directory: {path}"),
        )
    }
    pub fn unsupported(msg: impl Into<String>) -> Self {
        Self::new(ErrorCode::Unsupported, msg)
    }
    pub fn invalid(msg: impl Into<String>) -> Self {
        Self::new(ErrorCode::InvalidArgument, msg)
    }
    pub fn internal(msg: impl Into<String>) -> Self {
        Self::new(ErrorCode::Internal, msg)
    }
    pub fn connection(msg: impl Into<String>) -> Self {
        Self::new(ErrorCode::Connection, msg)
    }
    pub fn cancelled() -> Self {
        Self::new(ErrorCode::Cancelled, "Cancelled")
    }
    pub fn is_cancelled(&self) -> bool {
        self.code == ErrorCode::Cancelled
    }
    /// Attach a path to an io error for a readable message.
    pub fn io_at(err: io::Error, path: impl fmt::Display) -> Self {
        let mut e = Error::from(err);
        if matches!(
            e.code,
            ErrorCode::NotFound | ErrorCode::PermissionDenied | ErrorCode::AlreadyExists
        ) {
            e.message = format!("{}: {path}", e.message);
        }
        e
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for Error {}

/// Marker carried inside an `io::Error` when a transfer is aborted on purpose.
/// (`ErrorKind::Interrupted` must not be used: std and tar helpers silently retry it, forever.)
#[derive(Debug)]
pub struct CancelledIo;

impl fmt::Display for CancelledIo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("cancelled")
    }
}

impl std::error::Error for CancelledIo {}

pub fn cancelled_io() -> io::Error {
    io::Error::other(CancelledIo)
}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        if e.get_ref().is_some_and(|r| r.is::<CancelledIo>()) {
            return Error::cancelled();
        }
        use io::ErrorKind::*;
        let code = match e.kind() {
            NotFound => ErrorCode::NotFound,
            PermissionDenied => ErrorCode::PermissionDenied,
            AlreadyExists => ErrorCode::AlreadyExists,
            NotConnected | BrokenPipe | ConnectionAborted | ConnectionReset | ConnectionRefused
            | TimedOut | UnexpectedEof => ErrorCode::Connection,
            _ => match e.raw_os_error() {
                // ERROR_DIRECTORY (267) / ENOTDIR (20)
                Some(267) | Some(20) => ErrorCode::NotADirectory,
                // EISDIR (21)
                Some(21) => ErrorCode::IsADirectory,
                _ => ErrorCode::Io,
            },
        };
        let message = match code {
            ErrorCode::NotFound => "No such file or directory".to_string(),
            ErrorCode::PermissionDenied => "Permission denied".to_string(),
            ErrorCode::AlreadyExists => "Already exists".to_string(),
            ErrorCode::Cancelled => "Cancelled".to_string(),
            _ => e.to_string(),
        };
        Error {
            code,
            message,
            data: None,
        }
    }
}

impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Error::invalid(e.to_string())
    }
}
