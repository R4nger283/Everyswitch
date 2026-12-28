//! Drives have letters, and Windows looks after the Recycle Bin itself.

use std::fs::{Metadata, OpenOptions};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, FILE_READ_ATTRIBUTES, GetDiskFreeSpaceExW, GetDriveTypeW, GetFileInformationByHandle,
    GetLogicalDrives, GetVolumeInformationW,
};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Ioctl::{
    IOCTL_STORAGE_QUERY_PROPERTY, STORAGE_PROPERTY_QUERY, StorageDeviceSeekPenaltyProperty,
};
use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};
use windows::Win32::UI::Shell::{
    FO_DELETE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_WANTNUKEWARNING, FOLDERID_Desktop, FOLDERID_Documents,
    FOLDERID_LocalAppData, FOLDERID_Music, FOLDERID_Pictures, FOLDERID_Profile, FOLDERID_ProgramData, FOLDERID_ProgramFiles,
    FOLDERID_ProgramFilesX86, FOLDERID_RoamingAppData, FOLDERID_Videos, SHERB_NOCONFIRMATION, SHERB_NOPROGRESSUI,
    SHERB_NOSOUND, SHEmptyRecycleBinW, SHFILEOPSTRUCTW, SHFileOperationW, SHQUERYRBINFO, SHQueryRecycleBinW,
};
use windows::core::{HSTRING, PCWSTR};

use super::{Amount, BIN, CleanupKind, Drive, Twin, clean};
use crate::{Error, Result, services, t, win};

pub fn drives() -> Vec<Drive> {
    const REMOVABLE: u32 = 2;
    const FIXED: u32 = 3;
    let present = unsafe { GetLogicalDrives() };
    let read = |letter: char| {
        let root = HSTRING::from(format!("{letter}:\\"));
        let (mut label, mut total, mut free) = ([0u16; 64], 0u64, 0u64);
        unsafe {
            let kind = GetDriveTypeW(&root);
            if kind != REMOVABLE && kind != FIXED {
                return None;
            }
            // An empty card reader fails here.
            GetDiskFreeSpaceExW(&root, Some(&mut free), Some(&mut total), None).ok()?;
            let _ = GetVolumeInformationW(&root, Some(&mut label), None, None, None, None);
            let name = match win::text(&label) {
                label if !label.is_empty() => label,
                _ if kind == REMOVABLE => t!("Removable disk"),
                _ => t!("Local disk"),
            };
            Some(Drive { id: format!("{letter}:"), root: format!("{letter}:\\").into(), name, total, free })
        }
    };
    ('A'..='Z').enumerate().filter(|(i, _)| present >> i & 1 == 1).filter_map(|(_, letter)| read(letter)).collect()
}

/// Whether a head has to travel to the data.
pub fn is_hard_disk(root: &Path) -> Option<bool> {
    let letter = root.to_str()?.trim_end_matches('\\');
    // Nobody needs rights for this question.
    let drive = OpenOptions::new().access_mode(0).open(format!(r"\\.\{letter}")).ok()?;
    let question = STORAGE_PROPERTY_QUERY { PropertyId: StorageDeviceSeekPenaltyProperty, ..Default::default() };
    // Version, length, and in one byte the answer.
    let (mut answer, mut length) = ([0u32; 3], 0);
    unsafe {
        DeviceIoControl(
            HANDLE(drive.as_raw_handle()),
            IOCTL_STORAGE_QUERY_PROPERTY,
            Some((&raw const question).cast()),
            size_of_val(&question) as u32,
            Some(answer.as_mut_ptr().cast()),
            size_of_val(&answer) as u32,
            Some(&mut length),
            None,
        )
    }
    .ok()?;
    (length > 8).then_some(answer[2] as u8 != 0)
}

