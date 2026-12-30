//! The box at the top of the window: understands "volume 30", "45 dk sonra kapat" or just "chrome".

mod request;
mod words;

use std::cmp::Reverse;

use serde::{Deserialize, Serialize};

use crate::audio::{MASTER, MICROPHONE};
use crate::display::Control;
use crate::error::INVALID;
use crate::media::Button;
use crate::operation::{self, Action};
use crate::power::PowerAction;
use crate::processes::Kind;
use crate::{Error, Result, apps, audio, display, media, power, processes, scenes, system_pages, t, text, time, tweaks};
use request::{Request, Time, Verb};
use words::Meaning;

pub use words::more;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Command {
    Level {
        fader: String,
        level: f32,
    },
    Mute {
        fader: String,
        muted: bool,
    },
    Brightness {
        percent: u32,
    },
    Power {
        action: PowerAction,
    },
    Schedule {
        action: PowerAction,
        seconds: u64,
    },
    CancelSchedule,
    ScreenOff,
    Media {
        button: Button,
    },
    OpenApp {
        id: String,
    },
    CloseProgram {
        id: String,
    },
    Tweak {
        id: String,
        value: u32,
    },
    SystemPage {
        target: String,
    },
    Plan {
        id: String,
    },
    Scene {
        name: String,
    },
    /// A page of Everyswitch. The window goes there itself.
    Page {
        page: String,
    },
}

/// One line below the box.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Suggestion {
    pub title: String,
    /// What kind of thing it is, or what will happen.
    pub detail: String,
    /// Where its icon comes from, for programs.
    pub icon: Option<String>,
    pub command: Command,
}

/// A page of the window.
#[derive(Clone, Debug, Deserialize)]
pub struct Page {
    pub id: String,
    pub name: String,
}

/// Something that can be found by its name.
#[derive(Clone, Debug)]
struct Entry {
    name: Vec<String>,
    keywords: Vec<String>,
    kind: EntryKind,
    suggestion: Suggestion,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EntryKind {
    Program,
    App,
    /// The value a switch has now.
    Switch(u32),
    Other,
}

/// What can be found on this computer right now.
#[derive(Default)]
pub struct Context {
    entries: Vec<Entry>,
    /// Id and name of the faders of programs.
    faders: Vec<(String, String)>,
}

impl Context {
    /// Takes about a second the first time, because of the Start menu.
    pub fn gather(pages: &[Page]) -> Self {
        let mut context = Self::default();
        for page in pages {
            context.add(&page.name, EntryKind::Other, t!("Page"), Command::Page { page: page.id.clone() });
        }
        for program in processes::programs().unwrap_or_default().into_iter().filter(|p| p.kind == Kind::Window) {
            let title = t!("Close {0}", program.name);
            let command = Command::CloseProgram { id: program.id };
            context.add_titled(&program.name, title, "", EntryKind::Program, t!("Running program"), command);
            context.icon(program.path);
        }
        // This program is open already.
        for app in apps::list().unwrap_or_default().into_iter().filter(|app| app.name != "Everyswitch") {
            let title = t!("Open {0}", app.name);
            context.add_titled(
                &app.name,
                title,
                &app.keywords,
                EntryKind::App,
                t!("Program"),
                Command::OpenApp { id: app.id },
            );
            context.icon(Some(app.icon));
        }
        for row in tweaks::rows().into_iter().filter(|row| row.options.is_empty()) {
            let now = row.value.unwrap_or(0);
            let detail = if now == 0 { t!("Setting, off now") } else { t!("Setting, on now") };
            let command = Command::Tweak { id: row.id.to_owned(), value: 1 - now.min(1) };
            context.add(&row.name, EntryKind::Switch(now), detail, command);
        }
        for page in system_pages::all() {
            let command = Command::SystemPage { target: page.target };
            context.add_titled(
                &page.name,
                page.name.clone(),
                &page.keywords,
                EntryKind::Other,
                t!("In the settings of the system"),
                command,
            );
        }
        for plan in power::plans().unwrap_or_default() {
            let keywords = more(&t!("Power plan"));
            context.add_titled(
                &plan.name,
                plan.name.clone(),
                &keywords,
                EntryKind::Other,
                t!("Power plan"),
                Command::Plan { id: plan.id },
            );
        }
        for scene in scenes::summaries() {
            let command = Command::Scene { name: scene.name.clone() };
            let keywords = more(&t!("Scenes"));
            context.add_titled(
                &scene.name,
                scene.name.clone(),
                &keywords,
                EntryKind::Other,
                t!("Scene: {0}", scene.text),
                command,
            );
        }
        let own = [MASTER, MICROPHONE];
        let faders = audio::read().map(|state| state.faders).unwrap_or_default();
        context.faders = faders.into_iter().filter(|f| !own.contains(&f.id.as_str())).map(|f| (f.id, f.name)).collect();
        context
    }

