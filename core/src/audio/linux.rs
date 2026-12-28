//! PulseAudio, or PipeWire, which answers in the same language.

use std::cell::Cell;
use std::collections::{BTreeMap, HashMap};
use std::ops::Deref;
use std::rc::Rc;
use std::time::{Duration, Instant};

use libpulse_binding::callbacks::ListResult;
use libpulse_binding::context::introspect::Introspector;
use libpulse_binding::context::subscribe::InterestMaskSet;
use libpulse_binding::context::{self, Context};
use libpulse_binding::def::BufferAttr;
use libpulse_binding::error::PAErr;
use libpulse_binding::mainloop::standard::Mainloop;
use libpulse_binding::operation::{self, Operation};
use libpulse_binding::proplist::{Proplist, properties};
use libpulse_binding::sample::{Format, Spec};
use libpulse_binding::stream::{self, PeekResult, Stream};
use libpulse_binding::time::MicroSeconds;
use libpulse_binding::volume::{ChannelVolumes, Volume};

use super::{Device, Fader, MASTER, MICROPHONE, State, missing};
use crate::linux::entries;
use crate::{Error, Result, files, processes, t, text};

/// The ids of devices begin with their direction.
const OUTPUT: &str = "output:";
const INPUT: &str = "input:";

const LONGEST_ANSWER: Duration = Duration::from_secs(5);

fn no_service() -> Error {
    Error::new(t!("No sound service is running"))
}

fn failed(error: PAErr) -> Error {
    Error::new(error.to_string().unwrap_or_default())
}

/// The connection to the sound service.
struct Pulse {
    // The order matters: they are let go from top to bottom.
    context: Context,
    mainloop: Mainloop,
    /// Something was changed since the last look, maybe by another program.
    news: Rc<Cell<bool>>,
}

impl Pulse {
    fn connect() -> Result<Self> {
        let mut facts = Proplist::new().ok_or_else(no_service)?;
        // GNOME shows a microphone in its bar while something records. Mixers with this name only move their meters.
        let _ = facts.set_str(properties::APPLICATION_ID, "org.PulseAudio.pavucontrol");
        let mainloop = Mainloop::new().ok_or_else(no_service)?;
        let mut context = Context::new_with_proplist(&mainloop, "Everyswitch", &facts).ok_or_else(no_service)?;
        context.connect(None, context::FlagSet::NOAUTOSPAWN, None).map_err(|_| no_service())?;
        let mut pulse = Self { context, mainloop, news: Rc::default() };
        let start = Instant::now();
        while pulse.context.get_state() != context::State::Ready {
            pulse.turn()?;
            if start.elapsed() > LONGEST_ANSWER {
                return Err(no_service());
            }
        }
        let news = pulse.news.clone();
        pulse.context.set_subscribe_callback(Some(Box::new(move |_, _, _| news.set(true))));
        let what = InterestMaskSet::SINK | InterestMaskSet::SOURCE | InterestMaskSet::SINK_INPUT | InterestMaskSet::SERVER;
        pulse.context.subscribe(what, |_| {});
        Ok(pulse)
    }

    /// Lets the connection do its work, and waits a moment if there is none.
    fn turn(&mut self) -> Result<()> {
        self.mainloop.prepare(Some(MicroSeconds(50_000))).map_err(failed)?;
        self.mainloop.poll().map_err(failed)?;
        self.mainloop.dispatch().map_err(failed)?;
        if self.is_alive() { Ok(()) } else { Err(no_service()) }
    }

    /// The work that has piled up, without waiting for more.
    fn catch_up(&mut self) {
        while matches!(self.mainloop.iterate(false), libpulse_binding::mainloop::standard::IterateResult::Success(1..)) {}
    }

    fn is_alive(&self) -> bool {
        !matches!(self.context.get_state(), context::State::Failed | context::State::Terminated)
    }

    fn finish<F: ?Sized>(&mut self, operation: &Operation<F>) -> Result<()> {
        let start = Instant::now();
        while operation.get_state() == operation::State::Running {
            self.turn()?;
            if start.elapsed() > LONGEST_ANSWER {
                return Err(no_service());
            }
        }
        Ok(())
    }

