//! Files and programs on disk: their names, opening them, showing them in Explorer.

use std::collections::HashMap;
use std::ffi::c_void;
use std::path::Path;
use std::sync::{LazyLock, Mutex, PoisonError};

use windows::Win32::Foundation::ERROR_CANCELLED;
use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW, WIN32_FIND_DATAW};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IPersistFile, STGM_READ};
use windows::Win32::UI::Shell::{IShellLinkW, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, ShellExecuteExW, ShellLink};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HSTRING, Interface, PCWSTR};

use crate::{Error, Result, elevation, installed, t, win};

/// One of the texts a program carries, such as "FileDescription" or "CompanyName".
pub fn version_text(path: &str, field: &str) -> Option<String> {
    let path = HSTRING::from(path);
    let mut buffer = win::Buffer::new(unsafe { GetFileVersionInfoSizeW(&path, None) } as usize);
    if buffer.is_empty() {
        return None;
    }
    unsafe { GetFileVersionInfoW(&path, None, buffer.len(), buffer.ptr::<c_void>()).ok()? };
    let block: *const c_void = buffer.ptr();
    let query = |name: &str| {
        let (mut found, mut length) = (std::ptr::null_mut(), 0u32);
        let ok = unsafe { VerQueryValueW(block, &HSTRING::from(name), &mut found, &mut length) }.as_bool();
        (ok && !found.is_null() && length > 0).then_some((found, length))
    };
    let own = query(r"\VarFileInfo\Translation").map(|(found, _)| unsafe { *found.cast::<[u16; 2]>() });
    let languages = own.into_iter().chain([[0x0409, 0x04B0], [0x0409, 0x04E4], [0x0409, 0]]);
    let texts = languages.filter_map(|[language, page]| {
        let (found, length) = query(&format!(r"\StringFileInfo\{language:04x}{page:04x}\{field}"))?;
        let units = unsafe { std::slice::from_raw_parts(found.cast::<u16>(), length as usize) };
        Some(win::text(units).trim().to_owned())
    });
    texts.into_iter().find(|text| !text.is_empty())
}

/// `C:\...\chrome.exe` becomes "Google Chrome".
pub fn friendly_name(path: &str) -> String {
    static NAMES: LazyLock<Mutex<HashMap<String, String>>> = LazyLock::new(Mutex::default);
    if let Some(name) = NAMES.lock().unwrap_or_else(PoisonError::into_inner).get(path) {
        return name.clone();
    }
    // Some programs put meaningless or very long texts into their description. Store apps often only repeat the name
    // of the file, like "WhatsApp.Root", but their package knows better.
    let described = version_text(path, "FileDescription").filter(|d| d.chars().count() <= 60 && *d != stem(path));
    let of_the_store = || store_family(path).and_then(|family| installed::store_app_name(&family));
    let name = described.or_else(of_the_store).unwrap_or_else(|| stem(path));
    NAMES.lock().unwrap_or_else(PoisonError::into_inner).insert(path.to_owned(), name.clone());
    name
}

