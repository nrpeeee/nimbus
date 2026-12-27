//! Can the screen show HDR, and is Windows set up to send it?
//!
//! Settings uses this to warn when "HDR output" is on but Windows would just show a washed-out picture: the display
//! can't do HDR, or Windows' own HDR switch (Settings > System > Display > HDR) is off for it.

use parking_lot::Mutex;
use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// What Windows reports about its displays. With several displays this is true if any active one qualifies, so a
/// warning only appears when none of them could show HDR.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DisplayHdr {
    /// At least one active display can show HDR.
    pub supported: bool,
    /// At least one active display has Windows HDR switched on.
    pub enabled: bool,
}

/// `None` when this can't be found out (not Windows, or the query failed): the caller then says nothing.
#[cfg(windows)]
pub fn display_hdr() -> Option<DisplayHdr> {
    use std::mem::{size_of, zeroed};
    use windows_sys::Win32::Devices::Display::{
        DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO, DISPLAYCONFIG_DEVICE_INFO_HEADER, DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO,
        DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO, DisplayConfigGetDeviceInfo, GetDisplayConfigBufferSizes, QDC_ONLY_ACTIVE_PATHS,
        QueryDisplayConfig,
    };

    // `DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO_2` (Windows 11 24H2 and later). The first version reports "enabled" when
    // Windows' automatic color management is on even though HDR is off, so it can't tell the two apart; this one can.
    // Declared here because older bindings don't include it.
    const GET_ADVANCED_COLOR_INFO_2: i32 = 15;
    const MODE_HDR: i32 = 2;
    #[repr(C)]
    struct AdvancedColorInfo2 {
        header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
        /// Bit 4: HDR supported. (Bit 0: advanced color supported, bit 1: active.)
        value: u32,
        color_encoding: i32,
        bits_per_color_channel: u32,
        /// 0 SDR, 1 wide color gamut, 2 HDR.
        active_color_mode: i32,
    }

    // SAFETY: plain Win32 calls with buffers sized by the system's own answer; every struct is zero-initialized
    // plain data, and `size` is set to the real struct size as the API requires.
    unsafe {
        let (mut paths_len, mut modes_len) = (0u32, 0u32);
        let mut paths: Vec<DISPLAYCONFIG_PATH_INFO> = Vec::new();
        let mut queried = false;
        // The display layout can change between asking for the sizes and the query (ERROR_INSUFFICIENT_BUFFER,
        // 122): ask again a couple of times before giving up.
        for _ in 0..3 {
            if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut paths_len, &mut modes_len) != 0 {
                return None;
            }
            paths = vec![zeroed::<DISPLAYCONFIG_PATH_INFO>(); paths_len as usize];
            let mut modes = vec![zeroed::<DISPLAYCONFIG_MODE_INFO>(); modes_len as usize];
            let rc = QueryDisplayConfig(
                QDC_ONLY_ACTIVE_PATHS,
                &mut paths_len,
                paths.as_mut_ptr(),
                &mut modes_len,
                modes.as_mut_ptr(),
                std::ptr::null_mut(),
            );
            if rc == 0 {
                queried = true;
                break;
            }
            if rc != 122 {
                return None;
            }
        }
        if !queried {
            return None;
        }
        let mut out = DisplayHdr { supported: false, enabled: false };
        let mut answered = false;
        for path in &paths[..(paths_len as usize).min(paths.len())] {
            let mut v2: AdvancedColorInfo2 = zeroed();
            v2.header.r#type = GET_ADVANCED_COLOR_INFO_2;
            v2.header.size = size_of::<AdvancedColorInfo2>() as u32;
            v2.header.adapterId = path.targetInfo.adapterId;
            v2.header.id = path.targetInfo.id;
            if DisplayConfigGetDeviceInfo(&mut v2.header) == 0 {
                answered = true;
                out.supported |= v2.value & (1 << 4) != 0;
                out.enabled |= v2.active_color_mode == MODE_HDR;
                continue;
            }
            // Older Windows: the first version, where "enabled" means HDR is on.
            let mut info: DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO = zeroed();
            info.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO;
            info.header.size = size_of::<DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO>() as u32;
            info.header.adapterId = path.targetInfo.adapterId;
            info.header.id = path.targetInfo.id;
            if DisplayConfigGetDeviceInfo(&mut info.header) == 0 {
                answered = true;
                // Bit 0: advanced color (HDR) supported. Bit 1: it is enabled.
                let bits = info.Anonymous.value;
                out.supported |= bits & 0b01 != 0;
                out.enabled |= bits & 0b10 != 0;
            }
        }
        answered.then_some(out)
    }
}

