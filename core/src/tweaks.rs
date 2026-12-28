//! The switches on the Windows settings page.

use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify};
use windows::Win32::UI::WindowsAndMessaging::{HWND_BROADCAST, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_SETTINGCHANGE};
use windows::core::{PCWSTR, w};

use crate::input::{self, Switch};
use crate::operation::{Action, RegistryChange};
use crate::registry::{Key, Root, Value};
use crate::t;

/// Whom to tell after a value in the registry has changed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Announcement {
    #[default]
    Nobody,
    Theme,
    Explorer,
}

pub fn announce(announcement: Announcement) {
    let everybody = |topic: PCWSTR| {
        let topic = LPARAM(topic.0 as isize);
        unsafe { SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, WPARAM(0), topic, SMTO_ABORTIFHUNG, 500, None) };
    };
    match announcement {
        Announcement::Nobody => {}
        Announcement::Theme => everybody(w!("ImmersiveColorSet")),
        Announcement::Explorer => {
            unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
            everybody(w!("ShellState"));
        }
    }
}

/// The only values for the whole computer that the elevated helper may write.
pub fn is_allowed_machine_value(change: &RegistryChange) -> bool {
    [(GRAPHICS_DRIVERS, "HwSchMode"), (SESSION_POWER, "HiberbootEnabled")].iter().any(|(path, name)| {
        change.root == Root::Machine
            && change.path.eq_ignore_ascii_case(path)
            && change.name.eq_ignore_ascii_case(name)
            && change.value.as_ref().is_none_or(|value| value.as_dword().is_some())
    })
}

const ADVANCED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced";
const END_TASK: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced\TaskbarDeveloperSettings";
const SEARCH: &str = r"Software\Microsoft\Windows\CurrentVersion\Search";
const PERSONALIZE: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
const CONSENT: &str = r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore";
const NOTIFICATIONS: &str = r"Software\Microsoft\Windows\CurrentVersion\PushNotifications";
const ADVERTISING: &str = r"Software\Microsoft\Windows\CurrentVersion\AdvertisingInfo";
const CLIPBOARD: &str = r"Software\Microsoft\Clipboard";
const GAME_BAR: &str = r"Software\Microsoft\GameBar";
const GAME_CAPTURE: &str = r"Software\Microsoft\Windows\CurrentVersion\GameDVR";
const GAME_CONFIG: &str = r"System\GameConfigStore";
const CLASSIC_MENU: &str = r"Software\Classes\CLSID\{86ca1aa0-34aa-4e8b-a509-50c905bae2a2}\InprocServer32";
const GRAPHICS_DRIVERS: &str = r"SYSTEM\CurrentControlSet\Control\GraphicsDrivers";
const SESSION_POWER: &str = r"SYSTEM\CurrentControlSet\Control\Session Manager\Power";

/// Where a setting is kept and what its values are.
enum Kept {
    /// A number in the registry: what off and on are (or each option), and what a missing value means.
    Number { root: Root, path: &'static str, name: &'static str, values: &'static [u32], default: u32 },
    Switch(Switch),
    /// An empty text turns the new menu off; without it Windows uses the new one.
    ClassicMenu,
    /// Two values that have to agree.
    GameRecording,
    /// "Allow" or "Deny" for Store apps and for all others.
    Consent(&'static str),
}

/// One row on the Windows settings page.
pub struct Tweak {
    pub id: &'static str,
    pub group: String,
    pub name: String,
    pub description: String,
    /// Empty for a switch, whose values are 0 and 1.
    pub options: Vec<String>,
    /// More words that find it.
    pub keywords: &'static str,
    pub needs_explorer_restart: bool,
    pub needs_restart: bool,
    kept: Kept,
    announce: Announcement,
}

/// A setting as the window shows it.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    pub id: &'static str,
    pub group: String,
    pub name: String,
    pub description: String,
    pub options: Vec<String>,
    pub keywords: &'static str,
    pub needs_explorer_restart: bool,
    pub needs_restart: bool,
    pub needs_admin: bool,
    /// `None` when Windows did not tell.
    pub value: Option<u32>,
}

impl Tweak {
    fn new(id: &'static str, group: String, name: String, kept: Kept) -> Self {
        Self {
            id,
            group,
            name,
            description: String::new(),
            options: Vec::new(),
            keywords: "",
            needs_explorer_restart: false,
            needs_restart: matches!(kept, Kept::Number { root: Root::Machine, .. }),
            kept,
            announce: Announcement::Nobody,
        }
    }

