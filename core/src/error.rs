//! One error type, with a sentence that can be shown to the user.

#[cfg_attr(windows, path = "error/windows.rs")]
#[cfg_attr(target_os = "linux", path = "error/linux.rs")]
mod system;

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::t;

pub use system::{DENIED, INVALID, NOT_FOUND, describe};

/// The user said no when the system asked. The number is the one Windows uses.
pub const CANCELLED: i32 = 1223;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Error {
    pub code: i32,
    pub message: String,
}

pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    pub fn new(message: impl Into<String>) -> Self {
        Self::with_code(1, message)
    }

    pub fn with_code(code: i32, message: impl Into<String>) -> Self {
        Self { code, message: message.into() }
    }

    /// An error by the number the system uses for it.
    pub fn system(code: i32) -> Self {
        Self::with_code(code, describe(code))
    }

    /// Something went wrong and nobody said what.
    pub fn unknown() -> Self {
        Self::new(t!("The system could not do that"))
    }

    pub fn cancelled(message: impl Into<String>) -> Self {
        Self::with_code(CANCELLED, message)
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(error: std::io::Error) -> Self {
        match error.raw_os_error() {
            Some(code) => Self::system(code),
            None => Self::new(error.to_string()),
        }
    }
}

impl From<serde_json::Error> for Error {
    fn from(error: serde_json::Error) -> Self {
        Self::new(error.to_string())
    }
}
