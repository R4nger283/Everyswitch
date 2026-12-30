//! Reads the real computer and changes nothing. `--nocapture` shows what was found.
//!
//! What a computer has differs, on Linux more than on Windows, so a part that isn't there is fine. What is there has to
//! make sense.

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
    assert!((time::now_ms() - me.started).abs() < 120_000);
    let cpu: f64 = list.iter().map(|p| p.cpu).sum();
    assert!(cpu > 0.0 && cpu <= 101.0, "the processor is {cpu:.1} % busy");
    for name in common::VITAL {
        assert!(list.iter().any(|p| p.name == name && p.critical), "{name}");
    }

    let count = common::count_processes();
    assert!(count.abs_diff(list.len()) <= 8, "{} here, the system says {count}", list.len());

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
    println!(
        "{} windows of {} programs",
        windows.len(),
        windows.iter().filter_map(|w| w.path.as_ref()).collect::<std::collections::HashSet<_>>().len()
    );
    assert!(windows.iter().all(|w| w.pid != 0 && !w.title.is_empty()));
}

#[test]
fn services_of_the_system() {
    let list = match services::list() {
        Ok(list) => list,
        // A container or a system without systemd.
        Err(error) if cfg!(not(windows)) => return println!("{error}"),
        Err(error) => panic!("{error}"),
    };
    let (at_least, one, nobody) =
        if cfg!(windows) { (100, "Spooler", "NoSuchService") } else { (20, "systemd-journald.service", "no-such.service") };
    assert!(list.len() > at_least, "{} services", list.len());
    let service = list.iter().find(|s| s.id == one).unwrap();
    assert!(service.system && service.description.len() > 10 && !service.description.starts_with('@'));
    assert_eq!(services::start_type(one).unwrap(), service.start_type);
    assert_eq!(services::state(one).unwrap(), service.state);
    assert_eq!(services::state(nobody).unwrap_err().message, "There is no such service");
    println!(
        "not from the system: {:?}",
        list.iter().filter(|s| !s.system).map(|s| (&s.id, s.state, s.start_type)).collect::<Vec<_>>()
    );
}

#[test]
fn startup_programs() {
    let list = startup::list();
    for item in &list {
        println!("  {} {:?} {} [{:?}]", if item.enabled { "on " } else { "off" }, item.source, item.name, item.program);
        assert_eq!(startup::is_enabled(item.source, &item.id).unwrap(), item.enabled, "{}", item.id);
        assert!(!item.name.is_empty());
        #[cfg(windows)]
        assert!(startup::may_change_for_all(item.source, &item.id), "a task of Windows itself: {}", item.id);
    }
}

#[test]
fn power_state() {
    let plans = power::plans().unwrap();
    assert_eq!(plans.iter().filter(|p| p.active).count(), usize::from(!plans.is_empty()));
    assert!(!plans.is_empty() || cfg!(not(windows)));
    println!("{:?}", plans.iter().map(|p| (&p.name, p.active)).collect::<Vec<_>>());
    let timeouts = [power::timeout(true), power::timeout(false)];
    assert!(timeouts.iter().all(Result::is_ok) || cfg!(not(windows)), "{timeouts:?}");
    println!("minutes until the display turns off, and until sleep: {timeouts:?}");
    println!(
        "hibernation {}, on for {}",
        power::can_hibernate(),
        text::duration(((time::now_ms() - power::last_boot()) / 1000) as u64)
    );
}

#[test]
fn monitors_and_brightness() {
    let monitors = match display::monitors() {
        Ok(monitors) => monitors,
        // A console without a desktop.
        Err(error) if cfg!(not(windows)) => return println!("{error}"),
        Err(error) => panic!("{error}"),
    };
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
    let state = match audio::read() {
        Ok(state) => state,
        // Nothing here makes a sound.
        Err(error) if cfg!(not(windows)) => return println!("{error}"),
        Err(error) => panic!("{error}"),
    };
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
    if cfg!(not(windows)) && audio::read().is_err() {
        return println!("no sound: {updates:?}");
    }
    let audio::Update::State(state) = &updates[0] else { panic!("the state comes first") };
    let peaks: Vec<_> =
        updates.iter().filter_map(|u| if let audio::Update::Peaks(p) = u { Some(p) } else { None }).collect();
    // Twenty, or fewer while the computer is busy with other tests.
    assert!((8..=25).contains(&peaks.len()), "{} meter readings in a second", peaks.len());
    assert_eq!(peaks[0].len(), state.faders.len());
    assert!(peaks.iter().flat_map(|p| p.iter()).all(|p| (0.0..=1.0).contains(p)));
}

