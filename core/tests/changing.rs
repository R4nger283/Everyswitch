//! Changes something and puts it back. What touches real settings is ignored unless asked for:
//! `cargo test -p everyswitch-core --test changing -- --ignored`

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::time::{Duration, Instant};

use common::own_data_folder;
use everyswitch_core::operation::{self, Action};
use everyswitch_core::*;

#[cfg(windows)]
#[test]
fn registry_change_and_undo() {
    use operation::{Own, RegistryChange};
    use registry::{Key, Root, Value};
    let change =
        |path: &str, name: &str, value| RegistryChange { root: Root::User, path: path.into(), name: name.into(), value };
    own_data_folder();
    const PATH: &str = r"Software\EveryswitchTest";
    registry::delete_user_tree(PATH).unwrap();
    let key = Key::create(Root::User, PATH).unwrap();
    // Text with %NAMES% has a kind of its own that has to survive.
    let expandable = Value { kind: 2, ..Value::text("%TEMP%\\x") };
    key.set("number", &Value::dword(7)).unwrap();
    key.set("text", &expandable).unwrap();
    key.set("bytes", &Value::binary(&[1, 2, 3])).unwrap();

    let values = vec![
        change(PATH, "number", Some(Value::dword(u32::MAX))),
        change(PATH, "new", Some(Value::dword(1))),
        change(PATH, "text", Some(Value::text("yeni ğüş"))),
        change(PATH, "bytes", None),
    ];
    let entry =
        operation::run("test ğüş", vec![Action::Own(Own::Registry { values, announce: Default::default() })]).unwrap();
    assert_eq!(key.dword("number"), Some(u32::MAX));
    assert_eq!(key.dword("new"), Some(1));
    assert_eq!(key.text("text").as_deref(), Some("yeni ğüş"));
    assert!(key.get("bytes").is_none());
    assert!(
        history::lines().iter().any(|line| line.id == entry.id && line.can_undo && !line.undone && line.title == "test ğüş")
    );

    operation::undo(&entry.id).unwrap();
    assert_eq!(key.dword("number"), Some(7));
    assert!(key.get("new").is_none());
    assert_eq!(key.get("text"), Some(expandable));
    assert_eq!(key.get("bytes"), Some(Value::binary(&[1, 2, 3])));
    assert!(history::lines().iter().any(|line| line.id == entry.id && !line.can_undo && line.undone));
    assert!(operation::undo(&entry.id).is_err(), "undone twice");

    let file = std::fs::read_to_string(storage::path_of("history.jsonl")).unwrap();
    let stored: Vec<history::Entry> = file.lines().map(|line| serde_json::from_str(line).unwrap()).collect();
    let stored = stored.iter().find(|e| e.id == entry.id).unwrap();
    assert_eq!(stored.undo, entry.undo);

    // No key can have a name that long. What was done before that failed can still be undone.
    let set = |path: &str| {
        let values = vec![change(path, "number", Some(Value::dword(8)))];
        Action::Own(Own::Registry { values, announce: Default::default() })
    };
    assert!(operation::run("half", vec![set(PATH), set(&format!(r"{PATH}\{}", "x".repeat(300)))]).is_err());
    assert_eq!(key.dword("number"), Some(8));
    let half = history::lines().into_iter().find(|line| line.title == "half").unwrap();
    operation::undo(&half.id).unwrap();
    assert_eq!(key.dword("number"), Some(7));
    assert!(operation::run("nothing", vec![set(&format!(r"{PATH}\{}", "x".repeat(300)))]).is_err());
    assert!(history::lines().iter().all(|line| line.title != "nothing"));
    registry::delete_user_tree(PATH).unwrap();
    assert!(Key::open(Root::User, PATH).is_none());
}

#[test]
fn settings_and_scenes_are_kept() {
    let folder = own_data_folder();
    settings::change(|s| s.commands.push("ipconfig".into())).unwrap();
    let stored: settings::Settings = storage::read("settings.json");
    assert_eq!(stored.commands, ["ipconfig"]);

    std::fs::write(folder.join("scenes.json"), "{ broken").unwrap();
    assert!(scenes::list().is_empty());
    assert_eq!(std::fs::read_to_string(folder.join("scenes.broken")).unwrap(), "{ broken");
    let scene = |name: &str, volume| scenes::Scene { name: name.into(), volume: Some(volume), ..Default::default() };
    scenes::save(scene("Gece Işık", 0.2)).unwrap();
    scenes::save(scene("Oyun", 0.5)).unwrap();
    // The same name in other letters replaces it.
    scenes::save(scene("gece isik", 0.3)).unwrap();
    let list = scenes::list();
    assert_eq!(list.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["gece isik", "Oyun"]);
    assert_eq!(scenes::summaries()[0].text, "volume 30");
    assert!(scenes::save(scene("", 0.1)).is_err());
    scenes::delete("gece isik").unwrap();
    scenes::delete("Oyun").unwrap();
    assert!(scenes::list().is_empty() && scenes::apply("Oyun").is_err());
}

