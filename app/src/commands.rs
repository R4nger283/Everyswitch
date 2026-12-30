//! Everything the page can ask the program to do.
//!
//! Each command says exactly what it wants; the page has no way to send a raw registry change or any other
//! [`Action`]. What can be undone answers with its line in the history.

use std::collections::BTreeMap;
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use everyswitch_core::audio::{self, Update};
use everyswitch_core::command_box::{self, Command, Context, Suggestion};
use everyswitch_core::display::{self, Control, Mode};
use everyswitch_core::error::{DENIED, INVALID, NOT_FOUND};
use everyswitch_core::history::{self, Line};
use everyswitch_core::input::{self, Number};
use everyswitch_core::lang::{self, Language};
use everyswitch_core::operation::{self, Action};
use everyswitch_core::power::{self, PowerAction, Schedule};
use everyswitch_core::processes::{self, Priority, Program};
use everyswitch_core::services::{self, StartType, Step};
use everyswitch_core::settings::{self, Settings, Theme};
use everyswitch_core::shortcuts::{self, Does, Keys, Shortcut};
use everyswitch_core::startup::{self, Source};
use everyswitch_core::{
    Error, Result, apps, console, devices, disk, elevation, files, installed, media, metrics, network, open_windows,
    optimizer, scenes, system_pages, t, text, tweaks, updates,
};
#[cfg(windows)]
use everyswitch_core::{debloat, operation::Own, restore_point};
use serde::{Deserialize, Serialize};
use tauri::ipc::{Channel, Invoke};
use tauri::{AppHandle, Wry};

use crate::jobs::{self, Repeating};
use crate::{hotkey, tray, window};

pub fn handler() -> impl Fn(Invoke<Wry>) -> bool + Send + Sync + 'static {
    tauri::generate_handler![
        start,
        ready,
        change_settings,
        set_autostart,
        #[cfg(windows)]
        go_elevated,
        open_project_page,
        newer_version,
        open_release_page,
        update_everyswitch,
        read_shortcuts,
        add_shortcut,
        remove_shortcut,
        read_history,
        undo,
        suggest,
        refresh_suggestions,
        run_suggestion,
        watch_sound,
        stop_sound,
        watch_metrics,
        stop_metrics,
        set_level,
        set_muted,
        choose_audio_device,
        press_media,
        monitors,
        monitor_controls,
        set_control,
        try_mode,
        keep_mode,
        restore_mode,
        turn_off_screen,
        power_state,
        power_now,
        schedule,
        cancel_schedule,
        keep_awake,
        choose_plan,
        set_timeout,
        restart_to_firmware,
        read_scenes,
        save_scene,
        apply_scene,
        delete_scene,
        set_scene_when,
        programs,
        program_state,
        close_program,
        end_program,
        end_process,
        freeze_program,
        set_priority,
        #[cfg(windows)]
        block_internet,
        #[cfg(windows)]
        restart_explorer,
        show_in_folder,
        read_windows,
        change_window,
        read_apps,
        open_app,
        read_installed,
        goes_with,
        uninstall,
        #[cfg(windows)]
        is_installed,
        #[cfg(windows)]
        open_folder,
        can_update,
        find_updates,
        install_update,
        read_startup,
        set_startup,
        read_services,
        change_service,
        set_service_start,
        drives,
        cleanup_kinds,
        measure,
        clean,
        analyze,
        folder,
        recycle,
        stop_job,
        read_network,
        set_dns,
        flush_dns,
        ping,
        connections,
        read_devices,
        set_device,
        read_tweaks,
        set_tweak,
        check_computer,
        #[cfg(windows)]
        read_bloat,
        #[cfg(windows)]
        remove_bloat,
        #[cfg(windows)]
        turn_off_bloat,
        #[cfg(windows)]
        has_restore_points,
        #[cfg(windows)]
        make_restore_point,
        read_input,
        set_input,
        read_system_pages,
        open_system_page,
        run_console,
        stop_console,
    ]
}

/// Counts the work that is going on.
struct Busy;

static BUSY: AtomicUsize = AtomicUsize::new(0);

impl Busy {
    fn new() -> Self {
        BUSY.fetch_add(1, Ordering::Relaxed);
        Self
    }
}

impl Drop for Busy {
    fn drop(&mut self) {
        BUSY.fetch_sub(1, Ordering::Relaxed);
    }
}

/// Whether the page still waits for an answer.
pub fn is_busy() -> bool {
    BUSY.load(Ordering::Relaxed) > 0 || lock(&CONSOLE).is_some()
}

/// Talking to the system takes time, so it happens away from the thread that keeps the window alive.
async fn background<T: Send + 'static>(work: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    let busy = Busy::new();
    let work = move || {
        let _busy = busy;
        work()
    };
    tauri::async_runtime::spawn_blocking(work).await.unwrap_or_else(|_| Err(Error::unknown()))
}

