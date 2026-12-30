//! Runs a command and passes its output on, line by line or many lines at once.

#[cfg_attr(windows, path = "console/windows.rs")]
#[cfg_attr(target_os = "linux", path = "console/linux.rs")]
mod system;

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read};
use std::sync::mpsc;
use std::time::{Duration, Instant};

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

/// The window shows no more than this, so of more lines at once only the last ones are passed on.
pub const MOST_LINES: usize = 3000;

/// `heard` gets the lines, [`Line::End`] after them.
pub fn run(command: &str, heard: impl Fn(Vec<Line>) + Send + 'static) -> Result<Running> {
    let (mut child, running) = system::start(command)?;

    // A command that writes faster than we read has to wait, as with every pipe.
    let (lines, all_lines) = mpsc::sync_channel(MOST_LINES);
    let (read_to_the_end, pipes) = mpsc::channel();
    read_lines(child.stdout.take(), read_to_the_end.clone(), lines.clone(), Line::Output);
    read_lines(child.stderr.take(), read_to_the_end, lines.clone(), Line::Error);
    std::thread::spawn(move || pass_on(&all_lines, heard));
    std::thread::spawn(move || {
        let status = child.wait();
        // A program that the command has opened can hold on to the pipes for as long as it runs.
        while pipes.recv_timeout(Duration::from_secs(1)).is_ok() {}
        let _ = lines.send(Line::End(status.ok().and_then(|status| status.code()).unwrap_or(1)));
    });
    Ok(running)
}

/// What comes together is passed on together: every message costs the window some time, and a command can write
/// thousands of lines in a moment. After many lines the window gets a longer rest.
fn pass_on(lines: &mpsc::Receiver<Line>, heard: impl Fn(Vec<Line>)) {
    const SHORTEST: Duration = Duration::from_millis(40);
    const LONGER: Duration = Duration::from_millis(400);
    let mut pause = SHORTEST;
    while let Ok(first) = lines.recv() {
        let until = Instant::now() + pause;
        let mut together = VecDeque::from([first]);
        while !matches!(together.back(), Some(Line::End(_)))
            && let Some(left) = until.checked_duration_since(Instant::now())
            && let Ok(line) = lines.recv_timeout(left)
        {
            if together.len() == MOST_LINES {
                together.pop_front();
            }
            together.push_back(line);
        }
        pause = SHORTEST + LONGER * together.len() as u32 / MOST_LINES as u32;
        heard(together.into());
    }
}

fn read_lines(
    pipe: Option<impl Read + Send + 'static>,
    done: mpsc::Sender<()>,
    lines: mpsc::SyncSender<Line>,
    kind: fn(String) -> Line,
) {
    std::thread::spawn(move || {
        let mut reader = BufReader::new(pipe?);
        let mut line = Vec::new();
        while reader.read_until(b'\n', &mut line).is_ok_and(|length| length > 0) {
            let _ = lines.send(kind(String::from_utf8_lossy(&line).trim_end().to_owned()));
            line.clear();
        }
        done.send(()).ok()
    });
}