    fn about(self, description: String) -> Self {
        Self { description, ..self }
    }

    fn options<const N: usize>(self, options: [String; N]) -> Self {
        Self { options: options.into(), ..self }
    }

    fn found_by(self, keywords: &'static str) -> Self {
        Self { keywords, ..self }
    }

    fn tells(self, announce: Announcement) -> Self {
        Self { announce, ..self }
    }

    pub fn read(&self) -> Option<u32> {
        match &self.kept {
            Kept::Number { root, path, name, values, default } => {
                let value = Key::open(*root, path).and_then(|key| key.dword(name)).unwrap_or(*default);
                Some(values.iter().position(|v| *v == value).unwrap_or(0) as u32)
            }
            Kept::Switch(switch) => input::switch(*switch).ok().map(u32::from),
            Kept::ClassicMenu => {
                let text = Key::open(Root::User, CLASSIC_MENU).and_then(|key| key.text(""));
                Some(u32::from(text.is_some_and(|text| text.is_empty())))
            }
            Kept::GameRecording => {
                let on = |path, name| Key::open(Root::User, path).and_then(|key| key.dword(name)) != Some(0);
                Some(u32::from(on(GAME_CONFIG, "GameDVR_Enabled") && on(GAME_CAPTURE, "AppCaptureEnabled")))
            }
            Kept::Consent(what) => {
                let denied = |path: String| {
                    Key::open(Root::User, &path).and_then(|key| key.text("Value")).is_some_and(|text| text == "Deny")
                };
                Some(u32::from(!denied(format!(r"{CONSENT}\{what}")) && !denied(format!(r"{CONSENT}\{what}\NonPackaged"))))
            }
        }
    }

    /// The change that brings the setting to `value`.
    pub fn action(&self, value: u32) -> Action {
        let on = value != 0;
        let change = |root, path: &str, name: &str, value| RegistryChange { root, path: path.into(), name: name.into(), value };
        let user = |path: &str, name: &str, value| change(Root::User, path, name, value);
        let values = match &self.kept {
            Kept::Number { root, path, name, values, .. } => {
                let number = values.get(value as usize).or(values.last()).copied().unwrap_or_default();
                vec![change(*root, path, name, Some(Value::dword(number)))]
            }
            Kept::Switch(name) => return Action::Switch { name: *name, enabled: on },
            Kept::ClassicMenu => vec![user(CLASSIC_MENU, "", on.then(|| Value::text("")))],
            Kept::GameRecording => vec![
                user(GAME_CAPTURE, "AppCaptureEnabled", Some(Value::dword(value))),
                user(GAME_CONFIG, "GameDVR_Enabled", Some(Value::dword(value))),
            ],
            Kept::Consent(what) => {
                let text = Value::text(if on { "Allow" } else { "Deny" });
                vec![
                    user(&format!(r"{CONSENT}\{what}"), "Value", Some(text.clone())),
                    user(&format!(r"{CONSENT}\{what}\NonPackaged"), "Value", Some(text)),
                ]
            }
        };
        Action::Registry { values, announce: self.announce }
    }

    /// What the history calls the change.
    pub fn title(&self, value: u32) -> String {
        match self.options.get(value as usize) {
            Some(option) => format!("{}: {option}", self.name),
            None if value != 0 => t!("{0}: on", self.name),
            None => t!("{0}: off", self.name),
        }
    }

