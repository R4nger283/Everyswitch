//! The errors of Windows.

use windows::core::HRESULT;

use super::{CANCELLED, Error};
use crate::t;

pub const DENIED: i32 = 5;

pub const INVALID: i32 = 87;

pub const NOT_FOUND: i32 = 2;

impl Error {
    /// The error of the Windows call that just failed on this thread.
    pub fn last() -> Self {
        windows::core::Error::from_thread().into()
    }
}

impl From<windows::core::Error> for Error {
    fn from(error: windows::core::Error) -> Self {
        let code = error.code().0 as u32;
        if code & 0xFFFF_0000 == 0x8007_0000 {
            return Self::system((code & 0xFFFF) as i32);
        }
        let message = error.message().trim().to_owned();
        Self::with_code(code as i32, if message.is_empty() { t!("The system could not do that") } else { message })
    }
}

/// Turns a Windows error code into a sentence.
pub fn describe(code: i32) -> String {
    match code {
        1 => t!("The system could not do that"),
        NOT_FOUND | 3 => t!("File not found"),
        DENIED => t!("Access was denied"),
        INVALID => t!("The system did not accept this value"),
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
            if message.is_empty() { t!("The system could not do that") } else { message }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lang::Language::Turkish;
    use crate::testing::in_language;

    #[test]
    fn codes_become_sentences() {
        assert_eq!(Error::system(1060).message, "There is no such service");
        in_language(Turkish, || assert_eq!(Error::system(1060).message, "Böyle bir servis yok"));
        // a code without a text of our own: Windows has one
        assert!(Error::system(1450).message.len() > 10);
    }

    #[test]
    fn windows_errors_keep_their_code() {
        let denied = windows::core::Error::from_hresult(HRESULT::from_win32(DENIED as u32));
        assert_eq!(Error::from(denied).code, DENIED);
        let missing = std::fs::read(r"C:\no\such\file").map_err(Error::from).err();
        assert_eq!(missing.map(|e| e.code), Some(3));
    }
}