#[cfg(not(windows))]
pub fn display_hdr() -> Option<DisplayHdr> {
    None
}

// ───────────────────── fullscreen refresh-rate matching ─────────────────────

/// Standard cinema/TV refresh rates considered when matching display output to content FPS.
pub const STANDARD_REFRESH_RATES: &[f64] = &[23.976, 24.0, 25.0, 50.0, 59.94, 60.0];

/// Exact refresh-rate matching tolerance (in Hz). Tight enough that 60 Hz vs 59.94 Hz (`0.06 Hz`)
/// and 24 Hz vs 23.976 Hz (`0.024 Hz`) do not falsely match, so fractional switches actually trigger.
pub const REFRESH_MATCH_TOLERANCE_HZ: f64 = 0.005;

/// Whether automatic fullscreen display refresh-rate switching is implemented on this platform.
pub const fn refresh_rate_matching_supported() -> bool {
    cfg!(windows)
}

/// A display mode's refresh rate candidate reported by the OS.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RefreshCandidate {
    /// Integer Hz field (on Windows `DEVMODEW.dmDisplayFrequency`, where `23` represents `23.976` and `59` represents `59.94`).
    pub dm_frequency: u32,
    /// Exact refresh rate in Hz when known (e.g. from `QueryDisplayConfig`), or `dm_frequency as f64`.
    pub exact_hz: f64,
}

/// Effective Hz for a Windows `dmDisplayFrequency` integer (`23` → `23.976`, `59` → `59.94`, `119` → `119.88`).
pub fn effective_hz_from_dm(dm_frequency: u32) -> f64 {
    match dm_frequency {
        23 => 24_000.0 / 1_001.0,
        29 => 30_000.0 / 1_001.0,
        47 => 48_000.0 / 1_001.0,
        59 => 60_000.0 / 1_001.0,
        71 => 72_000.0 / 1_001.0,
        119 => 120_000.0 / 1_001.0,
        hz => f64::from(hz),
    }
}

/// Snap a raw `container-fps` value to the closest standard cinema/TV rate when within tolerance.
pub fn canonical_content_fps(fps: f64) -> Option<f64> {
    if !fps.is_finite() || fps < 10.0 || fps > 240.0 {
        return None;
    }
    if let Some(&std_fps) = STANDARD_REFRESH_RATES.iter().min_by(|a, b| (fps - **a).abs().total_cmp(&(fps - **b).abs()))
        && (fps - std_fps).abs() <= 0.08
    {
        return Some(std_fps);
    }
    Some(fps)
}

/// Pick the best display refresh candidate for `content_fps` from `candidates`.
/// Prefers an exact 1:1 match over clean integer multiples (`2x`, `3x`, `4x`, `5x`).
/// Returns `None` if no candidate matches cleanly within tolerance.
pub fn pick_best_refresh_candidate(content_fps: f64, candidates: &[RefreshCandidate]) -> Option<RefreshCandidate> {
    let target = canonical_content_fps(content_fps)?;
    let mut best: Option<(u32, f64, RefreshCandidate)> = None;
    for &c in candidates {
        if !c.exact_hz.is_finite() || c.exact_hz <= 0.0 || c.dm_frequency == 0 {
            continue;
        }
        for mult in 1u32..=5 {
            let ideal = target * f64::from(mult);
            let err = (c.exact_hz - ideal).abs();
            if err <= REFRESH_MATCH_TOLERANCE_HZ {
                let better = match best {
                    None => true,
                    Some((bm, be, _)) => mult < bm || (mult == bm && err < be),
                };
                if better {
                    best = Some((mult, err, c));
                }
                break;
            }
        }
    }
    best.map(|(_, _, c)| c)
}

/// Returns `true` if `current_hz` already matches `content_fps` cleanly (so switching is unnecessary).
pub fn is_refresh_matched(content_fps: f64, current_hz: f64) -> bool {
    pick_best_refresh_candidate(content_fps, &[RefreshCandidate { dm_frequency: current_hz.round() as u32, exact_hz: current_hz }])
        .is_some()
}

/// How long a matched refresh rate outlives the end of a file, for a next episode that is still being opened.
pub(crate) const HOLD_AFTER_END: Duration = Duration::from_secs(15);

