//! The box at the top of the window: understands "ses 30", "shut down in 45 min" or just "chrome".
//!
//! Everything is compared in the form [`text::normalize`] gives it, so "ışık" and "isik" are the same word.

use std::cmp::Reverse;

use serde::{Deserialize, Serialize};
use windows::Win32::System::SystemInformation::GetLocalTime;

use crate::audio::{MASTER, MICROPHONE};
use crate::display::Control;
use crate::media::Button;
use crate::operation::{self, Action};
use crate::power::PowerAction;
use crate::processes::Kind;
use crate::{Error, Result, apps, audio, display, media, power, processes, scenes, t, text, tweaks, windows_pages};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Command {
    Level { fader: String, level: f32 },
    Mute { fader: String, muted: bool },
    Brightness { percent: u32 },
    Power { action: PowerAction },
    Schedule { action: PowerAction, seconds: u64 },
    CancelSchedule,
    ScreenOff,
    Media { button: Button },
    OpenApp { id: String },
    CloseProgram { id: String },
    Tweak { id: String, value: u32 },
    WindowsPage { target: String },
    Plan { id: String },
    Scene { name: String },
    /// A page of Everyswitch. The window goes there itself.
    Page { page: String },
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

/// A page of the window, with more words that find it.
#[derive(Clone, Debug, Deserialize)]
pub struct Page {
    pub id: String,
    pub name: String,
    pub keywords: String,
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

fn words(text: &str) -> Vec<String> {
    // "1,5" is a number and must not fall apart.
    let chars: Vec<char> = text.chars().collect();
    let is_digit = |i: usize| chars.get(i).is_some_and(char::is_ascii_digit);
    let comma_in_number = |i: usize| chars[i] == ',' && i > 0 && is_digit(i - 1) && is_digit(i + 1);
    let text: String = chars.iter().enumerate().map(|(i, c)| if comma_in_number(i) { '.' } else { *c }).collect();
    text::normalize(&text.replace(['%', '-', '_', '/'], " ")).split(' ').filter(|w| !w.is_empty()).map(str::to_owned).collect()
}

impl Context {
    /// Takes about a second the first time, because of the Start menu.
    pub fn gather(pages: &[Page]) -> Self {
        let mut context = Self::default();
        for page in pages {
            let command = Command::Page { page: page.id.clone() };
            context.add(&page.name, &page.keywords, EntryKind::Other, t!("Page"), command);
        }
        for program in processes::programs().unwrap_or_default().into_iter().filter(|p| p.kind == Kind::Window) {
            let title = t!("Close {0}", program.name);
            let command = Command::CloseProgram { id: program.id };
            context.add_titled(&program.name, title, "", EntryKind::Program, t!("Running program"), command);
            context.icon(program.path);
        }
        for app in apps::list().unwrap_or_default() {
            let icon = format!(r"shell:AppsFolder\{}", app.id);
            context.add_titled(&app.name, t!("Open {0}", app.name), "", EntryKind::App, t!("Program"), Command::OpenApp { id: app.id });
            context.icon(Some(icon));
        }
        for row in tweaks::rows().into_iter().filter(|row| row.options.is_empty()) {
            let now = row.value.unwrap_or(0);
            let detail = if now == 0 { t!("Windows setting, off now") } else { t!("Windows setting, on now") };
            let command = Command::Tweak { id: row.id.to_owned(), value: 1 - now.min(1) };
            context.add(&row.name, row.keywords, EntryKind::Switch(now), detail, command);
        }
        for page in windows_pages::all() {
            let command = Command::WindowsPage { target: page.target.to_owned() };
            context.add(&page.name, page.keywords, EntryKind::Other, t!("Opens in Windows"), command);
        }
        for plan in power::plans().unwrap_or_default() {
            context.add(&plan.name, "guc plani power plan", EntryKind::Other, t!("Power plan"), Command::Plan { id: plan.id });
        }
        for scene in scenes::summaries() {
            let command = Command::Scene { name: scene.name.clone() };
            context.add(&scene.name, "sahne scene", EntryKind::Other, t!("Scene: {0}", scene.text), command);
        }
        let own = [MASTER, MICROPHONE];
        let faders = audio::read().map(|state| state.faders).unwrap_or_default();
        context.faders = faders.into_iter().filter(|f| !own.contains(&f.id.as_str())).map(|f| (f.id, f.name)).collect();
        context
    }

    fn add(&mut self, name: &str, keywords: &str, kind: EntryKind, detail: String, command: Command) {
        self.add_titled(name, name.to_owned(), keywords, kind, detail, command);
    }

    fn add_titled(&mut self, name: &str, title: String, keywords: &str, kind: EntryKind, detail: String, command: Command) {
        let suggestion = Suggestion { title, detail, icon: None, command };
        self.entries.push(Entry { name: words(name), keywords: words(keywords), kind, suggestion });
    }

    fn icon(&mut self, icon: Option<String>) {
        if let Some(entry) = self.entries.last_mut() {
            entry.suggestion.icon = icon;
        }
    }

    /// The best matches first.
    pub fn suggest(&self, input: &str) -> Vec<Suggestion> {
        self.suggest_at(input, seconds_of_today())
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
        const SOUND: &[&str] = &["ses", "volume", "vol", "sound"];
        const SILENCE: &[&str] = &["sustur", "sessiz", "mute"];
        const MIC: &[&str] = &["mikrofon", "microphone", "mic"];
        let (about_sound, silence, microphone) = (request.has(SOUND), request.has(SILENCE), request.has(MIC));
        let unmute = request.has(&["unmute"]);
        let rest: Vec<&String> = request.words.iter().filter(|w| ![SOUND, SILENCE, MIC, &["unmute"]].iter().any(|l| is_one_of(w, l))).collect();
        let program = |(_, name): &&(String, String)| {
            let name = words(name);
            !rest.is_empty() && rest.iter().all(|word| name.iter().any(|n| closeness(word, n) > 0))
        };
        let (fader, name) = match self.faders.iter().find(program) {
            Some((id, name)) if about_sound || silence || unmute || request.number.is_some() => (id.as_str(), name.clone()),
            _ if !rest.is_empty() || !(about_sound || silence || unmute || microphone) => return Vec::new(),
            _ if microphone => (MICROPHONE, t!("Microphone")),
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
        match request.verb {
            _ if unmute => vec![mute(false)],
            Some(Verb::On) => vec![mute(false)],
            Some(Verb::Off) => vec![mute(true)],
            None => vec![mute(true), mute(false)],
        }
    }

    /// Whatever has a name that fits.
    fn named(&self, request: &Request) -> Vec<Suggestion> {
        if request.words.is_empty() || request.time.is_some() {
            return Vec::new();
        }
        let mut found: Vec<(u32, usize, Suggestion)> = Vec::new();
        for (place, entry) in self.entries.iter().enumerate() {
            let best = |word: &String, list: &[String]| list.iter().map(|w| closeness(word, w)).max().unwrap_or(0);
            // A word of the name itself counts more than one of the additional words.
            let scores = request.words.iter().map(|word| best(word, &entry.name).max(best(word, &entry.keywords).saturating_sub(1)));
            let (lowest, sum) = scores.fold((u32::MAX, 0), |(lowest, sum), score| (lowest.min(score), sum + score));
            if lowest == 0 {
                continue;
            }
            let mut suggestion = entry.suggestion.clone();
            // The verb decides between opening and closing the same program, or gives a switch its direction.
            let fits = match (entry.kind, request.verb) {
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
            let whole_name = if request.words == entry.name { 20 } else { 0 };
            let score = sum * 10 / request.words.len() as u32 + fits + whole_name + 9 - (entry.name.len() as u32).min(9);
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
    if typed == word {
        10
    } else if word.starts_with(typed) {
        if typed.len() >= 3 { 8 } else { 6 }
    } else if typed.len() > word.len() && word.len() >= 3 && typed.starts_with(word) && typed.len() - word.len() <= 5 {
        // Turkish puts its endings on the word: "discordu", "servisleri".
        7
    } else if typed.len() >= 4 && word.contains(typed) {
        4
    } else {
        0
    }
}

/// Like [`closeness`], but only for the whole word with or without an ending.
fn is_one_of(typed: &str, list: &[&str]) -> bool {
    list.iter().any(|word| typed == *word || (word.len() >= 3 && closeness(typed, word) == 7))
}

// ---- power, brightness, music --------------------------------------------------------------

fn simple(request: &Request) -> Vec<Suggestion> {
    let mut found = Vec::new();
    if let Some(percent) = request.number.filter(|n| *n <= 100.0 && request.has(&["parlaklik", "parlakligi", "brightness"])) {
        let command = Command::Brightness { percent: percent.round() as u32 };
        found.push(plain(t!("Brightness: {0}", percent), t!("Monitor"), command));
    }
    if request.has(&["iptal", "cancel", "vazgec"]) {
        found.push(plain(t!("Cancel the timer"), t!("Power"), Command::CancelSchedule));
    }
    const SCREEN: &[&str] = &["ekran", "monitor", "screen", "display"];
    if request.verb == Some(Verb::Off) && request.has(SCREEN) && request.is_only(SCREEN) {
        found.push(plain(t!("Turn off the screen"), t!("Moving the mouse brings it back"), Command::ScreenOff));
    }
    let buttons: [(&[&str], Button, String); 3] = [
        (&["duraklat", "pause", "play", "oynat", "devam"], Button::PlayPause, t!("Play or pause")),
        (&["sonraki", "next", "skip"], Button::Next, t!("Next track")),
        (&["onceki", "previous", "prev"], Button::Previous, t!("Previous track")),
    ];
    for (names, button, title) in buttons {
        if request.is_only(&[names, &["sarki", "parca", "track", "song", "muzik", "music"]].concat()) && request.has(names) {
            found.push(plain(title, t!("Music"), Command::Media { button }));
        }
    }
    found.extend(power_actions(request));
    found
}

fn power_actions(request: &Request) -> Vec<Suggestion> {
    const COMPUTER: &[&str] = &["bilgisayar", "pc", "computer", "windows", "makine"];
    let has_words = |list: &[&str]| request.has(list) && request.words.iter().all(|w| is_one_of(w, list) || is_one_of(w, COMPUTER));
    let joined = request.all_words.join(" ");
    let action = if has_words(&["yeniden", "restart", "reboot", "baslat"]) && !joined.starts_with("baslat") {
        PowerAction::Restart
    } else if has_words(&["oturum", "sign", "out", "log", "logout"]) && (request.verb.is_some() || request.has(&["out", "logout"])) {
        PowerAction::SignOut
    } else if has_words(&["uyku", "uyut", "uyu", "sleep", "mod", "moduna"]) {
        PowerAction::Sleep
    } else if has_words(&["kilitle", "kilit", "lock"]) {
        PowerAction::Lock
    } else if has_words(&["shut", "shutdown", "down"]) || (request.verb == Some(Verb::Off) && request.is_only(COMPUTER)) {
        PowerAction::ShutDown
    } else {
        return Vec::new();
    };
    let name = action_name(action);
    match request.time {
        Some(Time::In(seconds)) if seconds >= 10 => {
            let title = t!("{0} in {1}", name, text::duration(seconds));
            vec![plain(title, t!("Timer"), Command::Schedule { action, seconds })]
        }
        Some(Time::At { seconds, hour, minute }) => {
            let title = t!("{0} at {1}", name, format!("{hour:02}:{minute:02}"));
            vec![plain(title, t!("Timer, in {0}", text::duration(seconds)), Command::Schedule { action, seconds })]
        }
        _ => vec![plain(name, t!("Right now"), Command::Power { action })],
    }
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

// ---- reading the words ---------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Verb {
    On,
    Off,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Time {
    In(u64),
    At { seconds: u64, hour: u32, minute: u32 },
}

#[derive(Debug, Default)]
struct Request {
    /// What is left without verbs, numbers, times and small words.
    words: Vec<String>,
    all_words: Vec<String>,
    verb: Option<Verb>,
    number: Option<f64>,
    time: Option<Time>,
}

const ON: &[&str] = &["ac", "acik", "baslat", "calistir", "open", "start", "launch", "run", "on", "enable"];
const OFF: &[&str] = &["kapat", "kapali", "kapa", "bitir", "sonlandir", "durdur", "close", "quit", "kill", "end", "stop", "off", "disable", "exit"];
/// Words that say nothing here, among them the Turkish endings that stand alone after an apostrophe.
const NOISE: &[&str] = &[
    "yap", "et", "olsun", "yuzde", "percent", "to", "the", "a", "an", "my", "set", "turn", "make", "go", "sonra", "icinde", "in", "at",
    "after", "u", "i", "yi", "yu", "ya", "ye", "da", "de", "ta", "te", "den", "dan", "ten", "tan", "nin", "nun", "un", "e", "please",
    "lutfen", "simdi", "now",
];

impl Request {
    fn read(input: &str, now: u64) -> Self {
        let all_words = words(input);
        let (time, rest) = read_time(&all_words, now);
        let mut request = Self { time, all_words, ..Self::default() };
        for word in rest {
            if let (None, Ok(number)) = (request.number, word.parse::<f64>()) {
                request.number = Some(number).filter(|n| n.is_finite() && *n >= 0.0);
            } else if ON.contains(&word.as_str()) && word != "baslat" {
                request.verb = Some(Verb::On);
            } else if word == "baslat" {
                // "yeniden başlat" is one thing, "chrome başlat" another.
                if request.words.last().is_some_and(|last| last == "yeniden") { request.words.push(word) } else { request.verb = Some(Verb::On) }
            } else if OFF.contains(&word.as_str()) {
                request.verb = Some(Verb::Off);
            } else if !NOISE.contains(&word.as_str()) {
                request.words.push(word);
            }
        }
        request
    }

    fn has(&self, list: &[&str]) -> bool {
        self.words.iter().any(|word| is_one_of(word, list))
    }

    /// Nothing but these words, or no words at all.
    fn is_only(&self, list: &[&str]) -> bool {
        self.words.iter().all(|word| is_one_of(word, list))
    }
}

/// Finds "45 dk", "1.5 saat", "yarim saat", "23:30" or "saat 5 te" and gives back the other words.
fn read_time(all: &[String], now: u64) -> (Option<Time>, Vec<String>) {
    let unit = |word: &str| match word {
        "sn" | "saniye" | "sec" | "secs" | "second" | "seconds" => Some(1.0),
        "dk" | "dakika" | "min" | "mins" | "minute" | "minutes" => Some(60.0),
        "sa" | "saat" | "h" | "hour" | "hours" => Some(3600.0),
        _ => None,
    };
    let number = |word: &str| match word {
        "yarim" | "half" => Some(0.5),
        "bir" | "one" => Some(1.0),
        _ => word.parse::<f64>().ok().filter(|n| n.is_finite() && *n >= 0.0),
    };
    let (mut rest, mut seconds, mut clock) = (Vec::new(), 0.0, None);
    let mut i = 0;
    while i < all.len() {
        let word = all[i].as_str();
        let next = |by: usize| all.get(i + by).map(String::as_str);
        let digits = word.len() > 1 && word.ends_with(|c: char| c.is_alphabetic()) && word.starts_with(|c: char| c.is_ascii_digit());
        if let Some((hour, minute)) = word.split_once(':').and_then(|(h, m)| Some((h.parse().ok()?, m.parse().ok()?))) {
            clock = Some((hour, minute, word.starts_with('0') || hour > 12));
        } else if let Some(hour) = next(1).filter(|_| word == "saat" || word == "at").and_then(|n| n.parse::<u32>().ok())
            && next(2).and_then(unit).is_none()
        {
            clock = Some((hour, 0, hour > 12));
            i += 1;
        } else if word == "saat" && next(1).is_some_and(|n| n.contains(':')) {
            // "saat 23:30": the time itself comes next.
        } else if let (Some(n), Some("bucuk"), Some(size)) = (number(word), next(1), next(2).and_then(unit)) {
            seconds += (n + 0.5) * size;
            i += 2;
        } else if let (Some(n), Some("an" | "a"), Some(size)) = (number(word), next(1), next(2).and_then(unit)) {
            seconds += n * size;
            i += 2;
        } else if let (Some(n), Some(size)) = (number(word), next(1).and_then(unit)) {
            seconds += n * size;
            i += 1;
        } else if digits && let Some((n, size)) = split_unit(word).and_then(|(n, u)| Some((n.parse::<f64>().ok()?, unit(u)?))) {
            // Written together: "45dk", "2h".
            seconds += n * size;
        } else if let (Some((hour, minute, _)), "pm" | "am") = (clock, word) {
            clock = Some((hour % 12 + if word == "pm" { 12 } else { 0 }, minute, true));
        } else {
            rest.push(all[i].clone());
        }
        i += 1;
    }
    let time = match clock {
        Some((hour, minute, exact)) if hour < 24 && minute < 60 => Some(next_time(hour, minute, exact, now)),
        _ if seconds > 0.0 => Some(Time::In(seconds as u64)),
        _ => None,
    };
    (time, rest)
}

fn split_unit(word: &str) -> Option<(&str, &str)> {
    word.find(|c: char| c.is_alphabetic()).map(|at| word.split_at(at))
}

/// "saat 5" means whichever five o'clock comes next, unless it is written in a way that leaves no doubt.
fn next_time(hour: u32, minute: u32, exact: bool, now: u64) -> Time {
    const DAY: u64 = 24 * 3600;
    let until = |hour: u32| (u64::from(hour) * 3600 + u64::from(minute) * 60 + DAY - now % DAY) % DAY;
    let hour = if exact || until(hour) <= until((hour + 12) % 24) { hour } else { (hour + 12) % 24 };
    let seconds = until(hour);
    // The minute that is running right now means tomorrow.
    Time::At { seconds: if seconds < 10 { seconds + DAY } else { seconds }, hour, minute }
}

fn seconds_of_today() -> u64 {
    let now = unsafe { GetLocalTime() };
    u64::from(now.wHour) * 3600 + u64::from(now.wMinute) * 60 + u64::from(now.wSecond)
}

// ---- doing it ------------------------------------------------------------------------------

/// Does what a suggestion says and tells what happened, if there is something to tell.
pub fn run(command: Command) -> Result<Option<String>> {
    match command {
        Command::Level { fader, level } => audio::set_level(&fader, level)?,
        Command::Mute { fader, muted } => audio::set_muted(&fader, muted)?,
        Command::Brightness { percent } => display::set_control(None, Control::Brightness, percent),
        Command::Power { action } => power::run(action)?,
        Command::Schedule { action, seconds } => {
            power::schedule(action, seconds)?;
        }
        Command::CancelSchedule => {
            let text = if power::cancel()? { t!("The timer is canceled") } else { t!("No timer was running") };
            return Ok(Some(text));
        }
        Command::ScreenOff => display::turn_off(),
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
            let tweak = tweaks::find(&id).ok_or_else(|| Error::win32(87))?;
            return Ok(Some(operation::run(tweak.title(value), vec![tweak.action(value)])?.title));
        }
        Command::WindowsPage { target } => windows_pages::open(&target)?,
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
    use crate::testing::in_turkish;

    fn context() -> Context {
        let mut context = Context::default();
        let page = |id: &str| Command::Page { page: id.into() };
        context.add("Disk", "temizlik yer cleanup", EntryKind::Other, String::new(), page("disk"));
        context.add("Servisler", "hizmet services", EntryKind::Other, String::new(), page("services"));
        for name in ["Discord", "Google Chrome"] {
            let close = Command::CloseProgram { id: name.into() };
            context.add_titled(name, format!("Close {name}"), "", EntryKind::Program, String::new(), close);
        }
        for name in ["Discord", "Google Chrome", "Paint", "Disk Cleanup"] {
            context.add_titled(name, format!("Open {name}"), "", EntryKind::App, String::new(), Command::OpenApp { id: name.into() });
        }
        let dark = Command::Tweak { id: "darkApps".into(), value: 0 };
        context.add("Uygulamalarda karanlık tema", "dark mode theme gece", EntryKind::Switch(1), String::new(), dark);
        let bluetooth = Command::WindowsPage { target: "ms-settings:bluetooth".into() };
        context.add("Bluetooth ve aygıtlar", "", EntryKind::Other, String::new(), bluetooth);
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
            assert_eq!(first(input).as_ref(), Some(&expected), "{input}");
        }
    }

    #[test]
    fn sound() {
        let level = |fader: &str, level| Command::Level { fader: fader.into(), level };
        check(&["ses 30", "sesi 30 yap", "Ses %30", "ses yüzde 30", "volume 30", "set volume to 30"], level(MASTER, 0.3));
        check(&["mikrofon 80", "mic 80"], level(MICROPHONE, 0.8));
        check(&["discord 40", "discord sesi 40", "discord volume 40", "Discord'un sesi 40"], level("discord.exe", 0.4));
        check(&["chrome sesini 10 yap"], level("chrome.exe", 0.1));
        let mute = |fader: &str, muted| Command::Mute { fader: fader.into(), muted };
        check(&["sesi kapat", "sustur", "mute", "sessiz"], mute(MASTER, true));
        check(&["sesi aç", "unmute"], mute(MASTER, false));
        check(&["mikrofonu kapat", "mic off"], mute(MICROPHONE, true));
        check(&["discord sustur", "mute discord", "discordun sesini kapat"], mute("discord.exe", true));
        assert_ne!(first("ses 130"), Some(level(MASTER, 1.3)));
    }

    #[test]
    fn timers() {
        let after = |action, seconds| Command::Schedule { action, seconds };
        let shut = |minutes: u64| after(PowerAction::ShutDown, minutes * 60);
        check(&["45 dk sonra kapat", "45dk sonra bilgisayarı kapat", "shut down in 45 min", "45 dakika sonra kapat"], shut(45));
        check(&["1,5 saat sonra kapat", "1.5 saat sonra kapat", "bir buçuk saat sonra kapat", "1 saat 30 dk sonra kapat"], shut(90));
        check(&["yarım saat sonra kapat", "shut down in half an hour"], shut(30));
        check(&["23:30'da kapat", "saat 23:30 da kapat", "shut down at 23:30", "shutdown at 11:30 pm"], shut(9 * 60 + 30));
        // At two in the afternoon the next five o'clock is at 17:00.
        check(&["saat 5'te kapat", "shut down at 5"], shut(3 * 60));
        check(&["05:00 da kapat", "saat 05:00'te kapat"], shut(15 * 60));
        check(&["2 saat sonra uyut", "sleep in 2 hours", "2h sleep"], after(PowerAction::Sleep, 7200));
        check(&["10 dk sonra yeniden başlat", "restart in 10 min"], after(PowerAction::Restart, 600));
        check(&["iptal", "zamanlayıcıyı iptal et", "cancel"], Command::CancelSchedule);
    }

    #[test]
    fn power() {
        let now = |action| Command::Power { action };
        check(&["kapat", "bilgisayarı kapat", "pc kapat", "shut down", "shutdown"], now(PowerAction::ShutDown));
        check(&["yeniden başlat", "bilgisayarı yeniden başlat", "restart", "reboot"], now(PowerAction::Restart));
        check(&["uyku", "uyku modu", "sleep"], now(PowerAction::Sleep));
        check(&["kilitle", "lock", "bilgisayarı kilitle"], now(PowerAction::Lock));
        check(&["oturumu kapat", "sign out", "log out"], now(PowerAction::SignOut));
        check(&["ekranı kapat", "screen off", "turn off the screen"], Command::ScreenOff);
        check(&["parlaklık 60", "parlaklığı 60 yap", "brightness 60"], Command::Brightness { percent: 60 });
        check(&["sonraki şarkı", "next"], Command::Media { button: Button::Next });
    }

    #[test]
    fn names() {
        let open = |id: &str| Command::OpenApp { id: id.into() };
        let close = |id: &str| Command::CloseProgram { id: id.into() };
        check(&["chrome aç", "open chrome", "chrome'u aç", "chrome başlat"], open("Google Chrome"));
        check(&["discord kapat", "discordu kapat", "close discord", "Discord'u kapat"], close("Discord"));
        check(&["paint"], open("Paint"));
        check(&["disk", "temizlik"], Command::Page { page: "disk".into() });
        check(&["servis", "servisleri aç", "services"], Command::Page { page: "services".into() });
        check(&["bluetooth"], Command::WindowsPage { target: "ms-settings:bluetooth".into() });
        let dark = |value| Command::Tweak { id: "darkApps".into(), value };
        check(&["karanlık temayı kapat", "dark mode off"], dark(0));
        check(&["karanlık tema aç", "dark mode on"], dark(1));
        assert!(context().suggest_at("", NOW).is_empty());
        assert!(context().suggest_at("qwertyz", NOW).is_empty());
        // Both things that can be done with it.
        let both: Vec<_> = context().suggest_at("discord", NOW).into_iter().map(|s| s.command).collect();
        assert!(both.contains(&open("Discord")) && both.contains(&close("Discord")), "{both:?}");
    }

    #[test]
    fn titles() {
        in_turkish(|| {
            let title = |input: &str| context().suggest_at(input, NOW)[0].title.clone();
            assert_eq!(title("23:30 kapat"), "Kapat: 23:30");
            assert_eq!(title("90 dk sonra uyut"), "Uyku: 1 sa 30 dk sonra");
        });
    }
}
