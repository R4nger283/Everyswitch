//! The one window of the program. While only the icon next to the clock is needed there is none, because the browser
//! engine behind it takes twenty times the memory of everything else.

#[cfg_attr(windows, path = "window/windows.rs")]
#[cfg_attr(target_os = "linux", path = "window/linux.rs")]
mod system;

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use everyswitch_core::settings::{self, Theme};
use everyswitch_core::{Error, automatic, elevation, notice, storage, t, updates};
use tauri::webview::{Color, NewWindowResponse, WebviewWindowBuilder};
use tauri::{AppHandle, Emitter, Manager, RunEvent, WebviewUrl, WebviewWindow, WindowEvent, Wry};

use crate::{commands, hotkey, icons, tray};

const LABEL: &str = "main";
/// Opens the command box as well.
pub const BOX_FLAG: &str = "--box";
/// How long a closed window is kept. It opens at once when somebody needs it again.
const KEPT: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, PartialEq)]
enum Stage {
    Missing,
    /// Its page is still loading. It shows itself when it is ready.
    Loading,
    There,
}

/// Nobody may wait for the main thread while holding this one, because the main thread asks for it too.
static STAGE: Mutex<Stage> = Mutex::new(Stage::Missing);
static SEEN: AtomicBool = AtomicBool::new(true);
static PAGE: Mutex<Option<String>> = Mutex::new(None);
static BOX_WANTED: AtomicBool = AtomicBool::new(false);
static TIMES_CLOSED: AtomicU32 = AtomicU32::new(0);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The page to open instead of the last one. Only the first page that asks gets it.
pub fn wanted_page() -> Option<String> {
    lock(&PAGE).take()
}

/// Whether the new page should open the command box right away.
pub fn is_box_wanted() -> bool {
    BOX_WANTED.swap(false, Ordering::Relaxed)
}

/// Whether somebody can look at the window. The page stops measuring while nobody can.
pub fn is_seen() -> bool {
    SEEN.load(Ordering::Relaxed)
}

pub fn error(error: tauri::Error) -> Error {
    Error::new(error.to_string())
}

pub fn run(page: Option<String>, hidden: bool, to_command_box: bool) {
    system::prepare();
    let settings = settings::current();
    settings::speak();
    *lock(&PAGE) = page;
    BOX_WANTED.store(to_command_box, Ordering::Relaxed);

    let mut builder = tauri::Builder::default();
    if !testing::is_on() {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, arguments, _| {
            show(app, arguments.iter().any(|a| a == BOX_FLAG))
        }));
    }
    let app = icons::register(builder)
        .invoke_handler(commands::handler())
        .setup(move |app| {
            if settings.stay_in_tray || hidden {
                let _ = tray::set(app.handle(), true);
            }
            if !hidden || !tray::is_there(app.handle()) {
                *lock(&STAGE) = Stage::Loading;
                build(app.handle())?;
            }
            if settings.hotkey || !settings.shortcuts.is_empty() {
                // Another program may have taken some of the keys meanwhile; the settings show which.
                let _ = hotkey::follow_settings(app.handle());
            }
            let app = app.handle().clone();
            automatic::watch(move |text| {
                notice::show(text, false);
                let _ = app.emit("scenes", ());
            });
            updates::clean_up();
            Ok(())
        })
        .build(tauri::generate_context!());
    match app {
        Ok(app) => app.run(|app, event| match event {
            RunEvent::WindowEvent { event, .. } => on_window_event(app, event),
            // The last window is gone, but nobody chose "Quit".
            RunEvent::ExitRequested { code: None, api, .. } if tray::is_there(app) => api.prevent_exit(),
            _ => {}
        }),
        Err(error) => {
            system::complain(&t!("Everyswitch could not start: {0}", error));
            std::process::exit(1);
        }
    }
}

fn build(app: &AppHandle) -> tauri::Result<WebviewWindow> {
    let settings = settings::current();
    // A process with the rights of an administrator can't share the folder with one that has none.
    let folder = storage::path_of(if elevation::is_elevated() { "WebView (administrator)" } else { "WebView" });
    let mut window = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::default())
        .title("Everyswitch")
        .inner_size(settings.width, settings.height)
        .min_inner_size(940.0, 600.0)
        .maximized(settings.maximized)
        .theme(tauri_theme(settings.theme))
        .data_directory(folder)
        .disable_drag_drop_handler()
        .on_navigation(system::is_our_page)
        .on_new_window(|_, _| NewWindowResponse::Deny);
    if testing::is_on() {
        window = testing::prepare(window);
    } else {
        // Shown when its page is ready.
        window = window.prevent_overflow().center().visible(false);
    }
    let window = system::tune(window).build()?;
    system::is_built(&window);
    paint_frame(&window);
    // If the page never says that it is ready, an empty window still tells more than none.
    let late = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(5));
        if *lock(&STAGE) == Stage::Loading {
            show_loaded(&late);
        }
    });
    Ok(window)
}

fn tauri_theme(theme: Theme) -> Option<tauri::Theme> {
    match theme {
        Theme::System => None,
        Theme::Dark => Some(tauri::Theme::Dark),
        Theme::Light => Some(tauri::Theme::Light),
    }
}

pub fn set_theme(app: &AppHandle, theme: Theme) {
    if let Some(window) = app.get_webview_window(LABEL) {
        let _ = window.set_theme(tauri_theme(theme));
        paint_frame(&window);
    }
}