#[test]
fn installed_programs() {
    let start = Instant::now();
    let list = installed::list();
    let mut origins = std::collections::BTreeMap::new();
    for program in &list {
        *origins.entry(program.origin).or_insert(0) += 1;
    }
    println!("{origins:?} in {:?}", start.elapsed());
    assert!(!list.is_empty() && list.iter().all(|p| !p.name.is_empty() && !p.id.is_empty()));
    let ids: std::collections::HashSet<_> = list.iter().map(|p| &p.id).collect();
    assert_eq!(ids.len(), list.len(), "an id is there twice");
    for p in list.iter().filter(|p| p.origin.is_some()) {
        println!(
            "  {:<40} {:<12} {:>8} {:?}",
            p.name,
            p.origin.unwrap_or_default(),
            p.size.map(text::size).unwrap_or_default(),
            p.icon
        );
        assert!(
            p.icon.as_ref().is_none_or(|icon| cfg!(not(windows)) || std::path::Path::new(icon).is_file()),
            "{:?}",
            p.icon
        );
    }
}

#[test]
fn start_menu() {
    let start = Instant::now();
    let list = apps::list().unwrap();
    println!("{} apps in {:?}: {:?}", list.len(), start.elapsed(), list.iter().map(|a| &a.name).collect::<Vec<_>>());
    assert!(list.len() > if cfg!(windows) { 10 } else { 0 } && list.iter().all(|a| !a.id.is_empty() && !a.name.is_empty()));
    let start = Instant::now();
    let some: Vec<&apps::App> = list.iter().take(12).collect();
    let icons = some.iter().filter(|a| icons::read(&a.icon, 32).is_some()).count();
    println!("{icons} of {} icons in {:?}", some.len(), start.elapsed());
    assert!(icons + 1 >= some.len() || cfg!(not(windows)), "only {icons} of {} have an icon", some.len());
}

#[test]
fn devices_have_groups() {
    let list = devices::list().unwrap();
    println!("{:#?}", list.iter().map(|d| (&d.group, &d.name, d.enabled, d.can_disable)).collect::<Vec<_>>());
    if let Some(screen) = list.iter().find(|d| d.group == "Graphics card") {
        assert!(!screen.can_disable && !devices::may_disable(&screen.id));
    }
    assert!(!list.is_empty());
    for d in &list {
        let enabled = devices::is_enabled(&d.id);
        assert!(enabled == Some(d.enabled) || (cfg!(not(windows)) && enabled.is_none() && !d.can_disable), "{}", d.id);
    }
    assert_eq!(devices::is_enabled(r"USB\NO_SUCH_DEVICE"), None);
}

#[test]
fn switches_of_the_system() {
    let rows = tweaks::rows();
    assert!(!rows.is_empty() || cfg!(not(windows)));
    for row in rows {
        assert!(row.value.is_some(), "{}", row.id);
        // Undo has to be able to come back from every value.
        let inverse = tweaks::find(row.id).unwrap().action(1).inverse().unwrap();
        assert!(inverse.is_some());
        println!("  {:<40} {:?}", row.name, row.value);
    }
    for number in input::Number::ALL {
        let (lowest, highest) = number.range();
        let value = match input::number(number) {
            Ok(value) => value,
            Err(error) if cfg!(windows) => panic!("{number:?}: {error}"),
            Err(_) => continue,
        };
        println!("  {number:?} {value}");
        assert!((lowest..=highest).contains(&value) || number == input::Number::WheelLines);
    }
}

