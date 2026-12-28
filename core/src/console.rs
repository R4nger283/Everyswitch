//! Runs one PowerShell command and passes its output on line by line.

use std::io::{BufRead, BufReader, Read};
use std::os::windows::io::AsRawHandle;
use std::process::{Child, Stdio};
use std::sync::{Arc, mpsc};
use std::time::Duration;

use serde::Serialize;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::JobObjects::{AssignProcessToJobObject, CreateJobObjectW, TerminateJobObject};
use windows::Win32::UI::Shell::FOLDERID_Profile;
use windows::core::{Owned, PCWSTR};

use crate::{Result, base64, win};

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Line {
    Output(String),
    Error(String),
    /// The command has ended with this exit code.
    End(i32),
}

/// A running command. Dropping this leaves the command alone.
pub struct Running(Owned<HANDLE>);
// The handle of a job belongs to the whole process, and Windows guards the job itself.
unsafe impl Send for Running {}
unsafe impl Sync for Running {}

impl Running {
    /// Ends the command and everything it has started.
    pub fn stop(&self) {
        let _ = unsafe { TerminateJobObject(*self.0, 1) };
    }
}

/// `heard` gets every line, [`Line::End`] after them.
pub fn run(command: &str, heard: impl Fn(Line) + Send + Sync + 'static) -> Result<Running> {
    let running = Running(unsafe { Owned::new(CreateJobObjectW(None, PCWSTR::null())?) });
    let mut child = start(command)?;
    unsafe { AssignProcessToJobObject(*running.0, HANDLE(child.as_raw_handle()))? };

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

/// The command becomes a script of its own, so that mistakes in it are reported like all other errors. Without the
/// middle part PowerShell would write its errors as XML. Out-String keeps wide tables from being cut off at 80 columns.
const SCRIPT: &str = r"
[Console]::OutputEncoding = [Text.Encoding]::UTF8
$ProgressPreference = 'SilentlyContinue'
$command = [Text.Encoding]::UTF8.GetString([Convert]::FromBase64String('COMMAND'))
try {
    . ([ScriptBlock]::Create($command)) 2>&1 | ForEach-Object {
        if ($_ -isnot [Management.Automation.ErrorRecord]) { $_ }
        elseif ($_.FullyQualifiedErrorId -like 'NativeCommandError*') { [Console]::Error.WriteLine($_.TargetObject) }
        else { [Console]::Error.WriteLine([string]$_) }
    } | Out-String -Stream -Width 180
} catch {
    $problem = $_.Exception
    while ($problem.InnerException) { $problem = $problem.InnerException }
    [Console]::Error.WriteLine($problem.Message)
    exit 1
}
if ($LASTEXITCODE) { exit $LASTEXITCODE }
";

fn start(command: &str) -> Result<Child> {
    let script = SCRIPT.replace("COMMAND", &base64::encode(command.as_bytes()));
    let script: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let mut program = win::hidden(win::system_folder().join(r"WindowsPowerShell\v1.0\powershell.exe"));
    program.args(["-NoLogo", "-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass"]);
    program.arg("-EncodedCommand").arg(base64::encode(&script));
    let home = win::folder(&FOLDERID_Profile);
    if home.is_dir() {
        program.current_dir(home);
    }
    Ok(program.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?)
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