/// Makes a change that can be undone.
async fn change(title: String, actions: Vec<Action>) -> Result<Line> {
    background(move || Ok(Line::from(&operation::run(title, actions)?))).await
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn on_or_off(name: &str, on: bool) -> String {
    if on { t!("{0}: on", name) } else { t!("{0}: off", name) }
}

// ---- Everyswitch itself ------------------------------------------------------------------------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Start {
    version: &'static str,
    /// "windows" or "linux".
    system: &'static str,
    offers: Offers,
    language: Language,
    /// The code of each language we speak, and what its speakers call it.
    languages: Vec<(&'static str, &'static str)>,
    /// The texts by their English ones. Empty in English.
    texts: &'static BTreeMap<String, String>,
    settings: Settings,
    /// The page to open.
    page: String,
    command_box: bool,
    /// Nobody can see the window yet.
    hidden: bool,
    elevated: bool,
    autostart: bool,
}

/// What not every computer has.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Offers {
    tray: bool,
    hotkey: bool,
    /// Programs can see each other's windows.
    open_windows: bool,
    hibernation: bool,
}

#[tauri::command]
async fn start() -> Result<Start> {
    background(|| {
        let settings = settings::current();
        let language = lang::current();
        Ok(Start {
            version: env!("CARGO_PKG_VERSION"),
            system: std::env::consts::OS,
            offers: Offers {
                tray: tray::is_offered(),
                hotkey: hotkey::is_offered(),
                open_windows: open_windows::are_visible(),
                hibernation: power::can_hibernate(),
            },
            language,
            languages: Language::ALL.iter().map(|language| (language.code(), language.own_name())).collect(),
            texts: language.texts(),
            page: window::wanted_page().unwrap_or_else(|| settings.page.clone()),
            command_box: window::is_box_wanted(),
            settings,
            hidden: !window::is_seen(),
            elevated: elevation::is_elevated(),
            autostart: startup::starts_by_itself(),
        })
    })
    .await
}

#[tauri::command]
fn ready(app: AppHandle) {
    window::show_loaded(&app);
}

/// Only what is there gets changed.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SettingsChange {
    theme: Option<Theme>,
    language: Option<Language>,
    stay_in_tray: Option<bool>,
    hotkey: Option<bool>,
    look_for_updates: Option<bool>,
    page: Option<String>,
    commands: Option<Vec<String>>,
}

#[tauri::command]
async fn change_settings(app: AppHandle, change: SettingsChange) -> Result<Settings> {
    background(move || {
        if change.hotkey == Some(true) {
            let keys: Keys = shortcuts::BOX.parse()?;
            if settings::current().shortcuts.iter().any(|shortcut| shortcut.keys == keys) {
                return Err(Error::new(t!("One of your shortcuts has these keys already")));
            }
            change_shortcuts(&app, &keys, |settings| settings.hotkey = true)?;
        } else if change.hotkey == Some(false) {
            settings::change(|settings| settings.hotkey = false)?;
            hotkey::follow_settings(&app)?;
        }
        let settings = settings::change(|settings| {
            settings.theme = change.theme.unwrap_or(settings.theme);
            settings.language = change.language.or(settings.language);
            settings.stay_in_tray = change.stay_in_tray.unwrap_or(settings.stay_in_tray);
            settings.look_for_updates = change.look_for_updates.unwrap_or(settings.look_for_updates);
            settings.page = change.page.unwrap_or_else(|| settings.page.clone());
            settings.commands = change.commands.unwrap_or_else(|| settings.commands.clone());
        })?;
        if let Some(language) = change.language {
            lang::set(language);
        }
        if let Some(theme) = change.theme {
            window::set_theme(&app, theme);
        }
        if change.stay_in_tray.is_some() || (change.language.is_some() && tray::is_there(&app)) {
            tray::set(&app, change.stay_in_tray.unwrap_or(true))?;
        }
        Ok(settings)
    })
    .await
}

#[tauri::command]
async fn set_autostart(on: bool) -> Result<Line> {
    let title = if on { t!("Start Everyswitch at sign-in") } else { t!("Don't start Everyswitch at sign-in") };
    change(title, startup::start_by_itself(on)?).await
}

/// Starts again with the rights of an administrator, on the same page.
#[cfg(windows)]
#[tauri::command]
async fn go_elevated(app: AppHandle, page: String) -> Result<()> {
    background(move || elevation::reopen_elevated(&page)).await?;
    app.exit(0);
    Ok(())
}

