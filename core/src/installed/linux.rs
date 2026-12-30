//! Programs come as packages of the distribution (apt), as Flatpaks or as snaps. Of the thousands of packages only
//! those with a place in the start menu are shown.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, SystemTime};

use serde_json::Value;

use super::{Program, Update, run};
use crate::disk::Amount;
use crate::linux::{entries, find_program, output, quiet, snapd};
use crate::operation::{Action, Own};
use crate::{Error, Result, elevation, error, t, text};

const DPKG: &str = "/var/lib/dpkg";

pub fn has_apt() -> bool {
    Path::new("/usr/bin/apt-get").exists()
}

/// What can be a name of a package, and nothing that `apt-get` could take for an option.
pub fn is_package_name(name: &str) -> bool {
    let is_plain = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || "+-.:_".contains(c);
    name.len() >= 2 && name.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit()) && name.chars().all(is_plain)
}

pub fn list() -> Vec<Program> {
    let mut programs = packages();
    programs.extend(flatpaks());
    programs.extend(snaps());
    programs.sort_by(|a, b| text::compare(&a.name, &b.name));
    programs
}

// ---- packages ------------------------------------------------------------------------------

/// The database of installed packages: one block of `Key: value` lines for each.
fn database() -> HashMap<String, HashMap<String, String>> {
    parse_database(&fs::read_to_string(Path::new(DPKG).join("status")).unwrap_or_default())
}

fn parse_database(text: &str) -> HashMap<String, HashMap<String, String>> {
    let block = |block: &str| {
        let lines = block.lines().filter(|line| !line.starts_with(' ')).filter_map(|line| line.split_once(": "));
        let facts: HashMap<String, String> = lines.map(|(key, value)| (key.to_owned(), value.trim().to_owned())).collect();
        facts.get("Status").is_some_and(|status| status.ends_with(" installed")).then_some(())?;
        Some((facts.get("Package")?.clone(), facts))
    };
    text.split("\n\n").filter_map(block).collect()
}

/// Which package has brought a file of the start menu.
fn owners() -> HashMap<String, String> {
    let mut owners = HashMap::new();
    for file in fs::read_dir(Path::new(DPKG).join("info")).into_iter().flatten().flatten().map(|entry| entry.path()) {
        if file.extension().is_none_or(|kind| kind != "list") {
            continue;
        }
        let name = file.file_stem().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        // `libc6:amd64.list`
        let package = name.split(':').next().unwrap_or_default().to_owned();
        for line in fs::read_to_string(&file)
            .unwrap_or_default()
            .lines()
            .filter(|line| line.starts_with("/usr/share/applications/") && line.ends_with(".desktop"))
        {
            owners.insert(line.to_owned(), package.clone());
        }
    }
    owners
}

fn packages() -> Vec<Program> {
    let (owners, database) = (owners(), database());
    let mut found: BTreeMap<&str, Program> = BTreeMap::new();
    let all = entries::all();
    let mut listed: Vec<_> = all.iter().filter(|entry| entry.listed).collect();
    // LibreOffice and others have several entries; the one with the short name stands for all.
    listed.sort_by_key(|entry| entry.id.len());
    for entry in listed {
        let Some(package) = owners.get(entry.file.to_string_lossy().as_ref()) else { continue };
        let Some(facts) = database.get(package).filter(|_| !found.contains_key(package.as_str())) else { continue };
        let fact = |key: &str| facts.get(key).cloned().unwrap_or_default();
        found.insert(
            package,
            Program {
                id: format!("apt:{package}"),
                name: entry.name.clone(),
                publisher: package.clone(),
                version: short_version(&fact("Version")).to_owned(),
                size: fact("Installed-Size").parse::<u64>().ok().map(|kb| kb * 1024),
                installed: installed_on(package),
                icon: Some(entry.id.clone()),
                folder: None,
                origin: None,
                own_uninstaller: false,
            },
        );
    }
    found.into_values().collect()
}

