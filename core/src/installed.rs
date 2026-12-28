//! Installed programs: the list, removing one, and updates through winget.

use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{LazyLock, Mutex, PoisonError};
use std::time::Duration;

use serde::Serialize;
use windows::ApplicationModel::{Package, PackageSignatureKind};
use windows::Management::Deployment::PackageManager;
use windows::Win32::UI::Shell::FOLDERID_LocalAppData;
use windows::core::HSTRING;

use crate::error::CANCELLED;
use crate::registry::{Key, Root};
use crate::{Error, Result, files, t, text, win};

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Program {
    pub id: String,
    pub name: String,
    pub publisher: String,
    pub version: String,
    /// `None` when the program doesn't say.
    pub size: Option<u64>,
    /// `YYYY-MM-DD`
    pub installed: Option<String>,
    /// A file whose icon stands for the program.
    pub icon: Option<String>,
    pub folder: Option<String>,
    pub store: bool,
    #[serde(skip)]
    uninstall: String,
}

const UNINSTALL: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";
const UNINSTALL_32: &str = r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall";

pub fn list() -> Vec<Program> {
    let mut programs = Vec::new();
    for (root, path) in [(Root::Machine, UNINSTALL), (Root::Machine, UNINSTALL_32), (Root::User, UNINSTALL)] {
        let Some(key) = Key::open(root, path) else { continue };
        programs.extend(key.child_names().iter().filter_map(|id| read(&key.child(id)?, format!("{root:?}|{path}|{id}"))));
    }
    programs.extend(store_apps().unwrap_or_default());
    // Some programs are registered twice, in the 32-bit and in the 64-bit list.
    let mut seen = HashSet::new();
    programs.retain(|p| seen.insert((p.name.clone(), p.version.clone(), p.uninstall.clone())));
    programs.sort_by(|a, b| text::compare(&a.name, &b.name));
    programs
}

fn read(key: &Key, id: String) -> Option<Program> {
    let text = |name| key.text(name).map(|text| text.trim().to_owned()).filter(|text| !text.is_empty());
    if key.dword("SystemComponent") == Some(1) || text("ParentKeyName").is_some() {
        return None;
    }
    Some(Program {
        id,
        name: text("DisplayName")?,
        uninstall: text("UninstallString")?,
        publisher: text("Publisher").unwrap_or_default(),
        version: text("DisplayVersion").unwrap_or_default(),
        size: key.dword("EstimatedSize").filter(|kb| *kb > 0).map(|kb| u64::from(kb) * 1024),
        installed: text("InstallDate").and_then(|date| iso_date(&date)),
        icon: text("DisplayIcon").map(|icon| icon_file(&icon)).filter(|icon| Path::new(icon).is_file()),
        folder: text("InstallLocation").map(|f| f.trim_matches('"').to_owned()).filter(|f| Path::new(f).is_dir()),
        store: false,
    })
}

/// `20261228` becomes `2026-12-28`.
fn iso_date(date: &str) -> Option<String> {
    if date.len() != 8 || !date.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let (year, month, day) = (&date[..4], &date[4..6], &date[6..]);
    (("01"..="12").contains(&month) && ("01"..="31").contains(&day)).then(|| format!("{year}-{month}-{day}"))
}

/// `"C:\x\app.exe",0` becomes `C:\x\app.exe`.
fn icon_file(icon: &str) -> String {
    let icon = icon.trim_matches('"');
    let file = match icon.rsplit_once(',') {
        Some((file, number)) if number.trim().parse::<i32>().is_ok() => file.trim_matches('"'),
        _ => icon,
    };
    win::expand(file)
}

fn packages(of: &str) -> windows::core::Result<Vec<Package>> {
    win::init_com();
    let (manager, me) = (PackageManager::new()?, HSTRING::new());
    let packages = if of.is_empty() {
        manager.FindPackagesByUserSecurityId(&me)?
    } else {
        manager.FindPackagesByUserSecurityIdPackageFamilyName(&me, &HSTRING::from(of))?
    };
    Ok(packages.into_iter().collect())
}

