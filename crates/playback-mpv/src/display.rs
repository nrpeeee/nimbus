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
    const GET_ADVANCED_COLOR_INFO_2: i32 = 14;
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
