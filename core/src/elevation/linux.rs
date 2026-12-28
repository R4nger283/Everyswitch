//! The helper is started with `pkexec`, which has the desktop ask for the password. What went wrong comes back as a
//! line of JSON, because 126 and 127 already mean something to `pkexec`.

use super::{FLAG, program};
use crate::{Error, Result, linux, t};

pub fn is_elevated() -> bool {
    unsafe { libc::geteuid() == 0 }
}

pub fn start_helper(payload: &str) -> Result<()> {
    let done = linux::quiet("pkexec").arg(program()?).arg(FLAG).arg(payload).output()?;
    match done.status.code() {
        Some(0) => Ok(()),
        // The window was closed, or the password was wrong too often.
        Some(126) => Err(Error::cancelled(t!("Administrator approval was not given; nothing changed"))),
        Some(127) => Err(Error::new(t!("Your desktop could not ask for the password"))),
        _ => Err(serde_json::from_slice(&done.stdout).unwrap_or_else(|_| Error::unknown())),
    }
}

/// There is nothing to get ready here.
pub fn prepare() {}

/// Writes down what went wrong for the Everyswitch that is waiting.
pub fn report(result: Result<()>) -> i32 {
    match result {
        Ok(()) => 0,
        Err(error) => {
            println!("{}", serde_json::to_string(&error).unwrap_or_default());
            1
        }
    }
}