/// A display and the mode it is in.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct DisplayMode {
    /// NUL-terminated UTF-16 device name; `None` is the primary display.
    device: Option<Vec<u16>>,
    width: u32,
    height: u32,
    bits_per_pixel: u32,
    rate: RefreshCandidate,
}

/// The operating system's side of refresh-rate matching, replaced by a fake in tests.
pub(crate) trait DisplayModes: Send + Sync {
    /// The mode of the display showing `window` (the primary display when `None`).
    fn current(&self, window: Option<i64>) -> Option<DisplayMode>;
    /// The refresh rates `mode`'s display offers at the same resolution and color depth.
    fn rates(&self, mode: &DisplayMode) -> Vec<RefreshCandidate>;
    /// Put `mode`'s display at `dm_frequency`, leaving the rest of the mode alone. `false` if it was refused.
    fn set_rate(&self, mode: &DisplayMode, dm_frequency: u32) -> bool;
    /// Put the display back in `mode`.
    fn restore(&self, mode: &DisplayMode);
}

/// What the display should be doing for the current video.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Video {
    /// Nothing is playing, or its frame rate isn't known.
    None,
    /// A video is being opened: its frame rate isn't known yet.
    Opening,
    Playing {
        fps: f64,
    },
    Ended {
        at: Instant,
    },
}

struct MatcherState {
    /// The mode to go back to, while the display is in one chosen for a video.
    original: Option<DisplayMode>,
    video: Video,
    window: Option<i64>,
    /// Which session `video` is about. Reports from an earlier one are ignored.
    ticket: u64,
}

/// Matches the display's refresh rate to the video in fullscreen. It belongs to the player rather than to one session,
/// so the display stays as it is from one episode to the next instead of going back to its own rate in between.
///
/// `state` is held across the display calls, which keeps them in order. They can take a second or more, so nothing
/// here that locks it may be called on the main thread or while holding the player's session lock.
pub(crate) struct RefreshMatcher {
    os: Box<dyn DisplayModes>,
    /// Whether the shell window is fullscreen (the rate is only switched then).
    fullscreen: AtomicBool,
    /// Mirrors `Settings::match_frame_rate` (device-local).
    enabled: AtomicBool,
    /// Whether the current source's own tuning asked for it.
    source_enabled: AtomicBool,
    state: Mutex<MatcherState>,
}

impl RefreshMatcher {
    pub fn new() -> Self {
        Self::with(Box::new(platform::SystemDisplay))
    }

    fn with(os: Box<dyn DisplayModes>) -> Self {
        Self {
            os,
            fullscreen: AtomicBool::new(false),
            enabled: AtomicBool::new(false),
            source_enabled: AtomicBool::new(false),
            state: Mutex::new(MatcherState { original: None, video: Video::None, window: None, ticket: 0 }),
        }
    }

    /// Returns whether this changed anything; if so, [`Self::reconcile`] has to follow. Never blocks.
    pub fn set_fullscreen(&self, on: bool) -> bool {
        self.fullscreen.swap(on, Ordering::SeqCst) != on
    }

    /// Returns whether this changed anything; if so, [`Self::reconcile`] has to follow. Never blocks.
    pub fn set_enabled(&self, on: bool) -> bool {
        let source_was = !on && self.source_enabled.swap(false, Ordering::SeqCst);
        self.enabled.swap(on, Ordering::SeqCst) != on || source_was
    }

    /// A video is about to be opened in `window`. Whatever played before no longer has a say, and the display stays as
    /// it is until the new video's frame rate is known. The ticket goes with the new session's reports.
    pub fn opening(&self, window: Option<i64>, source_enabled: bool) -> u64 {
        let mut s = self.state.lock();
        self.source_enabled.store(source_enabled, Ordering::SeqCst);
        s.ticket += 1;
        s.video = Video::Opening;
        s.window = window;
        self.apply(&mut s);
        s.ticket
    }

    /// The video is open, at `fps` if that is known.
    pub fn opened(&self, ticket: u64, fps: Option<f64>) {
        self.report(ticket, fps.map_or(Video::None, |fps| Video::Playing { fps }));
    }

    /// The video played to its end. The display stays as it is for [`HOLD_AFTER_END`] (see [`Self::expire`]).
    pub fn ended(&self, ticket: u64, at: Instant) {
        self.report(ticket, Video::Ended { at });
    }

    /// The video was stopped or failed: the display goes back to its own rate now.
    pub fn finished(&self, ticket: u64) {
        self.report(ticket, Video::None);
    }

