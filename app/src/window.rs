//! The one window of the program. While only the icon next to the clock is needed there is none, because the browser
//! engine behind it takes twenty times the memory of everything else.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use everyswitch_core::lang;
use everyswitch_core::settings::{self, Theme};
use everyswitch_core::{Error, elevation, storage, t, win};
use tauri::webview::{Color, NewWindowResponse, WebviewWindowBuilder};
use tauri::{AppHandle, Emitter, Manager, RunEvent, WebviewUrl, WebviewWindow, WindowEvent};
use windows::Win32::Graphics::Dwm::{DWMWA_BORDER_COLOR, DWMWA_CAPTION_COLOR, DwmSetWindowAttribute};
use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MessageBoxW};
use windows::core::{HSTRING, w};

use crate::{commands, hotkey, icons, tray};

const LABEL: &str = "main";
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

pub fn run(page: Option<String>, hidden: bool) {
    // These would let somebody else decide which browser engine runs here, maybe with the rights of an administrator.
    for name in ["BROWSER_EXECUTABLE_FOLDER", "USER_DATA_FOLDER", "ADDITIONAL_BROWSER_ARGUMENTS", "RELEASE_CHANNEL_PREFERENCE"] {
        // No other thread is running yet.
        unsafe { std::env::remove_var(format!("WEBVIEW2_{name}")) };
    }
    win::init_com();
    let settings = settings::current();
    lang::set(settings.language.unwrap_or_else(lang::of_the_system));
    *lock(&PAGE) = page;

    let mut builder = tauri::Builder::default();
    if !testing::is_on() {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, _, _| show(app, false)));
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
            if settings.hotkey {
                // Another program may have taken the keys meanwhile; the switch in the settings shows it.
                let _ = hotkey::set(app.handle(), true);
            }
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
            let text = HSTRING::from(t!("Everyswitch could not start: {0}", error));
            unsafe { MessageBoxW(None, &text, w!("Everyswitch"), MB_ICONERROR) };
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
        .browser_accelerator_keys(false)
        .disable_drag_drop_handler()
        .on_navigation(|url| url.host_str() == Some("tauri.localhost"))
        .on_new_window(|_, _| NewWindowResponse::Deny);
    window = match testing::port() {
        // Beside the screen and without ever taking the focus: somebody may be working or playing meanwhile.
        Some(port) => window
            .additional_browser_args(&format!("--remote-debugging-port={port}"))
            .position(-4000.0, 0.0)
            .skip_taskbar(true)
            .focusable(false)
            .focused(false),
        // Shown when its page is ready.
        None => window.prevent_overflow().center().visible(false),
    };
    let window = window.build()?;
    if let Ok(handle) = window.hwnd() {
        win::set_main_window(handle.0 as isize);
    }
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
        Theme::Windows => None,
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

/// The title bar gets the color of the page below it. Windows 10 doesn't know how, and that is fine.
fn paint_frame(window: &WebviewWindow) {
    let dark = window.theme().is_ok_and(|theme| theme == tauri::Theme::Dark);
    // The same color as `--rail` in ui/style.css.
    let (red, green, blue) = if dark { (0x0B, 0x19, 0x16) } else { (0xB2, 0xCB, 0xBD) };
    let _ = window.set_background_color(Some(Color(red, green, blue, 255)));
    let color = u32::from_le_bytes([red, green, blue, 0]);
    if let Ok(handle) = window.hwnd() {
        for part in [DWMWA_CAPTION_COLOR, DWMWA_BORDER_COLOR] {
            let _ = unsafe { DwmSetWindowAttribute(handle, part, (&raw const color).cast(), size_of::<u32>() as u32) };
        }
    }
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
    let mut stage = lock(&STAGE);
    match (*stage, app.get_webview_window(LABEL)) {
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
                win::set_main_window(0);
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

/// The interface test starts the program with a port to talk to. Its window stays outside the screen.
#[cfg(debug_assertions)]
pub mod testing {
    pub fn port() -> Option<u16> {
        std::env::var("EVERYSWITCH_TEST_PORT").ok()?.parse().ok()
    }

    pub fn is_on() -> bool {
        port().is_some()
    }
}

#[cfg(not(debug_assertions))]
pub mod testing {
    pub fn port() -> Option<u16> {
        None
    }

    pub fn is_on() -> bool {
        false
    }
}