#[tauri::command]
async fn open_project_page() -> Result<()> {
    background(|| files::open(env!("CARGO_PKG_REPOSITORY"))).await
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct NewerVersion {
    version: String,
    /// Otherwise the user has to download it.
    can_install: bool,
}

/// Asks at most once a day unless it is `urgent`, and not at all if the user doesn't want that.
#[tauri::command]
async fn newer_version(urgent: bool) -> Result<Option<NewerVersion>> {
    background(move || {
        let newer = updates::newer(urgent)?;
        Ok(newer.map(|version| NewerVersion { version, can_install: updates::can_install() }))
    })
    .await
}

#[tauri::command]
async fn open_release_page(version: String) -> Result<()> {
    background(move || files::open(&updates::page_of(&version)?)).await
}

/// Replaces this program by the newest one, which opens by itself.
#[tauri::command]
async fn update_everyswitch(app: AppHandle) -> Result<()> {
    background(updates::install).await?;
    app.exit(0);
    Ok(())
}

// ---- shortcuts -----------------------------------------------------------------------------

/// A shortcut as the window shows it.
#[derive(Serialize)]
struct ShortcutLine {
    keys: Keys,
    title: String,
    /// `false` when another program has the keys.
    works: bool,
}

#[tauri::command]
async fn read_shortcuts() -> Result<Vec<ShortcutLine>> {
    let line = |shortcut: Shortcut| ShortcutLine {
        title: shortcut.does.title(),
        works: hotkey::works(&shortcut.keys),
        keys: shortcut.keys,
    };
    background(move || Ok(settings::current().shortcuts.into_iter().map(line).collect())).await
}

/// Changes the settings of the keys. When another program has these keys, everything stays as it was.
fn change_shortcuts(app: &AppHandle, keys: &Keys, change: impl FnOnce(&mut Settings)) -> Result<()> {
    let before = settings::current();
    settings::change(change)?;
    let result = hotkey::follow_settings(app).and_then(|()| hotkey::check(keys));
    if result.is_err() {
        settings::change(|settings| (settings.hotkey, settings.shortcuts) = (before.hotkey, before.shortcuts))?;
        let _ = hotkey::follow_settings(app);
    }
    result
}

#[tauri::command]
async fn add_shortcut(app: AppHandle, keys: String, does: Does) -> Result<()> {
    background(move || {
        let keys: Keys = keys.parse()?;
        let settings = settings::current();
        let is_of_the_box = settings.hotkey && keys.to_string() == shortcuts::BOX;
        if is_of_the_box || settings.shortcuts.iter().any(|shortcut| shortcut.keys == keys) {
            return Err(Error::new(t!("One of your shortcuts has these keys already")));
        }
        let shortcut = Shortcut { keys: keys.clone(), does };
        change_shortcuts(&app, &keys, |settings| settings.shortcuts.push(shortcut))
    })
    .await
}

#[tauri::command]
async fn remove_shortcut(app: AppHandle, keys: String) -> Result<()> {
    background(move || {
        settings::change(|settings| settings.shortcuts.retain(|shortcut| shortcut.keys.to_string() != keys))?;
        hotkey::follow_settings(&app)
    })
    .await
}

// ---- history -------------------------------------------------------------------------------

#[tauri::command]
async fn read_history() -> Result<Vec<Line>> {
    background(|| Ok(history::lines())).await
}

#[tauri::command]
async fn undo(id: String) -> Result<Line> {
    background(move || Ok(Line::from(&operation::undo(&id)?))).await
}

// ---- command box ---------------------------------------------------------------------------

static CONTEXT: Mutex<Option<Arc<Context>>> = Mutex::new(None);

/// Looks at the computer again: programs come and go.
#[tauri::command]
async fn refresh_suggestions(pages: Vec<command_box::Page>) -> Result<()> {
    background(move || {
        let context = Arc::new(Context::gather(&pages));
        *lock(&CONTEXT) = Some(context);
        Ok(())
    })
    .await
}

#[tauri::command]
async fn suggest(text: String) -> Result<Vec<Suggestion>> {
    let context = lock(&CONTEXT).clone();
    Ok(context.map_or_else(Vec::new, |context| context.suggest(&text)))
}

#[tauri::command]
async fn run_suggestion(command: Command) -> Result<Option<String>> {
    background(move || command_box::run(command)).await
}

// ---- desk ----------------------------------------------------------------------------------

#[tauri::command]
fn watch_sound(channel: Channel<Update>) {
    audio::watch(move |update| {
        if channel.send(update).is_err() {
            audio::stop_watching();
        }
    });
}

#[tauri::command]
fn stop_sound() {
    audio::stop_watching();
}

/// What the desk shows once a second.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Vitals {
    metrics: metrics::Reading,
    playing: Option<media::NowPlaying>,
    schedule: Option<Schedule>,
}

static METRICS: Mutex<Option<Repeating>> = Mutex::new(None);

#[tauri::command]
fn watch_metrics(channel: Channel<Vitals>) {
    let repeating = Repeating::start(Duration::from_secs(1), move || {
        let _ =
            channel.send(Vitals { metrics: metrics::read(), playing: media::now_playing(), schedule: power::scheduled() });
    });
    *lock(&METRICS) = Some(repeating);
}

#[tauri::command]
fn stop_metrics() {
    *lock(&METRICS) = None;
}

#[tauri::command]
async fn set_level(fader: String, level: f32) -> Result<()> {
    background(move || audio::set_level(&fader, level)).await
}

