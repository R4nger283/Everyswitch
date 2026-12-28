//! Reads the real computer and changes nothing. `--nocapture` shows what was found.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::time::{Duration, Instant};

use everyswitch_core::*;

#[test]
fn processes_and_programs() {
    processes::list().unwrap();
    std::thread::sleep(Duration::from_millis(1000));
    let list = processes::list().unwrap();
    let me = list.iter().find(|p| p.pid == std::process::id()).unwrap();
    assert_eq!(me.path.as_deref(), std::env::current_exe().unwrap().to_str());
    assert!((win::now_ms() - me.started).abs() < 120_000);
    let cpu: f64 = list.iter().map(|p| p.cpu).sum();
    assert!(cpu > 0.0 && cpu <= 101.0, "the processor is {cpu:.1} % busy");
    for name in ["csrss.exe", "lsass.exe", "System", "wininit.exe"] {
        assert!(list.iter().any(|p| p.name == name && p.critical), "{name}");
    }

    let tasklist = win::hidden("tasklist").args(["/fo", "csv", "/nh"]).output().unwrap();
    // tasklist also counts the idle process and itself.
    let count = String::from_utf8_lossy(&tasklist.stdout).lines().count();
    assert!(count.abs_diff(list.len()) <= 8, "{} here, {count} in tasklist", list.len());

    let programs = processes::programs().unwrap();
    assert!(programs.iter().map(|p| p.processes.len()).sum::<usize>().abs_diff(list.len()) <= 8);
    let mut largest: Vec<_> = programs.iter().collect();
    largest.sort_by_key(|p| std::cmp::Reverse(p.memory));
    println!("{} processes, {} programs, {cpu:.1} % busy", list.len(), programs.len());
    for p in largest.iter().take(6) {
        println!("  {:<34} {:>8} {:?} {} processes", p.name, text::size(p.memory), p.kind, p.processes.len());
    }
}

#[test]
fn windows_on_the_taskbar() {
    let windows = open_windows::list();
    println!("{} windows of {} programs", windows.len(), windows.iter().filter_map(|w| w.path.as_ref()).collect::<std::collections::HashSet<_>>().len());
    assert!(windows.iter().all(|w| w.pid != 0 && !w.title.is_empty()));
}

#[test]
fn services_of_windows() {
    let list = services::list().unwrap();
    assert!(list.len() > 100, "{} services", list.len());
    let spooler = list.iter().find(|s| s.id == "Spooler").unwrap();
    assert!(spooler.windows && spooler.description.len() > 10 && !spooler.description.starts_with('@'));
    assert_eq!(services::start_type("Spooler").unwrap(), spooler.start_type);
    assert_eq!(services::state("NoSuchService").unwrap_err().code, 1060);
    println!("not from Windows: {:?}", list.iter().filter(|s| !s.windows).map(|s| (&s.id, s.state, s.start_type)).collect::<Vec<_>>());
}

#[test]
fn startup_programs() {
    let list = startup::list();
    for item in &list {
        println!("  {} {:?} {} [{:?}]", if item.enabled { "on " } else { "off" }, item.source, item.name, item.program);
        assert_eq!(startup::is_enabled(item.source, &item.id).unwrap(), item.enabled, "{}", item.id);
        assert!(!item.name.is_empty() && !startup::is_windows_task(&item.id));
    }
}

#[test]
fn power_state() {
    let plans = power::plans().unwrap();
    assert_eq!(plans.iter().filter(|p| p.active).count(), 1);
    println!("{:?}", plans.iter().map(|p| (&p.name, p.active)).collect::<Vec<_>>());
    println!("display {} min, sleep {} min", power::timeout(true).unwrap(), power::timeout(false).unwrap());
    println!("hibernation {}, on for {}", power::can_hibernate(), text::duration(((win::now_ms() - power::last_boot()) / 1000) as u64));
}

#[test]
fn monitors_and_brightness() {
    let monitors = display::monitors().unwrap();
    // A server without a screen has none.
    assert!(monitors.is_empty() || monitors.iter().filter(|m| m.main).count() == 1);
    for m in &monitors {
        assert!(!m.name.is_empty() && m.modes.contains(&m.current), "{m:?}");
        assert!(m.modes.windows(2).all(|two| two[0] != two[1]), "a mode is listed twice");
        println!("{} {:?}, {} modes, largest {:?}", m.name, m.current, m.modes.len(), m.modes[0]);
    }
    let controls = display::controls();
    println!("{controls:?}");
    assert!(controls.iter().all(|c| c.brightness.is_none_or(|b| b <= 100) && monitors.iter().any(|m| m.device == c.device)));
}

