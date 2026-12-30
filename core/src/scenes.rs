//! Snapshots of the desk, like "Gaming", "Study" or "Night".

use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};

use serde::{Deserialize, Serialize};

use crate::audio::{self, MASTER, MICROPHONE};
use crate::display::{self, Control};
use crate::error::INVALID;
use crate::operation::Action;
use crate::{Error, Result, automatic, power, storage, t, text, time, tweaks};

/// Parts that are `None` are left alone.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Scene {
    pub name: String,
    pub volume: Option<f32>,
    pub muted: Option<bool>,
    pub output: Option<String>,
    /// The device for calls, if they have one of their own.
    pub calls: Option<String>,
    pub brightness: Option<u32>,
    pub plan: Option<String>,
    pub dark: Option<bool>,
    /// Volumes of the programs, by the id of their fader.
    pub programs: BTreeMap<String, f32>,
    pub when: When,
}

/// When a scene comes by itself. It goes again when none of this is true any more.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct When {
    /// While one of these programs is running.
    pub programs: Vec<Trigger>,
    /// Every day in these hours.
    pub hours: Option<Hours>,
}

/// A program that brings a scene.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Trigger {
    /// For the user, like "Counter-Strike 2".
    pub name: String,
    /// The name of its file, like "cs2.exe". The folder may change with an update.
    pub file: String,
}

/// Minutes since midnight. The end is on the next day when it comes before the start.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hours {
    pub from: u16,
    pub until: u16,
}

impl Hours {
    pub fn contain(self, minute: u16) -> bool {
        if self.from <= self.until {
            (self.from..self.until).contains(&minute)
        } else {
            minute >= self.from || minute < self.until
        }
    }
}

impl When {
    pub fn is_empty(&self) -> bool {
        self.programs.is_empty() && self.hours.is_none()
    }

    fn is_valid(&self) -> bool {
        const DAY: u16 = 24 * 60;
        self.hours.is_none_or(|hours| hours.from < DAY && hours.until < DAY && hours.from != hours.until)
            && self.programs.iter().all(|program| !program.file.trim().is_empty())
    }

    /// "Counter-Strike 2, 23:00 – 07:00"
    fn summary(&self) -> String {
        let mut parts: Vec<String> = self.programs.iter().map(|program| program.name.clone()).collect();
        parts.extend(self.hours.map(|hours| format!("{} – {}", time::clock(hours.from), time::clock(hours.until))));
        parts.join(", ")
    }
}

/// A scene as the window shows it.
#[derive(Clone, Debug, Serialize)]
pub struct Summary {
    pub name: String,
    pub text: String,
    pub when: When,
    /// The same in words. Empty when it only comes by hand.
    pub automatic: String,
    /// It came by itself and is still there.
    pub active: bool,
}

const FILE: &str = "scenes.json";
/// Held while the file is read and written again.
static FILE_LOCK: Mutex<()> = Mutex::new(());

pub fn list() -> Vec<Scene> {
    storage::read(FILE)
}

pub fn summaries() -> Vec<Summary> {
    let active = automatic::active();
    let summary = |scene: Scene| Summary {
        text: scene.summary(),
        automatic: scene.when.summary(),
        active: active.contains(&scene.name),
        name: scene.name,
        when: scene.when,
    };
    list().into_iter().map(summary).collect()
}

impl Scene {
    fn summary(&self) -> String {
        let mut parts = Vec::new();
        if let Some(volume) = self.volume {
            let muted = self.muted == Some(true);
            parts.push(if muted { t!("muted") } else { t!("volume {0}", (volume * 100.0).round()) });
        }
        parts.extend(self.brightness.map(|brightness| t!("brightness {0}", brightness)));
        parts.extend(self.plan.as_ref().map(|plan| power::plan_name(plan).to_lowercase()));
        parts.extend(self.dark.map(|dark| if dark { t!("dark theme") } else { t!("light theme") }));
        parts.join(", ")
    }
}