#[tauri::command]
async fn set_muted(fader: String, muted: bool) -> Result<()> {
    background(move || audio::set_muted(&fader, muted)).await
}

#[tauri::command]
async fn choose_audio_device(device: String, name: String) -> Result<Line> {
    let title = t!("Sound goes to {0}", name);
    change(title, vec![Action::AudioDevice { device, calls: None }]).await
}

#[tauri::command]
async fn press_media(button: media::Button) -> Result<()> {
    background(move || media::press(button)).await
}

#[tauri::command]
async fn read_scenes() -> Result<Vec<scenes::Summary>> {
    background(|| Ok(scenes::summaries())).await
}

#[tauri::command]
async fn save_scene(name: String) -> Result<()> {
    background(move || scenes::save(scenes::capture(&name))).await
}

#[tauri::command]
async fn apply_scene(name: String) -> Result<Option<String>> {
    background(move || command_box::run(Command::Scene { name })).await
}

/// Together with the shortcuts that brought it.
#[tauri::command]
async fn delete_scene(app: AppHandle, name: String) -> Result<()> {
    background(move || {
        scenes::delete(&name)?;
        let before = settings::current().shortcuts.len();
        let brings_it = Does::Scene { name };
        let now = settings::change(|settings| settings.shortcuts.retain(|shortcut| shortcut.does != brings_it))?;
        if now.shortcuts.len() < before { hotkey::follow_settings(&app) } else { Ok(()) }
    })
    .await
}

#[tauri::command]
async fn set_scene_when(name: String, when: scenes::When) -> Result<()> {
    background(move || scenes::set_when(&name, when)).await
}

// ---- display -------------------------------------------------------------------------------

/// Longer than the page counts, so that the page's own answer comes first.
const TRIAL: Duration = Duration::from_secs(16);

#[tauri::command]
async fn monitors() -> Result<Vec<display::Monitor>> {
    background(display::monitors).await
}

#[tauri::command]
async fn monitor_controls() -> Result<Vec<display::Controls>> {
    background(|| Ok(display::controls())).await
}

#[tauri::command]
fn set_control(device: Option<String>, control: Control, percent: u32) {
    display::set_control(device.as_deref(), control, percent);
}

#[tauri::command]
async fn try_mode(device: String, mode: Mode) -> Result<()> {
    background(move || display::try_mode(&device, mode, TRIAL)).await
}

#[tauri::command]
async fn keep_mode(device: String, mode: Mode) -> Result<Line> {
    display::keep_trial();
    let title = t!("Resolution: {0}", format!("{} × {}, {} Hz", mode.width, mode.height, mode.hz));
    change(title, vec![Action::DisplayMode { device, mode }]).await
}

#[tauri::command]
async fn restore_mode(device: String) -> Result<()> {
    background(move || {
        display::keep_trial();
        display::restore(&device);
        Ok(())
    })
    .await
}

#[tauri::command]
async fn turn_off_screen() -> Result<()> {
    background(display::turn_off).await
}

// ---- power ---------------------------------------------------------------------------------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PowerState {
    plans: Vec<power::Plan>,
    display_minutes: Option<u32>,
    sleep_minutes: Option<u32>,
    awake: bool,
    schedule: Option<Schedule>,
    last_boot: i64,
}

#[tauri::command]
async fn power_state() -> Result<PowerState> {
    background(|| {
        Ok(PowerState {
            plans: power::plans()?,
            display_minutes: power::timeout(true).ok(),
            sleep_minutes: power::timeout(false).ok(),
            awake: power::is_kept_awake(),
            schedule: power::scheduled(),
            last_boot: power::last_boot(),
        })
    })
    .await
}

#[tauri::command]
async fn power_now(action: PowerAction) -> Result<()> {
    background(move || power::run(action)).await
}

#[tauri::command]
async fn schedule(action: PowerAction, seconds: u64) -> Result<Schedule> {
    background(move || power::schedule(action, seconds)).await
}

#[tauri::command]
async fn cancel_schedule() -> Result<bool> {
    background(power::cancel).await
}

#[tauri::command]
async fn keep_awake(on: bool) -> Result<()> {
    background(move || power::keep_awake(on)).await
}

#[tauri::command]
async fn choose_plan(id: String) -> Result<Line> {
    let title = t!("Power plan: {0}", power::plan_name(&id));
    change(title, vec![Action::PowerPlan { plan: id }]).await
}

#[tauri::command]
async fn set_timeout(display: bool, minutes: u32) -> Result<Line> {
    let time = if minutes == 0 { t!("never") } else { text::duration(u64::from(minutes) * 60) };
    let title = if display { t!("Turn off the screen: {0}", time) } else { t!("Go to sleep: {0}", time) };
    change(title, vec![Action::PowerTimeout { display, minutes }]).await
}

#[tauri::command]
async fn restart_to_firmware() -> Result<Line> {
    change(t!("Restart into the BIOS settings"), vec![Action::RestartToFirmware]).await
}

// ---- running programs ----------------------------------------------------------------------