    /// Something with a name of ours, for which there are more words.
    fn add(&mut self, name: &str, kind: EntryKind, detail: String, command: Command) {
        self.add_titled(name, name.to_owned(), &more(name), kind, detail, command);
    }

    fn add_titled(&mut self, name: &str, title: String, keywords: &str, kind: EntryKind, detail: String, command: Command) {
        let suggestion = Suggestion { title, detail, icon: None, command };
        self.entries.push(Entry { name: words::split(name), keywords: words::split(keywords), kind, suggestion });
    }

    fn icon(&mut self, icon: Option<String>) {
        if let Some(entry) = self.entries.last_mut() {
            entry.suggestion.icon = icon;
        }
    }

    /// The best matches first.
    pub fn suggest(&self, input: &str) -> Vec<Suggestion> {
        self.suggest_at(input, time::second_of_the_day())
    }

    fn suggest_at(&self, input: &str, now: u64) -> Vec<Suggestion> {
        const MOST: usize = 8;
        let request = Request::read(input, now);
        let mut found = self.sound(&request);
        found.extend(simple(&request));
        found.extend(self.named(&request));
        let mut unique: Vec<Suggestion> = Vec::new();
        for suggestion in found {
            if !unique.iter().any(|other| other.command == suggestion.command) {
                unique.push(suggestion);
            }
        }
        unique.truncate(MOST);
        unique
    }

    /// Volumes: of everything, of the microphone or of one program.
    fn sound(&self, request: &Request) -> Vec<Suggestion> {
        const ABOUT_SOUND: &[Meaning] = &[Meaning::Volume, Meaning::Mute, Meaning::Unmute, Meaning::Microphone];
        const VERBS: &[Meaning] = &[Meaning::On, Meaning::Off];
        let is_about_sound = request.tokens.iter().any(|token| token.is_any(ABOUT_SOUND));
        let rest: Vec<&String> =
            request.tokens.iter().filter(|t| !t.is_any(ABOUT_SOUND) && !t.is_any(VERBS)).flat_map(|t| &t.words).collect();
        let program = |(_, name): &&(String, String)| {
            let name = words::split(name);
            !rest.is_empty() && rest.iter().all(|word| name.iter().any(|n| closeness(word, n) > 0))
        };
        let (fader, name) = match self.faders.iter().find(program) {
            Some((id, name)) if is_about_sound || request.number.is_some() => (id.as_str(), name.clone()),
            _ if !rest.is_empty() || !is_about_sound => return Vec::new(),
            _ if request.has(Meaning::Microphone) => (MICROPHONE, t!("Microphone")),
            _ => (MASTER, t!("Volume")),
        };
        if let Some(percent) = request.number.filter(|n| *n <= 100.0) {
            let command = Command::Level { fader: fader.to_owned(), level: percent as f32 / 100.0 };
            return vec![plain(format!("{name}: {percent}"), t!("Sound"), command)];
        }
        let mute = |muted: bool| {
            let title = if muted { t!("Mute: {0}", name) } else { t!("Unmute: {0}", name) };
            plain(title, t!("Sound"), Command::Mute { fader: fader.to_owned(), muted })
        };
        match request.verb() {
            _ if request.has(Meaning::Unmute) => vec![mute(false)],
            Some(Verb::On) => vec![mute(false)],
            Some(Verb::Off) => vec![mute(true)],
            None => vec![mute(true), mute(false)],
        }
    }