/// The desk as it is right now. Without a sound service it has everything else.
pub fn capture(name: &str) -> Scene {
    let sound = audio::read().unwrap_or_default();
    let master = sound.faders.iter().find(|fader| fader.id == MASTER);
    let programs = sound.faders.iter().filter(|fader| fader.id != MASTER && fader.id != MICROPHONE);
    let output = sound.outputs.iter().find(|device| device.is_default);
    let output = output.and_then(|device| audio::defaults_like(&device.id).ok().flatten());
    let (output, calls) = output.map_or((None, None), |(output, calls)| (Some(output), calls));
    Scene {
        name: name.trim().to_owned(),
        volume: master.map(|fader| fader.level),
        muted: master.map(|fader| fader.muted),
        output,
        calls,
        brightness: display::controls().iter().find_map(|monitor| monitor.brightness),
        plan: power::active_plan().ok(),
        dark: Some(tweaks::is_dark()),
        programs: programs.map(|fader| (fader.id.clone(), fader.level)).collect(),
        when: When::default(),
    }
}

/// A scene of the same name is replaced, but it still comes by itself when the old one did.
pub fn save(mut scene: Scene) -> Result<()> {
    if scene.name.is_empty() {
        return Err(Error::new(t!("Give the scene a name first")));
    }
    let _guard = FILE_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    let mut scenes = list();
    match scenes.iter_mut().find(|other| text::normalize(&other.name) == text::normalize(&scene.name)) {
        Some(other) => {
            scene.when = std::mem::take(&mut other.when);
            *other = scene;
        }
        None => scenes.push(scene),
    }
    storage::write(FILE, &scenes)
}

pub fn delete(name: &str) -> Result<()> {
    let _guard = FILE_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    let mut scenes = list();
    scenes.retain(|scene| scene.name != name);
    storage::write(FILE, &scenes)?;
    automatic::look_again();
    Ok(())
}

/// Lets a scene come by itself, or no longer.
pub fn set_when(name: &str, when: When) -> Result<()> {
    if !when.is_valid() {
        return Err(Error::system(INVALID));
    }
    let _guard = FILE_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    let mut scenes = list();
    let scene = scenes.iter_mut().find(|scene| scene.name == name);
    scene.ok_or_else(|| Error::new(t!("This scene is gone")))?.when = when;
    storage::write(FILE, &scenes)?;
    automatic::look_again();
    Ok(())
}

/// The user wants this scene now. Something that fails, say an unplugged headset, does not stop the rest; what failed
/// is returned.
pub fn apply(name: &str) -> Result<Vec<String>> {
    let scene = list().into_iter().find(|scene| scene.name == name);
    let scene = scene.ok_or_else(|| Error::new(t!("This scene is gone")))?;
    automatic::user_has_chosen();
    Ok(scene.set())
}

impl Scene {
    /// Only what this scene changes, the way it is right now.
    pub fn before(&self) -> Self {
        let now = capture(&self.name);
        Self {
            name: now.name,
            volume: self.volume.and(now.volume),
            muted: self.muted.and(now.muted),
            calls: self.output.as_ref().and(now.calls),
            output: self.output.as_ref().and(now.output),
            brightness: self.brightness.and(now.brightness),
            plan: self.plan.as_ref().and(now.plan),
            dark: self.dark.and(now.dark),
            programs: now.programs.into_iter().filter(|(program, _)| self.programs.contains_key(program)).collect(),
            when: When::default(),
        }
    }

    /// Whatever the other one has too goes there and leaves this one.
    pub fn hand_over(&mut self, other: &mut Self) {
        fn give<T>(mine: &mut Option<T>, other: &mut Option<T>) {
            if other.is_some() && mine.is_some() {
                *other = mine.take();
            }
        }
        if self.output.is_some() && other.output.is_some() {
            other.calls = self.calls.take();
        }
        give(&mut self.output, &mut other.output);
        give(&mut self.volume, &mut other.volume);
        give(&mut self.muted, &mut other.muted);
        give(&mut self.brightness, &mut other.brightness);
        give(&mut self.plan, &mut other.plan);
        give(&mut self.dark, &mut other.dark);
        for (program, level) in &mut other.programs {
            if let Some(mine) = self.programs.remove(program) {
                *level = mine;
            }
        }
    }