#[tauri::command]
async fn programs() -> Result<Vec<Program>> {
    background(processes::programs).await
}

/// The program as it is right now; its processes come and go.
fn program(id: &str) -> Result<Program> {
    let program = processes::programs()?.into_iter().find(|program| program.id == id);
    program.ok_or_else(|| Error::new(t!("The program is not running any more")))
}

#[derive(Serialize)]
struct ProgramState {
    priority: Option<Priority>,
    blocked: bool,
}

#[tauri::command]
async fn program_state(id: String) -> Result<ProgramState> {
    background(move || {
        let program = program(&id)?;
        // The one that started the others. A browser gives the rest of them a lower priority.
        let is_first = |process: &&processes::Process| program.processes.iter().all(|other| other.pid != process.parent);
        Ok(ProgramState {
            priority: program.processes.iter().find(is_first).and_then(|process| processes::priority(process.pid)),
            #[cfg(windows)]
            blocked: program.path.is_some_and(|path| network::is_blocked(&path)),
            #[cfg(not(windows))]
            blocked: false,
        })
    })
    .await
}

/// Asks the program to close. `false` when it has no window that could be asked.
#[tauri::command]
async fn close_program(id: String) -> Result<bool> {
    background(move || {
        let pids: Vec<u32> = program(&id)?.processes.iter().map(|p| p.pid).collect();
        Ok(processes::close_gently(&pids))
    })
    .await
}

fn end(title: String, processes: &[processes::Process]) -> Result<Line> {
    let mut refused = Vec::new();
    for process in processes {
        match processes::terminate(process.pid, process.started) {
            // It belongs to another user or runs with more rights than we do.
            Err(error) if error.code == DENIED => {
                refused.push(Action::Terminate { pid: process.pid, started: process.started })
            }
            result => result?,
        }
    }
    Ok(Line::from(&operation::run(title, refused)?))
}

#[tauri::command]
async fn end_program(id: String) -> Result<Line> {
    background(move || {
        let program = program(&id)?;
        end(t!("Ended: {0}", program.name), &program.processes)
    })
    .await
}

#[tauri::command]
async fn end_process(id: String, pid: u32) -> Result<Line> {
    background(move || {
        let program = program(&id)?;
        let one: Vec<_> = program.processes.into_iter().filter(|process| process.pid == pid).collect();
        end(t!("Ended: {0}", format!("{} ({pid})", program.name)), &one)
    })
    .await
}

#[tauri::command]
async fn freeze_program(id: String, freeze: bool) -> Result<()> {
    background(move || program(&id)?.processes.iter().try_for_each(|p| processes::set_suspended(p.pid, freeze))).await
}

#[tauri::command]
async fn set_priority(id: String, priority: Priority) -> Result<()> {
    background(move || {
        // Some processes of a program may refuse, like the sandbox of a browser. One that agrees is enough.
        let results: Vec<Result<()>> =
            program(&id)?.processes.iter().map(|p| processes::set_priority(p.pid, priority)).collect();
        if results.iter().any(Result::is_ok) { Ok(()) } else { results.into_iter().next().unwrap_or(Ok(())) }
    })
    .await
}

#[cfg(windows)]
#[tauri::command]
async fn block_internet(path: String, blocked: bool) -> Result<Line> {
    let name = files::friendly_name(&path);
    let title = if blocked { t!("Kept off the internet: {0}", name) } else { t!("Back on the internet: {0}", name) };
    change(title, vec![Action::Own(Own::InternetBlock { program: path, blocked })]).await
}

#[tauri::command]
async fn show_in_folder(path: String) -> Result<()> {
    background(move || files::show_in_folder(&path)).await
}

#[cfg(windows)]
#[tauri::command]
async fn restart_explorer() -> Result<()> {
    background(processes::restart_explorer).await
}

