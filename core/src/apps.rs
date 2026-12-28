//! Everything in the Start menu, and starting it.

use serde::Serialize;
use windows::Win32::UI::Shell::{
    BHID_EnumItems, IEnumShellItems, IShellItem, SHCreateItemFromParsingName, SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING,
};
use windows::core::w;

use crate::{Error, Result, files, t, text, win};

#[derive(Clone, Debug, Serialize)]
pub struct App {
    /// What Windows calls it. Opens with `shell:AppsFolder\<id>`.
    pub id: String,
    pub name: String,
}

/// Classic programs and Store apps, by name.
pub fn list() -> Result<Vec<App>> {
    let mut apps = win::on_shell_thread(|| unsafe {
        let folder: IShellItem = SHCreateItemFromParsingName(w!("shell:AppsFolder"), None)?;
        let items: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems)?;
        let mut apps = Vec::new();
        loop {
            let mut item = [None];
            if items.Next(&mut item, None).is_err() {
                break;
            }
            let [Some(item)] = item else { break };
            let read = |part| item.GetDisplayName(part).map(|text| win::take(text));
            if let (Ok(name), Ok(id)) = (read(SIGDN_NORMALDISPLAY), read(SIGDN_PARENTRELATIVEPARSING)) {
                apps.push(App { id, name });
            }
        }
        Ok::<_, windows::core::Error>(apps)
    })?;
    apps.sort_by(|a, b| text::compare(&a.name, &b.name));
    Ok(apps)
}

/// Starts it through Explorer, so it runs with the user's own rights even while Everyswitch is an administrator.
pub fn open(id: &str) -> Result<()> {
    if id.contains('"') || !list()?.iter().any(|app| app.id == id) {
        return Err(Error::new(t!("The app is no longer installed")));
    }
    files::execute("explorer.exe", &format!("\"shell:AppsFolder\\{id}\""), "")
}