pub fn kinds() -> Vec<CleanupKind> {
    let kind =
        |id, name, description, needs_admin, recommended| CleanupKind { id, name, description, needs_admin, recommended };
    vec![
        kind(
            "temp",
            t!("Temporary files"),
            t!("Left behind by programs, older than 3 days and the last start"),
            false,
            true,
        ),
        kind("crashDumps", t!("Crash dumps"), t!("Files left by programs that crashed"), false, true),
        kind("windowsTemp", t!("Windows temporary files"), t!("Older than 3 days in C:\\Windows\\Temp"), true, true),
        kind(BIN, t!("Recycle Bin"), t!("Once emptied, its contents are gone for good"), false, false),
        kind(
            "shaderCache",
            t!("Game shader cache"),
            t!("Games stutter a little on the next start, then it's rebuilt"),
            false,
            false,
        ),
        kind(
            "packageCaches",
            t!("Developer caches"),
            t!("Downloads of npm, pip and NuGet; fetched again when needed"),
            false,
            false,
        ),
        kind(
            "updateDownloads",
            t!("Downloaded Windows updates"),
            t!("Pending updates will be downloaded again"),
            true,
            false,
        ),
    ]
}

pub fn folders_of(kind: &str) -> Vec<PathBuf> {
    let local = |names: &[&str]| {
        let base = win::folder(&FOLDERID_LocalAppData);
        // Without a base the names alone would mean the current folder.
        if base.as_os_str().is_empty() { Vec::new() } else { names.iter().map(|name| base.join(name)).collect() }
    };
    match kind {
        "temp" => vec![std::env::temp_dir()],
        "crashDumps" => local(&["CrashDumps", r"Microsoft\Windows\WER\ReportArchive", r"Microsoft\Windows\WER\ReportQueue"]),
        "windowsTemp" => vec![win::windows_folder().join("Temp")],
        "shaderCache" => local(&[r"NVIDIA\DXCache", r"NVIDIA\GLCache", "D3DSCache", r"AMD\DxCache"]),
        "packageCaches" => local(&[r"npm-cache\_cacache", r"pip\cache", r"NuGet\v3-cache"]),
        "updateDownloads" => vec![win::windows_folder().join(r"SoftwareDistribution\Download")],
        _ => Vec::new(),
    }
}

/// How much there is of the kinds that aren't folders.
pub fn measure_other(kind: &str) -> Option<Amount> {
    (kind == BIN).then(bin_contents)
}

/// Junctions, symbolic links and the like.
pub fn is_elsewhere(data: &Metadata) -> bool {
    const REPARSE_POINT: u32 = 0x400;
    data.file_attributes() & REPARSE_POINT != 0
}

/// Windows keeps the temporary files of users apart.
pub fn is_ours(_: &Metadata) -> bool {
    true
}

/// Files that are only in the cloud (OneDrive) take no space here.
pub fn on_disk(data: &Metadata) -> u64 {
    const NOT_ON_DISK: u32 = 0x0044_1000;
    if data.file_attributes() & NOT_ON_DISK != 0 { 0 } else { data.file_size() }
}

/// A drive in a folder of another one is a junction here, and those are not followed anyway.
pub fn other_drives_below(_: &Path) -> Vec<PathBuf> {
    Vec::new()
}

/// Lets everything else on the computer go first.
pub fn work_quietly() {
    let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
}

pub fn bin_contents() -> Amount {
    let mut info = SHQUERYRBINFO { cbSize: size_of::<SHQUERYRBINFO>() as u32, ..Default::default() };
    let _ = unsafe { SHQueryRecycleBinW(None, &mut info) };
    Amount { bytes: info.i64Size.max(0) as u64, files: info.i64NumItems.max(0) as u64 }
}

pub fn empty_bin() -> Result<()> {
    unsafe { SHEmptyRecycleBinW(None, None, SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND)? };
    Ok(())
}

/// For the elevated helper.
pub fn clean_for_the_system(kind: &str) -> Result<()> {
    const WINDOWS_UPDATE: &str = "wuauserv";
    let cancel = AtomicBool::new(false);
    // The service is stopped for a moment so that the folder isn't cleaned while Windows Update uses it.
    let pause = kind == "updateDownloads" && services::state(WINDOWS_UPDATE)? == services::State::Running;
    if pause {
        services::run(WINDOWS_UPDATE, services::Step::Stop)?;
    }
    let result = clean(kind, &cancel);
    if pause {
        services::run(WINDOWS_UPDATE, services::Step::Start)?;
    }
    result.map(drop)
}