#[tauri::command]
async fn read_windows() -> Result<Vec<open_windows::Window>> {
    background(|| Ok(open_windows::list())).await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
enum WindowStep {
    Front,
    Minimize,
    Close,
    Pin,
    Unpin,
}

#[tauri::command]
async fn change_window(handle: isize, step: WindowStep) -> Result<()> {
    background(move || {
        match step {
            WindowStep::Front => open_windows::bring_to_front(handle),
            WindowStep::Minimize => open_windows::minimize(handle),
            WindowStep::Close => open_windows::close(handle)?,
            WindowStep::Pin => open_windows::set_topmost(handle, true)?,
            WindowStep::Unpin => open_windows::set_topmost(handle, false)?,
        }
        Ok(())
    })
    .await
}

// ---- installed programs --------------------------------------------------------------------

#[tauri::command]
async fn read_apps() -> Result<Vec<apps::App>> {
    background(apps::list).await
}

#[tauri::command]
async fn open_app(id: String) -> Result<()> {
    background(move || apps::open(&id)).await
}

#[tauri::command]
async fn read_installed() -> Result<Vec<installed::Program>> {
    background(|| Ok(installed::list())).await
}

/// The names of what is removed together with it.
#[tauri::command]
async fn goes_with(id: String) -> Result<Vec<String>> {
    background(move || installed::goes_with(&id)).await
}

#[tauri::command]
async fn uninstall(id: String) -> Result<()> {
    background(move || installed::uninstall(&id)).await
}

#[cfg(windows)]
#[tauri::command]
async fn is_installed(id: String) -> Result<bool> {
    background(move || Ok(installed::is_installed(&id))).await
}

/// Linux spreads a program over many folders.
#[cfg(windows)]
#[tauri::command]
async fn open_folder(path: String) -> Result<()> {
    background(move || {
        // Only folders: this must not become a way to start something.
        if Path::new(&path).is_dir() { files::open(&path) } else { Err(Error::system(NOT_FOUND)) }
    })
    .await
}

#[tauri::command]
async fn can_update() -> Result<bool> {
    background(|| Ok(installed::can_update())).await
}

#[tauri::command]
async fn find_updates() -> Result<Vec<installed::Update>> {
    background(|| installed::find_updates(&jobs::begin("updates"))).await
}

#[tauri::command]
async fn install_update(id: String) -> Result<()> {
    background(move || installed::update(&id, &jobs::begin("updates"))).await
}

// ---- startup and services ------------------------------------------------------------------

#[tauri::command]
async fn read_startup() -> Result<Vec<startup::Item>> {
    background(|| Ok(startup::list())).await
}

#[tauri::command]
async fn set_startup(source: Source, id: String, name: String, enabled: bool) -> Result<Line> {
    let title = if enabled { t!("Starts by itself: {0}", name) } else { t!("No longer starts by itself: {0}", name) };
    let action = |admin| vec![Action::Startup { source, id: id.clone(), enabled, admin }];
    match change(title.clone(), action(false)).await {
        Err(error) if error.code == DENIED && source.may_need_admin() => change(title, action(true)).await,
        result => result,
    }
}

#[tauri::command]
async fn read_services() -> Result<Vec<services::Service>> {
    background(services::list).await
}

#[tauri::command]
async fn change_service(service: String, name: String, step: Step) -> Result<Line> {
    let title = match step {
        Step::Start => t!("Service started: {0}", name),
        Step::Stop => t!("Service stopped: {0}", name),
        Step::Restart => t!("Service restarted: {0}", name),
    };
    change(title, vec![Action::Service { service, step }]).await
}

#[tauri::command]
async fn set_service_start(service: String, name: String, start_type: StartType) -> Result<Line> {
    let kind = match start_type {
        StartType::AutomaticDelayed => t!("a little later"),
        StartType::Automatic => t!("at startup"),
        StartType::Manual => t!("when needed"),
        StartType::Disabled => t!("disabled"),
    };
    let title = t!("{0} starts: {1}", name, kind);
    change(title, vec![Action::ServiceStartType { service, start_type }]).await
}

// ---- disk ----------------------------------------------------------------------------------

#[tauri::command]
async fn drives() -> Result<Vec<disk::Drive>> {
    background(|| Ok(disk::drives())).await
}

#[tauri::command]
async fn cleanup_kinds() -> Result<Vec<disk::CleanupKind>> {
    background(|| Ok(disk::kinds())).await
}

fn kind_of(id: &str) -> Result<disk::CleanupKind> {
    disk::kinds().into_iter().find(|kind| kind.id == id).ok_or_else(|| Error::system(INVALID))
}

/// Measured one after another by the page, so one flag is enough for all of them.
#[tauri::command]
async fn measure(kind: String) -> Result<disk::Amount> {
    background(move || disk::measure(kind_of(&kind)?.id, &jobs::begin("measure"))).await
}

/// Cleans several kinds and says how much each of them freed. Those for the whole computer are done together, so
/// that the system asks only once.
#[tauri::command]
async fn clean(kinds: Vec<String>) -> Result<u64> {
    background(move || {
        let flag = jobs::begin("clean");
        let kinds = kinds.iter().map(|id| kind_of(id)).collect::<Result<Vec<_>>>()?;
        let (system, own): (Vec<_>, Vec<_>) = kinds.into_iter().partition(|kind| kind.needs_admin);
        let mut freed = 0;
        for kind in &own {
            freed += disk::clean(kind.id, &flag)?.bytes;
        }
        if !system.is_empty() {
            // The helper can't tell how much it deleted, so it is measured before and after.
            let sum =
                || -> Result<u64> { system.iter().map(|k| Ok(disk::measure(k.id, &AtomicBool::new(false))?.bytes)).sum() };
            let before = sum()?;
            let actions = system.iter().map(|kind| Action::SystemCleanup { kind: kind.id.to_owned() }).collect();
            operation::run(t!("Cleaned up: {0}", names(&system)), actions)?;
            freed += before.saturating_sub(sum()?);
        }
        if !own.is_empty() {
            operation::run(t!("Cleaned up: {0}", names(&own)), Vec::new())?;
        }
        Ok(freed)
    })
    .await
}

fn names(kinds: &[disk::CleanupKind]) -> String {
    kinds.iter().map(|kind| kind.name.as_str()).collect::<Vec<_>>().join(", ")
}

static TREE: Mutex<Option<disk::Tree>> = Mutex::new(None);

#[derive(Clone, Serialize)]
struct Progress {
    files: u64,
    place: PathBuf,
}

#[derive(Serialize)]
struct Folder {
    folder: disk::Item,
    /// The folders it is in, the outermost one first.
    above: Vec<Above>,
    items: Vec<disk::Item>,
}

#[derive(Serialize)]
struct Above {
    name: String,
    path: PathBuf,
}

fn show_folder(path: &Path) -> Result<Folder> {
    let tree = lock(&TREE);
    let listed = tree.as_ref().and_then(|tree| Some((tree.list(path)?, tree.root())));
    let ((folder, items), root) = listed.ok_or_else(|| Error::system(NOT_FOUND))?;
    let mut above: Vec<Above> = path
        .ancestors()
        .skip(1)
        .take_while(|path| path.starts_with(root))
        .map(|path| Above { name: disk::name_of(path), path: path.to_owned() })
        .collect();
    above.reverse();
    Ok(Folder { folder, above, items })
}

#[tauri::command]
async fn analyze(path: PathBuf, channel: Channel<Progress>) -> Result<Folder> {
    background(move || {
        let flag = jobs::begin("analyze");
        let tree = disk::analyze(&path, &flag, &|files, place| {
            let _ = channel.send(Progress { files, place: place.to_owned() });
        })?;
        *lock(&TREE) = Some(tree);
        show_folder(&path)
    })
    .await
}

#[tauri::command]
async fn folder(path: PathBuf) -> Result<Folder> {
    background(move || show_folder(&path)).await
}

/// Moves something to the trash and shows the folder it was in. `None` when the user stopped it.
#[tauri::command]
async fn recycle(path: PathBuf) -> Result<Option<Folder>> {
    background(move || {
        if !disk::recycle(&path)? {
            return Ok(None);
        }
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        operation::run(
            if cfg!(windows) { t!("Moved to the Recycle Bin: {0}", name) } else { t!("Moved to the trash: {0}", name) },
            Vec::new(),
        )?;
        if let Some(tree) = lock(&TREE).as_mut() {
            tree.remove(&path);
        }
        show_folder(path.parent().unwrap_or(&path)).map(Some)
    })
    .await
}

#[tauri::command]
fn stop_job(name: String) {
    jobs::stop(&name);
}

// ---- network and devices -------------------------------------------------------------------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Network {
    adapters: Vec<network::Adapter>,
    dns_options: Vec<network::DnsOption>,
    dns_redirected: bool,
}