fn store_apps() -> windows::core::Result<Vec<Program>> {
    let read = |package: Package| -> windows::core::Result<Option<Program>> {
        let own_part = package.IsFramework()? || package.IsResourcePackage()? || package.IsBundle()?;
        if own_part || package.SignatureKind()? == PackageSignatureKind::System {
            return Ok(None);
        }
        let name = package.DisplayName()?.to_string();
        if name.trim().is_empty() || name.starts_with("ms-resource") {
            return Ok(None);
        }
        let (id, version) = (package.Id()?, package.Id()?.Version()?);
        let logo = package.Logo().and_then(|logo| logo.RawUri()).map(|logo| logo.to_string());
        Ok(Some(Program {
            id: id.FullName()?.to_string(),
            name,
            publisher: package.PublisherDisplayName()?.to_string(),
            version: format!("{}.{}.{}.{}", version.Major, version.Minor, version.Build, version.Revision),
            size: None,
            installed: None,
            icon: logo.ok().and_then(|logo| picture_file(&logo)),
            folder: None,
            store: true,
            uninstall: String::new(),
        }))
    };
    Ok(packages("")?.into_iter().filter_map(|package| read(package).ok().flatten()).collect())
}

/// A package names its logo without the size that is part of the real file name: `Logo.png` is
/// `Logo.scale-200.png` on disk.
fn picture_file(logo: &str) -> Option<String> {
    let path = PathBuf::from(logo.trim_start_matches("file:///").replace('/', "\\"));
    if path.is_file() {
        return Some(path.to_string_lossy().into_owned());
    }
    let start = path.file_stem()?.to_string_lossy().to_lowercase() + ".";
    let files = std::fs::read_dir(path.parent()?).ok()?;
    let names = files.flatten().map(|file| file.path()).filter(|file| {
        let name = file.file_name().map(|name| name.to_string_lossy().to_lowercase()).unwrap_or_default();
        name.starts_with(&start) && !name.contains("contrast-")
    });
    names.max_by_key(|file| file.metadata().map_or(0, |data| data.len())).map(|file| file.to_string_lossy().into_owned())
}

/// The name of a Store app from its package family. `None` when it is not installed.
pub fn store_app_name(family: &str) -> Option<String> {
    static NAMES: LazyLock<Mutex<HashMap<String, Option<String>>>> = LazyLock::new(Mutex::default);
    if let Some(name) = NAMES.lock().unwrap_or_else(PoisonError::into_inner).get(family) {
        return name.clone();
    }
    let first = packages(family).ok().and_then(|packages| packages.into_iter().next());
    let name = first.and_then(|package| package.DisplayName().ok()).map(|name| name.to_string());
    NAMES.lock().unwrap_or_else(PoisonError::into_inner).insert(family.to_owned(), name.clone());
    name
}

/// Opens the uninstaller of a classic program, which asks its own questions. A Store app is removed directly.
pub fn uninstall(id: &str) -> Result<()> {
    let program = list().into_iter().find(|program| program.id == id);
    let program = program.ok_or_else(|| Error::new(t!("The app is no longer installed")))?;
    if program.store {
        let removal = PackageManager::new()?.RemovePackageAsync(&HSTRING::from(id))?.join()?;
        return match removal.ExtendedErrorCode()? {
            code if code.is_ok() => Ok(()),
            code => Err(Error::with_code(code.0, t!("Windows could not remove it: {0}", removal.ErrorText()?))),
        };
    }
    let (file, arguments) = split_command(&program.uninstall);
    let folder = Path::new(&file).parent().filter(|folder| folder.is_dir());
    let folder = folder.map(|folder| folder.to_string_lossy().into_owned()).unwrap_or_default();
    files::execute(&file, &arguments, &folder).map_err(|error| match error.code {
        CANCELLED => Error::cancelled(t!("The uninstall was not approved")),
        2 | 3 => Error::with_code(2, t!("The program's uninstaller is missing: {0}", file)),
        _ => error,
    })
}