#[test]
fn freeze_and_end_a_process() {
    let mut child = common::harmless().spawn().unwrap();
    let pid = child.id();
    let started = processes::started(pid).unwrap();
    processes::set_priority(pid, processes::Priority::BelowNormal).unwrap();
    assert_eq!(processes::priority(pid), Some(processes::Priority::BelowNormal));

    let is_frozen = || {
        std::thread::sleep(Duration::from_millis(250));
        processes::list().unwrap().iter().find(|p| p.pid == pid).unwrap().suspended
    };
    processes::set_suspended(pid, true).unwrap();
    assert!(is_frozen());
    processes::set_suspended(pid, false).unwrap();
    assert!(!is_frozen());

    processes::terminate(pid, started - 3_600_000).unwrap();
    assert!(child.try_wait().unwrap().is_none(), "a different process of the same number was ended");
    processes::terminate(pid, started).unwrap();
    child.wait().unwrap();
    assert_eq!(processes::started(pid), None);
    // It is gone already, and that is fine.
    processes::terminate(pid, started).unwrap();
    assert!(processes::set_suspended(std::process::id(), true).is_err());
}

#[test]
fn the_system_itself_is_never_ended() {
    let list = processes::list().unwrap();
    for name in common::VITAL.into_iter().filter(|name| *name != "lsass.exe") {
        let process = list.iter().find(|p| p.name == name).unwrap();
        // The refusal has to come before anything is tried.
        let error = processes::terminate(process.pid, process.started).unwrap_err();
        assert!(error.code == 1 || error.code == error::DENIED, "{name}: {error}");
    }
}