    /// Collects a list from the service.
    fn list<T: 'static, F: ?Sized>(
        &mut self,
        ask: impl FnOnce(&Introspector, Rc<Cell<Vec<T>>>) -> Operation<F>,
    ) -> Result<Vec<T>> {
        let list = Rc::new(Cell::new(Vec::new()));
        let operation = ask(&self.context.introspect(), list.clone());
        self.finish(&operation)?;
        Ok(list.take())
    }

    /// Has the service do something, and passes its refusal on.
    fn order<F: ?Sized>(&mut self, order: impl FnOnce(&mut Self, Box<dyn FnMut(bool)>) -> Operation<F>) -> Result<()> {
        let done = Rc::new(Cell::new(false));
        let answer = done.clone();
        let operation = order(self, Box::new(move |ok| answer.set(ok)));
        self.finish(&operation)?;
        if done.get() { Ok(()) } else { Err(self.context.errno().to_string().map_or_else(Error::unknown, Error::new)) }
    }
}

fn add<T>(list: &Cell<Vec<T>>, item: T) {
    let mut all = list.take();
    all.push(item);
    list.set(all);
}

fn owned(text: Option<&impl Deref<Target = str>>) -> String {
    text.map(|text| text.to_string()).unwrap_or_default()
}

/// Something with a volume: a device, or a program that plays on one.
#[derive(Clone, Default)]
struct Voice {
    /// A number for programs, a name for devices.
    index: u32,
    name: String,
    title: String,
    /// Where its sound can be heard, for the meter.
    source: String,
    volume: ChannelVolumes,
    muted: bool,
}

impl Voice {
    fn level(&self) -> f32 {
        (self.volume.max().0 as f32 / Volume::NORMAL.0 as f32).min(1.0)
    }

    /// The same balance between left and right, at another level.
    fn at(&self, level: f32) -> ChannelVolumes {
        let mut volume = self.volume;
        let new = Volume((f64::from(level) * f64::from(Volume::NORMAL.0)).round() as u32);
        if volume.scale(new).is_none() {
            volume.set(self.volume.len(), new);
        }
        volume
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Output,
    Input,
    Program,
}

struct Channel {
    id: String,
    name: String,
    path: Option<String>,
    kind: Kind,
    /// A program can play several things at once.
    voices: Vec<Voice>,
}

pub struct Desk {
    /// Before the connection they belong to.
    meters: HashMap<(String, u32), Meter>,
    pulse: Option<Pulse>,
    channels: Vec<Channel>,
    outputs: Vec<Device>,
    inputs: Vec<Device>,
}

struct Meter {
    stream: Stream,
    last: f32,
}

impl Drop for Meter {
    fn drop(&mut self) {
        let _ = self.stream.disconnect();
    }
}

impl Desk {
    pub fn new() -> Self {
        Self { meters: HashMap::new(), pulse: None, channels: Vec::new(), outputs: Vec::new(), inputs: Vec::new() }
    }

    pub fn state(&self) -> State {
        State {
            faders: self.channels.iter().map(Channel::fader).collect(),
            outputs: self.outputs.clone(),
            inputs: self.inputs.clone(),
        }
    }

    pub fn has_news(&mut self) -> bool {
        let Some(pulse) = &mut self.pulse else { return true };
        pulse.catch_up();
        pulse.news.get() || !pulse.is_alive()
    }

    /// Nobody looks any more: the meters would only keep the devices awake.
    pub fn rest(&mut self) {
        self.meters.clear();
        self.pulse = None;
    }

    fn pulse(&mut self) -> Result<&mut Pulse> {
        if self.pulse.as_ref().is_none_or(|pulse| !pulse.is_alive()) {
            self.rest();
            self.pulse = Some(Pulse::connect()?);
        }
        self.pulse.as_mut().ok_or_else(no_service)
    }

    pub fn scan(&mut self) -> Result<()> {
        let done = self.look();
        if done.is_err() {
            self.channels.clear();
            self.outputs.clear();
            self.inputs.clear();
        }
        done
    }