/// The program file and the rest of an uninstall command.
fn split_command(command: &str) -> (String, String) {
    let command = win::expand(command);
    let command = command.trim();
    if command.get(..7).is_some_and(|start| start.eq_ignore_ascii_case("msiexec")) {
        let arguments = command.split_once(' ').map_or("", |(_, rest)| rest).trim();
        return ("msiexec.exe".to_owned(), msi_removal(arguments));
    }
    let file = files::executable_of(command).or_else(|| {
        let end = command.to_ascii_lowercase().find(".exe")? + 4;
        Some(command[..end].trim_matches('"').to_owned())
    });
    let Some(file) = file else { return (command.to_owned(), String::new()) };
    // Behind the file name there may be its closing quote or an extension that was filled in.
    let start = command.find(&file).map_or(command.len(), |start| start + file.len());
    let rest = command.get(start..).unwrap_or_default();
    (file, rest.trim_start_matches(['"', ' ']).to_owned())
}

/// Some entries say `/I{...}`, which means repair or change; removing needs `/X{...}`.
fn msi_removal(arguments: &str) -> String {
    match arguments.find('{') {
        Some(brace) if arguments[..brace].trim_end().to_ascii_lowercase().ends_with("/i") => {
            let before = arguments[..brace].trim_end();
            format!("{}/X{}", &before[..before.len() - 2], &arguments[brace..])
        }
        _ => arguments.to_owned(),
    }
}

// ---- updates through winget ----------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Update {
    pub id: String,
    pub name: String,
    pub current: String,
    pub available: String,
}

fn winget() -> PathBuf {
    win::folder(&FOLDERID_LocalAppData).join(r"Microsoft\WindowsApps\winget.exe")
}

pub fn has_winget() -> bool {
    // It is an alias of a Store app, not a regular file.
    std::fs::symlink_metadata(winget()).is_ok()
}

pub fn find_updates(cancel: &AtomicBool) -> Result<Vec<Update>> {
    const NOTHING_TO_UPDATE: i32 = 0x8A15_002Bu32 as i32;
    let (code, output) = run_winget(&["upgrade", "--accept-source-agreements"], cancel)?;
    let updates = parse_updates(&output);
    if updates.is_empty() && code != 0 && code != NOTHING_TO_UPDATE {
        return Err(Error::with_code(code, t!("Could not get the list of updates: {0}", last_line(&output))));
    }
    Ok(updates)
}

pub fn update(id: &str, cancel: &AtomicBool) -> Result<()> {
    let arguments = ["upgrade", "--id", id, "--exact", "--silent", "--accept-source-agreements", "--accept-package-agreements"];
    let (code, output) = run_winget(&arguments, cancel)?;
    if code == 0 { Ok(()) } else { Err(Error::with_code(code, last_line(&output))) }
}

