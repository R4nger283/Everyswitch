//! Snapshots of the desk, like "Gaming", "Study" or "Night".

use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};

use serde::{Deserialize, Serialize};

use crate::audio::{self, MASTER, MICROPHONE};
use crate::display::{self, Control};
use crate::operation::Action;
use crate::{Error, Result, power, storage, t, text, tweaks};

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
}

/// A scene as the window shows it.
#[derive(Clone, Debug, Serialize)]
pub struct Summary {
    pub name: String,
    pub text: String,
}

const FILE: &str = "scenes.json";
/// Held while the file is read and written again.
static FILE_LOCK: Mutex<()> = Mutex::new(());

pub fn list() -> Vec<Scene> {
    storage::read(FILE)
}

pub fn summaries() -> Vec<Summary> {
    list().iter().map(|scene| Summary { name: scene.name.clone(), text: scene.summary() }).collect()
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

/// The desk as it is right now.
pub fn capture(name: &str) -> Result<Scene> {
    let sound = audio::read()?;
    let master = sound.faders.iter().find(|fader| fader.id == MASTER);
    let programs = sound.faders.iter().filter(|fader| fader.id != MASTER && fader.id != MICROPHONE);
    let output = sound.outputs.iter().find(|device| device.is_default);
    let output = output.and_then(|device| audio::defaults_like(&device.id).ok().flatten());
    let (output, calls) = output.map_or((None, None), |(output, calls)| (Some(output), calls));
    Ok(Scene {
        name: name.trim().to_owned(),
        volume: master.map(|fader| fader.level),
        muted: master.map(|fader| fader.muted),
        output,
        calls,
        brightness: display::controls().iter().find_map(|monitor| monitor.brightness),
        plan: power::active_plan().ok(),
        dark: Some(tweaks::is_dark()),
        programs: programs.map(|fader| (fader.id.clone(), fader.level)).collect(),
    })
}

/// A scene of the same name is replaced.
pub fn save(scene: Scene) -> Result<()> {
    if scene.name.is_empty() {
        return Err(Error::new(t!("Give the scene a name first")));
    }
    let _guard = FILE_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    let mut scenes = list();
    match scenes.iter_mut().find(|other| text::normalize(&other.name) == text::normalize(&scene.name)) {
        Some(other) => *other = scene,
        None => scenes.push(scene),
    }
    storage::write(FILE, &scenes)
}

pub fn delete(name: &str) -> Result<()> {
    let _guard = FILE_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    let mut scenes = list();
    scenes.retain(|scene| scene.name != name);
    storage::write(FILE, &scenes)
}

/// Something that fails, say an unplugged headset, does not stop the rest; what failed is returned.
pub fn apply(name: &str) -> Result<Vec<String>> {
    let scene = list().into_iter().find(|scene| scene.name == name);
    let scene = scene.ok_or_else(|| Error::new(t!("This scene is gone")))?;
    let sound = audio::read()?;
    let mut failed = Vec::new();
    let mut check = |what: String, result: Result<()>| {
        if result.is_err() && !failed.contains(&what) {
            failed.push(what);
        }
    };
    if let Some(output) = &scene.output {
        if !sound.outputs.iter().any(|device| device.id == *output) {
            check(t!("audio device (not plugged in)"), Err(Error::win32(1167)));
        } else if audio::defaults_like(output)? != Some((output.clone(), scene.calls.clone())) {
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
    Ok(failed)
}