    fn look(&mut self) -> Result<()> {
        let pulse = self.pulse()?;
        pulse.news.set(false);
        let sinks = sinks(pulse)?;
        let sources = sources(pulse)?;
        let (output, input) = defaults(pulse)?;
        let programs = programs(pulse, &sinks)?;
        let device = |voice: &Voice, kind: &str, default: &str| Device {
            id: format!("{kind}{}", voice.name),
            name: voice.title.clone(),
            is_default: voice.name == default,
        };
        self.outputs = sinks.iter().map(|sink| device(sink, OUTPUT, &output)).collect();
        self.inputs = sources.iter().map(|source| device(source, INPUT, &input)).collect();
        let endpoint = |all: &[Voice], default: &str, id: &str, name: String, kind: Kind| {
            let voice = all.iter().find(|voice| voice.name == default).cloned();
            voice.map(|voice| Channel { id: id.to_owned(), name, path: None, kind, voices: vec![voice] })
        };
        self.channels.clear();
        self.channels.extend(endpoint(&sinks, &output, MASTER, t!("Master volume"), Kind::Output));
        self.channels.extend(endpoint(&sources, &input, MICROPHONE, t!("Microphone"), Kind::Input));
        self.channels.extend(programs);
        Ok(())
    }

    /// How loud everything is. The meters are only set up when somebody asks.
    pub fn peaks(&mut self) -> Vec<f32> {
        let Some(pulse) = &mut self.pulse else { return Vec::new() };
        let key = |channel: &Channel, voice: &Voice| {
            (voice.source.clone(), if channel.kind == Kind::Program { voice.index } else { u32::MAX })
        };
        let wanted: Vec<_> =
            self.channels.iter().flat_map(|channel| channel.voices.iter().map(move |voice| key(channel, voice))).collect();
        self.meters.retain(|key, meter| {
            wanted.contains(key) && !matches!(meter.stream.get_state(), stream::State::Failed | stream::State::Terminated)
        });
        for key in wanted {
            if !self.meters.contains_key(&key)
                && let Some(stream) = listen(&mut pulse.context, &key.0, (key.1 != u32::MAX).then_some(key.1))
            {
                self.meters.insert(key, Meter { stream, last: 0.0 });
            }
        }
        pulse.catch_up();
        for meter in self.meters.values_mut() {
            meter.read();
        }
        let peak = |channel: &Channel| {
            channel
                .voices
                .iter()
                .filter_map(|voice| self.meters.get(&key(channel, voice)))
                .map(|meter| meter.last)
                .fold(0.0, f32::max)
        };
        self.channels.iter().map(peak).collect()
    }

    pub fn set_level(&mut self, id: &str, level: f32) -> Result<()> {
        self.change(id, |pulse, kind, voice| {
            let volume = voice.at(level);
            pulse.order(|pulse, done| {
                let mut device = pulse.context.introspect();
                match kind {
                    Kind::Output => device.set_sink_volume_by_name(&voice.name, &volume, Some(done)),
                    Kind::Input => device.set_source_volume_by_name(&voice.name, &volume, Some(done)),
                    Kind::Program => device.set_sink_input_volume(voice.index, &volume, Some(done)),
                }
            })?;
            voice.volume = volume;
            Ok(())
        })
    }

    pub fn set_muted(&mut self, id: &str, muted: bool) -> Result<()> {
        self.change(id, |pulse, kind, voice| {
            pulse.order(|pulse, done| {
                let mut device = pulse.context.introspect();
                match kind {
                    Kind::Output => device.set_sink_mute_by_name(&voice.name, muted, Some(done)),
                    Kind::Input => device.set_source_mute_by_name(&voice.name, muted, Some(done)),
                    Kind::Program => device.set_sink_input_mute(voice.index, muted, Some(done)),
                }
            })?;
            voice.muted = muted;
            Ok(())
        })
    }

    fn change(&mut self, id: &str, work: impl Fn(&mut Pulse, Kind, &mut Voice) -> Result<()>) -> Result<()> {
        let pulse = self.pulse.as_mut().ok_or_else(no_service)?;
        let channel = self.channels.iter_mut().find(|channel| channel.id == id).ok_or_else(|| missing(id))?;
        channel.voices.iter_mut().try_for_each(|voice| work(pulse, channel.kind, voice))
    }

    /// There is no other device for calls here.
    pub fn defaults_like(&mut self, device: &str) -> Result<Option<(String, Option<String>)>> {
        let (output, input) = defaults(self.pulse()?)?;
        let (kind, name) = if device.starts_with(INPUT) { (INPUT, input) } else { (OUTPUT, output) };
        Ok((!name.is_empty()).then(|| (format!("{kind}{name}"), None)))
    }