    pub fn changes_nothing(&self) -> bool {
        *self == Self { name: self.name.clone(), when: self.when.clone(), ..Self::default() }
    }

    /// Makes everything the way it is in this scene, and answers with what failed.
    pub fn set(&self) -> Vec<String> {
        set(self)
    }
}

fn set(scene: &Scene) -> Vec<String> {
    let sound = audio::read().unwrap_or_default();
    let mut failed = Vec::new();
    let mut check = |what: String, result: Result<()>| {
        if result.is_err() && !failed.contains(&what) {
            failed.push(what);
        }
    };
    if let Some(output) = &scene.output {
        if !sound.outputs.iter().any(|device| device.id == *output) {
            check(t!("audio device (not plugged in)"), Err(Error::unknown()));
        } else if audio::defaults_like(output) != Ok(Some((output.clone(), scene.calls.clone()))) {
            check(t!("audio device"), audio::make_default(output, scene.calls.as_deref()));
        }
    }
    if let Some(volume) = scene.volume {
        check(t!("volume"), audio::set_level(MASTER, volume));
    }
    if let Some(muted) = scene.muted {
        check(t!("volume"), audio::set_muted(MASTER, muted));
    }
    for (program, level) in &scene.programs {
        if sound.faders.iter().any(|fader| fader.id == *program) {
            check(t!("program volume"), audio::set_level(program, *level));
        }
    }
    if let Some(brightness) = scene.brightness {
        display::set_control(None, Control::Brightness, brightness);
    }
    if let Some(plan) = &scene.plan {
        check(t!("power plan"), power::select_plan(plan));
    }
    if let Some(dark) = scene.dark.filter(|dark| *dark != tweaks::is_dark()) {
        check(t!("theme"), tweaks::dark_theme(dark).iter().try_for_each(Action::apply));
    }
    failed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hours_may_go_over_midnight() {
        let night = Hours { from: 23 * 60, until: 7 * 60 };
        assert!([23 * 60, 0, 419].into_iter().all(|minute| night.contain(minute)));
        assert!([420, 12 * 60, 23 * 60 - 1].into_iter().all(|minute| !night.contain(minute)));
        let work = Hours { from: 9 * 60, until: 17 * 60 };
        assert!(work.contain(9 * 60) && work.contain(16 * 60 + 59));
        assert!(!work.contain(17 * 60) && !work.contain(0));
    }

    #[test]
    fn when_is_checked_and_described() {
        let game = Trigger { name: "Counter-Strike 2".into(), file: "cs2.exe".into() };
        let hours = Some(Hours { from: 23 * 60, until: 7 * 60 + 5 });
        let when = When { programs: vec![game], hours };
        assert!(when.is_valid() && !when.is_empty());
        assert_eq!(when.summary(), "Counter-Strike 2, 23:00 – 07:05");
        assert!(When::default().is_valid() && When::default().is_empty());
        assert!(!When { hours: Some(Hours { from: 60, until: 60 }), ..Default::default() }.is_valid());
        assert!(!When { hours: Some(Hours { from: 0, until: 1440 }), ..Default::default() }.is_valid());
        assert!(!When { programs: vec![Trigger { name: "x".into(), file: " ".into() }], hours: None }.is_valid());
    }

    #[test]
    fn scenes_of_the_first_version_can_still_be_read() {
        let old = r#"[{"name":"Oyun","volume":0.5,"muted":false,"output":null,"calls":null,"brightness":80,"plan":null,"dark":true,"programs":{}}]"#;
        let scenes: Vec<Scene> = serde_json::from_str(old).unwrap_or_default();
        assert_eq!(scenes.first().map(|scene| (scene.name.as_str(), scene.when.is_empty())), Some(("Oyun", true)));
    }
}