#[test]
fn sound() {
    let state = audio::read().unwrap();
    assert!(state.outputs.iter().filter(|d| d.is_default).count() <= 1);
    assert_eq!(state.faders.iter().any(|f| f.id == audio::MASTER), !state.outputs.is_empty());
    assert!(state.faders.iter().all(|f| (0.0..=1.0).contains(&f.level) && !f.name.is_empty()), "{state:?}");
    for f in &state.faders {
        println!("  {:<30} {:>3.0} muted={}", f.name, f.level * 100.0, f.muted);
    }
    println!("{:?}", state.outputs.iter().chain(&state.inputs).map(|d| (&d.name, d.is_default)).collect::<Vec<_>>());
    if let Some(output) = state.outputs.iter().find(|d| d.is_default) {
        assert_eq!(audio::defaults_like(&output.id).unwrap().unwrap().0, output.id);
    }
    assert!(audio::set_level("no such program", 1.0).is_err());
}

#[test]
fn sound_is_watched() {
    let (sender, updates) = std::sync::mpsc::channel();
    audio::watch(move |update| drop(sender.send(update)));
    std::thread::sleep(Duration::from_millis(1100));
    audio::stop_watching();
    std::thread::sleep(Duration::from_millis(100));
    let updates: Vec<_> = updates.try_iter().collect();
    let audio::Update::State(state) = &updates[0] else { panic!("the state comes first") };
    let peaks: Vec<_> = updates.iter().filter_map(|u| if let audio::Update::Peaks(p) = u { Some(p) } else { None }).collect();
    assert!((12..=25).contains(&peaks.len()), "{} meter readings in a second", peaks.len());
    assert_eq!(peaks[0].len(), state.faders.len());
    assert!(peaks.iter().flat_map(|p| p.iter()).all(|p| (0.0..=1.0).contains(p)));
}

#[test]
fn installed_programs() {
    let start = Instant::now();
    let list = installed::list();
    println!("{} classic, {} from the Store, {:?}", list.iter().filter(|p| !p.store).count(), list.iter().filter(|p| p.store).count(), start.elapsed());
    assert!(!list.is_empty() && list.iter().all(|p| !p.name.is_empty() && !p.id.is_empty()));
    let ids: std::collections::HashSet<_> = list.iter().map(|p| &p.id).collect();
    assert_eq!(ids.len(), list.len(), "an id is there twice");
    let store: Vec<_> = list.iter().filter(|p| p.store).collect();
    println!("Store: {:?}", store.iter().map(|p| (&p.name, p.icon.is_some())).collect::<Vec<_>>());
    for p in store.iter().filter_map(|p| p.icon.as_ref()) {
        assert!(std::path::Path::new(p).is_file(), "{p}");
    }
}

#[test]
fn start_menu() {
    let start = Instant::now();
    let list = apps::list().unwrap();
    println!("{} apps in {:?}", list.len(), start.elapsed());
    assert!(list.len() > 10 && list.iter().all(|a| !a.id.is_empty() && !a.name.is_empty()));
    let start = Instant::now();
    let icons = list.iter().take(12).filter(|a| icons::read(&format!("shell:AppsFolder\\{}", a.id), 32).is_some()).count();
    println!("12 icons in {:?}", start.elapsed());
    assert!(icons >= 11, "only {icons} of 12 have an icon");
}

#[test]
fn devices_have_groups() {
    let list = devices::list().unwrap();
    println!("{:#?}", list.iter().map(|d| (&d.group, &d.name, d.enabled, d.can_disable)).collect::<Vec<_>>());
    let screen = list.iter().find(|d| d.group == "Graphics card").unwrap();
    assert!(!screen.can_disable && !devices::may_disable(&screen.id));
    for d in &list {
        assert_eq!(devices::is_enabled(&d.id), Some(d.enabled), "{}", d.id);
    }
    assert_eq!(devices::is_enabled(r"USB\NO_SUCH_DEVICE"), None);
}

#[test]
fn windows_settings() {
    for row in tweaks::rows() {
        assert!(row.value.is_some(), "{}", row.id);
        // Undo has to be able to come back from every value.
        let inverse = tweaks::find(row.id).unwrap().action(1).inverse().unwrap();
        assert!(inverse.is_some());
        println!("  {:<40} {:?}", row.name, row.value);
    }
    for number in input::Number::ALL {
        let (lowest, highest) = number.range();
        let value = input::number(number).unwrap();
        println!("  {number:?} {value}");
        assert!((lowest..=highest).contains(&value) || number == input::Number::WheelLines);
    }
}

#[test]
fn drives_and_cleanup() {
    let drives = disk::drives();
    println!("{:?}", drives.iter().map(|d| (d.letter, &d.name, text::size(d.free))).collect::<Vec<_>>());
    assert!(drives.iter().any(|d| d.letter == 'C' && d.free < d.total));
    let nobody_cancels = std::sync::atomic::AtomicBool::new(false);
    for kind in disk::kinds() {
        let start = Instant::now();
        let amount = disk::measure(kind.id, &nobody_cancels).unwrap();
        println!("  {:<32} {:>8} {:>6} files, {:?}", kind.name, text::size(amount.bytes), amount.files, start.elapsed());
    }
}