    pub fn row(&self) -> Row {
        Row {
            id: self.id,
            group: self.group.clone(),
            name: self.name.clone(),
            description: self.description.clone(),
            options: self.options.clone(),
            keywords: self.keywords,
            needs_explorer_restart: self.needs_explorer_restart,
            needs_restart: self.needs_restart,
            needs_admin: matches!(self.kept, Kept::Number { root: Root::Machine, .. }),
            value: self.read(),
        }
    }
}

/// A number of the user, given as `[off, on]` or one value for each option.
fn number(path: &'static str, name: &'static str, values: &'static [u32], default: u32) -> Kept {
    Kept::Number { root: Root::User, path, name, values, default }
}

fn machine_number(path: &'static str, name: &'static str, values: &'static [u32], default: u32) -> Kept {
    Kept::Number { root: Root::Machine, path, name, values, default }
}

pub fn all() -> Vec<Tweak> {
    use Announcement::{Explorer, Theme};
    let (look, taskbar, explorer) = (t!("Appearance"), t!("Taskbar and Start"), t!("File Explorer"));
    let (games, input, notices) = (t!("Games"), t!("Mouse and keyboard"), t!("Notifications and clipboard"));
    let (privacy, startup) = (t!("Privacy"), t!("Startup and shutdown"));
    let new = |id, group: &String, name, kept| Tweak::new(id, group.clone(), name, kept);
    vec![
        new("darkApps", &look, t!("Dark theme in apps"), number(PERSONALIZE, "AppsUseLightTheme", &[1, 0], 1))
            .found_by("karanlik gece modu dark mode")
            .tells(Theme),
        new(
            "darkSystem",
            &look,
            t!("Dark theme on the taskbar and Start"),
            number(PERSONALIZE, "SystemUsesLightTheme", &[1, 0], 1),
        )
        .found_by("karanlik gece modu dark mode")
        .tells(Theme),
        new("transparency", &look, t!("Transparency effects"), number(PERSONALIZE, "EnableTransparency", &[0, 1], 1))
            .about(t!("The graphics card does a little less work when off"))
            .tells(Theme),
        new("animations", &look, t!("Animations"), Kept::Switch(Switch::Animations))
            .about(t!("Window opening and transition effects"))
            .found_by("hareket efekt motion"),
        new("taskbarAlignment", &taskbar, t!("Icon position"), number(ADVANCED, "TaskbarAl", &[0, 1], 1))
            .options([t!("Left"), t!("Center")])
            .found_by("gorev cubugu hizala sola align"),
        new("searchButton", &taskbar, t!("Search button"), number(SEARCH, "SearchboxTaskbarMode", &[0, 1, 2, 3], 2))
            .options([t!("Hidden"), t!("Icon"), t!("Box"), t!("Icon and label")]),
        new("taskView", &taskbar, t!("Task view button"), number(ADVANCED, "ShowTaskViewButton", &[0, 1], 1)),
        new("clockSeconds", &taskbar, t!("Seconds on the clock"), number(ADVANCED, "ShowSecondsInSystemClock", &[0, 1], 0)),
        new("endTask", &taskbar, t!("\"End task\" on right-click"), number(END_TASK, "TaskbarEndTask", &[0, 1], 0))
            .about(t!("Ends a stuck program from the taskbar")),
        new(
            "taskbarAutoHide",
            &taskbar,
            t!("Hide the taskbar automatically"),
            Kept::Switch(Switch::TaskbarAutoHide),
        )
        .found_by("otomatik gizle auto hide"),
        new("startSuggestions", &taskbar, t!("Suggestions in Start"), number(ADVANCED, "Start_IrisRecommendations", &[0, 1], 1))
            .found_by("reklam ipucu ads tips"),
        new("fileExtensions", &explorer, t!("Show file extensions"), number(ADVANCED, "HideFileExt", &[1, 0], 1))
            .about(t!("Like .txt and .exe"))
            .tells(Explorer),
        new("hiddenFiles", &explorer, t!("Show hidden files"), number(ADVANCED, "Hidden", &[2, 1], 2)).tells(Explorer),
        new("explorerStart", &explorer, t!("Open to"), number(ADVANCED, "LaunchTo", &[2, 1], 2))
            .options([t!("Home"), t!("This PC")]),
        Tweak {
            needs_explorer_restart: true,
            ..new("classicMenu", &explorer, t!("Classic right-click menu"), Kept::ClassicMenu)
                .about(t!("The whole menu without \"Show more options\""))
                .found_by("windows 10 klasik context menu sag tik")
        },
        new("gameMode", &games, t!("Game Mode"), number(GAME_BAR, "AutoGameModeEnabled", &[0, 1], 1))
            .about(t!("Windows holds back updates and notifications during a game")),
        new("gameRecording", &games, t!("Background game recording"), Kept::GameRecording)
            .about(t!("Turning it off can give a few more frames"))
            .found_by("xbox game bar dvr"),
        new(
            "gpuScheduling",
            &games,
            t!("Hardware-accelerated GPU scheduling"),
            machine_number(GRAPHICS_DRIVERS, "HwSchMode", &[1, 2], 1),
        )
        .about(t!("Lowers latency in some games; frame generation (DLSS FG) needs it"))
        .found_by("hags ekran karti"),
        new("mouseAcceleration", &input, t!("Mouse acceleration"), Kept::Switch(Switch::MouseAcceleration))
            .about(t!("When off, the pointer follows your hand one to one; shooter players keep it off"))
            .found_by("isaretci hassasiyeti pointer precision"),
        new("stickyKeys", &input, t!("Sticky Keys on five Shift presses"), Kept::Switch(Switch::StickyKeys))
            .about(t!("This is the warning that pops up during games"))
            .found_by("yapiskan tuslar"),
        new("notifications", &notices, t!("Notifications"), number(NOTIFICATIONS, "ToastEnabled", &[0, 1], 1)),
        new("clipboardHistory", &notices, t!("Clipboard history"), number(CLIPBOARD, "EnableClipboardHistory", &[0, 1], 0))
            .about(t!("Win + V shows what you copied last"))
            .found_by("kopyala yapistir pano copy paste"),
        new("camera", &privacy, t!("Let apps use the camera"), Kept::Consent("webcam")).found_by("kamerayi kapat webcam"),
        new("microphone", &privacy, t!("Let apps use the microphone"), Kept::Consent("microphone")).found_by("mikrofonu kapat"),
        new("advertisingId", &privacy, t!("Advertising ID"), number(ADVERTISING, "Enabled", &[0, 1], 1))
            .about(t!("Lets apps recognize you for ads")),
        new(
            "fastStartup",
            &startup,
            t!("Fast startup"),
            machine_number(SESSION_POWER, "HiberbootEnabled", &[0, 1], 1),
        )
        .about(t!("Saves the kernel to disk on shutdown; starting is faster, but it isn't a full shutdown"))
        .found_by("hizli baslatma"),
    ]
}

pub fn find(id: &str) -> Option<Tweak> {
    all().into_iter().find(|tweak| tweak.id == id)
}

/// Fast startup needs hibernation; without it the switch does nothing, so it isn't shown.
pub fn rows() -> Vec<Row> {
    let hibernation = crate::power::can_hibernate();
    all().iter().filter(|tweak| tweak.id != "fastStartup" || hibernation).map(Tweak::row).collect()
}

/// Both halves of the dark theme.
pub fn dark_theme(on: bool) -> Vec<Action> {
    let halves = all().into_iter().filter(|tweak| tweak.id == "darkApps" || tweak.id == "darkSystem");
    halves.map(|tweak| tweak.action(u32::from(on))).collect()
}

pub fn is_dark() -> bool {
    find("darkApps").and_then(|tweak| tweak.read()) == Some(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_setting_reads_and_builds() {
        let all = all();
        for (i, tweak) in all.iter().enumerate() {
            assert!(all[..i].iter().all(|other| other.id != tweak.id), "{} twice", tweak.id);
            let highest = if tweak.options.is_empty() { 1 } else { tweak.options.len() as u32 - 1 };
            assert!(tweak.read().is_none_or(|value| value <= highest), "{}", tweak.id);
            for value in 0..=highest {
                let action = tweak.action(value);
                // What goes to the elevated helper has to get past it.
                assert!(!action.needs_admin() || action.is_allowed(), "{}", tweak.id);
                assert!(!tweak.title(value).is_empty());
            }
            if let Kept::Number { values, .. } = tweak.kept {
                assert_eq!(values.len() as u32, highest + 1, "{}", tweak.id);
            }
        }
    }

    #[test]
    fn the_helper_refuses_other_places() {
        let change = |root, path: &str, name: &str, value| RegistryChange { root, path: path.into(), name: name.into(), value };
        let number = || Some(Value::dword(1));
        assert!(is_allowed_machine_value(&change(Root::Machine, GRAPHICS_DRIVERS, "HwSchMode", number())));
        assert!(is_allowed_machine_value(&change(Root::Machine, GRAPHICS_DRIVERS, "HwSchMode", None)));
        assert!(!is_allowed_machine_value(&change(Root::Machine, GRAPHICS_DRIVERS, "Other", number())));
        assert!(!is_allowed_machine_value(&change(Root::Machine, GRAPHICS_DRIVERS, "HwSchMode", Some(Value::text("x")))));
        assert!(!is_allowed_machine_value(&change(Root::User, GRAPHICS_DRIVERS, "HwSchMode", number())));
        assert!(!is_allowed_machine_value(&change(Root::Machine, r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run", "x", number())));
    }
}