    /// Whatever has a name that fits.
    fn named(&self, request: &Request) -> Vec<Suggestion> {
        let words = request.words();
        if words.is_empty() || request.time.is_some() {
            return Vec::new();
        }
        let mut found: Vec<(u32, usize, Suggestion)> = Vec::new();
        for (place, entry) in self.entries.iter().enumerate() {
            let best = |word: &String, list: &[String]| list.iter().map(|w| closeness(word, w)).max().unwrap_or(0);
            // A word of the name itself counts more than one of the additional words.
            let scores = words.iter().map(|word| best(word, &entry.name).max(best(word, &entry.keywords).saturating_sub(1)));
            let (lowest, sum) = scores.fold((u32::MAX, 0), |(lowest, sum), score| (lowest.min(score), sum + score));
            if lowest == 0 {
                continue;
            }
            let mut suggestion = entry.suggestion.clone();
            // The verb decides between opening and closing the same program, or gives a switch its direction.
            let fits = match (entry.kind, request.verb()) {
                (EntryKind::Program, Some(Verb::Off)) | (EntryKind::App, Some(Verb::On)) => 40,
                (EntryKind::Program, Some(Verb::On)) | (EntryKind::App, Some(Verb::Off)) => continue,
                (EntryKind::Switch(now), Some(verb)) => {
                    let wanted = u32::from(verb == Verb::On);
                    if let Command::Tweak { value, .. } = &mut suggestion.command {
                        *value = wanted;
                    }
                    if now == wanted { 10 } else { 30 }
                }
                (EntryKind::Other, Some(Verb::Off)) => continue,
                (EntryKind::App, None) => 5,
                _ => 0,
            };
            if let (EntryKind::Switch(_), Command::Tweak { id, value }) = (entry.kind, &suggestion.command) {
                suggestion.title = tweaks::find(id).map_or(suggestion.title, |tweak| tweak.title(*value));
            }
            // "disk" means the page of that name, not "Disk Management"; among the others the shorter name wins.
            let whole_name = if words.iter().copied().eq(&entry.name) { 20 } else { 0 };
            let score = sum * 10 / words.len() as u32 + fits + whole_name + 9 - (entry.name.len() as u32).min(9);
            found.push((score, place, suggestion));
        }
        found.sort_by_key(|(score, place, _)| (Reverse(*score), *place));
        found.into_iter().map(|(_, _, suggestion)| suggestion).collect()
    }
}

fn plain(title: String, detail: String, command: Command) -> Suggestion {
    Suggestion { title, detail, icon: None, command }
}

/// How well a typed word fits a word of a name: 0 is not at all.
fn closeness(typed: &str, word: &str) -> u32 {
    let (typed_letters, letters) = (words::letters(typed), words::letters(word));
    if typed == word {
        10
    } else if word.starts_with(typed) {
        if typed_letters >= 3 { 8 } else { 6 }
    } else if letters >= 3 && typed.starts_with(word) && typed_letters - letters <= 5 {
        // Some languages put endings on every word: "discordu", "servisleri".
        7
    } else if typed_letters >= 4 && word.contains(typed) {
        4
    } else {
        0
    }
}

// ---- power, brightness, music --------------------------------------------------------------

fn simple(request: &Request) -> Vec<Suggestion> {
    let mut found = Vec::new();
    if let Some(percent) = request.number.filter(|n| *n <= 100.0 && request.has(Meaning::Brightness)) {
        let command = Command::Brightness { percent: percent.round() as u32 };
        found.push(plain(t!("Brightness: {0}", percent), t!("Monitor"), command));
    }
    if request.has(Meaning::Cancel) {
        found.push(plain(t!("Cancel the timer"), t!("Power"), Command::CancelSchedule));
    }
    if request.verb() == Some(Verb::Off) && request.has(Meaning::Screen) && request.is_only(&[Meaning::Off, Meaning::Screen])
    {
        found.push(plain(t!("Turn off the screen"), t!("Moving the mouse brings it back"), Command::ScreenOff));
    }
    let buttons = [
        (Meaning::Play, Button::PlayPause, t!("Play or pause")),
        (Meaning::Next, Button::Next, t!("Next track")),
        (Meaning::Previous, Button::Previous, t!("Previous track")),
    ];
    for (meaning, button, title) in buttons {
        if request.has(meaning) && request.is_only(&[meaning, Meaning::Song]) {
            found.push(plain(title, t!("Music"), Command::Media { button }));
        }
    }
    found.extend(power_action(request));
    found
}

fn power_action(request: &Request) -> Option<Suggestion> {
    const ACTIONS: [(Meaning, PowerAction); 6] = [
        (Meaning::Restart, PowerAction::Restart),
        (Meaning::SignOut, PowerAction::SignOut),
        (Meaning::Sleep, PowerAction::Sleep),
        (Meaning::Hibernate, PowerAction::Hibernate),
        (Meaning::Lock, PowerAction::Lock),
        (Meaning::ShutDown, PowerAction::ShutDown),
    ];
    let is_meant = |meaning| request.has(meaning) && request.is_only(&[meaning, Meaning::Computer, Meaning::On]);
    let is_off = || {
        (request.has(Meaning::Computer) || request.time.is_some())
            && request.has(Meaning::Off)
            && request.is_only(&[Meaning::Off, Meaning::Computer])
    };
    let action = ACTIONS
        .iter()
        .find(|(meaning, _)| is_meant(*meaning))
        .map(|(_, action)| *action)
        .or_else(|| is_off().then_some(PowerAction::ShutDown))?;
    let name = action_name(action);
    Some(match request.time {
        Some(Time::In(seconds)) if seconds >= 10 => {
            let title = t!("{0} in {1}", name, text::duration(seconds));
            plain(title, t!("Timer"), Command::Schedule { action, seconds })
        }
        Some(Time::At { seconds, hour, minute }) => {
            let title = t!("{0} at {1}", name, format!("{hour:02}:{minute:02}"));
            plain(title, t!("Timer, in {0}", text::duration(seconds)), Command::Schedule { action, seconds })
        }
        _ => plain(name, t!("Right now"), Command::Power { action }),
    })
}

pub fn action_name(action: PowerAction) -> String {
    match action {
        PowerAction::ShutDown => t!("Shut down"),
        PowerAction::Restart => t!("Restart"),
        PowerAction::Sleep => t!("Sleep"),
        PowerAction::Hibernate => t!("Hibernate"),
        PowerAction::Lock => t!("Lock"),
        PowerAction::SignOut => t!("Sign out"),
    }
}

// ---- doing it ------------------------------------------------------------------------------

/// Does what a suggestion says and tells what happened, if there is something to tell.
pub fn run(command: Command) -> Result<Option<String>> {
    match command {
        Command::Level { fader, level } => audio::set_level(&fader, level)?,
        Command::Mute { fader, muted } => audio::set_muted(&fader, muted)?,
        Command::Brightness { percent } => {
            display::set_control(None, Control::Brightness, percent);
            // The monitors tell what they can do right after that.
            if display::controls().iter().all(|monitor| monitor.brightness.is_none()) {
                return Err(Error::new(t!("This screen does not let programs change its brightness.")));
            }
        }
        Command::Power { action } => power::run(action)?,
        Command::Schedule { action, seconds } => {
            power::schedule(action, seconds)?;
        }
        Command::CancelSchedule => {
            let text = if power::cancel()? { t!("The timer is canceled") } else { t!("No timer was running") };
            return Ok(Some(text));
        }
        Command::ScreenOff => display::turn_off()?,
        Command::Media { button } => media::press(button)?,
        Command::OpenApp { id } => apps::open(&id)?,
        Command::CloseProgram { id } => {
            let program = processes::programs()?.into_iter().find(|program| program.id == id);
            let program = program.ok_or_else(|| Error::new(t!("The program is not running any more")))?;
            let pids: Vec<u32> = program.processes.iter().map(|p| p.pid).collect();
            if !processes::close_gently(&pids) {
                return Err(Error::new(t!("{0} has no window to close", program.name)));
            }
        }
        Command::Tweak { id, value } => {
            let tweak = tweaks::find(&id).ok_or_else(|| Error::system(INVALID))?;
            return Ok(Some(operation::run(tweak.title(value), vec![tweak.action(value)])?.title));
        }
        Command::SystemPage { target } => system_pages::open(&target)?,
        Command::Plan { id } => {
            let title = t!("Power plan: {0}", power::plan_name(&id));
            return Ok(Some(operation::run(title, vec![Action::PowerPlan { plan: id }])?.title));
        }
        Command::Scene { name } => return scenes::apply(&name).map(|failed| failure_text(&name, &failed)),
        Command::Page { .. } => {}
    }
    Ok(None)
}

/// What to say after a scene was applied.
pub fn failure_text(scene: &str, failed: &[String]) -> Option<String> {
    Some(if failed.is_empty() {
        t!("Scene applied: {0}", scene)
    } else {
        t!("Scene applied, except: {0}", failed.join(", "))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lang::{self, Language};
    use crate::testing::in_language;

    /// A computer with some programs, whose settings have names in the current language.
    fn context() -> Context {
        let mut context = Context::default();
        let page = |id: &str| Command::Page { page: id.into() };
        context.add(&t!("Disk"), EntryKind::Other, String::new(), page("disk"));
        context.add(&t!("Services"), EntryKind::Other, String::new(), page("services"));
        for name in ["Discord", "Google Chrome"] {
            let close = Command::CloseProgram { id: name.into() };
            context.add_titled(name, format!("Close {name}"), "", EntryKind::Program, String::new(), close);
        }
        for name in ["Discord", "Google Chrome", "Paint", "Disk Cleanup"] {
            context.add_titled(
                name,
                format!("Open {name}"),
                "",
                EntryKind::App,
                String::new(),
                Command::OpenApp { id: name.into() },
            );
        }
        let dark = Command::Tweak { id: "darkApps".into(), value: 0 };
        context.add(
            &if cfg!(windows) { t!("Dark theme in apps") } else { t!("Dark theme") },
            EntryKind::Switch(1),
            String::new(),
            dark,
        );
        let bluetooth = Command::SystemPage { target: "ms-settings:bluetooth".into() };
        context.add(&t!("Bluetooth and devices"), EntryKind::Other, String::new(), bluetooth);
        context.faders = vec![("discord.exe".into(), "Discord".into()), ("chrome.exe".into(), "Google Chrome".into())];
        context
    }

    /// 14:00
    const NOW: u64 = 14 * 3600;

    fn first(input: &str) -> Option<Command> {
        context().suggest_at(input, NOW).into_iter().next().map(|s| s.command)
    }

    #[track_caller]
    fn check(inputs: &[&str], expected: Command) {
        for input in inputs {
            assert_eq!(first(input).as_ref(), Some(&expected), "{}: {input}", lang::current().code());
        }
    }

    fn after(action: PowerAction, minutes: u64) -> Command {
        Command::Schedule { action, seconds: minutes * 60 }
    }

    fn level(fader: &str, level: f32) -> Command {
        Command::Level { fader: fader.into(), level }
    }

    #[test]
    fn sound() {
        let mute = |fader: &str, muted| Command::Mute { fader: fader.into(), muted };
        check(&["volume 30", "Volume 30%", "set volume to 30", "vol30"], level(MASTER, 0.3));
        check(&["mic 80"], level(MICROPHONE, 0.8));
        check(&["discord 40", "discord volume 40", "Discord's volume 40"], level("discord.exe", 0.4));
        check(&["mute"], mute(MASTER, true));
        check(&["unmute"], mute(MASTER, false));
        check(&["mic off"], mute(MICROPHONE, true));
        check(&["mute discord"], mute("discord.exe", true));
        assert_ne!(first("volume 130"), Some(level(MASTER, 1.3)));
        in_language(Language::Turkish, || {
            check(&["ses 30", "sesi 30 yap", "Ses %30", "ses yüzde 30", "volume 30"], level(MASTER, 0.3));
            check(&["mikrofon 80"], level(MICROPHONE, 0.8));
            check(&["discord sesi 40", "Discord'un sesi 40"], level("discord.exe", 0.4));
            check(&["chrome sesini 10 yap"], level("chrome.exe", 0.1));
            check(&["sesi kapat", "sustur", "sessiz"], mute(MASTER, true));
            check(&["sesi aç"], mute(MASTER, false));
            check(&["mikrofonu kapat"], mute(MICROPHONE, true));
            check(&["discord sustur", "discordun sesini kapat"], mute("discord.exe", true));
        });
    }

    #[test]
    fn timers() {
        use PowerAction::{Restart, ShutDown, Sleep};
        check(&["shut down in 45 min", "45min shutdown", "turn off the pc in 45 minutes"], after(ShutDown, 45));
        check(
            &[
                "shut down in 1.5 hours",
                "shut down in one and a half hours",
                "shut down in an hour and a half",
                "1h30 shut down",
            ],
            after(ShutDown, 90),
        );
        check(&["shut down in half an hour"], after(ShutDown, 30));
        check(&["shut down at 23:30", "shutdown at 11:30 pm"], after(ShutDown, 9 * 60 + 30));
        // At two in the afternoon the next five o'clock is at 17:00.
        check(&["shut down at 5", "shut down at 5 pm", "shut down at 5 o'clock"], after(ShutDown, 3 * 60));
        check(&["shut down at 05:00", "shut down at 5 am"], after(ShutDown, 15 * 60));
        check(&["sleep in 2 hours", "2h sleep"], after(Sleep, 120));
        check(&["restart in 10 min"], after(Restart, 10));
        check(&["cancel"], Command::CancelSchedule);
        in_language(Language::Turkish, || {
            check(&["45 dk sonra kapat", "45dk sonra bilgisayarı kapat", "45 dakika sonra kapat"], after(ShutDown, 45));
            check(
                &["1,5 saat sonra kapat", "1.5 saat sonra kapat", "bir buçuk saat sonra kapat", "1 saat 30 dk sonra kapat"],
                after(ShutDown, 90),
            );
            check(&["yarım saat sonra kapat"], after(ShutDown, 30));
            check(&["23:30'da kapat", "saat 23:30 da kapat"], after(ShutDown, 9 * 60 + 30));
            check(&["saat 5'te kapat"], after(ShutDown, 3 * 60));
            check(&["05:00 da kapat", "saat 05:00'te kapat"], after(ShutDown, 15 * 60));
            check(&["2 saat sonra uyut"], after(Sleep, 120));
            check(&["10 dk sonra yeniden başlat"], after(Restart, 10));
            check(&["iptal", "zamanlayıcıyı iptal et"], Command::CancelSchedule);
        });
    }

    #[test]
    fn power() {
        let now = |action| Command::Power { action };
        check(&["shut down", "shutdown", "turn off the computer"], now(PowerAction::ShutDown));
        check(&["restart", "reboot"], now(PowerAction::Restart));
        check(&["sleep"], now(PowerAction::Sleep));
        check(&["lock"], now(PowerAction::Lock));
        check(&["sign out", "log out"], now(PowerAction::SignOut));
        check(&["screen off", "turn off the screen"], Command::ScreenOff);
        check(&["brightness 60"], Command::Brightness { percent: 60 });
        check(&["next", "next track"], Command::Media { button: Button::Next });
        in_language(Language::Turkish, || {
            check(&["kapat", "bilgisayarı kapat", "pc kapat"], now(PowerAction::ShutDown));
            check(&["yeniden başlat", "bilgisayarı yeniden başlat"], now(PowerAction::Restart));
            check(&["uyku", "uyku modu", "uyku moduna al"], now(PowerAction::Sleep));
            check(&["kilitle", "bilgisayarı kilitle"], now(PowerAction::Lock));
            check(&["oturumu kapat"], now(PowerAction::SignOut));
            check(&["ekranı kapat"], Command::ScreenOff);
            check(&["parlaklık 60", "parlaklığı 60 yap"], Command::Brightness { percent: 60 });
            check(&["sonraki şarkı"], Command::Media { button: Button::Next });
        });
    }

    #[test]
    fn names() {
        let open = |id: &str| Command::OpenApp { id: id.into() };
        let close = |id: &str| Command::CloseProgram { id: id.into() };
        let dark = |value| Command::Tweak { id: "darkApps".into(), value };
        let page = |id: &str| Command::Page { page: id.into() };
        check(&["open chrome"], open("Google Chrome"));
        check(&["close discord"], close("Discord"));
        check(&["paint"], open("Paint"));
        check(&["disk", "cache"], page("disk"));
        check(&["bluetooth", "headphones"], Command::SystemPage { target: "ms-settings:bluetooth".into() });
        check(&["dark mode off"], dark(0));
        check(&["dark mode on"], dark(1));
        in_language(Language::Turkish, || {
            check(&["chrome aç", "chrome'u aç", "chrome başlat"], open("Google Chrome"));
            check(&["discord kapat", "discordu kapat", "Discord'u kapat"], close("Discord"));
            check(&["disk", "temizlik", "cache"], page("disk"));
            check(&["servis", "servisleri aç", "services"], page("services"));
            check(&["karanlık temayı kapat", "koyu temayı kapat", "dark mode off"], dark(0));
            check(&["karanlık tema aç"], dark(1));
        });
        assert!(context().suggest_at("", NOW).is_empty());
        assert!(context().suggest_at("qwertyz", NOW).is_empty());
        // Both things that can be done with it.
        let both: Vec<_> = context().suggest_at("discord", NOW).into_iter().map(|s| s.command).collect();
        assert!(both.contains(&open("Discord")) && both.contains(&close("Discord")), "{both:?}");
    }

    /// The window shows these as examples and names, so they have to work.
    #[test]
    fn examples_of_every_language() {
        let mut wrong = Vec::new();
        for &language in Language::ALL {
            in_language(language, || {
                let mut check = |input: &str, expected: Command| {
                    let found = first(input);
                    if found.as_ref() != Some(&expected) {
                        wrong.push(format!("{}: {input} -> {found:?}", language.code()));
                    }
                };
                check(&t!("volume 30"), level(MASTER, 0.3));
                check(&t!("brightness 60"), Command::Brightness { percent: 60 });
                check(&t!("shut down in 45 min"), after(PowerAction::ShutDown, 45));
                check(&t!("dark theme off"), Command::Tweak { id: "darkApps".into(), value: 0 });
                let all = t!("Volume 30, close Chrome, shut down in 45 min…").replace('…', "");
                let [volume, close, shut] = all.split([',', '،', '、', '，']).collect::<Vec<_>>()[..] else {
                    panic!("{}: not three examples: {all}", language.code())
                };
                check(volume, level(MASTER, 0.3));
                check(close, Command::CloseProgram { id: "Google Chrome".into() });
                check(shut, after(PowerAction::ShutDown, 45));
                for action in [
                    PowerAction::ShutDown,
                    PowerAction::Restart,
                    PowerAction::Sleep,
                    PowerAction::Hibernate,
                    PowerAction::Lock,
                    PowerAction::SignOut,
                ] {
                    check(&action_name(action), Command::Power { action });
                }
                check(&t!("Turn off the screen"), Command::ScreenOff);
                check(&t!("Next track"), Command::Media { button: Button::Next });
                check(&t!("Previous track"), Command::Media { button: Button::Previous });
            });
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    /// The way people say it, in the languages that have no test of their own above.
    #[test]
    fn requests_in_other_languages() {
        let mut wrong = Vec::new();
        for (language, volume, half_an_hour, at_night, close, light) in [
            (
                Language::Czech,
                "nastav hlasitost na 30",
                "vypni počítač za půl hodiny",
                "restartuj ve 23:30",
                "zavři Discord",
                "vypni tmavý režim",
            ),
            (
                Language::German,
                "mach die Lautstärke auf 30",
                "fahr den PC in einer halben Stunde herunter",
                "um 23:30 Uhr neu starten",
                "schließ Discord",
                "Dunkelmodus aus",
            ),
            (
                Language::Spanish,
                "pon el volumen a 30",
                "apaga el PC en media hora",
                "reinicia a las 23:30",
                "cierra Discord",
                "desactiva el modo oscuro",
            ),
            (
                Language::French,
                "mets le volume à 30",
                "éteins le PC dans une demi-heure",
                "redémarre à 23h30",
                "ferme Discord",
                "désactive le mode sombre",
            ),
            (
                Language::Italian,
                "metti il volume a 30",
                "spegni il PC tra mezz'ora",
                "riavvia alle 23:30",
                "chiudi Discord",
                "disattiva la modalità scura",
            ),
            (
                Language::Hungarian,
                "legyen a hangerő 30",
                "kapcsold ki a gépet fél óra múlva",
                "indítsd újra 23:30-kor",
                "zárd be a Discordot",
                "kapcsold ki a sötét módot",
            ),
            (
                Language::Dutch,
                "zet het volume op 30",
                "sluit de pc af over een half uur",
                "herstart om 23:30",
                "sluit Discord",
                "zet de donkere modus uit",
            ),
            (
                Language::Polish,
                "ustaw głośność na 30",
                "wyłącz komputer za pół godziny",
                "uruchom ponownie o 23:30",
                "zamknij Discorda",
                "wyłącz tryb ciemny",
            ),
            (
                Language::Portuguese,
                "coloque o volume em 30",
                "desligue o PC em meia hora",
                "reinicie às 23:30",
                "feche o Discord",
                "desative o modo escuro",
            ),
            (
                Language::Romanian,
                "pune volumul la 30",
                "închide calculatorul peste o jumătate de oră",
                "repornește la 23:30",
                "închide Discord",
                "oprește modul întunecat",
            ),
            (
                Language::Swedish,
                "sätt volymen till 30",
                "stäng av datorn om en halvtimme",
                "starta om kl. 23:30",
                "stäng Discord",
                "stäng av mörkt läge",
            ),
            (
                Language::Russian,
                "сделай громкость 30",
                "выключи компьютер через полчаса",
                "перезагрузи в 23:30",
                "закрой Discord",
                "выключи тёмный режим",
            ),
            (
                Language::Ukrainian,
                "зроби гучність 30",
                "вимкни комп'ютер через пів години",
                "перезавантаж о 23:30",
                "закрий Discord",
                "вимкни темний режим",
            ),
            (
                Language::Greek,
                "βάλε την ένταση στο 30",
                "κλείσε τον υπολογιστή σε μισή ώρα",
                "επανεκκίνηση στις 23:30",
                "κλείσε το Discord",
                "απενεργοποίησε τη σκούρα λειτουργία",
            ),
            (
                Language::Arabic,
                "اجعل مستوى الصوت 30",
                "أطفئ الكمبيوتر بعد نصف ساعة",
                "أعد التشغيل الساعة 23:30",
                "أغلق Discord",
                "أوقف الوضع الداكن",
            ),
            (
                Language::Hindi,
                "वॉल्यूम 30 करो",
                "कंप्यूटर आधे घंटे में बंद करो",
                "23:30 बजे रीस्टार्ट करो",
                "Discord बंद करो",
                "डार्क मोड बंद करो",
            ),
            (
                Language::Indonesian,
                "atur volume ke 30",
                "matikan komputer setengah jam lagi",
                "mulai ulang jam 23:30",
                "tutup Discord",
                "matikan mode gelap",
            ),
            (
                Language::Vietnamese,
                "đặt âm lượng 30",
                "tắt máy tính sau nửa tiếng",
                "khởi động lại lúc 23:30",
                "đóng Discord",
                "tắt chế độ tối",
            ),
            (
                Language::Japanese,
                "音量を30にして",
                "30分後にパソコンをシャットダウンして",
                "23:30に再起動して",
                "Discordを閉じて",
                "ダークモードをオフにして",
            ),
            (
                Language::Korean,
                "볼륨을 30으로 해줘",
                "30분 뒤에 컴퓨터 꺼줘",
                "23:30에 다시 시작해줘",
                "Discord 닫아줘",
                "다크 모드 꺼줘",
            ),
            (Language::SimplifiedChinese, "把音量调到30", "半小时后关机", "23:30重启电脑", "关闭Discord", "关闭深色模式"),
            (Language::TraditionalChinese, "把音量調到30", "半小時後關機", "23:30重新開機", "關閉Discord", "關閉深色模式"),
        ] {
            in_language(language, || {
                let open_or_closed = Command::Tweak { id: "darkApps".into(), value: 0 };
                for (input, expected) in [
                    (volume, level(MASTER, 0.3)),
                    (half_an_hour, after(PowerAction::ShutDown, 30)),
                    (at_night, after(PowerAction::Restart, 9 * 60 + 30)),
                    (close, Command::CloseProgram { id: "Discord".into() }),
                    (light, open_or_closed),
                ] {
                    let found = first(input);
                    if found.as_ref() != Some(&expected) {
                        wrong.push(format!("{}: {input} -> {found:?}", language.code()));
                    }
                }
            });
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    #[test]
    fn titles() {
        in_language(Language::Turkish, || {
            let title = |input: &str| context().suggest_at(input, NOW)[0].title.clone();
            assert_eq!(title("23:30 kapat"), "Kapat: 23:30");
            assert_eq!(title("90 dk sonra uyut"), "Uyku: 1 sa 30 dk sonra");
        });
    }
}