#[tauri::command]
async fn read_network() -> Result<Network> {
    background(|| {
        Ok(Network {
            adapters: network::adapters(),
            dns_options: network::dns_options().into(),
            dns_redirected: network::dns_is_redirected(),
        })
    })
    .await
}

#[tauri::command]
async fn set_dns(adapter: String, option: String) -> Result<Line> {
    let option = network::dns_options().into_iter().find(|o| o.id == option).ok_or_else(|| Error::system(INVALID))?;
    let servers = option.servers.iter().map(|&server| server.to_owned()).collect();
    let title = t!("DNS: {0}", option.name);
    change(title, vec![Action::Dns { adapter, servers }]).await
}

#[tauri::command]
async fn flush_dns() -> Result<()> {
    background(network::flush_dns).await
}

/// Milliseconds to the router and to the internet.
#[tauri::command]
async fn ping(address: Ipv4Addr) -> Result<Option<u32>> {
    background(move || Ok(network::ping(address))).await
}

/// The connections of one program.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ProgramConnections {
    name: String,
    path: Option<String>,
    /// Where it is connected to, without doubles.
    remote: Vec<String>,
    /// The ports on which it waits for others.
    listening: Vec<u16>,
}

#[tauri::command]
async fn connections() -> Result<Vec<ProgramConnections>> {
    background(|| {
        let mut programs: BTreeMap<String, ProgramConnections> = BTreeMap::new();
        // Programs also talk to each other on the same computer; that is nobody else's business.
        let leaves = |c: &network::Connection| !c.remote.starts_with("127.") && c.remote != "::1";
        for connection in network::connections().into_iter().filter(leaves) {
            let path = processes::path_of(connection.pid);
            let id = processes::program_id(path.as_deref(), "system");
            let name = path.as_deref().map_or_else(|| t!("The system"), files::friendly_name);
            let empty = ProgramConnections { name, path, remote: Vec::new(), listening: Vec::new() };
            let program = programs.entry(id).or_insert(empty);
            if connection.listening {
                program.listening.push(connection.local_port);
            } else if connection.remote_port != 0 {
                program.remote.push(format!("{}:{}", connection.remote, connection.remote_port));
            }
        }
        let mut programs: Vec<_> = programs.into_values().collect();
        for program in &mut programs {
            program.remote.sort();
            program.remote.dedup();
            program.listening.sort_unstable();
            program.listening.dedup();
        }
        programs.sort_by(|a, b| b.remote.len().cmp(&a.remote.len()).then_with(|| text::compare(&a.name, &b.name)));
        Ok(programs)
    })
    .await
}

