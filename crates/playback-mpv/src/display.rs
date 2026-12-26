//! Can the screen show HDR, and is Windows set up to send it?
//!
//! Settings uses this to warn when "HDR output" is on but Windows would just show a washed-out picture: the display
//! can't do HDR, or Windows' own HDR switch (Settings > System > Display > HDR) is off for it.

use serde::Serialize;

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

/// RAII guard that restores the original display refresh rate on [`RefreshRateGuard::restore`] or [`Drop`].
/// Guaranteed to run even on `stop()`, fullscreen exit, or panic unwind.
#[derive(Debug)]
pub struct RefreshRateGuard {
    state: Option<SavedRefreshMode>,
}

impl RefreshRateGuard {
    /// Switch the display containing `hwnd` (or the primary display when `None`) to match `content_fps`.
    /// Returns a guard that restores the original mode when dropped; returns `None` if switching wasn't needed
    /// or isn't supported on this platform/display.
    pub fn enter(hwnd: Option<i64>, content_fps: f64) -> Option<Self> {
        let target_fps = canonical_content_fps(content_fps)?;
        let saved = platform::switch_refresh_rate(hwnd, target_fps)?;
        Some(Self { state: Some(saved) })
    }

    /// Explicitly restore the original display mode (idempotent).
    pub fn restore(&mut self) {
        if let Some(saved) = self.state.take() {
            platform::restore_refresh_rate(saved);
        }
    }

    /// Whether this guard currently owns a modified display mode that will be restored on drop.
    pub fn is_active(&self) -> bool {
        self.state.is_some()
    }
}

impl Drop for RefreshRateGuard {
    fn drop(&mut self) {
        self.restore();
    }
}

#[cfg(windows)]
use platform::SavedRefreshMode;
#[cfg(windows)]
mod platform {
    use super::{RefreshCandidate, effective_hz_from_dm, is_refresh_matched, pick_best_refresh_candidate};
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

    pub struct SavedRefreshMode {
        device_name: Option<Vec<u16>>,
        devmode: DEVMODEW,
    }

