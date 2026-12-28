//! Commands run in PowerShell, inside a job that ends everything they have started.

use std::os::windows::io::AsRawHandle;
use std::process::{Child, Stdio};

use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::JobObjects::{AssignProcessToJobObject, CreateJobObjectW, TerminateJobObject};
use windows::Win32::UI::Shell::FOLDERID_Profile;
use windows::core::{Owned, PCWSTR};

use crate::{Result, base64, win};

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

/// Starts the command with pipes for its output.
pub fn start(command: &str) -> Result<(Child, Running)> {
    let running = Running(unsafe { Owned::new(CreateJobObjectW(None, PCWSTR::null())?) });
    let script = SCRIPT.replace("COMMAND", &base64::encode(command.as_bytes()));
    let script: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let mut program = win::hidden(win::system_folder().join(r"WindowsPowerShell\v1.0\powershell.exe"));
    program.args(["-NoLogo", "-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass"]);
    program.arg("-EncodedCommand").arg(base64::encode(&script));
    let home = win::folder(&FOLDERID_Profile);
    if home.is_dir() {
        program.current_dir(home);
    }
    let child = program.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    unsafe { AssignProcessToJobObject(*running.0, HANDLE(child.as_raw_handle()))? };
    Ok((child, running))
}