#[test]
fn drives_and_cleanup() {
    let drives = disk::drives();
    for drive in &drives {
        println!("  {} {}, {} free, {:?}", drive.id, drive.name, text::size(drive.free), disk::is_hard_disk(&drive.root));
    }
    let main = if cfg!(windows) { r"C:\" } else { "/" };
    assert!(drives.iter().any(|d| d.root == std::path::Path::new(main) && d.free < d.total));
    // Some folders hold hundreds of thousands of files. Then this also shows that it can be canceled.
    let enough = std::sync::atomic::AtomicBool::new(false);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            std::thread::sleep(Duration::from_secs(4));
            enough.store(true, std::sync::atomic::Ordering::Relaxed);
        });
        for kind in disk::kinds() {
            scope.spawn(|| {
                let start = Instant::now();
                let kind = kind;
                match disk::measure(kind.id, &enough) {
                    Ok(amount) => println!(
                        "  {:<32} {:>8} {:>6} files, {:?}",
                        kind.name,
                        text::size(amount.bytes),
                        amount.files,
                        start.elapsed()
                    ),
                    Err(error) => {
                        println!("  {:<32} {error}, {:?}", kind.name, start.elapsed());
                        assert!(
                            error.code == error::CANCELLED && start.elapsed() < Duration::from_secs(8),
                            "{}: {error}",
                            kind.name
                        );
                    }
                }
            });
        }
    });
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
        println!(
            "  {} [{}] connected={} on={} manual dns={} {} Mbit",
            a.name,
            a.model,
            a.connected,
            a.enabled,
            a.manual_dns,
            a.speed / 1_000_000
        );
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

#[cfg(windows)]
#[test]
fn firewall_is_readable() {
    let start = Instant::now();
    assert!(!network::is_blocked(r"C:\no\such\program.exe"));
    println!("asked the firewall in {:?}", start.elapsed());
}

/// Runs a command to its end. Every line comes with the time it took to arrive.
fn run(command: &str) -> Vec<(Duration, console::Line)> {
    let (sender, lines) = std::sync::mpsc::channel();
    let start = Instant::now();
    let _running = console::run(command, move |lines| {
        lines.into_iter().for_each(|line| drop(sender.send((start.elapsed(), line))));
    })
    .unwrap();
    let mut got: Vec<(Duration, console::Line)> = Vec::new();
    while !matches!(got.last(), Some((_, console::Line::End(_)))) {
        got.push(lines.recv_timeout(Duration::from_secs(30)).unwrap());
    }
    println!("{command}\n{got:#?}");
    got
}

#[test]
fn the_console_answers_line_by_line() {
    use console::Line;
    let got = run(if cfg!(windows) {
        "'ğüşıöç €'; Start-Sleep -Milliseconds 700; cmd /c 'echo ikinci& exit 3' # note"
    } else {
        "echo 'ğüşıöç €'; sleep 0.7; echo ikinci; exit 3 # note"
    });
    let texts: Vec<_> = got.iter().map(|(_, line)| line.clone()).collect();
    assert_eq!(texts, [Line::Output("ğüşıöç €".into()), Line::Output("ikinci".into()), Line::End(3)]);
    assert!(got[1].0 - got[0].0 > Duration::from_millis(400), "the first line did not come at once");
}

#[test]
fn errors_of_the_console_are_readable() {
    use console::Line;
    let parts = |command| {
        let (mut output, mut error, mut code) = (Vec::new(), String::new(), None);
        for (_, line) in run(command) {
            match line {
                Line::Output(text) => output.push(text),
                Line::Error(text) => error += &text,
                Line::End(number) => code = Some(number),
            }
        }
        (output, error, code)
    };
    // One command that fails, one that writes to its error output, and one that isn't even valid.
    if cfg!(not(windows)) {
        let (output, error, code) = parts("cat /no/such/file; echo 'warnung ü' >&2; echo after");
        assert!(output == ["after"] && code == Some(0), "{output:?} {code:?}");
        assert!(error.contains("/no/such/file") && error.ends_with("warnung ü"), "{error}");
        let (output, error, code) = parts("echo $(");
        assert!(output.is_empty() && !error.is_empty() && code.is_some_and(|code| code != 0), "{error} {code:?}");
        return;
    }
    let (output, error, code) = parts("Get-Item C:\\no\\such\\file; cmd /c 'echo warnung ü 1>&2'; 'after'");
    assert!(output == ["after"] && code == Some(0), "{output:?} {code:?}");
    assert!(error.contains("such") && error.ends_with("warnung ü ") | error.ends_with("warnung ü"), "{error}");
    assert!(!error.contains("CLIXML") && !error.contains("NativeCommandError"), "{error}");
    let (output, error, code) = parts("'a' + (");
    assert!(output.is_empty() && !error.is_empty() && !error.contains("CLIXML") && code == Some(1), "{error} {code:?}");
}