/// `1:42.6-0ubuntu1.22.04.1` is version 42.6; the rest counts the builds of the distribution.
fn short_version(version: &str) -> &str {
    let version = version.split_once(':').map_or(version, |(_, rest)| rest);
    let version = version.rsplit_once('-').map_or(version, |(start, _)| start);
    version.split(['+', '~']).next().unwrap_or(version)
}

/// `YYYY-MM-DD`, from the date of the list of its files.
fn installed_on(package: &str) -> Option<String> {
    let names = [format!("{package}.list"), format!("{package}:amd64.list"), format!("{package}:arm64.list")];
    let time = names.iter().find_map(|name| Path::new(DPKG).join("info").join(name).metadata().ok()?.modified().ok())?;
    Some(date(time.duration_since(SystemTime::UNIX_EPOCH).ok()?.as_secs() as i64))
}

fn date(seconds: i64) -> String {
    let mut time: libc::tm = unsafe { std::mem::zeroed() };
    let seconds = seconds as libc::time_t;
    unsafe { libc::localtime_r(&seconds, &mut time) };
    format!("{:04}-{:02}-{:02}", time.tm_year + 1900, time.tm_mon + 1, time.tm_mday)
}

/// The packages that a dry run of `apt-get` would remove.
fn would_go(arguments: &[&str]) -> Result<Vec<String>> {
    let text = output(quiet("apt-get").arg("--simulate").args(arguments))?;
    Ok(text.lines().filter_map(|line| line.strip_prefix("Remv ")?.split(' ').next()).map(str::to_owned).collect())
}

/// Without these there is no desktop, no network or no start any more.
fn is_vital(package: &str, facts: Option<&HashMap<String, String>>) -> bool {
    const NAMES: [&str; 20] = [
        "gnome-shell",
        "gnome-session",
        "gnome-session-bin",
        "gdm3",
        "sddm",
        "lightdm",
        "plasma-desktop",
        "plasma-workspace",
        "kwin-wayland",
        "kwin-x11",
        "cinnamon",
        "cinnamon-session",
        "xserver-xorg",
        "xorg",
        "xwayland",
        "network-manager",
        "systemd",
        "apt",
        "sudo",
        "polkitd",
    ];
    let is = |key: &str| facts.and_then(|facts| facts.get(key)).is_some_and(|value| value == "yes");
    NAMES.contains(&package) || is("Essential") || is("Protected") || package.starts_with("linux-image-generic")
}

/// What goes together with a program, by the names of the packages. Says no if the desktop is among it.
pub fn goes_with(id: &str) -> Result<Vec<String>> {
    let Some(package) = id.strip_prefix("apt:") else { return Ok(Vec::new()) };
    let mut gone = would_go(&["remove", package])?;
    let database = database();
    if let Some(vital) = gone.iter().find(|name| is_vital(name, database.get(*name))) {
        return Err(Error::new(t!("Your desktop needs it: {0} would go with it", vital)));
    }
    gone.retain(|name| name != package);
    Ok(gone)
}

/// For the elevated helper.
pub fn remove_package(package: &str) -> Result<()> {
    goes_with(&format!("apt:{package}"))?;
    apt(&["remove", package])
}

/// For the elevated helper.
pub fn update_package(package: Option<&str>) -> Result<()> {
    match package {
        Some(package) => apt(&["install", "--only-upgrade", package]),
        None => apt(&["upgrade", "--with-new-pkgs"]),
    }
}

/// For the elevated helper: a package from a file, with what it needs.
pub fn install_file(package: &Path) -> Result<()> {
    apt(&["install", &package.to_string_lossy()])
}

fn apt(arguments: &[&str]) -> Result<()> {
    let mut command = quiet("apt-get");
    command
        .env("DEBIAN_FRONTEND", "noninteractive")
        .env("PATH", "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin");
    // Another package manager may be busy; settings files that were changed stay as they are.
    command.args(["-y", "-q", "-o", "DPkg::Lock::Timeout=60", "-o", "Dpkg::Options::=--force-confold"]);
    output(command.args(arguments)).map(drop)
}