    /// Give up waiting for a next video if the last one ended too long ago. Returns whether it is still waiting.
    pub fn expire(&self, ticket: u64, now: Instant) -> bool {
        let mut s = self.state.lock();
        let Video::Ended { at } = s.video else { return false };
        if s.ticket != ticket {
            return false;
        }
        if now.saturating_duration_since(at) < HOLD_AFTER_END {
            return true;
        }
        s.video = Video::None;
        self.apply(&mut s);
        false
    }

    /// The ticket of the latest video.
    pub fn ticket(&self) -> u64 {
        self.state.lock().ticket
    }

    /// Bring the display in line with the latest fullscreen state and setting.
    pub fn reconcile(&self) {
        self.apply(&mut self.state.lock());
    }

    fn report(&self, ticket: u64, video: Video) {
        let mut s = self.state.lock();
        if s.ticket == ticket {
            s.video = video;
            self.apply(&mut s);
        }
    }

    fn apply(&self, s: &mut MatcherState) {
        let wanted =
            self.fullscreen.load(Ordering::SeqCst) && (self.enabled.load(Ordering::SeqCst) || self.source_enabled.load(Ordering::SeqCst));
        match s.video {
            Video::Playing { fps } if wanted => self.match_rate(s, fps),
            Video::Opening | Video::Ended { .. } if wanted => {}
            _ => self.restore(s),
        }
    }

    fn restore(&self, s: &mut MatcherState) {
        if let Some(original) = s.original.take() {
            self.os.restore(&original);
        }
    }

    fn match_rate(&self, s: &mut MatcherState, fps: f64) {
        let mut current = self.os.current(s.window);
        // The window is on another display now: the one it left gets its own rate back.
        if s.original.is_some() && s.original.as_ref().map(|o| &o.device) != current.as_ref().map(|c| &c.device) {
            self.restore(s);
            current = self.os.current(s.window);
        }
        let Some(current) = current else { return };
        if is_refresh_matched(fps, current.rate.exact_hz) {
            tracing::debug!(current_hz = current.rate.exact_hz, fps, "display refresh rate already matches content");
            return;
        }
        // Its own rate suits this video, or nothing better is on offer: go back to it.
        if s.original.as_ref().is_some_and(|o| is_refresh_matched(fps, o.rate.exact_hz)) {
            return self.restore(s);
        }
        let Some(chosen) = pick_best_refresh_candidate(fps, &self.os.rates(&current)) else {
            return self.restore(s);
        };
        if chosen.dm_frequency == current.rate.dm_frequency {
            return;
        }
        if !self.os.set_rate(&current, chosen.dm_frequency) {
            return self.restore(s);
        }
        tracing::info!(
            from_hz = current.rate.dm_frequency,
            to_hz = chosen.dm_frequency,
            target_fps = canonical_content_fps(fps),
            "switched display refresh rate for fullscreen playback"
        );
        s.original.get_or_insert(current);
    }
}

#[cfg(windows)]
mod platform {
    use super::{DisplayMode, DisplayModes, RefreshCandidate, effective_hz_from_dm};
    use std::mem::{size_of, zeroed};
    use windows_sys::Win32::Devices::Display::{
        DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO, GetDisplayConfigBufferSizes, QDC_ONLY_ACTIVE_PATHS, QueryDisplayConfig,
    };
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::Graphics::Gdi::{
        CDS_FULLSCREEN, ChangeDisplaySettingsExW, DEVMODEW, DISP_CHANGE_SUCCESSFUL, DM_BITSPERPEL, DM_DISPLAYFREQUENCY, DM_PELSHEIGHT,
        DM_PELSWIDTH, ENUM_CURRENT_SETTINGS, EnumDisplaySettingsW, GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFOEXW,
        MonitorFromWindow,
    };

    pub struct SystemDisplay;

    fn monitor_device_name(hwnd: Option<i64>) -> Option<Vec<u16>> {
        let raw_hwnd = hwnd? as isize as HWND;
        // SAFETY: Win32 handles an invalid/null hwnd gracefully by returning null or nearest monitor.
        unsafe {
            let hmon = MonitorFromWindow(raw_hwnd, MONITOR_DEFAULTTONEAREST);
            if hmon.is_null() {
                return None;
            }
            let mut info: MONITORINFOEXW = zeroed();
            info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
            if GetMonitorInfoW(hmon, &mut info.monitorInfo) == 0 {
                return None;
            }
            let len = info.szDevice.iter().position(|&c| c == 0).unwrap_or(info.szDevice.len());
            if len == 0 {
                return None;
            }
            let mut name = info.szDevice[..len].to_vec();
            name.push(0);
            Some(name)
        }
    }

