//! Keeping mpv's embedded video window underneath the app's webview.
//!
//! With `--wid`, mpv creates a child window named `mpv` that fills the parent
//! and resizes with it. New child windows go to the top of the stacking order,
//! which would cover the webview (and every control drawn in it), so it is
//! moved to the bottom. The webview has a transparent background, so the video
//! shows wherever the page doesn't paint.

#[cfg(windows)]
pub fn keep_video_below(parent: i64) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        FindWindowExW, GW_HWNDLAST, GetWindow, HWND_BOTTOM, IsWindow, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER,
        SWP_NOSIZE, SetWindowPos,
    };
    if parent == 0 {
        return;
    }
    let class: Vec<u16> = "mpv\0".encode_utf16().collect();
    let parent = parent as isize as windows_sys::Win32::Foundation::HWND;
    // SAFETY: plain Win32 calls on window handles; `IsWindow` screens out a stale handle, and a foreign one makes the
    // rest fail harmlessly. This runs on mpv's event thread, not the one that owns the windows, so the move is
    // posted (`SWP_ASYNCWINDOWPOS`) rather than waited for: a wait could deadlock against the webview's thread.
    unsafe {
        if IsWindow(parent) == 0 {
            return;
        }
        // Every window of that class, in case a recreated one sits beside an older one.
        let mut child = std::ptr::null_mut();
        loop {
            child = FindWindowExW(parent, child, class.as_ptr(), std::ptr::null());
            if child.is_null() {
                break;
            }
            // Already the bottom-most child: nothing to do (avoids needless repaints).
            if GetWindow(child, GW_HWNDLAST) != child {
                SetWindowPos(
                    child,
                    HWND_BOTTOM,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_ASYNCWINDOWPOS,
                );
            }
        }
    }
}

/// Embedding is only implemented on Windows; elsewhere mpv uses its own window.
#[cfg(not(windows))]
pub fn keep_video_below(_parent: i64) {}
