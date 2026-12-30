//! A small label of our own near the bottom of the screen, like the one the volume keys bring up. It never takes the
//! focus, and the mouse goes through it.

use std::ffi::c_void;
use std::sync::atomic::{AtomicIsize, Ordering};

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CLEARTYPE_QUALITY, CreateFontW, CreateSolidBrush, DEFAULT_CHARSET, DT_END_ELLIPSIS, DT_NOPREFIX,
    DT_RTLREADING, DT_SINGLELINE, DT_VCENTER, DeleteObject, DrawTextW, EndPaint, FW_SEMIBOLD, FillRect, GetDC,
    GetMonitorInfoW, GetStockObject, GetTextExtentPoint32W, HFONT, HGDIOBJ, MONITOR_DEFAULTTOPRIMARY, MONITORINFO,
    MonitorFromWindow, NULL_PEN, PAINTSTRUCT, Polygon, ReleaseDC, SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Accessibility::NotifyWinEvent;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForMonitor, MDT_EFFECTIVE_DPI, SetThreadDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, EVENT_SYSTEM_ALERT, GWLP_USERDATA,
    GetForegroundWindow, GetMessageW, GetWindowLongPtrW, LWA_ALPHA, MSG, OBJID_ALERT, PostMessageW, PostQuitMessage,
    RegisterClassW, SW_SHOWNOACTIVATE, SetLayeredWindowAttributes, SetTimer, SetWindowLongPtrW, ShowWindow, WM_CLOSE,
    WM_DESTROY, WM_PAINT, WM_TIMER, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::{HSTRING, PCWSTR, Result, w};

use crate::lang;

const MILLISECONDS: u32 = 1800;

// The dark colors of ui/style.css, as Windows wants them: blue, green, red.
const GROUND: COLORREF = COLORREF(0x28_2E_17);
const WORDS: COLORREF = COLORREF(0xEE_F4_EA);
const MARK: COLORREF = COLORREF(0x4D_B8_FF);
const BAD_MARK: COLORREF = COLORREF(0x70_84_FF);

/// The one that is on the screen, so that the next can send it away.
static SHOWN: AtomicIsize = AtomicIsize::new(0);

/// What the window needs to paint itself.
struct Label {
    text: Vec<u16>,
    font: HFONT,
    bad: bool,
    /// Pixels for each of the units that a screen without scaling has.
    scale: f32,
}

pub fn show(text: &str, bad: bool) {
    let text: Vec<u16> = text.encode_utf16().collect();
    // A window belongs to its thread. This one ends together with it.
    std::thread::spawn(move || unsafe { appear(text, bad) });
}

unsafe fn appear(text: Vec<u16>, bad: bool) -> Result<()> {
    SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    let monitor = MonitorFromWindow(GetForegroundWindow(), MONITOR_DEFAULTTOPRIMARY);
    let mut about = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    GetMonitorInfoW(monitor, &mut about).ok()?;
    let (mut dpi, mut same) = (96u32, 96u32);
    let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut same);
    let scale = dpi as f32 / 96.0;
    let pixels = |units: f32| (units * scale).round() as i32;

    let height = -pixels(17.0);
    let weight = FW_SEMIBOLD.0 as i32;
    let quality = CLEARTYPE_QUALITY;
    let font = CreateFontW(
        height,
        0,
        0,
        0,
        weight,
        0,
        0,
        0,
        DEFAULT_CHARSET,
        Default::default(),
        Default::default(),
        quality,
        0,
        w!("Segoe UI"),
    );
    let work = about.rcWork;
    let width = (width_of(&text, font) + pixels(62.0)).min((work.right - work.left) * 3 / 4);
    let (tall, above) = (pixels(46.0), pixels(56.0));
    let (left, top) = ((work.left + work.right - width) / 2, work.bottom - above - tall);

    let class = w!("Everyswitch notice");
    let module = GetModuleHandleW(None)?;
    // Fails when it is known already.
    RegisterClassW(&WNDCLASSW {
        lpfnWndProc: Some(on_message),
        hInstance: module.into(),
        lpszClassName: class,
        ..Default::default()
    });
    let kind = WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT | WS_EX_LAYERED;
    // Screen readers read the title of the window.
    let title = HSTRING::from_wide(&text);
    let window = CreateWindowExW(
        kind,
        class,
        PCWSTR(title.as_ptr()),
        WS_POPUP,
        left,
        top,
        width,
        tall,
        None,
        None,
        Some(module.into()),
        None,
    )?;
    let label = Box::new(Label { text, font, bad, scale });
    SetWindowLongPtrW(window, GWLP_USERDATA, &raw const *label as isize);
    let _ = SetLayeredWindowAttributes(window, COLORREF(0), 245, LWA_ALPHA);
    let round = DWMWCP_ROUND;
    // Windows 10 has no round corners.
    let _ = DwmSetWindowAttribute(
        window,
        DWMWA_WINDOW_CORNER_PREFERENCE,
        (&raw const round).cast::<c_void>(),
        size_of_val(&round) as u32,
    );
    let before = SHOWN.swap(window.0 as isize, Ordering::Relaxed);
    if before != 0 {
        let _ = PostMessageW(Some(HWND(before as *mut c_void)), WM_CLOSE, WPARAM(0), LPARAM(0));
    }
    let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
    SetTimer(Some(window), 1, MILLISECONDS, None);
    NotifyWinEvent(EVENT_SYSTEM_ALERT, window, OBJID_ALERT.0, 0);
    let mut message = MSG::default();
    while GetMessageW(&mut message, None, 0, 0).0 > 0 {
        DispatchMessageW(&message);
    }
    let _ = SHOWN.compare_exchange(window.0 as isize, 0, Ordering::Relaxed, Ordering::Relaxed);
    let _ = DeleteObject(HGDIOBJ(label.font.0));
    Ok(())
}