#[tauri::command]
async fn read_devices() -> Result<Vec<devices::Device>> {
    background(devices::list).await
}

#[tauri::command]
async fn set_device(device: String, name: String, enabled: bool) -> Result<Line> {
    change(on_or_off(&name, enabled), vec![Action::Device { device, enabled }]).await
}

// ---- settings of the system -----------------------------------------------------------------

#[tauri::command]
async fn read_tweaks() -> Result<Vec<tweaks::Row>> {
    background(|| Ok(tweaks::rows())).await
}

#[tauri::command]
async fn set_tweak(id: String, value: u32) -> Result<Line> {
    let tweak = tweaks::find(&id).ok_or_else(|| Error::system(INVALID))?;
    change(tweak.title(value), vec![tweak.action(value)]).await
}

/// What keeps the computer from being as fast as it could be.
#[tauri::command]
async fn check_computer() -> Result<Vec<optimizer::Finding>> {
    background(|| Ok(optimizer::check())).await
}

/// The apps that came with Windows.
#[cfg(windows)]
#[tauri::command]
async fn read_bloat() -> Result<Vec<debloat::App>> {
    background(|| Ok(debloat::apps())).await
}

#[cfg(windows)]
#[tauri::command]
async fn remove_bloat(id: String, name: String) -> Result<Line> {
    let title = t!("Removed: {0}", name);
    change(title, vec![Action::Own(Own::StoreApp { family: id, installed: false })]).await
}

/// Every switch for ads and tracking at once, so that Windows asks only once.
#[cfg(windows)]
#[tauri::command]
async fn turn_off_bloat(restore_point: bool) -> Result<Line> {
    background(move || {
        let on = tweaks::rows().into_iter().filter(|row| row.bloat && row.value == Some(1));
        let actions = on.filter_map(|row| Some(tweaks::find(row.id)?.action(0))).collect();
        let first = if restore_point { vec![Action::Own(Own::RestorePoint)] } else { Vec::new() };
        Ok(Line::from(&operation::run_after(first, on_or_off(&t!("Ads and tracking"), false), actions)?))
    })
    .await
}

/// Whether Windows makes restore points on this computer.
#[cfg(windows)]
#[tauri::command]
async fn has_restore_points() -> Result<bool> {
    background(|| Ok(restore_point::are_on())).await
}

#[cfg(windows)]
#[tauri::command]
async fn make_restore_point() -> Result<Line> {
    change(t!("There is a restore point of today"), vec![Action::Own(Own::RestorePoint)]).await
}

/// A slider for the mouse or the keyboard.
#[derive(Serialize)]
struct Input {
    name: Number,
    lowest: u32,
    highest: u32,
    value: Option<u32>,
}

#[tauri::command]
async fn read_input() -> Result<Vec<Input>> {
    let read = |name: Number| {
        let (lowest, highest) = name.range();
        Input { name, lowest, highest, value: input::number(name).ok() }
    };
    background(move || Ok(Number::ALL.map(read).into())).await
}

#[tauri::command]
async fn set_input(name: Number, value: u32) -> Result<Line> {
    let title = match name {
        Number::MouseSpeed => t!("Pointer speed: {0}", value),
        Number::WheelLines => t!("Lines per wheel step: {0}", value),
        Number::KeyRepeat => t!("Key repeat rate: {0}", value),
        Number::KeyDelay => t!("Delay before a key repeats: {0}", value),
    };
    change(title, vec![Action::Number { name, value }]).await
}

#[tauri::command]
async fn read_system_pages() -> Result<Vec<system_pages::Page>> {
    background(|| Ok(system_pages::all())).await
}

#[tauri::command]
async fn open_system_page(target: String) -> Result<()> {
    background(move || system_pages::open(&target)).await
}

// ---- command line --------------------------------------------------------------------------

static CONSOLE: Mutex<Option<console::Running>> = Mutex::new(None);

#[tauri::command]
async fn run_console(command: String, channel: Channel<Vec<console::Line>>) -> Result<()> {
    background(move || {
        // Held until the command is noted down: a short one may end before that.
        let mut slot = lock(&CONSOLE);
        *slot = Some(console::run(&command, move |lines| {
            if matches!(lines.last(), Some(console::Line::End(_))) {
                // What the command has opened may live on, so there is nothing left to stop.
                *lock(&CONSOLE) = None;
            }
            let _ = channel.send(lines);
        })?);
        Ok(())
    })
    .await
}

#[tauri::command]
fn stop_console() {
    if let Some(running) = lock(&CONSOLE).as_ref() {
        running.stop();
    }
}