/// The title bar gets the color of the page below it, where that is possible.
fn paint_frame(window: &WebviewWindow) {
    let dark = window.theme().is_ok_and(|theme| theme == tauri::Theme::Dark);
    // The same color as `--rail` in ui/style.css.
    let (red, green, blue) = if dark { (0x0B, 0x19, 0x16) } else { (0xB2, 0xCB, 0xBD) };
    let _ = window.set_background_color(Some(Color(red, green, blue, 255)));
    system::paint_frame(window, [red, green, blue]);
}

/// The page is ready. That happens again when a new language was chosen, and then the window may be closed already.
pub fn show_loaded(app: &AppHandle) {
    *lock(&STAGE) = Stage::There;
    if let Some(window) = app.get_webview_window(LABEL).filter(|w| is_seen() && !w.is_visible().unwrap_or(true)) {
        let _ = window.show();
        let _ = window.set_focus();
    }
}

/// Brings the window to the front, from next to the clock or from behind others.
pub fn show(app: &AppHandle, to_command_box: bool) {
    let window = app.get_webview_window(LABEL);
    window.iter().for_each(system::before_it_comes_to_the_front);
    let mut stage = lock(&STAGE);
    match (*stage, window) {
        (Stage::There, Some(window)) => {
            let _ = window.unminimize();
            let _ = window.show();
            let _ = window.set_focus();
            tell_whether_seen(&window, true);
            if to_command_box {
                let _ = window.emit("command-box", ());
            }
        }
        (Stage::Loading, _) => {
            BOX_WANTED.fetch_or(to_command_box, Ordering::Relaxed);
        }
        _ => {
            *stage = Stage::Loading;
            SEEN.store(true, Ordering::Relaxed);
            BOX_WANTED.store(to_command_box, Ordering::Relaxed);
            let app = app.clone();
            // On this thread, which may be the main one, making a window would wait for itself.
            std::thread::spawn(move || {
                // The window before this one takes a moment to go.
                for _ in 0..500 {
                    if app.get_webview_window(LABEL).is_none() {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
                if build(&app).is_err() {
                    *lock(&STAGE) = Stage::Missing;
                }
            });
        }
    }
}

/// Leaves only the icon next to the clock.
fn put_away(app: &AppHandle, window: &WebviewWindow) {
    let _ = window.hide();
    tell_whether_seen(window, false);
    let time = TIMES_CLOSED.fetch_add(1, Ordering::Relaxed) + 1;
    let app = app.clone();
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(KEPT);
            let mut stage = lock(&STAGE);
            if is_seen() || TIMES_CLOSED.load(Ordering::Relaxed) != time {
                return;
            }
            // An update or a cleanup still wants to tell how it went.
            if !commands::is_busy() {
                *stage = Stage::Missing;
                system::is_gone();
                let _ = app.get_webview_window(LABEL).map(|window| window.destroy());
                return;
            }
        }
    });
}

fn tell_whether_seen(window: &WebviewWindow, seen: bool) {
    if SEEN.swap(seen, Ordering::Relaxed) != seen {
        let _ = window.emit("seen", seen);
    }
}

fn on_window_event(app: &AppHandle, event: WindowEvent) {
    let Some(window) = app.get_webview_window(LABEL) else { return };
    match event {
        WindowEvent::CloseRequested { api, .. } => {
            remember_size(&window);
            if tray::is_there(app) {
                api.prevent_close();
                put_away(app, &window);
            }
        }
        // A minimized window has no size. One that is hidden can still get a new one.
        WindowEvent::Resized(size) if size.width == 0 => tell_whether_seen(&window, false),
        WindowEvent::Resized(_) if window.is_visible().unwrap_or(true) => tell_whether_seen(&window, true),
        WindowEvent::ThemeChanged(_) => paint_frame(&window),
        _ => {}
    }
}

fn remember_size(window: &WebviewWindow) {
    let maximized = window.is_maximized().unwrap_or(false);
    let size = window.inner_size().ok().zip(window.scale_factor().ok()).map(|(size, scale)| size.to_logical::<f64>(scale));
    let _ = settings::change(|settings| {
        settings.maximized = maximized;
        // While maximized or minimized the size is not the one to come back to.
        if let Some(size) = size.filter(|size| !maximized && size.width >= 900.0 && size.height >= 500.0) {
            (settings.width, settings.height) = (size.width.round(), size.height.round());
        }
    });
}

type Builder<'a> = WebviewWindowBuilder<'a, Wry, AppHandle>;

/// The interface test starts the program with a port to talk to it, see `tools/window.mjs`.
#[cfg(debug_assertions)]
mod testing {
    pub fn is_on() -> bool {
        std::env::var_os("EVERYSWITCH_TEST_PORT").is_some()
    }

    /// These scripts run before those of the page.
    pub fn prepare(mut window: super::Builder<'_>) -> super::Builder<'_> {
        if let Ok(script) = std::env::var("EVERYSWITCH_TEST_WATCH") {
            window = window.initialization_script(script);
        }
        let file = std::env::var("EVERYSWITCH_TEST_SCRIPT").unwrap_or_default();
        window = window.initialization_script(std::fs::read_to_string(file).unwrap_or_default());
        super::system::prepare_for_tests(window)
    }
}

#[cfg(not(debug_assertions))]
mod testing {
    pub fn is_on() -> bool {
        false
    }

    pub fn prepare(window: super::Builder<'_>) -> super::Builder<'_> {
        window
    }
}