    /// Best-effort exact rational refresh rate for the active path via `QueryDisplayConfig`.
    fn query_active_exact_hz() -> Option<f64> {
        // SAFETY: standard Win32 buffer sizing + query using zero-initialized POD structs.
        unsafe {
            let (mut paths_len, mut modes_len) = (0u32, 0u32);
            if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut paths_len, &mut modes_len) != 0 {
                return None;
            }
            let mut paths = vec![zeroed::<DISPLAYCONFIG_PATH_INFO>(); paths_len as usize];
            let mut modes = vec![zeroed::<DISPLAYCONFIG_MODE_INFO>(); modes_len as usize];
            if QueryDisplayConfig(
                QDC_ONLY_ACTIVE_PATHS,
                &mut paths_len,
                paths.as_mut_ptr(),
                &mut modes_len,
                modes.as_mut_ptr(),
                std::ptr::null_mut(),
            ) != 0
            {
                return None;
            }
            let path = paths.first()?;
            let r = path.targetInfo.refreshRate;
            if r.Denominator == 0 || r.Numerator == 0 {
                return None;
            }
            Some(f64::from(r.Numerator) / f64::from(r.Denominator))
        }
    }

    fn device_ptr(mode: &DisplayMode) -> *const u16 {
        mode.device.as_ref().map_or(std::ptr::null(), Vec::as_ptr)
    }

    fn read_mode(device: *const u16, index: u32) -> Option<DEVMODEW> {
        // SAFETY: `device` is null (primary display) or a NUL-terminated UTF-16 string; `mode` is a sized, zeroed POD.
        unsafe {
            let mut mode: DEVMODEW = zeroed();
            mode.dmSize = size_of::<DEVMODEW>() as u16;
            (EnumDisplaySettingsW(device, index, &mut mode) != 0).then_some(mode)
        }
    }

    /// `ChangeDisplaySettingsExW` for this process only: Windows undoes it by itself if Nimbus goes away.
    fn change_rate(mode: &DisplayMode, dm_frequency: u32) -> i32 {
        // SAFETY: the device name is null or NUL-terminated, and `dmFields` names exactly the fields filled in.
        unsafe {
            let mut target: DEVMODEW = zeroed();
            target.dmSize = size_of::<DEVMODEW>() as u16;
            target.dmPelsWidth = mode.width;
            target.dmPelsHeight = mode.height;
            target.dmBitsPerPel = mode.bits_per_pixel;
            target.dmDisplayFrequency = dm_frequency;
            target.dmFields = DM_PELSWIDTH | DM_PELSHEIGHT | DM_BITSPERPEL | DM_DISPLAYFREQUENCY;
            ChangeDisplaySettingsExW(device_ptr(mode), &target, std::ptr::null_mut(), CDS_FULLSCREEN, std::ptr::null())
        }
    }

    impl DisplayModes for SystemDisplay {
        fn current(&self, window: Option<i64>) -> Option<DisplayMode> {
            let device = monitor_device_name(window);
            let mode = read_mode(device.as_ref().map_or(std::ptr::null(), Vec::as_ptr), ENUM_CURRENT_SETTINGS)?;
            let from_dm = effective_hz_from_dm(mode.dmDisplayFrequency);
            let exact_hz = if window.is_none() { query_active_exact_hz().unwrap_or(from_dm) } else { from_dm };
            Some(DisplayMode {
                device,
                width: mode.dmPelsWidth,
                height: mode.dmPelsHeight,
                bits_per_pixel: mode.dmBitsPerPel,
                rate: RefreshCandidate { dm_frequency: mode.dmDisplayFrequency, exact_hz },
            })
        }

        fn rates(&self, mode: &DisplayMode) -> Vec<RefreshCandidate> {
            (0u32..)
                .map_while(|i| read_mode(device_ptr(mode), i))
                .filter(|m| {
                    m.dmPelsWidth == mode.width
                        && m.dmPelsHeight == mode.height
                        && m.dmBitsPerPel == mode.bits_per_pixel
                        && m.dmDisplayFrequency != 0
                })
                .map(|m| RefreshCandidate { dm_frequency: m.dmDisplayFrequency, exact_hz: effective_hz_from_dm(m.dmDisplayFrequency) })
                .collect()
        }

        fn set_rate(&self, mode: &DisplayMode, dm_frequency: u32) -> bool {
            let rc = change_rate(mode, dm_frequency);
            if rc != DISP_CHANGE_SUCCESSFUL {
                tracing::warn!(rc, dm_frequency, "ChangeDisplaySettingsExW failed");
            }
            rc == DISP_CHANGE_SUCCESSFUL
        }

        fn restore(&self, mode: &DisplayMode) {
            let hz = mode.rate.dm_frequency;
            let rc = change_rate(mode, hz);
            if rc == DISP_CHANGE_SUCCESSFUL {
                tracing::info!(hz, "restored display refresh rate");
                return;
            }
            // Fallback: ask Windows to restore registry defaults.
            // SAFETY: the device name is null or NUL-terminated; a null mode means the registry's.
            unsafe {
                let _ = ChangeDisplaySettingsExW(device_ptr(mode), std::ptr::null(), std::ptr::null_mut(), 0, std::ptr::null());
            }
            tracing::warn!(rc, hz, "failed to restore saved refresh rate; reset to default");
        }
    }
}