#[cfg(windows)]
#[test]
#[ignore = "adds a startup entry of its own for a moment"]
fn startup_switch() {
    use registry::{Key, Root, Value};
    use startup::Source;
    own_data_folder();
    const NAME: &str = "EveryswitchTest";
    let run = Key::create(Root::User, r"Software\Microsoft\Windows\CurrentVersion\Run").unwrap();
    let approved = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
    let approved = Key::create(Root::User, approved).unwrap();
    let program = win::system_folder().join("where.exe");
    run.set(NAME, &Value::text(&format!("\"{}\" no-such-thing", program.display()))).unwrap();

    let result = std::panic::catch_unwind(|| {
        let approved =
            Key::open(Root::User, r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run").unwrap();
        assert!(startup::is_enabled(Source::UserRegistry, NAME).unwrap(), "on without a mark");
        let off = Action::Startup { source: Source::UserRegistry, id: NAME.into(), enabled: false, admin: false };
        let entry = operation::run("test", vec![off]).unwrap();
        let mark = approved.get(NAME).unwrap();
        let mark = mark.as_binary().unwrap();
        // The same bytes that Task Manager writes: 03 and the time.
        assert_eq!((mark.len(), mark[0]), (12, 3));
        let time = u64::from_le_bytes(mark[4..].try_into().unwrap());
        assert!((win::unix_ms(time) - time::now_ms()).abs() < 60_000);
        let item = startup::list().into_iter().find(|item| item.id == NAME).unwrap();
        assert!(!item.enabled && item.program == Some(program.to_string_lossy().into_owned()));
        operation::undo(&entry.id).unwrap();
        assert!(startup::is_enabled(Source::UserRegistry, NAME).unwrap());
    });
    run.remove(NAME).unwrap();
    approved.remove(NAME).unwrap();
    result.unwrap();
}

/// The file of the system stays as it is; one of the user with the same name switches it off.
#[cfg(target_os = "linux")]
#[test]
#[ignore = "adds a startup entry of its own for a moment"]
fn startup_switch() {
    use startup::Source;
    own_data_folder();
    const NAME: &str = "everyswitch-test.desktop";
    let file = linux::config_home().join("autostart").join(NAME);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    let text = "[Desktop Entry]\nType=Application\nName=Everyswitch test\nExec=true\n";
    std::fs::write(&file, text).unwrap();
    let result = std::panic::catch_unwind(|| {
        let find = || startup::list().into_iter().find(|item| item.id == NAME).unwrap();
        assert!(find().enabled && find().source == Source::UserFolder);
        let off = Action::Startup { source: Source::UserFolder, id: NAME.into(), enabled: false, admin: false };
        let entry = operation::run("test", vec![off.clone()]).unwrap();
        assert!(!find().enabled && !startup::is_enabled(Source::UserFolder, NAME).unwrap());
        operation::undo(&entry.id).unwrap();
        assert!(find().enabled && startup::is_enabled(Source::UserFolder, NAME).unwrap());

        // What was done before something failed can still be undone.
        let impossible = Action::Own(operation::Own::Desktop { changes: Vec::new() });
        assert!(operation::run("half", vec![off, impossible.clone()]).is_err() && !find().enabled);
        let half = history::lines().into_iter().find(|line| line.title == "half").unwrap();
        operation::undo(&half.id).unwrap();
        assert!(find().enabled);
        assert!(operation::run("nothing", vec![impossible]).is_err());
        assert!(history::lines().iter().all(|line| line.title != "nothing"));
    });
    std::fs::remove_file(&file).unwrap();
    result.unwrap();
}

/// Writes what is there already, so nobody notices.
#[test]
#[ignore = "writes the current settings again"]
fn same_values_again() {
    use input::Number;
    // Windows has all of this. On Linux it depends on the desktop.
    let is_there = |found: bool| assert!(found || cfg!(not(windows)));
    let plan = power::active_plan();
    is_there(plan.is_ok());
    if let Ok(plan) = plan {
        power::select_plan(&plan).unwrap();
        assert_eq!(power::active_plan().unwrap(), plan);
    }
    for display in [true, false] {
        let minutes = power::timeout(display);
        is_there(minutes.is_ok());
        if let Ok(minutes) = minutes {
            power::set_timeout(display, minutes).unwrap();
            assert_eq!(power::timeout(display).unwrap(), minutes);
        }
    }
    for number in Number::ALL {
        let value = input::number(number);
        is_there(value.is_ok());
        if let Ok(value) = value {
            input::set_number(number, value).unwrap();
            assert_eq!(input::number(number).unwrap(), value, "{number:?}");
        }
    }
    #[cfg(windows)]
    for switch in [input::Switch::Animations, input::Switch::MouseAcceleration, input::Switch::StickyKeys] {
        let on = input::switch(switch).unwrap();
        input::set_switch(switch, on).unwrap();
        assert_eq!(input::switch(switch).unwrap(), on, "{switch:?}");
    }
}

#[test]
#[ignore = "writes the current volume and brightness again"]
fn same_volume_and_brightness_again() {
    let before = audio::read().unwrap();
    for fader in &before.faders {
        audio::set_level(&fader.id, fader.level).unwrap();
        audio::set_muted(&fader.id, fader.muted).unwrap();
    }
    let after = audio::read().unwrap();
    for (a, b) in before.faders.iter().zip(&after.faders) {
        assert!(a.id == b.id && (a.level - b.level).abs() < 0.006 && a.muted == b.muted, "{a:?} {b:?}");
    }
    let before = display::controls();
    for monitor in &before {
        if let Some(brightness) = monitor.brightness {
            display::set_control(Some(&monitor.device), display::Control::Brightness, brightness);
        }
    }
    assert_eq!(display::controls(), before);
}

#[test]
#[ignore = "applies a scene that is the desk as it is"]
fn scene_of_right_now() {
    own_data_folder();
    let scene = scenes::capture("  Test scene ").unwrap();
    assert_eq!(scene.name, "Test scene");
    scenes::save(scene.clone()).unwrap();
    assert!(scenes::list().contains(&scene));
    println!("{:?}", scenes::summaries());
    assert_eq!(scenes::apply("Test scene").unwrap(), [""; 0]);
    scenes::delete("Test scene").unwrap();
}

#[test]
#[ignore = "keeps the screen on for a moment"]
fn kept_awake() {
    assert!(!power::is_kept_awake());
    power::keep_awake(true).unwrap();
    power::keep_awake(true).unwrap();
    assert!(power::is_kept_awake());
    power::keep_awake(false).unwrap();
    assert!(!power::is_kept_awake());
}

#[test]
#[ignore = "sets a shutdown three hours ahead and cancels it"]
fn shutdown_timer() {
    own_data_folder();
    let first = power::schedule(power::PowerAction::ShutDown, 3 * 3600).unwrap();
    let found = power::scheduled();
    // The second timer takes the place of the first.
    let second = power::schedule(power::PowerAction::Restart, 4 * 3600);
    let replaced = power::scheduled();
    let cancelled = power::cancel();
    // Windows itself says that nothing is left: "No shutdown is in progress".
    #[cfg(windows)]
    let windows = win::hidden("shutdown").arg("/a").stderr(std::process::Stdio::null()).status().unwrap();
    assert_eq!(found.map(|s| s.time), Some(first.time));
    assert_eq!(replaced.map(|s| s.time), Some(second.unwrap().time));
    assert!(cancelled.unwrap());
    #[cfg(windows)]
    assert_eq!(windows.code(), Some(1116));
    assert!(power::scheduled().is_none() && !power::cancel().unwrap());
}

#[test]
#[ignore = "shows another refresh rate for two seconds"]
fn a_mode_nobody_keeps_goes_away() {
    let monitor = display::monitors().unwrap().into_iter().find(|monitor| monitor.main).unwrap();
    let (device, before) = (monitor.device, monitor.current);
    let same_size =
        |mode: &&display::Mode| (mode.width, mode.height) == (before.width, before.height) && mode.hz != before.hz;
    let Some(other) = monitor.modes.iter().find(same_size) else { return };
    assert_eq!(display::saved_mode(&device).unwrap(), before, "a game or somebody else is using a mode of its own");

    let lights = display::controls();
    let started = Instant::now();
    display::try_mode(&device, *other, Duration::from_secs(2)).unwrap();
    let (during, saved) = (display::current_mode(&device).unwrap(), display::saved_mode(&device).unwrap());
    // The monitor doesn't listen while it changes, and that must not look as if it had no brightness.
    let lights_during = display::controls();
    println!("{before:?} -> {during:?}, the monitor listened again after {:?}", started.elapsed());
    std::thread::sleep(Duration::from_secs(5).saturating_sub(started.elapsed()));
    assert_eq!((during, saved, display::current_mode(&device).unwrap()), (*other, before, before));
    assert_eq!((lights_during, display::controls()), (lights.clone(), lights));
}

#[test]
#[ignore = "chooses the current sound devices again"]
fn same_sound_devices_again() {
    let state = audio::read().unwrap();
    for device in state.outputs.iter().chain(&state.inputs).filter(|device| device.is_default) {
        let before = audio::defaults_like(&device.id).unwrap().unwrap();
        assert_eq!(before.0, device.id);
        audio::make_default(&before.0, before.1.as_deref()).unwrap();
        assert_eq!(audio::defaults_like(&device.id).unwrap().unwrap(), before);
        println!("{}: a device of its own for calls: {}", device.name, before.1.is_some());
    }
}

/// The window around a Store app belongs to Windows, so finding the app behind it needs some care.
#[cfg(windows)]
#[test]
#[ignore = "opens the calculator for a few seconds"]
fn open_and_close_a_store_app() {
    let find =
        || open_windows::list().into_iter().find(|w| w.path.as_ref().is_some_and(|path| path.contains("WindowsCalculator")));
    let wait_until = |done: &dyn Fn() -> bool| {
        (0..50).any(|_| {
            std::thread::sleep(Duration::from_millis(200));
            done()
        })
    };
    assert!(find().is_none(), "somebody is using the calculator");
    apps::open("Microsoft.WindowsCalculator_8wekyb3d8bbwe!App").unwrap();
    assert!(wait_until(&|| find().is_some()), "no window");
    let window = find().unwrap();
    open_windows::minimize(window.handle);
    std::thread::sleep(Duration::from_secs(8));
    // Asleep by now, and still the same program.
    let asleep = find().map(|window| (window.pid, window.minimized));
    let program = processes::programs()
        .unwrap()
        .into_iter()
        .find(|program| program.processes.iter().any(|p| p.pid == window.pid))
        .unwrap();
    println!("{} {:?} {}", program.name, program.kind, window.title);
    let pids: Vec<u32> = program.processes.iter().map(|p| p.pid).collect();
    let asked = processes::close_gently(&pids);
    assert_eq!(asleep, Some((window.pid, true)));
    assert_eq!(program.kind, processes::Kind::Window);
    assert!(asked && wait_until(&|| find().is_none()), "still open");
}
