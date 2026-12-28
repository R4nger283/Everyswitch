//! The `.desktop` files: what a program is called, how it is started and which icon it has.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};
use std::time::{Duration, Instant};

use crate::lang::{self, Language};
use crate::{files, linux};

/// One `.desktop` file.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Entry {
    /// `org.gnome.Nautilus`, the name of the file.
    pub id: String,
    pub file: PathBuf,
    pub name: String,
    /// More words that find it.
    pub keywords: String,
    pub icon: Option<String>,
    /// The command line, cut into its parts and without the places for files.
    pub command: Vec<String>,
    /// The program file behind it, links followed.
    pub program: Option<PathBuf>,
    pub terminal: bool,
    /// Switched off: the desktop acts as if the file wasn't there.
    pub hidden: bool,
    /// Belongs into the start menu of this desktop.
    pub listed: bool,
    /// Not meant for other desktops only, and its program is there.
    pub for_us: bool,
}

/// The keys of the main group, with the texts in our language in place of the English ones.
pub fn keys(text: &str) -> HashMap<String, String> {
    let mut keys = HashMap::new();
    let mut inside = false;
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            inside = line == "[Desktop Entry]";
        } else if let Some((key, value)) = line.split_once('=').filter(|_| inside && !line.starts_with('#')) {
            keys.entry(key.trim().to_owned()).or_insert_with(|| value.trim().to_owned());
        }
    }
    // `Name[pt_BR]` comes before `Name[pt]`.
    let ours = lang::current().code().replace('-', "_");
    for key in ["Name", "GenericName", "Keywords"] {
        let text = [ours.as_str(), ours.split('_').next().unwrap_or_default()]
            .iter()
            .find_map(|code| keys.get(&format!("{key}[{code}]")).cloned());
        keys.extend(text.map(|text| (key.to_owned(), text)));
    }
    keys
}

/// Cuts a command line the way the rules for `Exec=` say: quotes, backslashes, and `%u` and its like left out.
pub fn split_command(text: &str) -> Vec<String> {
    let (mut parts, mut part, mut started, mut quoted) = (Vec::new(), String::new(), false, false);
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => (quoted, started) = (!quoted, true),
            '\\' => part.extend(chars.next().inspect(|_| started = true)),
            '%' => {
                if chars.next() == Some('%') {
                    part.push('%');
                    started = true;
                }
            }
            c if c.is_whitespace() && !quoted => {
                if std::mem::take(&mut started) || !part.is_empty() {
                    parts.push(std::mem::take(&mut part));
                }
            }
            c => {
                part.push(c);
                started = true;
            }
        }
    }
    if started || !part.is_empty() {
        parts.push(part);
    }
    // What is left of `--file=%f` or of a lone %u.
    parts.retain(|part| !part.is_empty());
    parts
}

/// The program file that a command starts, links followed. `env X=1 program` starts `program`.
pub fn program_of(command: &[String]) -> Option<PathBuf> {
    let first = command.iter().find(|part| !part.contains('=') && files::stem(part) != "env")?;
    let path = if first.starts_with('/') { PathBuf::from(first) } else { linux::find_program(first)? };
    path.canonicalize().ok()
}

pub fn read(file: &Path) -> Option<Entry> {
    let keys = keys(&std::fs::read_to_string(file).ok()?);
    let is = |key: &str| keys.get(key).is_some_and(|value| value == "true");
    let command = split_command(keys.get("Exec").map_or("", String::as_str));
    let desktops = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    let names = |key: &str| {
        keys.get(key)
            .is_some_and(|list| list.split(';').any(|name| !name.is_empty() && desktops.split(':').any(|d| d == name)))
    };
    let for_us = if keys.contains_key("OnlyShowIn") { names("OnlyShowIn") } else { !names("NotShowIn") };
    let there = keys.get("TryExec").is_none_or(|program| {
        program.starts_with('/') && Path::new(program).exists() || linux::find_program(program).is_some()
    });
    Some(Entry {
        id: file.file_stem()?.to_string_lossy().into_owned(),
        file: file.to_owned(),
        name: keys.get("Name").cloned().unwrap_or_else(|| files::stem(&file.to_string_lossy())),
        keywords: ["GenericName", "Keywords"].map(|key| keys.get(key).map_or("", String::as_str)).join(" "),
        icon: keys.get("Icon").filter(|icon| !icon.is_empty()).cloned(),
        program: program_of(&command),
        terminal: is("Terminal"),
        hidden: is("Hidden"),
        listed: !is("NoDisplay")
            && !is("Hidden")
            && for_us
            && there
            && keys.get("Type").is_none_or(|kind| kind == "Application"),
        for_us: for_us && there,
        command,
    })
}