/// The package a program from the Microsoft Store belongs to:
/// `...\WindowsApps\Spotify_1.2.3.0_x64__zpdnekdrzrea0\Spotify.exe` is in `Spotify_zpdnekdrzrea0`.
pub fn store_family(path: &str) -> Option<String> {
    let (_, rest) = path.split_once(r"\WindowsApps\")?;
    let parts: Vec<&str> = rest.split('\\').next()?.split('_').collect();
    // Name, version, processor, language (mostly empty) and publisher.
    if let [name, _, _, _, publisher] = parts[..] { Some(format!("{name}_{publisher}")) } else { None }
}

/// The file name without the folder and the extension.
pub fn stem(path: &str) -> String {
    Path::new(path).file_stem().map_or_else(|| path.to_owned(), |name| name.to_string_lossy().into_owned())
}

/// Picks the program file out of a command line.
pub fn executable_of(command: &str) -> Option<String> {
    let command = win::expand(command);
    let command = command.trim();
    if let Some(rest) = command.strip_prefix('"') {
        let end = rest.find('"')?;
        return (end > 0).then(|| rest[..end].to_owned());
    }
    if Path::new(command).is_file() {
        return Some(command.to_owned());
    }
    // Unquoted paths with spaces: C:\Program Files\X\x.exe -a
    command.match_indices(' ').find_map(|(i, _)| {
        let candidate = &command[..i];
        [candidate.to_owned(), format!("{candidate}.exe")].into_iter().find(|c| Path::new(c).is_file())
    })
}

/// Where a `.lnk` file points to. Call it on a shell thread.
pub fn target_of_shortcut(path: &Path) -> Option<String> {
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        link.cast::<IPersistFile>().ok()?.Load(&HSTRING::from(path), STGM_READ).ok()?;
        let mut buffer = [0u16; 1024];
        link.GetPath(&mut buffer, std::ptr::null_mut::<WIN32_FIND_DATAW>(), 0).ok()?;
        Some(win::text(&buffer)).filter(|target| !target.is_empty())
    }
}

/// Starts a program or opens a document the way a double click would.
pub fn execute(file: &str, arguments: &str, folder: &str) -> Result<()> {
    let [file, arguments, folder] = [file, arguments, folder].map(HSTRING::from);
    win::on_shell_thread(|| {
        let mut info = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOASYNC,
            hwnd: win::main_window(),
            lpFile: PCWSTR(file.as_ptr()),
            lpParameters: PCWSTR(arguments.as_ptr()),
            lpDirectory: PCWSTR(folder.as_ptr()),
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        match unsafe { ShellExecuteExW(&mut info) } {
            Err(e) if e.code() == ERROR_CANCELLED.to_hresult() => Err(Error::cancelled(t!("Canceled"))),
            result => Ok(result?),
        }
    })
}

/// Opens something for the user with the user's own rights, even while Everyswitch runs as administrator.
pub fn open(target: &str) -> Result<()> {
    if elevation::is_elevated() {
        execute("explorer.exe", &format!("\"{target}\""), "")
    } else {
        execute(target, "", "")
    }
}

pub fn show_in_folder(path: &str) -> Result<()> {
    if !Path::new(path).exists() {
        return Err(Error::new(t!("The file is no longer there")));
    }
    execute("explorer.exe", &format!("/select,\"{path}\""), "")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programs_have_names() {
        let explorer = win::windows_folder().join("explorer.exe");
        let explorer = explorer.to_string_lossy();
        assert_eq!(version_text(&explorer, "CompanyName").as_deref(), Some("Microsoft Corporation"));
        assert_eq!(friendly_name(&explorer), "Windows Explorer");
        assert_eq!(friendly_name(r"C:\nothing\here.exe"), "here");
        let store = r"C:\Program Files\WindowsApps\Spotify_1.2.3.0_x64__zpdnekdrzrea0\Spotify.exe";
        assert_eq!(store_family(store).as_deref(), Some("Spotify_zpdnekdrzrea0"));
        assert_eq!(store_family(r"C:\Program Files\WindowsApps\x.exe"), None);
        assert_eq!(store_family(&explorer), None);
    }

    #[test]
    fn program_file_of_a_command_line() {
        let cmd = win::system_folder().join("cmd.exe").to_string_lossy().into_owned();
        assert_eq!(executable_of(&format!("\"{cmd}\" /c echo a")), Some(cmd.clone()));
        assert_eq!(executable_of(&format!("{cmd} /c echo a")), Some(cmd.clone()));
        assert_eq!(executable_of(&format!("{} /c", &cmd[..cmd.len() - 4])), Some(cmd));
        assert_eq!(executable_of(r"%SystemRoot%\explorer.exe").map(|p| stem(&p)), Some("explorer".to_owned()));
        assert_eq!(executable_of(r"C:\no\such.exe -x"), None);
    }
}
