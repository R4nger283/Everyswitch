//! Most settings of Windows are values in the registry.

use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify};
use windows::Win32::UI::WindowsAndMessaging::{HWND_BROADCAST, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_SETTINGCHANGE};
use windows::core::{PCWSTR, w};

use super::{Row, Tweak};
use crate::input::{self, Switch};
use crate::operation::{Action, Own, RegistryChange};
use crate::registry::{Key, Root, Value};
use crate::{power, t, win};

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
    const ALLOWED: &[(&str, &str)] = &[
        (GRAPHICS_DRIVERS, "HwSchMode"),
        (SESSION_POWER, "HiberbootEnabled"),
        (WIDGETS, "AllowNewsAndInterests"),
        (EDGE, "StartupBoostEnabled"),
        (EDGE, "BackgroundModeEnabled"),
        (DIAGNOSTICS, "AllowTelemetry"),
        (DIAGNOSTICS_POLICY, "AllowTelemetry"),
    ];
    ALLOWED.iter().any(|(path, name)| {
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

/// What Windows shows, installs and advertises for Microsoft and others.
const CONTENT: &str = r"Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager";

const PROFILE: &str = r"Software\Microsoft\Windows\CurrentVersion\UserProfileEngagement";

const SEARCH_BOX: &str = r"Software\Microsoft\Windows\CurrentVersion\SearchSettings";

const TAILORED: &str = r"Software\Microsoft\Windows\CurrentVersion\Privacy";

const TYPING: &str = r"Software\Microsoft\Input\TIPC";

const SPEECH: &str = r"Software\Microsoft\Speech_OneCore\Settings\OnlineSpeechPrivacy";

const FEEDBACK: &str = r"Software\Microsoft\Siuf\Rules";

/// The button on the taskbar has a value of its own, but Windows no longer lets other programs write it.
const WIDGETS: &str = r"SOFTWARE\Policies\Microsoft\Dsh";

const EDGE: &str = r"SOFTWARE\Policies\Microsoft\Edge";

/// Where the settings of Windows keep the level.
const DIAGNOSTICS: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\DataCollection";

const DIAGNOSTICS_POLICY: &str = r"SOFTWARE\Policies\Microsoft\Windows\DataCollection";

/// One of several numbers that belong together: where it is, what it is when off, and what it is when on. Without a
/// number for on it goes away.
type Part = (&'static str, &'static str, u32, Option<u32>);

/// The levels of diagnostic data.
const REQUIRED: u32 = 1;
const OPTIONAL: u32 = 3;

/// Where a setting is kept and what its values are.
pub enum Kept {
    /// A number in the registry: what off and on are (or each option), and what a missing value means.
    Number {
        root: Root,
        path: &'static str,
        name: &'static str,
        values: &'static [u32],
        default: u32,
        announce: Announcement,
    },
    /// Off means that every part has its number for off. Anything else is on.
    Together {
        root: Root,
        parts: &'static [Part],
    },
    /// How much Windows tells Microsoft about the use of this computer. What it needs for updates it always sends.
    Diagnostics,
    Switch(Switch),
    /// An empty text turns the new menu off; without it Windows uses the new one.
    ClassicMenu,
    /// Two values that have to agree.
    GameRecording,
    /// "Allow" or "Deny" for Store apps and for all others.
    Consent(&'static str),
}

impl Kept {
    fn tells(self, announcement: Announcement) -> Self {
        match self {
            Self::Number { root, path, name, values, default, .. } => {
                Self::Number { root, path, name, values, default, announce: announcement }
            }
            other => other,
        }
    }

    pub fn needs_admin(&self) -> bool {
        matches!(
            self,
            Self::Number { root: Root::Machine, .. } | Self::Together { root: Root::Machine, .. } | Self::Diagnostics
        )
    }

    /// How many values there are, if the number isn't always two.
    #[cfg(test)]
    pub fn count(&self) -> Option<usize> {
        match self {
            Self::Number { values, .. } => Some(values.len()),
            _ => None,
        }
    }

    pub fn read(&self) -> Option<u32> {
        match self {
            Self::Number { root, path, name, values, default, .. } => {
                let value = Key::open(*root, path).and_then(|key| key.dword(name)).unwrap_or(*default);
                Some(values.iter().position(|v| *v == value).unwrap_or(0) as u32)
            }
            Self::Together { root, parts } => {
                let is_on = |(path, name, off, _): &Part| {
                    Key::open(*root, path).and_then(|key| key.dword(name)).is_none_or(|value| value > *off)
                };
                Some(u32::from(parts.iter().any(is_on)))
            }
            Self::Diagnostics => {
                let level = |path| Key::open(Root::Machine, path).and_then(|key| key.dword("AllowTelemetry"));
                let level = level(DIAGNOSTICS_POLICY).or_else(|| level(DIAGNOSTICS));
                Some(u32::from(level.is_some_and(|level| level > REQUIRED)))
            }
            Self::Switch(switch) => input::switch(*switch).ok().map(u32::from),
            Self::ClassicMenu => {
                let text = Key::open(Root::User, CLASSIC_MENU).and_then(|key| key.text(""));
                Some(u32::from(text.is_some_and(|text| text.is_empty())))
            }
            Self::GameRecording => {
                let on = |path, name| Key::open(Root::User, path).and_then(|key| key.dword(name)) != Some(0);
                Some(u32::from(on(GAME_CONFIG, "GameDVR_Enabled") && on(GAME_CAPTURE, "AppCaptureEnabled")))
            }
            Self::Consent(what) => {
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
        let change =
            |root, path: &str, name: &str, value| RegistryChange { root, path: path.into(), name: name.into(), value };
        let user = |path: &str, name: &str, value| change(Root::User, path, name, value);
        let values = match self {
            Self::Number { root, path, name, values, .. } => {
                let number = values.get(value as usize).or(values.last()).copied().unwrap_or_default();
                vec![change(*root, path, name, Some(Value::dword(number)))]
            }
            Self::Together { root, parts } => {
                let number = |(path, name, off, when_on): &Part| {
                    change(*root, path, name, if on { *when_on } else { Some(*off) }.map(Value::dword))
                };
                parts.iter().map(number).collect()
            }
            Self::Diagnostics => vec![
                // A policy would win over the settings, and they would say that an organization manages this computer.
                change(Root::Machine, DIAGNOSTICS_POLICY, "AllowTelemetry", None),
                change(
                    Root::Machine,
                    DIAGNOSTICS,
                    "AllowTelemetry",
                    Some(Value::dword(if on { OPTIONAL } else { REQUIRED })),
                ),
            ],
            Self::Switch(name) => return Action::Own(Own::Switch { name: *name, enabled: on }),
            Self::ClassicMenu => vec![user(CLASSIC_MENU, "", on.then(|| Value::text("")))],
            Self::GameRecording => vec![
                user(GAME_CAPTURE, "AppCaptureEnabled", Some(Value::dword(value))),
                user(GAME_CONFIG, "GameDVR_Enabled", Some(Value::dword(value))),
            ],
            Self::Consent(what) => {
                let text = Value::text(if on { "Allow" } else { "Deny" });
                vec![
                    user(&format!(r"{CONSENT}\{what}"), "Value", Some(text.clone())),
                    user(&format!(r"{CONSENT}\{what}\NonPackaged"), "Value", Some(text)),
                ]
            }
        };
        let announce = if let Self::Number { announce, .. } = self { *announce } else { Announcement::Nobody };
        Action::Own(Own::Registry { values, announce })
    }
}

/// A number of the user, given as `[off, on]` or one value for each option.
fn number(path: &'static str, name: &'static str, values: &'static [u32], default: u32) -> Kept {
    Kept::Number { root: Root::User, path, name, values, default, announce: Announcement::Nobody }
}

fn machine_number(path: &'static str, name: &'static str, values: &'static [u32], default: u32) -> Kept {
    Kept::Number { root: Root::Machine, path, name, values, default, announce: Announcement::Nobody }
}

fn several(parts: &'static [Part]) -> Kept {
    Kept::Together { root: Root::User, parts }
}

pub fn all() -> Vec<Tweak> {
    use Announcement::{Explorer, Theme};
    let (look, taskbar, explorer) = (t!("Appearance"), t!("Taskbar and Start"), t!("File Explorer"));
    let (games, input, notices) = (t!("Games"), t!("Mouse and keyboard"), t!("Notifications and clipboard"));
    let (privacy, startup) = (t!("Privacy"), t!("Startup and shutdown"));
    let new = Tweak::new;
    vec![
        new("darkApps", &look, t!("Dark theme in apps"), number(PERSONALIZE, "AppsUseLightTheme", &[1, 0], 1).tells(Theme)),
        new(
            "darkSystem",
            &look,
            t!("Dark theme on the taskbar and Start"),
            number(PERSONALIZE, "SystemUsesLightTheme", &[1, 0], 1).tells(Theme),
        ),
        new(
            "transparency",
            &look,
            t!("Transparency effects"),
            number(PERSONALIZE, "EnableTransparency", &[0, 1], 1).tells(Theme),
        )
        .about(t!("The graphics card does a little less work when off")),
        new("animations", &look, t!("Animations"), Kept::Switch(Switch::Animations))
            .about(t!("Window opening and transition effects")),
        new("taskbarAlignment", &taskbar, t!("Icon position"), number(ADVANCED, "TaskbarAl", &[0, 1], 1))
            .options([t!("Left"), t!("Center")]),
        new("searchButton", &taskbar, t!("Search button"), number(SEARCH, "SearchboxTaskbarMode", &[0, 1, 2, 3], 2))
            .options([t!("Hidden"), t!("Icon"), t!("Box"), t!("Icon and label")]),
        new("taskView", &taskbar, t!("Task view button"), number(ADVANCED, "ShowTaskViewButton", &[0, 1], 1)),
        new("clockSeconds", &taskbar, t!("Seconds on the clock"), number(ADVANCED, "ShowSecondsInSystemClock", &[0, 1], 0)),
        new("endTask", &taskbar, t!("\"End task\" on right-click"), number(END_TASK, "TaskbarEndTask", &[0, 1], 0))
            .about(t!("Ends a stuck program from the taskbar")),
        new("taskbarAutoHide", &taskbar, t!("Hide the taskbar automatically"), Kept::Switch(Switch::TaskbarAutoHide)),
        new(
            "fileExtensions",
            &explorer,
            t!("Show file extensions"),
            number(ADVANCED, "HideFileExt", &[1, 0], 1).tells(Explorer),
        )
        .about(t!("Like .txt and .exe")),
        new("hiddenFiles", &explorer, t!("Show hidden files"), number(ADVANCED, "Hidden", &[2, 1], 2).tells(Explorer)),
        new("explorerStart", &explorer, t!("Open to"), number(ADVANCED, "LaunchTo", &[2, 1], 2))
            .options([t!("Home"), t!("This PC")]),
        Tweak {
            needs_explorer_restart: true,
            ..new("classicMenu", &explorer, t!("Classic right-click menu"), Kept::ClassicMenu)
                .about(t!("The whole menu without \"Show more options\""))
        },
        new("gameMode", &games, t!("Game Mode"), number(GAME_BAR, "AutoGameModeEnabled", &[0, 1], 1))
            .about(t!("Windows holds back updates and notifications during a game")),
        new("gameRecording", &games, t!("Background game recording"), Kept::GameRecording)
            .about(t!("Turning it off can give a few more frames")),
        new(
            "gpuScheduling",
            &games,
            t!("Hardware-accelerated GPU scheduling"),
            machine_number(GRAPHICS_DRIVERS, "HwSchMode", &[1, 2], 1),
        )
        .about(t!("Lowers latency in some games; frame generation (DLSS FG) needs it")),
        new("mouseAcceleration", &input, t!("Mouse acceleration"), Kept::Switch(Switch::MouseAcceleration))
            .about(t!("When off, the pointer follows your hand one to one; shooter players keep it off")),
        new("stickyKeys", &input, t!("Sticky Keys on five Shift presses"), Kept::Switch(Switch::StickyKeys))
            .about(t!("This is the warning that pops up during games")),
        new("notifications", &notices, t!("Notifications"), number(NOTIFICATIONS, "ToastEnabled", &[0, 1], 1)),
        new("clipboardHistory", &notices, t!("Clipboard history"), number(CLIPBOARD, "EnableClipboardHistory", &[0, 1], 0))
            .about(t!("Win + V shows what you copied last")),
        new("camera", &privacy, t!("Let apps use the camera"), Kept::Consent("webcam")),
        new("microphone", &privacy, t!("Let apps use the microphone"), Kept::Consent("microphone")),
        new("fastStartup", &startup, t!("Fast startup"), machine_number(SESSION_POWER, "HiberbootEnabled", &[0, 1], 1))
            .about(t!("Saves the kernel to disk on shutdown; starting is faster, but it isn't a full shutdown")),
    ]
    .into_iter()
    .chain(bloat())
    .collect()
}

/// What Windows does for its maker and not for the one who sits in front of it.
fn bloat() -> Vec<Tweak> {
    let (ads, background, usage) = (t!("Ads and suggestions"), t!("In the background"), t!("Usage data"));
    let new = |id, group: &str, name, kept| Tweak { bloat: true, ..Tweak::new(id, group, name, kept) };
    vec![
        new("startSuggestions", &ads, t!("Suggestions in Start"), number(ADVANCED, "Start_IrisRecommendations", &[0, 1], 1))
            .about(t!("Tips, websites and new apps among your own")),
        new(
            "accountReminders",
            &ads,
            t!("Account reminders in Start"),
            number(ADVANCED, "Start_AccountNotifications", &[0, 1], 1),
        )
        .about(t!("Asks you to sign in to Microsoft or to back up your files")),
        new("webSearch", &ads, t!("Web results in the search"), number(SEARCH, "BingSearchEnabled", &[0, 1], 1))
            .about(t!("Without them, Start only finds what is on this computer")),
        new(
            "searchHighlights",
            &ads,
            t!("Pictures and news in the search"),
            number(SEARCH_BOX, "IsDynamicSearchBoxEnabled", &[0, 1], 1),
        ),
        new(
            "sponsoredApps",
            &ads,
            t!("Apps that install themselves"),
            several(&[
                (CONTENT, "SilentInstalledAppsEnabled", 0, Some(1)),
                (CONTENT, "PreInstalledAppsEnabled", 0, Some(1)),
                (CONTENT, "OemPreInstalledAppsEnabled", 0, Some(1)),
            ]),
        )
        .about(t!("Windows may add sponsored apps without asking")),
        new(
            "settingsSuggestions",
            &ads,
            t!("Suggestions in the settings of Windows"),
            several(&[
                (CONTENT, "SubscribedContent-338393Enabled", 0, Some(1)),
                (CONTENT, "SubscribedContent-353694Enabled", 0, Some(1)),
                (CONTENT, "SubscribedContent-353696Enabled", 0, Some(1)),
            ]),
        ),
        new(
            "lockScreenTips",
            &ads,
            t!("Tips and ads on the lock screen"),
            several(&[
                (CONTENT, "SubscribedContent-338387Enabled", 0, Some(1)),
                (CONTENT, "RotatingLockScreenOverlayEnabled", 0, Some(1)),
            ]),
        )
        .about(t!("The pictures stay")),
        new(
            "windowsTips",
            &ads,
            t!("Tips about Windows"),
            several(&[
                (CONTENT, "SubscribedContent-338389Enabled", 0, Some(1)),
                (CONTENT, "SoftLandingEnabled", 0, Some(1)),
            ]),
        )
        .about(t!("Notifications about what else Windows can do")),
        new(
            "welcomePage",
            &ads,
            t!("Welcome page after updates"),
            several(&[(CONTENT, "SubscribedContent-310093Enabled", 0, Some(1))]),
        ),
        new(
            "finishSetup",
            &ads,
            t!("\"Finish setting up this device\""),
            number(PROFILE, "ScoobeSystemSettingEnabled", &[0, 1], 1),
        )
        .about(t!("Offers OneDrive and Microsoft 365 after signing in")),
        new("explorerAds", &ads, t!("Ads in File Explorer"), number(ADVANCED, "ShowSyncProviderNotifications", &[0, 1], 1))
            .about(t!("Mostly for OneDrive")),
        new(
            "widgets",
            &background,
            t!("Widgets"),
            Kept::Together { root: Root::Machine, parts: &[(WIDGETS, "AllowNewsAndInterests", 0, None)] },
        )
        .about(t!("News and weather on the taskbar; they keep a small browser running")),
        new(
            "edgeBackground",
            &background,
            t!("Edge in the background"),
            Kept::Together {
                root: Root::Machine,
                parts: &[(EDGE, "StartupBoostEnabled", 0, None), (EDGE, "BackgroundModeEnabled", 0, None)],
            },
        )
        .about(t!("Starts with Windows and stays when you close it; when off, Edge says an organization manages it")),
        new("optionalDiagnostics", &usage, t!("Optional diagnostic data"), Kept::Diagnostics)
            .about(t!("Which websites and apps you use; what Windows needs for updates it always sends")),
        new(
            "personalAds",
            &usage,
            t!("Personal tips and ads"),
            number(TAILORED, "TailoredExperiencesWithDiagnosticDataEnabled", &[0, 1], 1),
        )
        .about(t!("Made from the diagnostic data of this computer")),
        new("advertisingId", &usage, t!("Advertising ID"), number(ADVERTISING, "Enabled", &[0, 1], 1))
            .about(t!("Lets apps recognize you for ads")),
        new("typingData", &usage, t!("Samples of what you write"), number(TYPING, "Enabled", &[0, 1], 1))
            .about(t!("Microsoft improves its typing suggestions with them")),
        new("onlineSpeech", &usage, t!("Online speech recognition"), number(SPEECH, "HasAccepted", &[0, 1], 0))
            .about(t!("Sends your voice to Microsoft; dictating with Win + H needs it")),
        new("appLaunches", &usage, t!("Remember which apps you open"), number(ADVANCED, "Start_TrackProgs", &[0, 1], 1))
            .about(t!("Start and the search show those first")),
        new("feedback", &usage, t!("Questions about Windows"), several(&[(FEEDBACK, "NumberOfSIUFInPeriod", 0, None)]))
            .about(t!("Now and then Windows asks what you think of it")),
    ]
}

/// Leaves out what does nothing on this computer.
pub fn is_offered(row: &Row) -> bool {
    match row.id {
        // It is a part of hibernation.
        "fastStartup" => power::can_hibernate(),
        "edgeBackground" => win::has_edge(),
        "taskbarAlignment" | "endTask" | "classicMenu" | "startSuggestions" | "accountReminders" | "widgets" => win::is_11(),
        _ => true,
    }
}

/// Both halves of the dark theme.
pub fn dark_theme(on: bool) -> Vec<Action> {
    let halves = all().into_iter().filter(|tweak| tweak.id == "darkApps" || tweak.id == "darkSystem");
    halves.map(|tweak| tweak.action(u32::from(on))).collect()
}

pub fn is_dark() -> bool {
    Key::open(Root::User, PERSONALIZE).and_then(|key| key.dword("AppsUseLightTheme")) == Some(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_helper_refuses_other_places() {
        let change =
            |root, path: &str, name: &str, value| RegistryChange { root, path: path.into(), name: name.into(), value };
        let number = || Some(Value::dword(1));
        assert!(is_allowed_machine_value(&change(Root::Machine, GRAPHICS_DRIVERS, "HwSchMode", number())));
        assert!(is_allowed_machine_value(&change(Root::Machine, GRAPHICS_DRIVERS, "HwSchMode", None)));
        assert!(!is_allowed_machine_value(&change(Root::Machine, GRAPHICS_DRIVERS, "Other", number())));
        assert!(!is_allowed_machine_value(&change(Root::Machine, GRAPHICS_DRIVERS, "HwSchMode", Some(Value::text("x")))));
        assert!(!is_allowed_machine_value(&change(Root::User, GRAPHICS_DRIVERS, "HwSchMode", number())));
        assert!(!is_allowed_machine_value(&change(
            Root::Machine,
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run",
            "x",
            number()
        )));
    }
}
