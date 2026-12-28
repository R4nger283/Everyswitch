//! One error type, with a sentence that can be shown to the user.

use std::fmt;

use serde::Serialize;
use windows::core::HRESULT;

use crate::t;

/// The user said no when Windows asked.
pub const CANCELLED: i32 = 1223;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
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

    pub fn win32(code: i32) -> Self {
        Self::with_code(code, describe(code))
    }

    /// The error of the Windows call that just failed on this thread.
    pub fn last() -> Self {
        windows::core::Error::from_thread().into()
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

impl From<windows::core::Error> for Error {
    fn from(error: windows::core::Error) -> Self {
        let code = error.code().0 as u32;
        if code & 0xFFFF_0000 == 0x8007_0000 {
            return Self::win32((code & 0xFFFF) as i32);
        }
        let message = error.message().trim().to_owned();
        Self::with_code(code as i32, if message.is_empty() { t!("Windows could not do that") } else { message })
    }
}

impl From<std::io::Error> for Error {
    fn from(error: std::io::Error) -> Self {
        match error.raw_os_error() {
            Some(code) => Self::win32(code),
            None => Self::new(error.to_string()),
        }
    }
}

impl From<serde_json::Error> for Error {
    fn from(error: serde_json::Error) -> Self {
        Self::new(error.to_string())
    }
}

/// Turns a Windows error code into a sentence.
pub fn describe(code: i32) -> String {
    match code {
        1 => t!("Windows could not do that"),
        2 | 3 => t!("File not found"),
        5 => t!("Windows denied access"),
        87 => t!("Windows did not accept this value"),
        1051 => t!("Other running services depend on this one"),
        1052 => t!("This service does not accept being stopped"),
        1053 => t!("The service did not respond in time"),
        1056 => t!("Already running"),
        1058 => t!("The service is disabled; change its startup type first"),
        1060 => t!("There is no such service"),
        1062 => t!("Already stopped"),
        1072 => t!("The service is marked for deletion"),
        1116 => t!("No shutdown is scheduled"),
        1190 => t!("A shutdown is already scheduled"),
        CANCELLED => t!("Administrator approval was not given"),
        _ => {
            let message = HRESULT::from_win32(code as u32).message().trim().to_owned();
            if message.is_empty() { t!("Windows could not do that") } else { message }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::in_turkish;

    #[test]
    fn codes_become_sentences() {
        assert_eq!(Error::win32(1060).message, "There is no such service");
        in_turkish(|| assert_eq!(Error::win32(1060).message, "Böyle bir servis yok"));
        // a code without a text of our own: Windows has one
        assert!(Error::win32(1450).message.len() > 10);
    }

    #[test]
    fn windows_errors_keep_their_code() {
        let denied = windows::core::Error::from_hresult(HRESULT::from_win32(5));
        assert_eq!(Error::from(denied).code, 5);
        let missing = std::fs::read(r"C:\no\such\file").map_err(Error::from).err();
        assert_eq!(missing.map(|e| e.code), Some(3));
    }
}
