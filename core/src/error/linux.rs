//! The errors of Linux and of the services on its message bus.

use super::{CANCELLED, Error};
use crate::t;

pub const DENIED: i32 = libc::EACCES;
pub const INVALID: i32 = libc::EINVAL;
pub const NOT_FOUND: i32 = libc::ENOENT;

impl From<zbus::Error> for Error {
    fn from(error: zbus::Error) -> Self {
        let zbus::Error::MethodError(name, text, _) = &error else {
            return Self::new(error.to_string());
        };
        let kind = name.as_str();
        // Services say the same when the password window was closed and when somebody may not do it at all.
        if ["AccessDenied", "NotAuthorized", "InteractiveAuthorizationRequired", "PermissionDenied"]
            .iter()
            .any(|end| kind.ends_with(end))
        {
            return Self::system(DENIED);
        }
        if ["ServiceUnknown", "NameHasNoOwner", "UnknownMethod", "UnknownObject", "UnknownInterface"]
            .iter()
            .any(|end| kind.ends_with(end))
        {
            return Self::new(t!("Your system doesn't offer this"));
        }
        if kind.ends_with("NoSuchUnit") {
            return Self::new(t!("There is no such service"));
        }
        Self::new(text.clone().unwrap_or_else(|| kind.to_owned()))
    }
}

impl From<zbus::fdo::Error> for Error {
    fn from(error: zbus::fdo::Error) -> Self {
        zbus::Error::from(error).into()
    }
}

impl From<zbus::zvariant::Error> for Error {
    fn from(error: zbus::zvariant::Error) -> Self {
        Self::new(error.to_string())
    }
}

/// Turns an error number into a sentence.
pub fn describe(code: i32) -> String {
    match code {
        NOT_FOUND => t!("File not found"),
        DENIED | libc::EPERM => t!("Access was denied"),
        INVALID => t!("The system did not accept this value"),
        libc::ESRCH => t!("It is no longer running"),
        CANCELLED => t!("Administrator approval was not given"),
        _ => {
            let message = std::io::Error::from_raw_os_error(code).to_string();
            message.split(" (os error").next().unwrap_or(&message).to_owned()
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
        assert_eq!(Error::system(NOT_FOUND).message, "File not found");
        in_language(Turkish, || assert_eq!(Error::system(NOT_FOUND).message, "Dosya bulunamadı"));
        assert_eq!(Error::system(libc::EBUSY).message, "Device or resource busy");
        let missing = std::fs::read("/no/such/file").map_err(Error::from).err();
        assert_eq!(missing.map(|e| e.code), Some(NOT_FOUND));
    }
}