#[test]
fn busy_with_what() {
    metrics::read();
    std::thread::sleep(Duration::from_millis(1000));
    let start = Instant::now();
    let reading = metrics::read();
    println!("{reading:?} in {:?}", start.elapsed());
    assert!((0.0..=100.0).contains(&reading.cpu));
    assert!(reading.memory_used > 0 && reading.memory_used < reading.memory_total);
    println!("playing: {}", media::now_playing().is_some());
}

#[test]
fn network_adapters() {
    let adapters = network::adapters();
    for a in &adapters {
        println!("  {} [{}] connected={} on={} manual dns={} {} Mbit", a.name, a.model, a.connected, a.enabled, a.manual_dns, a.speed / 1_000_000);
        assert!(!a.device.is_empty() && !a.name.is_empty());
        assert!(!a.connected || a.enabled);
    }
    if network::ping(std::net::Ipv4Addr::LOCALHOST).is_none() {
        panic!("this computer does not answer itself");
    }
    println!("DNS redirected: {}", network::dns_is_redirected());
}

#[test]
fn connections_belong_to_processes() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let client = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    let list = network::connections();
    let me = std::process::id();
    assert!(list.iter().any(|c| c.pid == me && c.listening && c.local_port == port));
    let mine = list.iter().find(|c| c.pid == me && !c.listening && c.remote_port == port).unwrap();
    assert_eq!((mine.remote.as_str(), mine.local_port), ("127.0.0.1", client.local_addr().unwrap().port()));
    println!("{} connections", list.len());
}

#[test]
fn firewall_is_readable() {
    let start = Instant::now();
    assert!(!network::is_blocked(r"C:\no\such\program.exe"));
    println!("asked the firewall in {:?}", start.elapsed());
}

/// Runs a command to its end. Every line comes with the time it took to arrive.
fn powershell(command: &str) -> Vec<(Duration, console::Line)> {
    let (sender, lines) = std::sync::mpsc::channel();
    let start = Instant::now();
    let _running = console::run(command, move |line| drop(sender.send((start.elapsed(), line)))).unwrap();
    let mut got: Vec<(Duration, console::Line)> = Vec::new();
    while !matches!(got.last(), Some((_, console::Line::End(_)))) {
        got.push(lines.recv_timeout(Duration::from_secs(30)).unwrap());
    }
    println!("{command}\n{got:#?}");
    got
}

#[test]
fn powershell_answers_line_by_line() {
    use console::Line;
    let got = powershell("'ğüşıöç €'; Start-Sleep -Milliseconds 700; cmd /c 'echo ikinci& exit 3' # note");
    let texts: Vec<_> = got.iter().map(|(_, line)| line.clone()).collect();
    assert_eq!(texts, [Line::Output("ğüşıöç €".into()), Line::Output("ikinci".into()), Line::End(3)]);
    assert!(got[1].0 - got[0].0 > Duration::from_millis(400), "the first line did not come at once");
}

#[test]
fn powershell_errors_are_readable() {
    use console::Line;
    let parts = |command| {
        let (mut output, mut error, mut code) = (Vec::new(), String::new(), None);
        for (_, line) in powershell(command) {
            match line {
                Line::Output(text) => output.push(text),
                Line::Error(text) => error += &text,
                Line::End(number) => code = Some(number),
            }
        }
        (output, error, code)
    };
    // One command that fails, one that writes to its error output, and one that isn't even valid.
    let (output, error, code) = parts("Get-Item C:\\no\\such\\file; cmd /c 'echo warnung ü 1>&2'; 'after'");
    assert!(output == ["after"] && code == Some(0), "{output:?} {code:?}");
    assert!(error.contains("such") && error.ends_with("warnung ü ") | error.ends_with("warnung ü"), "{error}");
    assert!(!error.contains("CLIXML") && !error.contains("NativeCommandError"), "{error}");
    let (output, error, code) = parts("'a' + (");
    assert!(output.is_empty() && !error.is_empty() && !error.contains("CLIXML") && code == Some(1), "{error} {code:?}");
}

#[test]
fn powershell_can_be_stopped() {
    use console::Line;
    let (sender, lines) = std::sync::mpsc::channel();
    let running = console::run("ping -n 60 127.0.0.1", move |line| drop(sender.send(line))).unwrap();
    // Wait until ping itself runs, so that the whole tree is there.
    let first = lines.iter().find(|line| matches!(line, Line::Output(text) if text.contains("127.0.0.1")));
    assert!(first.is_some());
    let start = Instant::now();
    running.stop();
    let end = lines.iter().find(|line| matches!(line, Line::End(_)));
    assert_eq!(end, Some(Line::End(1)));
    assert!(start.elapsed() < Duration::from_secs(3), "{:?}", start.elapsed());
}

#[test]
fn nothing_was_written() {
    let folder = common::own_data_folder();
    assert!(settings::current().commands.is_empty());
    assert!(scenes::list().is_empty() && history::lines().is_empty());
    assert_eq!(std::fs::read_dir(folder).unwrap().count(), 0);
}
