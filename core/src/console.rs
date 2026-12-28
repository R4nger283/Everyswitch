//! Runs a command and passes its output on line by line.

#[cfg_attr(windows, path = "console/windows.rs")]
#[cfg_attr(target_os = "linux", path = "console/linux.rs")]
mod system;

use std::io::{BufRead, BufReader, Read};
use std::sync::{Arc, mpsc};
use std::time::Duration;

use serde::Serialize;

use crate::Result;

pub use system::Running;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Line {
    Output(String),
    Error(String),
    /// The command has ended with this exit code.
    End(i32),
}

/// `heard` gets every line, [`Line::End`] after them.
pub fn run(command: &str, heard: impl Fn(Line) + Send + Sync + 'static) -> Result<Running> {
    let (mut child, running) = system::start(command)?;

    let heard = Arc::new(heard);
    let (read_to_the_end, pipes) = mpsc::channel();
    read_lines(child.stdout.take(), read_to_the_end.clone(), heard.clone(), Line::Output);
    read_lines(child.stderr.take(), read_to_the_end, heard.clone(), Line::Error);
    std::thread::spawn(move || {
        let status = child.wait();
        // A program that the command has opened can hold on to the pipes for as long as it runs.
        while pipes.recv_timeout(Duration::from_secs(1)).is_ok() {}
        heard(Line::End(status.ok().and_then(|status| status.code()).unwrap_or(1)));
    });
    Ok(running)
}

fn read_lines(
    pipe: Option<impl Read + Send + 'static>,
    done: mpsc::Sender<()>,
    heard: Arc<impl Fn(Line) + Send + Sync + 'static>,
    kind: fn(String) -> Line,
) {
    std::thread::spawn(move || {
        let mut reader = BufReader::new(pipe?);
        let mut line = Vec::new();
        while reader.read_until(b'\n', &mut line).is_ok_and(|length| length > 0) {
            heard(kind(String::from_utf8_lossy(&line).trim_end().to_owned()));
            line.clear();
        }
        done.send(()).ok()
    });
}