unsafe fn width_of(text: &[u16], font: HFONT) -> i32 {
    let screen = GetDC(None);
    let before = SelectObject(screen, HGDIOBJ(font.0));
    let mut size = SIZE::default();
    let _ = GetTextExtentPoint32W(screen, text, &mut size);
    SelectObject(screen, before);
    ReleaseDC(None, screen);
    size.cx
}

unsafe extern "system" fn on_message(window: HWND, message: u32, wide: WPARAM, long: LPARAM) -> LRESULT {
    match message {
        WM_PAINT => {
            let label = GetWindowLongPtrW(window, GWLP_USERDATA) as *const Label;
            if let Some(label) = label.as_ref() {
                paint(window, label);
                return LRESULT(0);
            }
        }
        WM_TIMER | WM_CLOSE => {
            let _ = DestroyWindow(window);
            return LRESULT(0);
        }
        WM_DESTROY => {
            // Nothing may look at the label from here on.
            SetWindowLongPtrW(window, GWLP_USERDATA, 0);
            PostQuitMessage(0);
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(window, message, wide, long)
}

unsafe fn paint(window: HWND, label: &Label) {
    let mut about = PAINTSTRUCT::default();
    let canvas = BeginPaint(window, &mut about);
    let mut place = RECT::default();
    let _ = windows::Win32::UI::WindowsAndMessaging::GetClientRect(window, &mut place);
    let pixels = |units: f32| (units * label.scale).round() as i32;
    let rtl = lang::current().is_right_to_left();

    let ground = CreateSolidBrush(GROUND);
    FillRect(canvas, &place, ground);
    let _ = DeleteObject(HGDIOBJ(ground.0));

    // The beak of the finch, pointing at the words.
    let mark = CreateSolidBrush(if label.bad { BAD_MARK } else { MARK });
    let (pen, brush) = (SelectObject(canvas, GetStockObject(NULL_PEN)), SelectObject(canvas, HGDIOBJ(mark.0)));
    let middle = place.bottom / 2;
    let across = |units: f32| if rtl { place.right - pixels(units) } else { pixels(units) };
    let beak = [(18.0, -8.0), (32.0, 0.0), (18.0, 8.0)];
    let _ = Polygon(canvas, &beak.map(|(x, y)| POINT { x: across(x), y: middle + pixels(y) }));
    SelectObject(canvas, pen);
    SelectObject(canvas, brush);
    let _ = DeleteObject(HGDIOBJ(mark.0));

    let font = SelectObject(canvas, HGDIOBJ(label.font.0));
    SetBkMode(canvas, TRANSPARENT);
    SetTextColor(canvas, WORDS);
    let (near, far) = (pixels(42.0), pixels(16.0));
    (place.left, place.right) = if rtl { (far, place.right - near) } else { (near, place.right - far) };
    let mut how = DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS;
    if rtl {
        how |= DT_RTLREADING | windows::Win32::Graphics::Gdi::DT_RIGHT;
    }
    // It wants to be able to write into the text, although it doesn't without being asked.
    DrawTextW(canvas, &mut label.text.clone(), &mut place, how);
    SelectObject(canvas, font);
    let _ = EndPaint(window, &about);
}
