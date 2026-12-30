//! The Settings app, the old Control Panel and the tools for administrators.

use super::Page;
use crate::command_box::more;
use crate::error::NOT_FOUND;
use crate::{Error, Result, files, t, win};

pub fn all() -> Vec<Page> {
    let page = |name: String, target: &str| Page { target: target.to_owned(), keywords: more(&name), name, display: false };
    let display = |name, target| Page { display: true, ..page(name, target) };
    vec![
        page(t!("Bluetooth and devices"), "ms-settings:bluetooth"),
        page(t!("Printers"), "ms-settings:printers"),
        page(t!("Wi-Fi"), "ms-settings:network-wifi"),
        page(t!("VPN"), "ms-settings:network-vpn"),
        display(t!("Night light"), "ms-settings:nightlight"),
        display(t!("Display scale and HDR"), "ms-settings:display"),
        page(t!("Multiple displays"), "ms-settings:display-advanced"),
        display(t!("Graphics preference per game"), "ms-settings:display-advancedgraphics"),
        page(t!("Volume and device per app"), "ms-settings:apps-volume"),
        page(t!("Wallpaper"), "ms-settings:personalization-background"),
        page(t!("Colors"), "ms-settings:colors"),
        page(t!("Lock screen"), "ms-settings:lockscreen"),
        page(t!("Taskbar"), "ms-settings:taskbar"),
        page(t!("Default apps"), "ms-settings:defaultapps"),
        page(t!("Windows Update"), "ms-settings:windowsupdate"),
        page(t!("Windows Security"), "windowsdefender:"),
        page(t!("Password, PIN and fingerprint"), "ms-settings:signinoptions"),
        page(t!("Accounts"), "ms-settings:otherusers"),
        page(t!("Date and time"), "ms-settings:dateandtime"),
        page(t!("Language and keyboard layout"), "ms-settings:regionlanguage"),
        page(t!("Do not disturb"), "ms-settings:quiethours"),
        page(t!("Storage recommendations"), "ms-settings:storagesense"),
        page(t!("Recovery and reset"), "ms-settings:recovery"),
        page(t!("About this PC"), "ms-settings:about"),
        page(t!("Accessibility"), "ms-settings:easeofaccess"),
        page(t!("Mouse properties"), "main.cpl"),
        page(t!("Sound devices (classic window)"), "mmsys.cpl"),
        page(t!("Network connections"), "ncpa.cpl"),
        page(t!("Power options"), "powercfg.cpl"),
        page(t!("Game controllers"), "joy.cpl"),
        page(t!("Device Manager"), "devmgmt.msc"),
        page(t!("Disk Management"), "diskmgmt.msc"),
        page(t!("Event Viewer"), "eventvwr.msc"),
        page(t!("Task Scheduler"), "taskschd.msc"),
        page(t!("Registry Editor"), "regedit.exe"),
        page(t!("Task Manager"), "taskmgr.exe"),
        page(t!("System Restore"), "rstrui.exe"),
        page(t!("System protection"), "SystemPropertiesProtection.exe"),
        page(t!("Control Panel"), "control.exe"),
    ]
}

pub fn open(target: &str) -> Result<()> {
    if !all().iter().any(|page| page.target == target) {
        return Err(Error::system(NOT_FOUND));
    }
    let system = |file: &str| win::system_folder().join(file).to_string_lossy().into_owned();
    match target.rsplit_once('.').map(|(_, kind)| kind) {
        Some("cpl") => files::execute(&system("control.exe"), target, ""),
        Some("msc") => files::execute(&system("mmc.exe"), &format!("\"{}\"", system(target)), ""),
        _ if target == "regedit.exe" => files::execute(&win::windows_folder().join(target).to_string_lossy(), "", ""),
        Some("exe") => files::execute(&system(target), "", ""),
        _ => files::open(target),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn targets_are_there() {
        let pages = all();
        for (i, page) in pages.iter().enumerate() {
            assert!(pages[..i].iter().all(|other| other.target != page.target), "{} twice", page.target);
            let folder = if page.target == "regedit.exe" { win::windows_folder() } else { win::system_folder() };
            assert!(page.target.contains(':') || folder.join(&page.target).is_file(), "{} is missing", page.target);
        }
    }
}