/// How much `apt-get autoremove` would free.
pub fn unused_packages() -> Amount {
    let (gone, database) = (would_go(&["autoremove"]).unwrap_or_default(), database());
    let size = |package: &String| database.get(package)?.get("Installed-Size")?.parse::<u64>().ok();
    Amount { bytes: gone.iter().filter_map(size).sum::<u64>() * 1024, files: gone.len() as u64 }
}

/// For the elevated helper.
pub fn remove_unused() -> Result<()> {
    let database = database();
    if would_go(&["autoremove"])?.iter().any(|package| is_vital(package, database.get(package))) {
        return Err(Error::system(error::INVALID));
    }
    apt(&["autoremove"])
}

// ---- Flatpak and snap ----------------------------------------------------------------------

fn has_flatpak() -> bool {
    find_program("flatpak").is_some()
}

/// The lines of a table that Flatpak writes, cut into their columns.
fn flatpak(arguments: &[&str]) -> Vec<Vec<String>> {
    let text = output(quiet("flatpak").args(arguments)).unwrap_or_default();
    text.lines().map(|line| line.split('\t').map(|part| part.trim().to_owned()).collect()).collect()
}

fn flatpaks() -> Vec<Program> {
    if !has_flatpak() {
        return Vec::new();
    }
    let rows = flatpak(&["list", "--app", "--columns=application,name,version,size,origin,installation"]);
    let program = |row: Vec<String>| {
        let [id, name, version, size, origin, place] = <[String; 6]>::try_from(row).ok()?;
        Some(Program {
            name: if name.is_empty() { id.clone() } else { name },
            icon: Some(id.clone()),
            id: format!("flatpak:{place}:{id}"),
            publisher: origin,
            version,
            size: parse_size(&size),
            installed: None,
            folder: None,
            origin: Some("Flatpak"),
            own_uninstaller: false,
        })
    };
    rows.into_iter().filter_map(program).collect()
}

/// `1.2 GB` in the units of Flatpak, which count to 1000.
fn parse_size(text: &str) -> Option<u64> {
    let (number, unit) = text.split_once(['\u{a0}', ' '])?;
    let factor = match unit.trim() {
        "bytes" => 1.0,
        "kB" => 1e3,
        "MB" => 1e6,
        "GB" => 1e9,
        _ => return None,
    };
    Some((number.replace(',', ".").parse::<f64>().ok()? * factor) as u64)
}

fn snaps() -> Vec<Program> {
    if !snapd::is_there() {
        return Vec::new();
    }
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    let program = |snap: Value| {
        // Bases and drivers are only there for other snaps.
        if snap["type"] != "app"
            || snap["apps"].as_array().is_none_or(|apps| apps.iter().all(|app| app["desktop-file"].is_null()))
        {
            return None;
        }
        let name = text(&snap["name"]);
        let entry = snap["apps"].as_array()?.iter().find_map(|app| {
            Path::new(app["desktop-file"].as_str()?).file_stem().map(|name| name.to_string_lossy().into_owned())
        });
        let title = Some(text(&snap["title"])).filter(|title| !title.is_empty());
        Some(Program {
            id: format!("snap:{name}"),
            name: title.unwrap_or(name),
            publisher: text(&snap["publisher"]["display-name"]),
            version: text(&snap["version"]),
            size: snap["installed-size"].as_u64(),
            installed: snap["install-date"].as_str().and_then(|date| date.get(..10)).map(str::to_owned),
            icon: entry,
            folder: None,
            origin: Some("Snap"),
            own_uninstaller: false,
        })
    };
    snapd::get("/v2/snaps").unwrap_or_default().into_iter().filter_map(program).collect()
}

pub fn uninstall(id: &str) -> Result<()> {
    let missing = || Error::new(t!("The app is no longer installed"));
    match id.split_once(':').ok_or_else(missing)? {
        ("apt", package) => elevation::run(&[Action::Own(Own::RemovePackage { package: package.to_owned() })]),
        ("snap", name) => snapd::act(name, "remove"),
        ("flatpak", place) => {
            let (place, name) = place.split_once(':').ok_or_else(missing)?;
            output(quiet("flatpak").args(["uninstall", "-y", flag_of(place), name])).map(drop)
        }
        _ => Err(missing()),
    }
}

