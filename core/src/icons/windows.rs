//! Windows draws the icon, and it becomes a 32-bit BMP.

use std::sync::OnceLock;
use std::time::Duration;

use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC, GetDIBits, HBITMAP,
};
use windows::Win32::UI::Shell::{
    ExtractIconExW, IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_BIGGERSIZEOK, SIIGBF_ICONONLY,
};
use windows::core::{HRESULT, HSTRING, Owned};

use super::Picture;
use crate::apps::{self, App};
use crate::{files, win};

/// "The data is not yet available."
const E_PENDING: HRESULT = HRESULT(0x8000_000A_u32 as i32);

/// `source` is a file, or `shell:AppsFolder\<id>`. The picture is a square of `size` pixels.
pub fn read(source: &str, size: u32) -> Option<Picture> {
    let size = size.clamp(16, 256) as i32;
    let source = HSTRING::from(of_the_store(source).as_deref().unwrap_or(source));
    let mut pixels = win::on_shell_thread(|| unsafe {
        let item: IShellItemImageFactory = SHCreateItemFromParsingName(&source, None).ok()?;
        for _ in 0..20 {
            match item.GetImage(SIZE { cx: size, cy: size }, SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK) {
                Ok(bitmap) => return pixels_of(&Owned::new(bitmap)),
                // Another thread is loading the same icon for the first time.
                Err(error) if error.code() == E_PENDING => std::thread::sleep(Duration::from_millis(50)),
                Err(_) => return None,
            }
        }
        None
    })?;
    let has_alpha = pixels.2.iter().any(|pixel| pixel[3] != 0);
    for pixel in &mut pixels.2 {
        make_plain(pixel, has_alpha);
    }
    Some(Picture { kind: "image/bmp", data: bmp(pixels.0, pixels.1, &pixels.2) })
}

/// Where the icon of a Store app is, when its program file has none.
fn of_the_store(source: &str) -> Option<String> {
    static APPS: OnceLock<Vec<App>> = OnceLock::new();
    let family = files::store_family(source)?;
    if unsafe { ExtractIconExW(&HSTRING::from(source), -1, None, None, 0) } > 0 {
        return None;
    }
    let apps = APPS.get_or_init(|| apps::list().unwrap_or_default());
    let app = apps.iter().find(|app| app.id.strip_prefix(&family).is_some_and(|rest| rest.starts_with('!')))?;
    Some(format!(r"shell:AppsFolder\{}", app.id))
}

/// Width, height and the pixels (blue, green, red, alpha) from the bottom row up.
unsafe fn pixels_of(bitmap: &HBITMAP) -> Option<(u32, u32, Vec<[u8; 4]>)> {
    let screen = CreateCompatibleDC(None);
    let mut info = BITMAPINFO::default();
    info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
    // Without a target it only tells the size.
    let known = GetDIBits(screen, *bitmap, 0, 0, None, &mut info, DIB_RGB_COLORS) != 0;
    let (width, height) = (info.bmiHeader.biWidth.unsigned_abs(), info.bmiHeader.biHeight.unsigned_abs());
    let mut pixels = vec![[0u8; 4]; (width * height) as usize];
    info.bmiHeader = BITMAPINFOHEADER {
        biSize: size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: width as i32,
        biHeight: height as i32,
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB.0,
        ..Default::default()
    };
    let target = Some(pixels.as_mut_ptr().cast());
    let read = known && GetDIBits(screen, *bitmap, 0, height, target, &mut info, DIB_RGB_COLORS) == height as i32;
    let _ = DeleteDC(screen);
    (read && !pixels.is_empty()).then_some((width, height, pixels))
}

/// Windows stores colors already multiplied by their opacity; a picture file wants them plain.
fn make_plain(pixel: &mut [u8; 4], has_alpha: bool) {
    let alpha = u32::from(pixel[3]);
    if !has_alpha {
        // Very old icons have no transparency at all.
        pixel[3] = 255;
    } else if alpha > 0 && alpha < 255 {
        for color in &mut pixel[..3] {
            *color = (u32::from(*color) * 255 / alpha).min(255) as u8;
        }
    }
}

/// The header has to be the long one, otherwise the fourth byte does not count as opacity.
fn bmp(width: u32, height: u32, pixels: &[[u8; 4]]) -> Vec<u8> {
    const FILE_HEADER: u32 = 14;
    const HEADER: u32 = 124;
    const BIT_FIELDS: u32 = 3;
    let start = FILE_HEADER + HEADER;
    let size = pixels.len() as u32 * 4;
    let mut file = Vec::with_capacity((start + size) as usize);
    file.extend(b"BM");
    for number in [start + size, 0, start, HEADER, width, height, 1 | 32 << 16, BIT_FIELDS, size, 0, 0, 0, 0] {
        file.extend(number.to_le_bytes());
    }
    // Where red, green, blue and opacity are, then "sRGB".
    for mask in [0x00FF_0000u32, 0x0000_FF00, 0x0000_00FF, 0xFF00_0000, 0x7352_4742] {
        file.extend(mask.to_le_bytes());
    }
    file.resize(start as usize, 0);
    file.extend(pixels.iter().flatten());
    file
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_become_plain() {
        let mut half = [64, 32, 0, 128];
        make_plain(&mut half, true);
        assert_eq!(half, [127, 63, 0, 128]);
        let mut old = [10, 20, 30, 0];
        make_plain(&mut old, false);
        assert_eq!(old, [10, 20, 30, 255]);
    }

    #[test]
    fn picture_file_is_complete() {
        let file = bmp(2, 1, &[[1, 2, 3, 4], [5, 6, 7, 8]]);
        assert_eq!(file.len(), 14 + 124 + 8);
        assert_eq!(file[2..6], (file.len() as u32).to_le_bytes());
        assert_eq!(file[10..14], 138u32.to_le_bytes());
        assert_eq!(file[138..], [1, 2, 3, 4, 5, 6, 7, 8]);
    }

    #[test]
    fn explorer_has_an_icon() {
        let explorer = win::windows_folder().join("explorer.exe");
        let icon = read(&explorer.to_string_lossy(), 32).map(|icon| icon.data).unwrap_or_default();
        assert!(icon.starts_with(b"BM") && icon.len() >= 138 + 32 * 32 * 4, "{} bytes", icon.len());
        assert!(icon[138..].chunks(4).any(|pixel| pixel[3] == 0), "no transparent pixel");
        assert!(read(r"C:\no\such\file.exe", 32).is_none());
    }

    #[test]
    fn many_can_ask_for_the_same_icon() {
        // A size nobody has asked for yet, so that Windows has to load it.
        let notepad = win::system_folder().join("notepad.exe").to_string_lossy().into_owned();
        std::thread::scope(|scope| {
            let threads: Vec<_> = (0..4).map(|_| scope.spawn(|| read(&notepad, 43).is_some())).collect();
            assert!(threads.into_iter().all(|thread| thread.join().is_ok_and(|found| found)));
        });
    }
}
