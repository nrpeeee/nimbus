//! Windows: the native title bar keeps only the minimize, maximize and close buttons. Its icon and caption text are
//! hidden (the brand already sits in the app's top bar; the taskbar and Alt+Tab still show "Nimbus"), and on Windows 11
//! the bar and border take the app's canvas color (#141415), so the bar and the header read as one surface.
//! Older Windows ignores the color attributes and keeps the system colors; nothing else changes.

use std::ffi::c_void;

#[link(name = "dwmapi")]
unsafe extern "system" {
    fn DwmSetWindowAttribute(hwnd: *mut c_void, attribute: u32, value: *const c_void, size: u32) -> i32;
}

#[link(name = "uxtheme")]
unsafe extern "system" {
    fn SetWindowThemeAttribute(hwnd: *mut c_void, attribute: u32, value: *const c_void, size: u32) -> i32;
}

/// `WTA_OPTIONS`: which non-client parts to skip drawing.
#[repr(C)]
struct WtaOptions {
    flags: u32,
    mask: u32,
}
const WTA_NONCLIENT: u32 = 1;

#[link(name = "user32")]
unsafe extern "system" {
    fn GetWindowLongPtrW(hwnd: *mut c_void, index: i32) -> isize;
    fn SetWindowLongPtrW(hwnd: *mut c_void, index: i32, value: isize) -> isize;
    fn SendMessageW(hwnd: *mut c_void, msg: u32, wparam: usize, lparam: isize) -> isize;
    fn SetWindowPos(hwnd: *mut c_void, after: *mut c_void, x: i32, y: i32, cx: i32, cy: i32, flags: u32) -> i32;
}
const GWL_EXSTYLE: i32 = -20;
const WS_EX_DLGMODALFRAME: isize = 0x0000_0001;
const WM_SETICON: u32 = 0x0080;
const ICON_SMALL: usize = 0;
const ICON_BIG: usize = 1;
const SWP_NOSIZE: u32 = 0x0001;
const SWP_NOMOVE: u32 = 0x0002;
const SWP_NOZORDER: u32 = 0x0004;
const SWP_NOACTIVATE: u32 = 0x0010;
const SWP_FRAMECHANGED: u32 = 0x0020;
const WTNCA_NODRAWCAPTION: u32 = 0x1;
const WTNCA_NODRAWICON: u32 = 0x2;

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
    set(hwnd, DWMWA_CAPTION_COLOR, rgb(0x14, 0x14, 0x15));
    set(hwnd, DWMWA_BORDER_COLOR, rgb(0x14, 0x14, 0x15));
    set(hwnd, DWMWA_TEXT_COLOR, rgb(0xC8, 0xCD, 0xD6));
    // No icon or caption text in the bar: only the window buttons stay.
    let bits = WTNCA_NODRAWCAPTION | WTNCA_NODRAWICON;
    let options = WtaOptions { flags: bits, mask: bits };
    // SAFETY: `hwnd` is the live main window and `options` is a `WTA_OPTIONS` that outlives the call. On failure the
    // bar keeps its icon and title, which is harmless, so the result is ignored.
    let _ = unsafe { SetWindowThemeAttribute(hwnd, WTA_NONCLIENT, (&raw const options).cast(), size_of::<WtaOptions>() as u32) };
    hide_caption_icon(hwnd);
}

/// Windows 11 still draws the caption icon despite `WTNCA_NODRAWICON`. A window with the dialog-frame extended style and
/// no icon of its own draws none; the taskbar and Alt+Tab fall back to the icon in the executable.
fn hide_caption_icon(hwnd: *mut c_void) {
    // SAFETY: `hwnd` is the live main window, and these are plain Win32 calls on it with valid arguments.
    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex | WS_EX_DLGMODALFRAME);
        SendMessageW(hwnd, WM_SETICON, ICON_SMALL, 0);
        SendMessageW(hwnd, WM_SETICON, ICON_BIG, 0);
        // Redraw the frame so the change shows at once.
        SetWindowPos(hwnd, std::ptr::null_mut(), 0, 0, 0, 0, SWP_NOSIZE | SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
    }
}