fn flag_of(place: &str) -> &'static str {
    if place == "user" { "--user" } else { "--system" }
}

// ---- updates -------------------------------------------------------------------------------

/// Whether there is somebody to ask for updates.
pub fn can_update() -> bool {
    has_apt() || has_flatpak() || snapd::is_there()
}

pub fn find_updates(cancel: &AtomicBool) -> Result<Vec<Update>> {
    let mut updates = if has_apt() { apt_updates(cancel)? } else { Vec::new() };
    if has_flatpak() {
        let mine = flatpaks();
        for place in ["user", "system"] {
            let (code, text) = run(
                quiet("flatpak").args([
                    "remote-ls",
                    "--updates",
                    "--app",
                    flag_of(place),
                    "--columns=application,name,version",
                ]),
                cancel,
            )?;
            let rows = text
                .lines()
                .filter(|_| code == 0)
                .filter_map(|line| <[&str; 3]>::try_from(line.split('\t').map(str::trim).collect::<Vec<_>>()).ok());
            updates.extend(rows.map(|[app, name, version]| {
                let id = format!("flatpak:{place}:{app}");
                let current = mine.iter().find(|program| program.id == id).map(|program| program.version.clone());
                Update {
                    icon: Some(app.to_owned()),
                    id,
                    name: name.to_owned(),
                    current: current.unwrap_or_default(),
                    available: version.to_owned(),
                }
            }));
        }
    }
    if snapd::is_there() {
        let mine = snaps();
        for snap in snapd::get("/v2/find?select=refresh").unwrap_or_default() {
            let Some(name) = snap["name"].as_str() else { continue };
            let id = format!("snap:{name}");
            let program = mine.iter().find(|program| program.id == id);
            updates.push(Update {
                icon: program.and_then(|program| program.icon.clone()),
                id,
                name: snap["title"].as_str().filter(|title| !title.is_empty()).unwrap_or(name).to_owned(),
                current: program.map(|program| program.version.clone()).unwrap_or_default(),
                available: snap["version"].as_str().unwrap_or_default().to_owned(),
            });
        }
    }
    Ok(updates)
}

/// All packages together, and then the programs of the start menu among them: nobody knows the others by name.
fn apt_updates(cancel: &AtomicBool) -> Result<Vec<Update>> {
    refresh(cancel)?;
    // A dry run. It leaves out what Ubuntu hands out bit by bit until it is our turn.
    let (code, text) = run(quiet("apt-get").args(["--simulate", "upgrade", "--with-new-pkgs"]), cancel)?;
    if code != 0 {
        return Err(Error::new(t!("Could not get the list of updates: {0}", "apt")));
    }
    let found = parse_upgrade(&text);
    if found.is_empty() {
        return Ok(Vec::new());
    }
    let all = Update {
        icon: None,
        id: "apt:*".to_owned(),
        name: t!("System packages: {0}", found.len()),
        current: String::new(),
        available: String::new(),
    };
    let update = |program: Program| {
        let package = program.id.strip_prefix("apt:")?;
        let (_, current, available) = found.iter().find(|(name, _, _)| name == package)?;
        let (mut current, mut available) = (current.as_str(), available.as_str());
        if short_version(current) != short_version(available) {
            (current, available) = (short_version(current), short_version(available));
        }
        Some(Update {
            icon: program.icon,
            name: program.name,
            current: current.to_owned(),
            available: available.to_owned(),
            id: program.id,
        })
    };
    Ok(std::iter::once(all).chain(packages().into_iter().filter_map(update)).collect())
}

/// `Inst firefox [129.0] (130.0 Ubuntu:22.04/jammy-updates [amd64])`: the name, the version that is here and the new one.
/// A package that comes in addition has no first version.
fn parse_upgrade(text: &str) -> Vec<(String, String, String)> {
    let update = |line: &str| {
        let (name, rest) = line.strip_prefix("Inst ")?.split_once(' ')?;
        let current = rest.strip_prefix('[').and_then(|rest| rest.split_once(']')).map_or("", |(current, _)| current);
        let available = rest.split_once('(')?.1.split(' ').next()?;
        is_package_name(name).then(|| (name.to_owned(), current.to_owned(), available.to_owned()))
    };
    text.lines().filter_map(update).collect()
}