    impl std::fmt::Debug for SavedRefreshMode {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("SavedRefreshMode").field("dmDisplayFrequency", &self.devmode.dmDisplayFrequency).finish()
        }
    }

    // SAFETY: `SavedRefreshMode` contains only plain owned integers/arrays (`Vec<u16>` and POD `DEVMODEW`).
    unsafe impl Send for SavedRefreshMode {}
    unsafe impl Sync for SavedRefreshMode {}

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

    pub fn switch_refresh_rate(hwnd: Option<i64>, target_fps: f64) -> Option<SavedRefreshMode> {
        let device_name = monitor_device_name(hwnd);
        let dev_ptr = device_name.as_ref().map_or(std::ptr::null(), Vec::as_ptr);

        // SAFETY: `dev_ptr` is either null (primary display) or a NUL-terminated UTF-16 string.
        unsafe {
            let mut current: DEVMODEW = zeroed();
            current.dmSize = size_of::<DEVMODEW>() as u16;
            if EnumDisplaySettingsW(dev_ptr, ENUM_CURRENT_SETTINGS, &mut current) == 0 {
                return None;
            }
            let current_exact = if hwnd.is_none() {
                query_active_exact_hz().unwrap_or_else(|| effective_hz_from_dm(current.dmDisplayFrequency))
            } else {
                effective_hz_from_dm(current.dmDisplayFrequency)
            };
            if is_refresh_matched(target_fps, current_exact) {
                tracing::debug!(current_hz = current_exact, target_fps, "display refresh rate already matches content");
                return None;
            }

            let mut candidates: Vec<RefreshCandidate> = Vec::new();
            let mut mode_idx = 0u32;
            loop {
                let mut mode: DEVMODEW = zeroed();
                mode.dmSize = size_of::<DEVMODEW>() as u16;
                if EnumDisplaySettingsW(dev_ptr, mode_idx, &mut mode) == 0 {
                    break;
                }
                mode_idx = mode_idx.saturating_add(1);
                if mode.dmPelsWidth == current.dmPelsWidth
                    && mode.dmPelsHeight == current.dmPelsHeight
                    && mode.dmBitsPerPel == current.dmBitsPerPel
                    && mode.dmDisplayFrequency != 0
                {
                    candidates.push(RefreshCandidate {
                        dm_frequency: mode.dmDisplayFrequency,
                        exact_hz: effective_hz_from_dm(mode.dmDisplayFrequency),
                    });
                }
            }
            let chosen = pick_best_refresh_candidate(target_fps, &candidates)?;
            if chosen.dm_frequency == current.dmDisplayFrequency {
                return None;
            }
            let mut target_mode = current;
            target_mode.dmDisplayFrequency = chosen.dm_frequency;
            target_mode.dmFields = DM_PELSWIDTH | DM_PELSHEIGHT | DM_BITSPERPEL | DM_DISPLAYFREQUENCY;
            let rc = ChangeDisplaySettingsExW(dev_ptr, &target_mode, std::ptr::null_mut(), CDS_FULLSCREEN, std::ptr::null());
            if rc != DISP_CHANGE_SUCCESSFUL {
                tracing::warn!(rc, dm_frequency = chosen.dm_frequency, "ChangeDisplaySettingsExW failed");
                return None;
            }
            tracing::info!(
                from_hz = current.dmDisplayFrequency,
                to_hz = chosen.dm_frequency,
                target_fps,
                "switched display refresh rate for fullscreen playback"
            );
            Some(SavedRefreshMode { device_name, devmode: current })
        }
    }

    pub fn restore_refresh_rate(saved: SavedRefreshMode) {
        let dev_ptr = saved.device_name.as_ref().map_or(std::ptr::null(), Vec::as_ptr);
        let mut orig = saved.devmode;
        orig.dmFields = DM_PELSWIDTH | DM_PELSHEIGHT | DM_BITSPERPEL | DM_DISPLAYFREQUENCY;
        // SAFETY: restores the exact mode returned by `EnumDisplaySettingsW(ENUM_CURRENT_SETTINGS)`.
        unsafe {
            let rc = ChangeDisplaySettingsExW(dev_ptr, &orig, std::ptr::null_mut(), CDS_FULLSCREEN, std::ptr::null());
            if rc != DISP_CHANGE_SUCCESSFUL {
                // Fallback: ask Windows to restore registry defaults.
                let _ = ChangeDisplaySettingsExW(dev_ptr, std::ptr::null(), std::ptr::null_mut(), 0, std::ptr::null());
                tracing::warn!(rc, hz = orig.dmDisplayFrequency, "failed to restore saved refresh rate; reset to default");
            } else {
                tracing::info!(hz = orig.dmDisplayFrequency, "restored display refresh rate");
            }
        }
    }
}

#[cfg(not(windows))]
use platform::SavedRefreshMode;
#[cfg(not(windows))]
mod platform {
    /// Linux Wayland/DRM hook placeholder for Nimbus OS appliances.
    /// Full DRM atomic mode switching requires compositor cooperation (wlr-output-management / KMS lease).
    #[derive(Debug)]
    pub struct SavedRefreshMode {
        #[cfg(target_os = "linux")]
        original_hz: f64,
        #[cfg(not(target_os = "linux"))]
        _unused: (),
    }

    #[cfg(target_os = "linux")]
    pub fn switch_refresh_rate(_hwnd: Option<i64>, target_fps: f64) -> Option<SavedRefreshMode> {
        // Hook for Nimbus OS / wlroots Wayland compositors: only log cleanly when no compositor switch helper is wired.
        tracing::debug!(target_fps, "Linux Wayland/DRM refresh-rate matching hook invoked (no active mode switch backend)");
        let _ = SavedRefreshMode { original_hz: target_fps };
        None
    }

    #[cfg(target_os = "linux")]
    pub fn restore_refresh_rate(saved: SavedRefreshMode) {
        tracing::debug!(hz = saved.original_hz, "Linux Wayland/DRM refresh-rate restore hook");
    }

    #[cfg(not(target_os = "linux"))]
    pub fn switch_refresh_rate(_hwnd: Option<i64>, _target_fps: f64) -> Option<SavedRefreshMode> {
        None
    }

    #[cfg(not(target_os = "linux"))]
    pub fn restore_refresh_rate(_saved: SavedRefreshMode) {}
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
}