#[cfg(not(windows))]
mod platform {
    use super::{DisplayMode, DisplayModes, RefreshCandidate};

    /// Linux Wayland/DRM hook placeholder for Nimbus OS appliances.
    /// Full DRM atomic mode switching requires compositor cooperation (wlr-output-management / KMS lease).
    pub struct SystemDisplay;

    impl DisplayModes for SystemDisplay {
        fn current(&self, _window: Option<i64>) -> Option<DisplayMode> {
            tracing::debug!("refresh-rate matching hook invoked (no active mode switch backend)");
            None
        }
        fn rates(&self, _mode: &DisplayMode) -> Vec<RefreshCandidate> {
            Vec::new()
        }
        fn set_rate(&self, _mode: &DisplayMode, _dm_frequency: u32) -> bool {
            false
        }
        fn restore(&self, _mode: &DisplayMode) {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_fps_snaps_standard_rates_and_rejects_invalid() {
        assert_eq!(canonical_content_fps(23.976023976), Some(23.976));
        assert_eq!(canonical_content_fps(24.0), Some(24.0));
        assert_eq!(canonical_content_fps(25.0), Some(25.0));
        assert_eq!(canonical_content_fps(50.0), Some(50.0));
        assert_eq!(canonical_content_fps(59.94006), Some(59.94));
        assert_eq!(canonical_content_fps(60.0), Some(60.0));
        assert_eq!(canonical_content_fps(0.0), None);
        assert_eq!(canonical_content_fps(f64::NAN), None);
        assert_eq!(canonical_content_fps(1000.0), None);
    }

    #[test]
    fn refresh_matcher_prefers_exact_then_integer_multiples() {
        let modes = [
            RefreshCandidate { dm_frequency: 23, exact_hz: effective_hz_from_dm(23) },
            RefreshCandidate { dm_frequency: 24, exact_hz: 24.0 },
            RefreshCandidate { dm_frequency: 50, exact_hz: 50.0 },
            RefreshCandidate { dm_frequency: 59, exact_hz: effective_hz_from_dm(59) },
            RefreshCandidate { dm_frequency: 60, exact_hz: 60.0 },
            RefreshCandidate { dm_frequency: 120, exact_hz: 120.0 },
        ];
        assert_eq!(pick_best_refresh_candidate(23.976, &modes).map(|c| c.dm_frequency), Some(23));
        assert_eq!(pick_best_refresh_candidate(24.0, &modes).map(|c| c.dm_frequency), Some(24));
        assert_eq!(pick_best_refresh_candidate(25.0, &modes).map(|c| c.dm_frequency), Some(50));
        assert_eq!(pick_best_refresh_candidate(59.94, &modes).map(|c| c.dm_frequency), Some(59));
        assert_eq!(pick_best_refresh_candidate(60.0, &modes).map(|c| c.dm_frequency), Some(60));
        assert!(is_refresh_matched(23.976, 24_000.0 / 1_001.0));
        assert!(!is_refresh_matched(23.976, 60.0));
    }

    #[test]
    fn fractional_tolerance_distinguishes_ntsc_and_integer_refresh_rates() {
        // 60 Hz must NOT count as matching 59.94 fps (and vice versa), so 60 -> 59.94 switches trigger.
        assert!(!is_refresh_matched(59.94, 60.0));
        assert!(!is_refresh_matched(60.0, effective_hz_from_dm(59)));
        assert!(is_refresh_matched(59.94, effective_hz_from_dm(59)));
        assert!(is_refresh_matched(60.0, 60.0));

        // 24 Hz must NOT count as matching 23.976 fps (and vice versa), so 24 -> 23.976 switches trigger.
        assert!(!is_refresh_matched(23.976, 24.0));
        assert!(!is_refresh_matched(24.0, effective_hz_from_dm(23)));
        assert!(is_refresh_matched(23.976, effective_hz_from_dm(23)));
        assert!(is_refresh_matched(24.0, 24.0));

        // 5x multiple: 119.88 Hz matches 23.976 fps, while 120.0 Hz does not.
        assert!(is_refresh_matched(23.976, effective_hz_from_dm(119)));
        assert!(!is_refresh_matched(23.976, 120.0));

        // Boundary check around <= 0.005 Hz.
        assert!(is_refresh_matched(60.0, 60.004));
        assert!(!is_refresh_matched(60.0, 60.006));

        // Monitors supporting only integer rates must not falsely claim a fractional match.
        let integer_only = [RefreshCandidate { dm_frequency: 24, exact_hz: 24.0 }, RefreshCandidate { dm_frequency: 60, exact_hz: 60.0 }];
        assert_eq!(pick_best_refresh_candidate(23.976, &integer_only), None);
        assert_eq!(pick_best_refresh_candidate(59.94, &integer_only), None);
        assert_eq!(pick_best_refresh_candidate(24.0, &integer_only).map(|c| c.dm_frequency), Some(24));
        assert_eq!(pick_best_refresh_candidate(60.0, &integer_only).map(|c| c.dm_frequency), Some(60));
        assert_eq!(refresh_rate_matching_supported(), cfg!(windows));
    }

    /// Displays 1 and 2 (windows 1 and 2 are on them), with the changes made to them in order.
    #[derive(Clone)]
    struct FakeDisplays(std::sync::Arc<Mutex<Fake>>);
    struct Fake {
        hz: [u32; 2],
        offered: Vec<u32>,
        refuse: bool,
        changes: Vec<(usize, u32)>,
    }

    fn rate(hz: u32) -> RefreshCandidate {
        RefreshCandidate { dm_frequency: hz, exact_hz: effective_hz_from_dm(hz) }
    }

    fn index(mode: &DisplayMode) -> usize {
        mode.device.as_ref().map_or(0, |d| d[0] as usize)
    }

    impl DisplayModes for FakeDisplays {
        fn current(&self, window: Option<i64>) -> Option<DisplayMode> {
            let i = window? as usize - 1;
            Some(DisplayMode {
                device: Some(vec![i as u16, 0]),
                width: 1920,
                height: 1080,
                bits_per_pixel: 32,
                rate: rate(self.0.lock().hz[i]),
            })
        }
        fn rates(&self, _mode: &DisplayMode) -> Vec<RefreshCandidate> {
            self.0.lock().offered.iter().map(|&hz| rate(hz)).collect()
        }
        fn set_rate(&self, mode: &DisplayMode, hz: u32) -> bool {
            let mut f = self.0.lock();
            if f.refuse {
                return false;
            }
            f.hz[index(mode)] = hz;
            f.changes.push((index(mode) + 1, hz));
            true
        }
        fn restore(&self, mode: &DisplayMode) {
            let mut f = self.0.lock();
            f.hz[index(mode)] = mode.rate.dm_frequency;
            f.changes.push((index(mode) + 1, mode.rate.dm_frequency));
        }
    }

    impl FakeDisplays {
        /// The changes since the last call.
        fn changes(&self) -> Vec<(usize, u32)> {
            std::mem::take(&mut self.0.lock().changes)
        }
    }

    const FILM: Option<f64> = Some(23.976);

    /// Fullscreen on display 1 (60 Hz) with matching on, and a 23.976 fps video playing. Returns its ticket.
    fn playing_a_film() -> (RefreshMatcher, FakeDisplays, u64) {
        let fake = FakeDisplays(std::sync::Arc::new(Mutex::new(Fake {
            hz: [60, 60],
            offered: vec![23, 24, 50, 59, 60],
            refuse: false,
            changes: Vec::new(),
        })));
        let m = RefreshMatcher::with(Box::new(fake.clone()));
        assert!(m.set_fullscreen(true) && m.set_enabled(true));
        let t = m.opening(Some(1), false);
        assert_eq!(fake.changes(), [], "nothing to match yet");
        m.opened(t, FILM);
        assert_eq!(fake.changes(), [(1, 23)]);
        (m, fake, t)
    }

    #[test]
    fn the_next_episode_at_the_same_rate_leaves_the_display_alone() {
        let (m, fake, t) = playing_a_film();
        // Skipped to, while the first was still playing.
        let t2 = m.opening(Some(1), false);
        m.finished(t);
        m.opened(t2, FILM);
        // And after one that played to its end.
        m.ended(t2, Instant::now());
        let t3 = m.opening(Some(1), false);
        m.opened(t3, FILM);
        assert_eq!(fake.changes(), []);
        m.finished(t3);
        assert_eq!(fake.changes(), [(1, 60)], "the original rate comes back at the end");
    }

    #[test]
    fn another_rate_takes_one_change_and_the_original_is_remembered() {
        let (m, fake, _) = playing_a_film();
        let t = m.opening(Some(1), false);
        m.opened(t, Some(25.0));
        assert_eq!(fake.changes(), [(1, 50)]);
        m.finished(t);
        assert_eq!(fake.changes(), [(1, 60)]);
    }

    #[test]
    fn a_video_that_suits_the_original_rate_or_none_restores_it() {
        for fps in [Some(60.0), Some(17.3), None] {
            let (m, fake, _) = playing_a_film();
            let t = m.opening(Some(1), false);
            m.opened(t, fps);
            assert_eq!(fake.changes(), [(1, 60)], "{fps:?}");
            m.finished(t);
            assert_eq!(fake.changes(), [], "restored once only");
        }
    }

    #[test]
    fn a_refused_change_restores_the_original_rate() {
        let (m, fake, _) = playing_a_film();
        fake.0.lock().refuse = true;
        let t = m.opening(Some(1), false);
        m.opened(t, Some(25.0));
        assert_eq!(fake.changes(), [(1, 60)]);
    }

    #[test]
    fn reports_from_a_replaced_session_are_ignored() {
        let (m, fake, old) = playing_a_film();
        let t = m.opening(Some(1), false);
        m.opened(t, FILM);
        m.finished(old);
        m.ended(old, Instant::now());
        assert!(!m.expire(old, Instant::now() + HOLD_AFTER_END));
        m.opened(old, Some(25.0));
        assert_eq!(fake.changes(), []);
    }

    #[test]
    fn leaving_fullscreen_or_the_setting_off_restores_at_once_even_between_episodes() {
        for between in [false, true] {
            for leave in [RefreshMatcher::set_fullscreen, RefreshMatcher::set_enabled] {
                let (m, fake, t) = playing_a_film();
                let t = if between { m.opening(Some(1), false) } else { t };
                assert!(leave(&m, false));
                m.reconcile();
                assert_eq!(fake.changes(), [(1, 60)]);
                m.opened(t, FILM);
                assert_eq!(fake.changes(), []);
                assert!(leave(&m, true));
                m.reconcile();
                assert_eq!(fake.changes(), [(1, 23)], "and back again");
            }
        }
    }

    #[test]
    fn turning_the_setting_off_also_covers_what_the_source_asked_for() {
        let (m, fake, _) = playing_a_film();
        m.set_enabled(false);
        let t = m.opening(Some(1), true);
        m.opened(t, FILM);
        assert_eq!(fake.changes(), [], "the source asked for it itself");
        assert!(m.set_enabled(false));
        m.reconcile();
        assert_eq!(fake.changes(), [(1, 60)]);
    }

    #[test]
    fn an_ended_video_holds_the_rate_for_a_limited_time() {
        let (m, fake, t) = playing_a_film();
        let end = Instant::now();
        m.ended(t, end);
        assert!(m.expire(t, end + HOLD_AFTER_END - Duration::from_millis(1)));
        assert_eq!(fake.changes(), []);
        assert!(!m.expire(t, end + HOLD_AFTER_END));
        assert_eq!(fake.changes(), [(1, 60)]);
    }

    #[test]
    fn moving_to_another_display_restores_the_first() {
        let (m, fake, _) = playing_a_film();
        let t = m.opening(Some(2), false);
        m.opened(t, FILM);
        assert_eq!(fake.changes(), [(1, 60), (2, 23)]);
        m.finished(t);
        assert_eq!(fake.changes(), [(2, 60)]);
    }
}