#[test]
fn many_lines_come_together() {
    use console::Line;
    let (sender, parts) = std::sync::mpsc::channel();
    let command = if cfg!(windows) { "1..60000" } else { "seq 60000" };
    let start = Instant::now();
    let _running = console::run(command, move |lines| drop(sender.send(lines))).unwrap();
    let parts: Vec<Vec<Line>> = parts.iter().collect();
    println!("{} parts in {:?}", parts.len(), start.elapsed());
    // Each of them costs the window some time.
    assert!(parts.len() < 100, "{} parts", parts.len());
    assert!(parts.iter().all(|lines| !lines.is_empty() && lines.len() <= console::MOST_LINES));
    let last: Vec<_> = parts.iter().flatten().rev().take(2).cloned().collect();
    assert_eq!(last, [Line::End(0), Line::Output("60000".into())]);
}

#[test]
fn the_console_can_be_stopped() {
    use console::Line;
    let (sender, lines) = std::sync::mpsc::channel();
    let command = if cfg!(windows) { "ping -n 60 127.0.0.1" } else { "echo 127.0.0.1; sleep 60; echo never" };
    let running = console::run(command, move |lines| lines.into_iter().for_each(|line| drop(sender.send(line)))).unwrap();
    // Wait until the program itself runs, so that the whole tree is there.
    let first = lines.iter().find(|line| matches!(line, Line::Output(text) if text.contains("127.0.0.1")));
    assert!(first.is_some());
    let start = Instant::now();
    running.stop();
    let end = lines.iter().find(|line| matches!(line, Line::End(_)));
    assert!(matches!(end, Some(Line::End(code)) if code != 0), "{end:?}");
    assert!(start.elapsed() < Duration::from_secs(3), "{:?}", start.elapsed());
}

#[test]
fn nothing_was_written() {
    let folder = common::own_data_folder();
    assert!(settings::current().commands.is_empty());
    assert!(scenes::list().is_empty() && history::lines().is_empty());
    assert_eq!(std::fs::read_dir(folder).unwrap().count(), 0);
}

#[test]
fn what_slows_the_computer_down() {
    let start = Instant::now();
    let found = optimizer::check();
    for finding in &found {
        let sign = if finding.good { "fine  " } else { "better" };
        println!("  {sign} {}: {} {:?}", finding.name, finding.detail, finding.remedy);
        let is_hardware = ["Monitor cable", "System drive"].contains(&finding.name.as_str());
        assert!(finding.good || finding.remedy.is_some() || is_hardware);
        assert!(!finding.good || finding.remedy.is_none());
    }
    println!("{:.1} s", start.elapsed().as_secs_f64());
    for name in ["Startup", "Temporary files", "Last restart", "Memory", "Processor"] {
        assert!(found.iter().any(|finding| finding.name == name), "{name}");
    }
    assert!(found.iter().any(|finding| finding.name.starts_with("Room on ")));
}

#[cfg(windows)]
#[test]
fn apps_that_came_with_windows() {
    let apps = debloat::apps();
    for app in &apps {
        println!("  {} {}: {} {:?}", if app.recommended { "x" } else { " " }, app.name, app.description, app.uninstaller);
        assert!(debloat::is_installed(&app.id).unwrap() && !app.name.is_empty());
        assert!(app.icon.as_ref().is_none_or(|icon| std::path::Path::new(icon).is_file()));
    }
    // The Store itself is there and not offered.
    assert!(apps.iter().all(|app| !app.id.contains("WindowsStore")));
}
