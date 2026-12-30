//! Classic programs are in the registry, those from the Store are packages. Updates come from winget.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{LazyLock, Mutex, PoisonError};

use windows::ApplicationModel::{Package, PackageSignatureKind};
use windows::Management::Deployment::{DeploymentOptions, DeploymentResult, PackageManager, PackageVolume};
use windows::Win32::UI::Shell::FOLDERID_LocalAppData;
use windows::core::HSTRING;
use windows_collections::IIterable;

use super::{Program, Update, run};
use crate::error::CANCELLED;
use crate::registry::{Key, Root};
use crate::{Error, Result, files, t, text, win};

const UNINSTALL: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";

const UNINSTALL_32: &str = r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall";

fn classic_programs() -> Vec<Program> {
    let mut programs = Vec::new();
    for (root, path) in [(Root::Machine, UNINSTALL), (Root::Machine, UNINSTALL_32), (Root::User, UNINSTALL)] {
        let Some(key) = Key::open(root, path) else { continue };
        programs.extend(key.child_names().iter().filter_map(|id| read(&key.child(id)?, format!("{root:?}|{path}|{id}"))));
    }
    programs
}

pub fn list() -> Vec<Program> {
    let mut programs = classic_programs();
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
        origin: None,
        own_uninstaller: true,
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
        Ok(Some(Program {
            id: id.FullName()?.to_string(),
            name,
            publisher: package.PublisherDisplayName()?.to_string(),
            version: format!("{}.{}.{}.{}", version.Major, version.Minor, version.Build, version.Revision),
            size: None,
            installed: None,
            icon: logo_of(&package),
            folder: None,
            origin: Some("Microsoft Store"),
            own_uninstaller: false,
            uninstall: String::new(),
        }))
    };
    Ok(packages("")?.into_iter().filter_map(|package| read(package).ok().flatten()).collect())
}

fn logo_of(package: &Package) -> Option<String> {
    picture_file(&package.Logo().ok()?.RawUri().ok()?.to_string())
}

/// An app from the Store.
pub struct StoreApp {
    pub full_name: HSTRING,
    pub name: String,
    pub icon: Option<String>,
    /// A classic program that only has a package to look like an app. Its own uninstaller removes it: this is its id
    /// in [`list`].
    pub uninstaller: Option<String>,
}

/// What this user has of a package family.
pub fn store_app(family: &str) -> Result<Option<StoreApp>> {
    let is_part = |package: &Package| -> windows::core::Result<bool> {
        Ok(package.IsFramework()? || package.IsResourcePackage()? || package.IsBundle()?)
    };
    let package = packages(family)?.into_iter().find(|package| is_part(package).is_ok_and(|is_part| !is_part));
    let Some(package) = package else { return Ok(None) };
    // Older Windows doesn't have such programs and can't answer.
    let elsewhere = package.EffectiveExternalPath().map(|path| path.to_string().to_lowercase()).unwrap_or_default();
    Ok(Some(StoreApp {
        full_name: package.Id()?.FullName()?,
        name: package.DisplayName()?.to_string(),
        icon: logo_of(&package),
        uninstaller: (!elsewhere.is_empty()).then(|| {
            let is_its = |program: &Program| program.uninstall.to_lowercase().contains(&elsewhere);
            classic_programs().into_iter().find(is_its).map_or_else(String::new, |program| program.id)
        }),
    }))
}

/// Removes an app from the Store for this user, together with its data.
pub fn remove_package(full_name: &HSTRING) -> Result<()> {
    let result = PackageManager::new()?.RemovePackageAsync(full_name)?.join()?;
    done(&result, |reason| t!("Windows could not remove it: {0}", reason))
}

fn done(result: &DeploymentResult, tell: impl FnOnce(HSTRING) -> String) -> Result<()> {
    match result.ExtendedErrorCode()? {
        code if code.is_ok() => Ok(()),
        code => Err(Error::with_code(code.0, tell(result.ErrorText()?))),
    }
}

/// Windows keeps what came with it for new accounts, so most apps are back at once. Others come from the Store.
pub fn bring_back(family: &str, product: &str) -> Result<()> {
    let has_it = || store_app(family).ok().flatten().is_some();
    if register(family).is_ok() && has_it() {
        return Ok(());
    }
    let arguments = [
        "install",
        "--id",
        product,
        "--source",
        "msstore",
        "--silent",
        "--accept-source-agreements",
        "--accept-package-agreements",
    ];
    if run_winget(&arguments, &AtomicBool::new(false)).is_ok() && has_it() {
        return Ok(());
    }
    files::open(&format!("ms-windows-store://pdp/?ProductId={product}"))?;
    Err(Error::new(t!("Windows has no copy of it. You can install it again in the Microsoft Store, which is open now")))
}