fn run_winget(arguments: &[&str], cancel: &AtomicBool) -> Result<(i32, String)> {
    let mut command = win::hidden(winget());
    command.args(arguments).arg("--disable-interactivity");
    let started = command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn();
    let mut child = started.map_err(|_| Error::new(t!("winget could not be started")))?;
    let pipe = child.stdout.take();
    let output = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = pipe.map(|mut pipe| pipe.read_to_end(&mut bytes));
        String::from_utf8_lossy(&bytes).into_owned()
    });
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok((status.code().unwrap_or(1), output.join().unwrap_or_default()));
        }
        if cancel.load(Ordering::Relaxed) {
            child.kill()?;
            return Err(Error::cancelled(t!("Canceled")));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// winget draws its progress over the same line again and again; only the last picture counts.
fn lines(output: &str) -> impl Iterator<Item = &str> {
    output.split('\n').map(|line| line.trim_end_matches('\r')).map(|line| line.rsplit('\r').next().unwrap_or(line))
}

fn last_line(output: &str) -> String {
    let tells_something = |line: &&str| line.len() > 3 && line.contains(char::is_alphabetic);
    lines(output).map(str::trim).filter(tells_something).last().map_or_else(|| t!("winget reported an error"), str::to_owned)
}

/// One character for each place on the screen: Chinese, Japanese and Korean ones take up two of them.
fn places(line: &str) -> Vec<char> {
    let is_wide = |c: char| {
        matches!(c, '\u{1100}'..='\u{115F}' | '\u{2E80}'..='\u{A4CF}' | '\u{AC00}'..='\u{D7A3}' | '\u{F900}'..='\u{FAFF}'
            | '\u{FE30}'..='\u{FE6F}' | '\u{FF00}'..='\u{FF60}' | '\u{FFE0}'..='\u{FFE6}' | '\u{1F300}'..='\u{1FAFF}')
    };
    line.chars().flat_map(|c| [Some(c), is_wide(c).then_some(FILLER)]).flatten().collect()
}

const FILLER: char = '\0';

/// winget prints a table. Where the columns begin is read from the heading, which works in every language.
fn parse_updates(output: &str) -> Vec<Update> {
    let lines: Vec<Vec<char>> = lines(output).map(places).collect();
    let is_rule = |line: &Vec<char>| line.len() >= 20 && line.iter().all(|c| *c == '-');
    let Some(rule) = lines.iter().position(is_rule).filter(|rule| *rule > 0) else { return Vec::new() };
    let heading = &lines[rule - 1];
    let starts_word = |&i: &usize| heading[i] != ' ' && (i == 0 || heading[i - 1] == ' ');
    let columns: Vec<usize> = (0..heading.len()).filter(starts_word).collect();
    let [name, id, current, available, rest @ ..] = columns.as_slice() else { return Vec::new() };
    let text = |line: &[char], from: usize, to: usize| {
        line[from..to].iter().filter(|c| **c != FILLER).collect::<String>().trim().to_owned()
    };
    let rows = lines[rule + 1..].iter().take_while(|line| {
        // The table ends where the columns no longer fit.
        line.len() > *available && [id, current, available].iter().all(|start| line[**start - 1] == ' ')
    });
    rows.map(|line| Update {
        id: text(line, *id, *current),
        name: text(line, *name, *id),
        current: text(line, *current, *available),
        available: text(line, *available, rest.first().map_or(line.len(), |end| line.len().min(*end))),
    })
    // A cut-off id can't be used to update anything.
    .filter(|update| !update.id.is_empty() && !update.id.contains([' ', '…']))
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uninstall_commands() {
        let split = |command: &str| split_command(command);
        let pair = |a: &str, b: &str| (a.to_owned(), b.to_owned());
        assert_eq!(split("MsiExec.exe /I{12-AB}"), pair("msiexec.exe", "/X{12-AB}"));
        assert_eq!(split("MsiExec.exe /X{12-AB} /qb"), pair("msiexec.exe", "/X{12-AB} /qb"));
        assert_eq!(split(r#""C:\a b\un.exe" /S /D=1"#), pair(r"C:\a b\un.exe", "/S /D=1"));
        assert_eq!(split(r"C:\a b\un.exe /S"), pair(r"C:\a b\un.exe", "/S"));
        let cmd = win::system_folder().join("cmd.exe").to_string_lossy().into_owned();
        assert_eq!(split(&format!("{cmd} /c rem")), pair(&cmd, "/c rem"));
    }

    #[test]
    fn small_things() {
        assert_eq!(iso_date("20261228").as_deref(), Some("2026-12-28"));
        assert_eq!(iso_date("28.12.2026"), None);
        assert_eq!(icon_file(r#""C:\x\app.exe",0"#), r"C:\x\app.exe");
        assert_eq!(icon_file(r"C:\a,b\app.ico"), r"C:\a,b\app.ico");
    }

    #[test]
    fn table_of_updates() {
        let output = "\r   - \r   \\ \rName              Id                 Version   Available Source\r\n\
                      ----------------------------------------------------------------\r\n\
                      Git               Git.Git            2.51.0    2.52.0    winget\r\n\
                      Çok Uzun İsimli … Uzun.Program.Kiml… 1.0       2.0       winget\r\n\
                      原神 Genshin      Example.Genshin    5.1       5.2       winget\r\n\
                      VLC               VideoLAN.VLC       3.0.21    3.0.23    winget\r\n\
                      2 upgrades available.\r\n";
        let updates = parse_updates(output);
        let ids: Vec<&str> = updates.iter().map(|u| u.id.as_str()).collect();
        assert_eq!(ids, ["Git.Git", "Example.Genshin", "VideoLAN.VLC"]);
        assert_eq!(updates[1].name, "原神 Genshin");
        assert_eq!((updates[0].current.as_str(), updates[0].available.as_str()), ("2.51.0", "2.52.0"));
        assert!(parse_updates("No installed package found.").is_empty());
        assert_eq!(last_line("- \r\nNo package found.\r\n\r\n"), "No package found.");
    }
}
