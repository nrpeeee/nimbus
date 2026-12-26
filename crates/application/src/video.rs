//! Which expert video choices make sense on this computer, for Settings → Advanced → Video.
//!
//! The values come from the same fixed lists the player checks (`VideoTuning::*`); this only decides which of them to
//! offer, so nobody is shown "NVDEC" on a Mac or "VideoToolbox" on Windows.

use serde::Serialize;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Choice {
    pub value: &'static str,
    pub label: &'static str,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoChoices {
    pub decoders: Vec<Choice>,
    pub renderers: Vec<Choice>,
    pub graphics_apis: Vec<Choice>,
    pub tone_mappings: Vec<Choice>,
    /// Whether this platform's desktop video backend supports automatic fullscreen display refresh-rate switching.
    pub refresh_rate_matching_supported: bool,
}

const fn c(value: &'static str, label: &'static str) -> Choice {
    Choice { value, label }
}

pub fn video_choices_for(os: &str) -> VideoChoices {
    let mut decoders = vec![c("auto-safe", "Automatic (recommended)")];
    let mut apis = vec![c("auto", "Automatic")];
    match os {
        "windows" => {
            decoders.extend([
                c("d3d11va", "Direct3D 11"),
                c("d3d11va-copy", "Direct3D 11, copy-back (slower, most compatible)"),
                c("nvdec", "NVIDIA NVDEC"),
                c("dxva2", "DXVA2 (older)"),
            ]);
            apis.extend([c("d3d11", "Direct3D 11"), c("vulkan", "Vulkan"), c("opengl", "OpenGL")]);
        }
        "linux" => {
            decoders.extend([c("vaapi", "VA-API"), c("vaapi-copy", "VA-API, copy-back"), c("nvdec", "NVIDIA NVDEC"), c("vdpau", "VDPAU")]);
            apis.extend([c("vulkan", "Vulkan"), c("opengl", "OpenGL")]);
        }
        "macos" => {
            decoders.push(c("videotoolbox", "VideoToolbox"));
            apis.push(c("opengl", "OpenGL"));
        }
        _ => {}
    }
    VideoChoices {
        decoders,
        renderers: vec![c("auto", "Automatic"), c("gpu-next", "gpu-next (newer)"), c("gpu", "gpu (classic)")],
        graphics_apis: apis,
        tone_mappings: vec![
            c("auto", "Automatic"),
            c("bt.2390", "BT.2390 (balanced)"),
            c("mobius", "Mobius (keeps highlights)"),
            c("hable", "Hable (filmic)"),
            c("reinhard", "Reinhard (soft)"),
            c("clip", "Clip (no compression)"),
        ],
        refresh_rate_matching_supported: os == "windows",
    }
}

pub fn video_choices() -> VideoChoices {
    video_choices_for(std::env::consts::OS)
}

#[cfg(test)]
mod tests {
    use super::*;
    use nimbus_playback::VideoTuning;

    #[test]
    fn every_offered_value_is_one_the_player_accepts_and_defaults_come_first() {
        for os in ["windows", "linux", "macos", "freebsd"] {
            let v = video_choices_for(os);
            assert!(v.decoders.iter().all(|d| VideoTuning::DECODERS.contains(&d.value)), "{os}");
            assert!(v.renderers.iter().all(|d| VideoTuning::RENDERERS.contains(&d.value)), "{os}");
            assert!(v.graphics_apis.iter().all(|d| VideoTuning::GRAPHICS_APIS.contains(&d.value)), "{os}");
            assert!(v.tone_mappings.iter().all(|d| VideoTuning::TONE_MAPPINGS.contains(&d.value)), "{os}");
            assert_eq!(
                (v.decoders[0].value, v.renderers[0].value, v.graphics_apis[0].value, v.tone_mappings[0].value),
                ("auto-safe", "auto", "auto", "auto")
            );
        }
        let win = video_choices_for("windows");
        assert!(
            win.decoders.iter().any(|d| d.value == "d3d11va")
                && !win.decoders.iter().any(|d| d.value == "videotoolbox" || d.value == "vaapi")
        );
        assert!(win.refresh_rate_matching_supported);
        assert!(!video_choices_for("linux").refresh_rate_matching_supported);
        assert!(!video_choices_for("macos").refresh_rate_matching_supported);
        assert!(video_choices_for("macos").decoders.iter().any(|d| d.value == "videotoolbox"));
    }
}