    pub fn make_default(&mut self, device: &str, _: Option<&str>) -> Result<()> {
        let pulse = self.pulse()?;
        match (device.strip_prefix(OUTPUT), device.strip_prefix(INPUT)) {
            (Some(name), _) => pulse.order(|pulse, done| pulse.context.set_default_sink(name, done)),
            (_, Some(name)) => pulse.order(|pulse, done| pulse.context.set_default_source(name, done)),
            _ => Err(Error::system(crate::error::INVALID)),
        }
    }
}

impl Channel {
    /// The loudest voice is shown; muted means all of them are.
    fn fader(&self) -> Fader {
        let level = self.voices.iter().map(Voice::level).fold(0.0, f32::max);
        Fader {
            id: self.id.clone(),
            name: self.name.clone(),
            path: self.path.clone(),
            level,
            muted: self.voices.iter().all(|voice| voice.muted),
        }
    }
}

fn sinks(pulse: &mut Pulse) -> Result<Vec<Voice>> {
    pulse.list(|introspector, list| {
        introspector.get_sink_info_list(move |answer| {
            if let ListResult::Item(sink) = answer {
                let voice = Voice {
                    index: sink.index,
                    name: owned(sink.name.as_ref()),
                    title: owned(sink.description.as_ref()),
                    source: owned(sink.monitor_source_name.as_ref()),
                    volume: sink.volume,
                    muted: sink.mute,
                };
                // What stands in for a device when there is none.
                if voice.name != "auto_null" {
                    add(&list, voice);
                }
            }
        })
    })
}

fn sources(pulse: &mut Pulse) -> Result<Vec<Voice>> {
    pulse.list(|introspector, list| {
        introspector.get_source_info_list(move |answer| {
            // Every output can also be listened to; that isn't a microphone.
            if let ListResult::Item(source) = answer
                && source.monitor_of_sink.is_none()
            {
                let name = owned(source.name.as_ref());
                add(
                    &list,
                    Voice {
                        index: source.index,
                        title: owned(source.description.as_ref()),
                        source: name.clone(),
                        name,
                        volume: source.volume,
                        muted: source.mute,
                    },
                );
            }
        })
    })
}

/// The names of the default output and input.
fn defaults(pulse: &mut Pulse) -> Result<(String, String)> {
    let answer = pulse.list(|introspector, list| {
        introspector.get_server_info(move |server| {
            add(&list, (owned(server.default_sink_name.as_ref()), owned(server.default_source_name.as_ref())))
        })
    })?;
    Ok(answer.into_iter().next().unwrap_or_default())
}

fn programs(pulse: &mut Pulse, sinks: &[Voice]) -> Result<Vec<Channel>> {
    type Playing = (Voice, u32, HashMap<String, String>);
    let playing: Vec<Playing> = pulse.list(|introspector, list| {
        introspector.get_sink_input_info_list(move |answer| {
            if let ListResult::Item(input) = answer
                && input.has_volume
            {
                let facts =
                    input.proplist.iter().filter_map(|key| Some((key.clone(), input.proplist.get_str(&key)?))).collect();
                add(
                    &list,
                    (
                        Voice { index: input.index, volume: input.volume, muted: input.mute, ..Voice::default() },
                        input.sink,
                        facts,
                    ),
                );
            }
        })
    })?;
    let mut programs: BTreeMap<String, Channel> = BTreeMap::new();
    for (voice, sink, facts) in playing {
        // The short sounds of the desktop come and go too fast for a fader.
        if facts.get("media.role").is_some_and(|role| role == "event") {
            continue;
        }
        let (id, name, path) = describe(&facts);
        let source =
            sinks.iter().find(|device| device.index == sink).map(|device| device.source.clone()).unwrap_or_default();
        let empty = || Channel { id: id.clone(), name, path, kind: Kind::Program, voices: Vec::new() };
        programs.entry(id.clone()).or_insert_with(empty).voices.push(Voice { source, ..voice });
    }
    let mut programs: Vec<Channel> = programs.into_values().collect();
    programs.sort_by(|a, b| text::compare(&a.name, &b.name));
    Ok(programs)
}

/// The id, the name and the file of the program that plays something.
fn describe(facts: &HashMap<String, String>) -> (String, String, Option<String>) {
    let fact = |key: &str| facts.get(key).filter(|value| !value.is_empty());
    let pid = |key: &str| fact(key).and_then(|pid| pid.parse::<u32>().ok());
    // A program in a box counts its processes itself, so what it says can be the number of somebody else.
    let is_right = |pid: &u32| {
        let file = std::fs::read_link(format!("/proc/{pid}/exe"))
            .ok()
            .and_then(|path| Some(path.file_name()?.to_string_lossy().into_owned()));
        fact("application.process.binary").is_some_and(|binary| file.as_ref() == Some(binary))
    };
    let path =
        pid("pipewire.sec.pid").or_else(|| pid("application.process.id").filter(is_right)).and_then(processes::path_of);
    if let Some(path) = path {
        return (processes::program_id(Some(&path), ""), files::friendly_name(&path), Some(path));
    }
    if let Some(entry) = fact("pipewire.access.portal.app_id").and_then(|id| entries::find(id)) {
        return (processes::program_id(None, &entry.id), entry.name, Some(entry.id));
    }
    let name = fact("application.name").or_else(|| fact("media.name")).cloned().unwrap_or_else(|| t!("Unnamed program"));
    (processes::program_id(None, &name), name, fact("application.icon_name").cloned())
}

/// A stream that carries nothing but the loudest moment of every 40 ms.
fn listen(context: &mut Context, source: &str, of_program: Option<u32>) -> Option<Stream> {
    use stream::FlagSet;
    let spec = Spec { format: Format::FLOAT32NE, channels: 1, rate: 25 };
    let mut stream = Stream::new(context, "Meter", &spec, None)?;
    if let Some(index) = of_program {
        stream.set_monitor_stream(index).ok()?;
    }
    let small = BufferAttr {
        maxlength: u32::MAX,
        tlength: u32::MAX,
        prebuf: u32::MAX,
        minreq: u32::MAX,
        fragsize: size_of::<f32>() as u32,
    };
    let flags = FlagSet::PEAK_DETECT | FlagSet::ADJUST_LATENCY | FlagSet::DONT_MOVE | FlagSet::DONT_INHIBIT_AUTO_SUSPEND;
    stream.connect_record(Some(source), Some(&small), flags).ok()?;
    Some(stream)
}

impl Meter {
    /// Takes over the newest value, if there is one.
    fn read(&mut self) {
        if self.stream.get_state() != stream::State::Ready {
            return;
        }
        let mut loudest: Option<f32> = None;
        loop {
            match self.stream.peek() {
                Ok(PeekResult::Data(bytes)) => {
                    let values = bytes.as_chunks::<4>().0.iter().map(|four| f32::from_ne_bytes(*four).abs());
                    loudest = values.fold(loudest, |loudest, value| Some(loudest.unwrap_or(0.0).max(value)));
                }
                Ok(PeekResult::Hole(_)) => {}
                _ => break,
            }
            if self.stream.discard().is_err() {
                break;
            }
        }
        // A device that sleeps sends nothing at all.
        self.last = loudest.unwrap_or(if self.stream.is_suspended() == Ok(true) { 0.0 } else { self.last * 0.8 }).min(1.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels() {
        let mut volume = ChannelVolumes::default();
        volume.set(2, Volume(Volume::NORMAL.0 / 2));
        let voice = Voice { volume, ..Voice::default() };
        assert_eq!(voice.level(), 0.5);
        assert_eq!(Voice { volume: voice.at(0.25), ..Voice::default() }.level(), 0.25);
        // Out of silence there is no balance to keep.
        let silent = Voice { volume: voice.at(0.0), ..Voice::default() };
        assert_eq!(silent.level(), 0.0);
        assert_eq!(Voice { volume: silent.at(1.0), ..Voice::default() }.level(), 1.0);
    }

    #[test]
    fn who_plays() {
        let own = std::env::current_exe().unwrap();
        let facts = |binary: &str| {
            HashMap::from([
                ("application.process.id".to_owned(), std::process::id().to_string()),
                ("application.process.binary".to_owned(), binary.to_owned()),
                ("application.name".to_owned(), "Player".to_owned()),
            ])
        };
        let binary = own.file_name().unwrap().to_string_lossy().into_owned();
        assert_eq!(describe(&facts(&binary)).2.as_deref(), own.to_str());
        // The number of another process.
        let (_, name, path) = describe(&facts("somebody-else"));
        assert_eq!((name.as_str(), path), ("Player", None));
    }
}
