//! Core abstractions of SCP GUI: the [`Backend`] trait, local file system and the transfer engine.

pub mod backend;
pub mod error;
pub mod io;
pub mod local;
pub mod spec;
pub mod ssh_config;
pub mod transfer;
pub mod types;

pub use backend::{posix, Backend, BoxRead, ReadHandle};
pub use error::{Error, ErrorCode, Result};
pub use local::LocalFs;
pub use types::*;