/// Opening a file takes much longer than listing it, so this is only asked for the large ones.
pub fn twin_of(path: &Path, _: &Metadata) -> Option<Twin> {
    let file = OpenOptions::new().access_mode(FILE_READ_ATTRIBUTES.0).open(path).ok()?;
    let mut facts = BY_HANDLE_FILE_INFORMATION::default();
    unsafe { GetFileInformationByHandle(HANDLE(file.as_raw_handle()), &mut facts) }.ok()?;
    let file = u64::from(facts.nFileIndexHigh) << 32 | u64::from(facts.nFileIndexLow);
    (facts.nNumberOfLinks > 1).then_some(Twin { file, names: facts.nNumberOfLinks })
}

/// Why deleting this would break Windows or an installed program. `None`: it may be deleted.
pub fn why_protected(path: &Path) -> Option<String> {
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
    let folded = |path: &Path| path.to_string_lossy().trim_end_matches('\\').to_lowercase();
    let own = folded(&path);
    // Is `child` the folder `parent` itself or inside it?
    let under = |child: &str, parent: &str| {
        !parent.is_empty() && child.strip_prefix(parent).is_some_and(|rest| rest.is_empty() || rest.starts_with('\\'))
    };
    if own.len() <= 2 {
        return Some(t!("This is the drive itself"));
    }
    let known = |id| folded(&win::folder(id));
    let drive = &own[..2];
    let (parent, name) = own.rsplit_once('\\').unwrap_or((drive, ""));
    let at_the_top = |names: &[&str]| names.iter().any(|name| under(&own, &format!("{drive}\\{name}")));
    if under(&own, &folded(&win::windows_folder())) {
        return Some(t!("Files of Windows itself"));
    }
    if [&FOLDERID_ProgramFiles, &FOLDERID_ProgramFilesX86].into_iter().any(|id| under(&own, &known(id))) {
        return Some(t!("An installed program; remove it on the Installed programs page"));
    }
    if under(&own, &known(&FOLDERID_ProgramData)) {
        return Some(t!("Shared data of programs"));
    }
    if at_the_top(&["system volume information", "$recycle.bin", "recovery", "boot", "efi", "$winreagent", "bootmgr"]) {
        return Some(t!("Files of Windows itself"));
    }
    if parent == drive && name.ends_with(".sys") {
        return Some(t!("The memory file of Windows"));
    }
    let profile = known(&FOLDERID_Profile);
    if under(&profile, &own) {
        return Some(t!("Your user folder is inside this"));
    }
    let main = [
        &FOLDERID_LocalAppData,
        &FOLDERID_RoamingAppData,
        &FOLDERID_Desktop,
        &FOLDERID_Documents,
        &FOLDERID_Pictures,
        &FOLDERID_Videos,
        &FOLDERID_Music,
    ];
    if main.into_iter().any(|id| under(&known(id), &own)) {
        return Some(t!("One of the main folders Windows uses"));
    }
    (parent == profile && name.starts_with("ntuser")).then(|| t!("Files of Windows itself"))
}

/// Moves something to the Recycle Bin. `false` when the user stopped it.
/// If it doesn't fit, Windows itself asks before deleting for good.
pub fn recycle(path: &Path) -> Result<bool> {
    if let Some(reason) = why_protected(path) {
        return Err(Error::new(reason));
    }
    let mut list: Vec<u16> = path.to_string_lossy().encode_utf16().collect();
    list.extend([0, 0]);
    let (status, aborted) = win::on_shell_thread(|| {
        let mut operation = SHFILEOPSTRUCTW {
            hwnd: win::main_window(),
            wFunc: FO_DELETE,
            pFrom: PCWSTR(list.as_ptr()),
            fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_WANTNUKEWARNING).0 as u16,
            ..Default::default()
        };
        let status = unsafe { SHFileOperationW(&mut operation) };
        (status, operation.fAnyOperationsAborted.as_bool())
    });
    if status != 0 && !aborted {
        return Err(Error::with_code(status, t!("Could not be moved to the Recycle Bin; it may be in use")));
    }
    Ok(!aborted)
}
