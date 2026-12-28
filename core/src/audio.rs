//! Volumes, the programs that make sound and the audio devices.

#[cfg_attr(windows, path = "audio/windows.rs")]
#[cfg_attr(target_os = "linux", path = "audio/linux.rs")]
mod system;

use std::sync::LazyLock;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::{Error, Result, t};
use system::Desk;

pub const MASTER: &str = "master";

pub const MICROPHONE: &str = "microphone";

const METER_INTERVAL: Duration = Duration::from_millis(50);

const SCAN_INTERVAL: Duration = Duration::from_millis(1500);

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Device {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

/// One fader on the desk: the master volume, the microphone or a program that makes sound.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Fader {
    pub id: String,
    pub name: String,
    pub path: Option<String>,
    /// 0 to 1.
    pub level: f32,
    pub muted: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct State {
    /// The master volume and the microphone come first, if there are any.
    pub faders: Vec<Fader>,
    pub outputs: Vec<Device>,
    pub inputs: Vec<Device>,
}

/// What a watcher hears about 20 times a second.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Update {
    /// Something other than the sound itself changed.
    State(State),
    /// How loud each fader is right now, 0 to 1, in the order of the last state.
    Peaks(Vec<f32>),
}

/// The error for a fader that isn't there any more.
fn missing(fader: &str) -> Error {
    Error::new(match fader {
        MASTER => t!("No speaker or headphones found"),
        MICROPHONE => t!("No microphone found"),
        _ => t!("This program no longer plays sound"),
    })
}

pub fn read() -> Result<State> {
    in_room(|room| {
        room.scan()?;
        Ok(room.desk.state())
    })
}

pub fn set_level(fader: &str, level: f32) -> Result<()> {
    let id = fader.to_owned();
    in_room(move |room| room.fresh_desk()?.set_level(&id, level.clamp(0.0, 1.0)))
}

pub fn set_muted(fader: &str, muted: bool) -> Result<()> {
    let id = fader.to_owned();
    in_room(move |room| room.fresh_desk()?.set_muted(&id, muted))
}

/// What is the default now among devices of the same kind (output or input), and the one for calls if that is another.
pub fn defaults_like(device: &str) -> Result<Option<(String, Option<String>)>> {
    let id = device.to_owned();
    in_room(move |room| room.desk.defaults_like(&id))
}

/// Everything that plays or records moves to this device. Calls go with it unless they have one of their own.
pub fn make_default(device: &str, calls: Option<&str>) -> Result<()> {
    let (id, calls) = (device.to_owned(), calls.map(str::to_owned));
    in_room(move |room| {
        room.scanned = None;
        room.desk.make_default(&id, calls.as_deref())
    })
}

/// Tells `listener` about every change and the meters until [`stop_watching`]. A new watcher replaces the old one.
pub fn watch(listener: impl Fn(Update) + Send + 'static) {
    let _ = ROOM.send(Box::new(move |room| {
        room.listener = Some(Box::new(listener));
        (room.scanned, room.told, room.next) = (None, None, Instant::now());
    }));
}

pub fn stop_watching() {
    let _ = ROOM.send(Box::new(|room| {
        room.listener = None;
        room.desk.rest();
    }));
}

type Job = Box<dyn FnOnce(&mut Room) + Send>;

/// The faders stay on one thread: they don't travel well, and a slow driver must not hold up anything else.
static ROOM: LazyLock<Sender<Job>> = LazyLock::new(|| {
    let (sender, jobs) = mpsc::channel();
    let _ = std::thread::Builder::new().name("audio".to_owned()).spawn(move || Room::new().run(&jobs));
    sender
});

fn in_room<T: Send + 'static>(work: impl FnOnce(&mut Room) -> Result<T> + Send + 'static) -> Result<T> {
    let (answer, result) = mpsc::channel();
    let _ = ROOM.send(Box::new(move |room| {
        let _ = answer.send(work(room));
    }));
    result.recv().unwrap_or_else(|_| Err(Error::unknown()))
}

struct Room {
    desk: Desk,
    scanned: Option<Instant>,
    listener: Option<Box<dyn Fn(Update) + Send>>,
    /// What the listener knows.
    told: Option<State>,
    next: Instant,
}

impl Room {
    fn new() -> Self {
        Self { desk: Desk::new(), scanned: None, listener: None, told: None, next: Instant::now() }
    }

    fn run(mut self, jobs: &Receiver<Job>) {
        loop {
            let job = if self.listener.is_some() {
                jobs.recv_timeout(self.next.saturating_duration_since(Instant::now()))
            } else {
                jobs.recv().map_err(|_| RecvTimeoutError::Disconnected)
            };
            match job {
                Ok(job) => job(&mut self),
                Err(RecvTimeoutError::Disconnected) => return,
                Err(RecvTimeoutError::Timeout) => {
                    self.update();
                    self.next = Instant::now() + METER_INTERVAL;
                }
            }
        }
    }

    fn scan(&mut self) -> Result<()> {
        self.scanned = Some(Instant::now());
        self.desk.scan()
    }

    fn fresh_desk(&mut self) -> Result<&mut Desk> {
        if self.scanned.is_none_or(|scanned| scanned.elapsed() > SCAN_INTERVAL) || self.desk.has_news() {
            self.scan()?;
        }
        Ok(&mut self.desk)
    }

    fn update(&mut self) {
        // Fails for a moment while a device is being unplugged; the next scan sorts it out.
        let _ = self.fresh_desk();
        let (state, peaks) = (self.desk.state(), self.desk.peaks());
        let Some(listener) = &self.listener else { return };
        if self.told.as_ref() != Some(&state) {
            listener(Update::State(state.clone()));
            self.told = Some(state);
        }
        listener(Update::Peaks(peaks));
    }
}
