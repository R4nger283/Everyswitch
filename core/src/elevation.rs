//! The app runs with normal rights. What needs an administrator is done by a helper: Everyswitch itself, started a
//! second time with more rights for that one job. That is when the system asks.

#[cfg_attr(windows, path = "elevation/windows.rs")]
#[cfg_attr(target_os = "linux", path = "elevation/linux.rs")]
mod system;

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

use crate::error::INVALID;
use crate::lang::{self, Language};
use crate::operation::Action;
use crate::{Error, Result, base64};

pub use system::*;

pub const FLAG: &str = "--elevated";

static PROGRAM: OnceLock<PathBuf> = OnceLock::new();

/// The tests are a program of their own; they name the real one here.
pub fn use_program(path: &Path) {
    let _ = PROGRAM.set(path.to_owned());
}

/// The Everyswitch that is started for the elevated helper and the timer.
pub fn program() -> Result<PathBuf> {
    match PROGRAM.get() {
        Some(path) => Ok(path.clone()),
        None => Ok(std::env::current_exe()?),
    }
}

/// What the helper is told to do.
#[derive(Serialize, Deserialize)]
struct Job {
    /// For what it has to say.
    language: Language,
    actions: Vec<Action>,
}

fn pack(actions: &[Action]) -> Result<String> {
    Ok(base64::encode(&serde_json::to_vec(&Job { language: lang::current(), actions: actions.to_vec() })?))
}

/// Has the elevated helper do the actions and waits for it.
pub fn run(actions: &[Action]) -> Result<()> {
    start_helper(&pack(actions)?)
}

/// Body of the elevated helper. The return value is the exit code.
pub fn run_helper(payload: &str) -> i32 {
    report(work(payload))
}

fn work(payload: &str) -> Result<()> {
    system::prepare();
    let job: Option<Job> = base64::decode(payload).and_then(|json| serde_json::from_slice(&json).ok());
    let job = job.ok_or_else(|| Error::system(INVALID))?;
    lang::set(job.language);
    // Whoever may have started it, it only does what Everyswitch would ask for.
    if job.actions.is_empty() || !job.actions.iter().all(|action| action.needs_admin() && action.is_allowed()) {
        return Err(Error::system(INVALID));
    }
    job.actions.iter().try_for_each(Action::apply)
}
