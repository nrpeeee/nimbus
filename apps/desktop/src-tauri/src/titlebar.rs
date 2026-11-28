//! Windows 11: color the native title bar and window border to the app's canvas (#090B10), so the title bar, sidebar and
//! header read as one surface instead of a gray strip above the UI. Windows 10 and older ignore these
//! attributes and keep the system title bar; nothing else changes.

use std::ffi::c_void;

#[link(name = "dwmapi")]
unsafe extern "system" {
    fn DwmSetWindowAttribute(hwnd: *mut c_void, attribute: u32, value: *const c_void, size: u32) -> i32;
}

const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;
const DWMWA_BORDER_COLOR: u32 = 34;
const DWMWA_CAPTION_COLOR: u32 = 35;
const DWMWA_TEXT_COLOR: u32 = 36;

/// A `COLORREF` is `0x00BBGGRR`.
const fn rgb(r: u8, g: u8, b: u8) -> u32 {
    ((b as u32) << 16) | ((g as u32) << 8) | r as u32
}

fn set(hwnd: *mut c_void, attribute: u32, color: u32) {
    // SAFETY: `hwnd` is the live main window and `color` is a 4-byte `COLORREF` that outlives the call.
    // A failure (older Windows) just leaves the default title bar, so the result is ignored.
    let _ = unsafe { DwmSetWindowAttribute(hwnd, attribute, (&raw const color).cast(), size_of::<u32>() as u32) };
}

pub fn match_theme(hwnd: isize) {
    let hwnd = hwnd as *mut c_void;
    // Without this the system menu (right-click on the title bar, Alt+Space) stays light.
    set(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, 1);
    set(hwnd, DWMWA_CAPTION_COLOR, rgb(0x09, 0x0B, 0x10));
    set(hwnd, DWMWA_BORDER_COLOR, rgb(0x0D, 0x10, 0x17));
    set(hwnd, DWMWA_TEXT_COLOR, rgb(0xCB, 0xD5, 0xE1));
}