fn register(family: &str) -> Result<()> {
    let nothing = None::<&IIterable<HSTRING>>;
    let manager = PackageManager::new()?;
    let work = manager.RegisterPackageByFamilyNameAndOptionalPackagesAsync(
        &HSTRING::from(family),
        nothing,
        DeploymentOptions::None,
        None::<&PackageVolume>,
        nothing,
    )?;
    done(&work.join()?, |reason| reason.to_string())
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

/// The uninstaller of a program tells itself what else goes.
pub fn goes_with(_: &str) -> Result<Vec<String>> {
    Ok(Vec::new())
}

/// Opens the uninstaller of a classic program, which asks its own questions. A Store app is removed directly.
pub fn uninstall(id: &str) -> Result<()> {
    let program = list().into_iter().find(|program| program.id == id);
    let program = program.ok_or_else(|| Error::new(t!("The app is no longer installed")))?;
    if program.origin.is_some() {
        return remove_package(&HSTRING::from(id));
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

/// Whether a classic program is still in the list. Its uninstaller doesn't tell when it is done.
pub fn is_installed(id: &str) -> bool {
    classic_programs().iter().any(|program| program.id == id)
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

fn winget() -> PathBuf {
    win::folder(&FOLDERID_LocalAppData).join(r"Microsoft\WindowsApps\winget.exe")
}

/// Where winget found the updates, by their id. Without this it asks everywhere, and one source out of order is enough
/// for it to give up.
static SOURCES: LazyLock<Mutex<HashMap<String, String>>> = LazyLock::new(Mutex::default);

/// Whether there is somebody to ask for updates.
pub fn can_update() -> bool {
    // It is an alias of a Store app, not a regular file.
    std::fs::symlink_metadata(winget()).is_ok()
}

pub fn find_updates(cancel: &AtomicBool) -> Result<Vec<Update>> {
    const NOTHING_TO_UPDATE: i32 = 0x8A15_002Bu32 as i32;
    let (code, output) = run_winget(&["upgrade", "--accept-source-agreements"], cancel)?;
    let (updates, sources) = parse_updates(&output);
    *SOURCES.lock().unwrap_or_else(PoisonError::into_inner) = sources;
    if updates.is_empty() && code != 0 && code != NOTHING_TO_UPDATE {
        return Err(Error::with_code(code, t!("Could not get the list of updates: {0}", last_line(&output))));
    }
    Ok(updates)
}

pub fn update(id: &str, cancel: &AtomicBool) -> Result<()> {
    let mut arguments =
        vec!["upgrade", "--id", id, "--exact", "--silent", "--accept-source-agreements", "--accept-package-agreements"];
    let source = SOURCES.lock().unwrap_or_else(PoisonError::into_inner).get(id).cloned();
    arguments.extend(source.iter().flat_map(|source| ["--source", source.as_str()]));
    let (code, output) = run_winget(&arguments, cancel)?;
    if code == 0 { Ok(()) } else { Err(Error::with_code(code, last_line(&output))) }
}

fn run_winget(arguments: &[&str], cancel: &AtomicBool) -> Result<(i32, String)> {
    if !can_update() {
        return Err(Error::new(t!("winget could not be started")));
    }
    run(win::hidden(winget()).args(arguments).arg("--disable-interactivity"), cancel)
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

/// winget prints a table. Where the columns begin is read from the heading, which works in every language. The second
/// part of the answer is the source of each update.
fn parse_updates(output: &str) -> (Vec<Update>, HashMap<String, String>) {
    let lines: Vec<Vec<char>> = lines(output).map(places).collect();
    let is_rule = |line: &Vec<char>| line.len() >= 20 && line.iter().all(|c| *c == '-');
    let Some(rule) = lines.iter().position(is_rule).filter(|rule| *rule > 0) else { return Default::default() };
    let heading = &lines[rule - 1];
    let starts_word = |&i: &usize| heading[i] != ' ' && (i == 0 || heading[i - 1] == ' ');
    let columns: Vec<usize> = (0..heading.len()).filter(starts_word).collect();
    let [name, id, current, available, rest @ ..] = columns.as_slice() else { return Default::default() };
    let text = |line: &[char], from: usize, to: usize| {
        line[from..to].iter().filter(|c| **c != FILLER).collect::<String>().trim().to_owned()
    };
    let rows = lines[rule + 1..].iter().take_while(|line| {
        // The table ends where the columns no longer fit.
        line.len() > *available && [id, current, available].iter().all(|start| line[**start - 1] == ' ')
    });
    let read = |line: &Vec<char>| {
        let end = rest.first().map_or(line.len(), |end| line.len().min(*end));
        let update = Update {
            icon: None,
            id: text(line, *id, *current),
            name: text(line, *name, *id),
            current: text(line, *current, *available),
            available: text(line, *available, end),
        };
        (update, text(line, end, line.len()))
    };
    // A cut-off id can't be used to update anything.
    let is_whole = |(update, _): &(Update, String)| !update.id.is_empty() && !update.id.contains([' ', '…']);
    let found: Vec<_> = rows.map(read).filter(is_whole).collect();
    let is_name = |(_, source): &&(Update, String)| !source.is_empty() && !source.contains(' ');
    let sources = found.iter().filter(is_name).map(|(update, source)| (update.id.clone(), source.clone())).collect();
    (found.into_iter().map(|(update, _)| update).collect(), sources)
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
        let (updates, sources) = parse_updates(output);
        assert_eq!(sources.get("Example.Genshin").map(String::as_str), Some("winget"));
        assert_eq!(sources.len(), 3);
        let ids: Vec<&str> = updates.iter().map(|u| u.id.as_str()).collect();
        assert_eq!(ids, ["Git.Git", "Example.Genshin", "VideoLAN.VLC"]);
        assert_eq!(updates[1].name, "原神 Genshin");
        assert_eq!((updates[0].current.as_str(), updates[0].available.as_str()), ("2.51.0", "2.52.0"));
        assert!(parse_updates("No installed package found.").0.is_empty());
        assert_eq!(last_line("- \r\nNo package found.\r\n\r\n"), "No package found.");
    }
}
