//! Commands run in the user's own shell, in a process group of their own.

use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use crate::{Result, linux};

/// A running command. Dropping this leaves the command alone.
pub struct Running(i32);

impl Running {
    /// Ends the command and everything it has started.
    pub fn stop(&self) {
        let group = self.0;
        unsafe { libc::killpg(group, libc::SIGTERM) };
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(1));
            unsafe { libc::killpg(group, libc::SIGKILL) };
        });
    }
}

/// Starts the command with pipes for its output.
pub fn start(command: &str) -> Result<(Child, Running)> {
    let shell = std::env::var("SHELL")
        .ok()
        .filter(|shell| linux::is_program(shell.as_ref()))
        .unwrap_or_else(|| "/bin/sh".to_owned());
    let mut program = Command::new(shell);
    // Without a terminal nobody could answer sudo; this way it says so instead of waiting.
    program.arg("-c").arg(command).env("TERM", "dumb").current_dir(linux::home()).process_group(0);
    let child = program.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    let running = Running(child.id() as i32);
    Ok((child, running))
}
