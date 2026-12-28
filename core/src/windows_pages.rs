//! Shortcuts to the settings windows of Windows itself, for everything Everyswitch doesn't have.

use serde::Serialize;

use crate::{Error, Result, files, t, win};

#[derive(Clone, Debug, Serialize)]
pub struct Page {
    /// Also the id of the page.
    pub target: &'static str,
    pub name: String,
    /// More words that find it.
    pub keywords: &'static str,
}

pub fn all() -> Vec<Page> {
    let page = |name, target, keywords| Page { target, name, keywords };
    vec![
        page(t!("Bluetooth and devices"), "ms-settings:bluetooth", "kulaklik eslestir pair"),
        page(t!("Printers"), "ms-settings:printers", "printer tarayici scanner"),
        page(t!("Wi-Fi"), "ms-settings:network-wifi", "kablosuz internet wireless"),
        page(t!("VPN"), "ms-settings:network-vpn", ""),
        page(t!("Night light"), "ms-settings:nightlight", "mavi isik goz sari blue"),
        page(t!("Display scale and HDR"), "ms-settings:display", "buyutme dpi cozunurluk resolution"),
        page(t!("Multiple displays"), "ms-settings:display-advanced", "ikinci monitor yenileme hizi hz refresh"),
        page(t!("Graphics preference per game"), "ms-settings:display-advancedgraphics", "grafik gpu"),
        page(t!("Volume and device per app"), "ms-settings:apps-volume", "mikser mixer"),
        page(t!("Wallpaper"), "ms-settings:personalization-background", "arka plan background"),
        page(t!("Colors"), "ms-settings:colors", "vurgu accent"),
        page(t!("Lock screen"), "ms-settings:lockscreen", ""),
        page(t!("Taskbar"), "ms-settings:taskbar", "widget pencere ogesi"),
        page(t!("Default apps"), "ms-settings:defaultapps", "tarayici degistir browser"),
        page(t!("Windows Update"), "ms-settings:windowsupdate", "guncelleme"),
        page(t!("Windows Security"), "windowsdefender:", "virus antivirus defender tarama scan"),
        page(t!("Password, PIN and fingerprint"), "ms-settings:signinoptions", "sifre oturum acma sign in"),
        page(t!("Accounts"), "ms-settings:otherusers", "kullanici ekle user"),
        page(t!("Date and time"), "ms-settings:dateandtime", "saat dilimi clock"),
        page(t!("Language and keyboard layout"), "ms-settings:regionlanguage", "turkce ingilizce q f"),
        page(t!("Do not disturb"), "ms-settings:quiethours", "odak bildirim sustur focus"),
        page(t!("Storage recommendations"), "ms-settings:storagesense", "disk temizle"),
        page(t!("Recovery and reset"), "ms-settings:recovery", "format geri yukle"),
        page(t!("About this PC"), "ms-settings:about", "sistem bilgisi ad degistir rename"),
        page(t!("Accessibility"), "ms-settings:easeofaccess", "buyutec ekran okuyucu magnifier"),
        page(t!("Mouse properties"), "main.cpl", "cift tiklama imlec cursor"),
        page(t!("Sound devices (classic window)"), "mmsys.cpl", "kayit hoparlor mikrofon recording"),
        page(t!("Network connections"), "ncpa.cpl", "ethernet adaptor"),
        page(t!("Power options"), "powercfg.cpl", ""),
        page(t!("Game controllers"), "joy.cpl", "gamepad kontrolcu"),
        page(t!("Device Manager"), "devmgmt.msc", "surucu driver"),
        page(t!("Disk Management"), "diskmgmt.msc", "bolum format partition"),
        page(t!("Event Viewer"), "eventvwr.msc", "hata kaydi log"),
        page(t!("Task Scheduler"), "taskschd.msc", ""),
        page(t!("Registry Editor"), "regedit.exe", "registry"),
        page(t!("Task Manager"), "taskmgr.exe", ""),
        page(t!("System Restore"), "rstrui.exe", "geri yukleme noktasi restore point"),
        page(t!("Control Panel"), "control.exe", ""),
    ]
}

pub fn open(target: &str) -> Result<()> {
    if !all().iter().any(|page| page.target == target) {
        return Err(Error::win32(2));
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
            assert!(page.target.contains(':') || folder.join(page.target).is_file(), "{} is missing", page.target);
        }
    }
}