/// All programs that are installed with a `.desktop` file. A file in the user's own folder replaces one of the system.
pub fn all() -> Arc<Vec<Entry>> {
    type Kept = Option<(Instant, Language, Arc<Vec<Entry>>)>;
    static KEPT: LazyLock<Mutex<Kept>> = LazyLock::new(Mutex::default);
    let mut kept = KEPT.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((time, language, entries)) = &*kept
        && time.elapsed() < Duration::from_secs(15)
        && *language == lang::current()
    {
        return entries.clone();
    }
    let (mut entries, mut known) = (Vec::new(), HashSet::new());
    for folder in linux::data_folders() {
        visit(&folder.join("applications"), "", 0, &mut |file, id| {
            if known.insert(id.clone())
                && let Some(entry) = read(file)
            {
                entries.push(Entry { id, ..entry });
            }
        });
    }
    let entries = Arc::new(entries);
    *kept = Some((Instant::now(), lang::current(), entries.clone()));
    entries
}

/// A file in a subfolder is called `subfolder-name`.
fn visit(folder: &Path, before: &str, depth: usize, found: &mut impl FnMut(&Path, String)) {
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let (path, name) = (entry.path(), entry.file_name().to_string_lossy().into_owned());
        if let Some(stem) = name.strip_suffix(".desktop") {
            found(&path, format!("{before}{stem}"));
        } else if depth < 3 && path.is_dir() {
            visit(&path, &format!("{before}{name}-"), depth + 1, found);
        }
    }
}

pub fn find(id: &str) -> Option<Entry> {
    all().iter().find(|entry| entry.id == id).cloned()
}

/// Which Flatpak a program file belongs to. Its path means something only inside of its box.
static BOXED: LazyLock<Mutex<HashMap<String, String>>> = LazyLock::new(Mutex::default);

pub fn remember(path: &str, id: String) {
    BOXED.lock().unwrap_or_else(PoisonError::into_inner).insert(path.to_owned(), id);
}

/// The entry of a running program, found by its file.
pub fn of_program(path: &str) -> Option<Entry> {
    let entries = all();
    let boxed = BOXED.lock().unwrap_or_else(PoisonError::into_inner).get(path).cloned();
    if let Some(id) = boxed {
        return entries.iter().find(|entry| entry.id == id).cloned();
    }
    // `/snap/firefox/4793/usr/lib/firefox/firefox` has the entry `firefox_firefox`.
    if let Some(name) = path.strip_prefix("/snap/").and_then(|rest| rest.split('/').next()) {
        return pick(&entries, |entry| entry.id.split_once('_').is_some_and(|(snap, _)| snap == name));
    }
    // Terminals, whose windows belong to a helper.
    const HELPERS: [(&str, &str); 2] =
        [("gnome-terminal-server", "org.gnome.Terminal"), ("ptyxis-agent", "org.gnome.Ptyxis")];
    if let Some((_, id)) = HELPERS.iter().find(|(name, _)| files::stem(path) == *name) {
        return entries.iter().find(|entry| entry.id == *id).cloned();
    }
    const SHARED: [&str; 9] =
        ["/usr/bin", "/bin", "/usr/local/bin", "/usr/lib", "/usr/libexec", "/usr/sbin", "/sbin", "/opt", "/"];
    let (file, stem) = (Path::new(path), files::stem(path).to_lowercase());
    let folder = file.parent().filter(|folder| SHARED.iter().all(|shared| Path::new(shared) != *folder));
    pick(&entries, |entry| entry.program.as_deref() == Some(file))
        .or_else(|| {
            pick(&entries, |entry| {
                entry.id.to_lowercase() == stem || entry.id.to_lowercase().rsplit('.').next() == Some(&stem)
            })
        })
        // `/opt/google/chrome/chrome` is started by `/opt/google/chrome/google-chrome`.
        .or_else(|| {
            folder.and_then(|folder| pick(&entries, |entry| entry.program.as_deref().and_then(Path::parent) == Some(folder)))
        })
}

/// Of several entries for one program the one in the start menu with the shortest id is the main one.
fn pick(entries: &[Entry], fits: impl Fn(&Entry) -> bool) -> Option<Entry> {
    entries.iter().filter(|entry| fits(entry)).min_by_key(|entry| (!entry.listed, entry.id.len())).cloned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lang::Language::Turkish;
    use crate::testing::in_language;

    #[test]
    fn command_lines() {
        let split = |text: &str| split_command(text).join("|");
        assert_eq!(split("firefox %u"), "firefox");
        assert_eq!(
            split(r#"env A=1 "/opt/My App/run me" --file=%f --rate 50%% -x"#),
            "env|A=1|/opt/My App/run me|--file=|--rate|50%|-x"
        );
        assert_eq!(split(r#"sh -c "echo \"a b\"""#), r#"sh|-c|echo "a b""#);
        assert_eq!(split(""), "");
        let parts = split_command("env LC_ALL=C sh -c true");
        assert_eq!(program_of(&parts), Path::new("/bin/sh").canonicalize().ok());
    }

    #[test]
    fn names_in_both_languages() {
        let text = "[Desktop Entry]\nName=Files\n# Name=no\nName[de]=Dateien\nName[tr]=Dosyalar\nExec=a=b\n[Desktop Action new]\nName=New window\n";
        assert_eq!(keys(text)["Name"], "Files");
        assert_eq!(keys(text)["Exec"], "a=b");
        in_language(Turkish, || assert_eq!(keys(text)["Name"], "Dosyalar"));
    }
}
