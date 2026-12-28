//! Icons are files in folders that depend on the theme.

use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use super::Picture;
use crate::linux::{self, entries};

/// `source` is a program file, the id of a `.desktop` file, the name of an icon or the file of one.
pub fn read(source: &str, size: u32) -> Option<Picture> {
    let entry = if source.starts_with('/') { entries::of_program(source) } else { entries::find(source) };
    let name = entry.map_or_else(|| Some(source.to_owned()), |entry| entry.icon)?;
    let file = if name.starts_with('/') { PathBuf::from(name) } else { find(&name, size)? };
    let kind = match file.extension()?.to_str()? {
        "png" => "image/png",
        "svg" => "image/svg+xml",
        _ => return None,
    };
    Some(Picture { kind, data: std::fs::read(file).ok()? })
}

/// The theme of the user, then the one that every other theme builds on.
static THEMES: LazyLock<Vec<String>> = LazyLock::new(|| {
    let asked = linux::output(linux::quiet("gsettings").args(["get", "org.gnome.desktop.interface", "icon-theme"])).ok();
    let plasma = || {
        let settings = std::fs::read_to_string(linux::config_home().join("kdeglobals")).ok()?;
        let icons = settings.split("[Icons]").nth(1)?;
        icons.lines().find_map(|line| line.strip_prefix("Theme=")).map(str::to_owned)
    };
    let own = if linux::desktop() == linux::Desktop::Plasma { plasma().or(Some("breeze".to_owned())) } else { asked };
    let mut themes: Vec<String> =
        own.into_iter().map(|name| name.trim().trim_matches('\'').to_owned()).filter(|name| !name.is_empty()).collect();
    let mut at = 0;
    while at < themes.len() && at < 12 {
        let parents =
            folders().iter().find_map(|folder| std::fs::read_to_string(folder.join(&themes[at]).join("index.theme")).ok());
        let parents = parents
            .and_then(|text| text.lines().find_map(|line| line.strip_prefix("Inherits=")).map(str::to_owned))
            .unwrap_or_default();
        for parent in parents.split(',').map(str::trim).filter(|name| !name.is_empty()) {
            if !themes.iter().any(|theme| theme == parent) {
                themes.push(parent.to_owned());
            }
        }
        at += 1;
    }
    themes.retain(|theme| theme != "hicolor");
    themes.push("hicolor".to_owned());
    themes
});

fn folders() -> &'static [PathBuf] {
    static FOLDERS: LazyLock<Vec<PathBuf>> = LazyLock::new(|| {
        let mut folders = vec![linux::home().join(".icons")];
        folders.extend(linux::data_folders().into_iter().map(|folder| folder.join("icons")));
        folders
    });
    &FOLDERS
}

/// The file of an icon that is at least this big, or the biggest there is.
fn find(name: &str, size: u32) -> Option<PathBuf> {
    for theme in THEMES.iter() {
        let mut best: Option<(u32, PathBuf)> = None;
        for folder in folders().iter().map(|folder| folder.join(theme)) {
            // `48x48/apps`, `scalable/apps`, `48x48@2x/apps`, and in KDE's themes `apps/48`.
            for (outer, inner) in subfolders(&folder)
                .into_iter()
                .flat_map(|outer| subfolders(&outer).into_iter().map(move |inner| (outer.clone(), inner)))
            {
                let names = [&outer, &inner]
                    .map(|path| path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default());
                if !names.iter().any(|part| part == "apps") {
                    continue;
                }
                let of = names.iter().filter(|part| *part != "apps").find_map(|part| {
                    if part == "scalable" { Some(1024) } else { part.split(['x', '@']).next()?.parse::<u32>().ok() }
                });
                let Some(of) = of else { continue };
                for file in ["png", "svg"].map(|kind| inner.join(format!("{name}.{kind}"))) {
                    // The smallest that is big enough.
                    let rank = if of >= size { 2048 - of } else { of };
                    if best.as_ref().is_none_or(|(before, _)| rank > *before) && file.is_file() {
                        best = Some((rank, file));
                    }
                }
            }
        }
        if let Some((_, file)) = best {
            return Some(file);
        }
    }
    ["png", "svg"].iter().map(|kind| PathBuf::from(format!("/usr/share/pixmaps/{name}.{kind}"))).find(|file| file.is_file())
}

fn subfolders(folder: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect()
}