/// Asks the servers for new lists of packages if the ones we have are from another day. PackageKit may do that
/// without a password; where it isn't installed, the lists are as old as the system lets them get.
fn refresh(cancel: &AtomicBool) -> Result<()> {
    let is_old = || {
        Path::new("/var/lib/apt/lists")
            .metadata()
            .ok()?
            .modified()
            .ok()?
            .elapsed()
            .ok()
            .map(|age| age > Duration::from_secs(12 * 3600))
    };
    if is_old() != Some(false) && find_program("pkcon").is_some() {
        run(quiet("pkcon").args(["--plain", "--noninteractive", "refresh"]), cancel)?;
    }
    Ok(())
}

/// `apt:*` is everything that apt has a new version of.
pub fn update(id: &str, cancel: &AtomicBool) -> Result<()> {
    match id.split_once(':') {
        Some(("apt", package)) => {
            let package = Some(package.to_owned()).filter(|package| package != "*");
            elevation::run(&[Action::Own(Own::UpdatePackage { package })])
        }
        Some(("snap", name)) => snapd::act(name, "refresh"),
        Some(("flatpak", place)) => {
            let (place, name) = place.split_once(':').ok_or_else(|| Error::system(error::INVALID))?;
            let (code, _) = run(quiet("flatpak").args(["update", "-y", flag_of(place), name]), cancel)?;
            if code == 0 { Ok(()) } else { Err(Error::unknown()) }
        }
        _ => Err(Error::system(error::INVALID)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn database_of_packages() {
        let text = "Package: nautilus\nStatus: install ok installed\nInstalled-Size: 2048\nVersion: 1:42.6-0ubuntu1\nDescription: files\n more text: here\n\n\
                    Package: old\nStatus: deinstall ok config-files\nVersion: 1\n";
        let known = parse_database(text);
        assert_eq!(known.len(), 1);
        assert_eq!(known["nautilus"]["Installed-Size"], "2048");
        assert_eq!(
            ["1:42.6-0ubuntu1.22.04.1", "2.36.6-1", "130.0+build2-0ubuntu0.22.04.1~mt1", "7"].map(short_version),
            ["42.6", "2.36.6", "130.0", "7"]
        );
    }

    #[test]
    fn updates_of_apt() {
        let text = "Reading package lists...\nThe following packages will be upgraded:\n  firefox libc6\n\
                    Inst libc6 [2.35-0ubuntu3.7] (2.35-0ubuntu3.8 Ubuntu:22.04/jammy-updates [amd64]) []\n\
                    Inst linux-image-6.8.0-50-generic (6.8.0-50.51 Ubuntu:22.04/jammy-updates [amd64])\n\
                    Inst firefox [129.0] (130.0 Ubuntu:22.04/jammy-updates [amd64])\nConf libc6 (2.35-0ubuntu3.8 Ubuntu:22.04/jammy-updates [amd64])\n";
        let updates = parse_upgrade(text);
        let updates: Vec<[&str; 3]> =
            updates.iter().map(|(name, current, available)| [name.as_str(), current, available]).collect();
        assert_eq!(
            updates,
            [
                ["libc6", "2.35-0ubuntu3.7", "2.35-0ubuntu3.8"],
                ["linux-image-6.8.0-50-generic", "", "6.8.0-50.51"],
                ["firefox", "129.0", "130.0"]
            ]
        );
    }

    #[test]
    fn small_things() {
        assert_eq!(parse_size("1.2\u{a0}GB"), Some(1_200_000_000));
        assert_eq!(parse_size("512 bytes"), Some(512));
        assert!(
            is_package_name("libreoffice-writer")
                && is_package_name("g++")
                && !is_package_name("--purge")
                && !is_package_name("a;b")
        );
        assert!(is_vital("gnome-shell", None) && !is_vital("vlc", None));
    }
}
