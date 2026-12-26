//! The mpv options a playback is started with on the desktop. The options themselves are worked out by the shared
//! crate, which the Android app uses too; the tests are here.

use super::*;

pub(crate) use nimbus_playback::HARDENED;

/// Options applied before `mpv_initialize`.
pub fn base_options(config: &MpvConfig, source: &MediaSource) -> Vec<(String, String)> {
    mpv_options(
        &MpvTarget::Desktop {
            headless: config.headless,
            embed_window: config.embed_window,
            own_surface: config.surface.is_some(),
            hardware_decoding: config.hardware_decoding,
        },
        source,
    )
}

/// `MPV_ERROR_OPTION_NOT_FOUND`.
const OPTION_NOT_FOUND: std::ffi::c_int = -5;

/// Whether mpv turning down an option is fine: a libmpv built without Lua (the Flatpak's) has no scripts, on-screen
/// controller or youtube-dl hook, and so no options for them. Anything else has to be accepted.
pub(crate) fn may_be_missing(option: &str, error: std::ffi::c_int) -> bool {
    error == OPTION_NOT_FOUND && matches!(option, "load-scripts" | "ytdl" | "osc")
}

pub use nimbus_playback::{audio_properties, colorspace_hint, subtitle_style_properties, video_properties};

#[cfg(test)]
mod tests {
    use super::*;
    use nimbus_domain::HttpHeader;
    use nimbus_playback::AudioProcessing;

    fn source() -> MediaSource {
        MediaSource {
            url: "https://cdn/v.mp4".into(),
            headers: vec![
                HttpHeader { name: "user-agent".into(), value: "UA".into() },
                HttpHeader { name: "cookie".into(), value: "a=1, b=2".into() },
            ],
            title: "Film $(rm -rf)".into(),
            start_ms: Some(65_500),
            subtitles: vec![],
            audio_languages: vec!["en".into(), "eng".into()],
            subtitle_languages: vec![],
            tuning: Default::default(),
            dolby_vision: false,
            session: 1,
        }
    }

    #[test]
    fn options_are_hardened() {
        let o = base_options(&MpvConfig::default(), &source());
        let get = |k: &str| o.iter().filter(|(a, _)| a == k).map(|(_, b)| b.as_str()).collect::<Vec<_>>();
        assert_eq!(get("ytdl"), vec!["no"]);
        assert_eq!(get("config"), vec!["no"]);
        assert_eq!(get("load-scripts"), vec!["no"]);
        assert_eq!(get("stop-screensaver"), vec!["no"]);
        assert!(get("demuxer-lavf-o")[0].contains("protocol_whitelist") && !get("demuxer-lavf-o")[0].contains("file"));
        assert_eq!(get("start"), vec!["65.500"]);
        assert_eq!(get("user-agent"), vec!["UA"]);
        assert_eq!(get("http-header-fields"), vec!["%16%Cookie: a=1, b=2"]);
        assert_eq!(get("title"), vec!["Film (rm -rf) — Nimbus"], "property expansion stripped");
        assert_eq!(get("alang"), vec!["en,eng"]);
    }

    #[test]
    fn every_hardening_option_is_in_the_playing_options_too() {
        let o = base_options(&MpvConfig::default(), &source());
        for (k, v) in HARDENED {
            assert!(o.iter().any(|(ok, ov)| ok == k && ov == v), "{k}");
        }
        assert!(HARDENED.iter().any(|(k, v)| *k == "ytdl" && *v == "no"));
    }

    #[test]
    fn only_script_options_may_be_missing_from_libmpv() {
        assert!(may_be_missing("ytdl", OPTION_NOT_FOUND) && may_be_missing("osc", OPTION_NOT_FOUND));
        assert!(!may_be_missing("ytdl", -7), "refused for another reason");
        assert!(!may_be_missing("config", OPTION_NOT_FOUND) && !may_be_missing("demuxer-lavf-o", OPTION_NOT_FOUND));
    }

    #[test]
    fn buffer_settings_reach_mpv_and_are_kept_in_range() {
        let get = |o: &[(String, String)], k: &str| o.iter().filter(|(a, _)| a == k).map(|(_, b)| b.clone()).collect::<Vec<_>>();
        // Untouched settings behave exactly as before they were settings.
        let o = base_options(&MpvConfig::default(), &source());
        assert_eq!(get(&o, "demuxer-max-bytes"), vec!["150MiB"]);
        assert_eq!(get(&o, "cache-pause-wait"), vec!["4"]);
        assert_eq!(get(&o, "network-timeout"), vec!["30"]);
        // Chosen values go through, and nonsense is clamped rather than handed to mpv.
        let mut src = source();
        src.tuning.buffer = nimbus_playback::BufferTuning { cache_mib: 512, resume_after_secs: 10, network_timeout_secs: 60 };
        let o = base_options(&MpvConfig::default(), &src);
        assert_eq!(
            (get(&o, "demuxer-max-bytes"), get(&o, "cache-pause-wait"), get(&o, "network-timeout")),
            (vec!["512MiB".to_owned()], vec!["10".to_owned()], vec!["60".to_owned()])
        );
        src.tuning.buffer = nimbus_playback::BufferTuning { cache_mib: u32::MAX, resume_after_secs: u32::MAX, network_timeout_secs: 0 };
        let o = base_options(&MpvConfig::default(), &src);
        assert_eq!((get(&o, "demuxer-max-bytes"), get(&o, "network-timeout")), (vec!["2048MiB".to_owned()], vec!["5".to_owned()]));
    }

    #[test]
    fn subtitle_style_maps_to_mpv_properties() {
        let get =
            |style: &SubtitleStyle, k: &str| subtitle_style_properties(style.clone()).into_iter().find(|(n, _)| *n == k).map(|(_, v)| v);
        let d = SubtitleStyle::default();
        assert_eq!(get(&d, "sub-scale").as_deref(), Some("1.00"));
        assert_eq!(get(&d, "sub-pos").as_deref(), Some("100"));
        assert_eq!(get(&d, "sub-border-style").as_deref(), Some("outline-and-shadow"));
        assert_eq!(get(&d, "sub-font").as_deref(), Some("sans-serif"));
        assert_eq!(get(&d, "sub-color").as_deref(), Some("#FFFFFF"));
        let big = SubtitleStyle {
            size_percent: 150,
            position: 90,
            outline: 5,
            shadow: 2,
            background: true,
            font: "Georgia".into(),
            color: "#ffd400".into(),
        };
        assert_eq!(get(&big, "sub-scale").as_deref(), Some("1.50"));
        assert_eq!(get(&big, "sub-pos").as_deref(), Some("90"));
        assert_eq!(get(&big, "sub-border-style").as_deref(), Some("background-box"));
        assert_eq!(get(&big, "sub-font").as_deref(), Some("Georgia"));
        assert_eq!(get(&big, "sub-color").as_deref(), Some("#FFD400"));
        assert_eq!(get(&SubtitleStyle { size_percent: 9999, ..d.clone() }, "sub-scale").as_deref(), Some("2.00"), "clamped");
    }

    #[test]
    fn video_choices_reach_mpv_only_when_changed_and_only_from_the_lists() {
        let get = |o: &[(String, String)], k: &str| o.iter().filter(|(a, _)| a == k).map(|(_, b)| b.clone()).collect::<Vec<_>>();
        // Defaults: exactly what it did before.
        let o = base_options(&MpvConfig::default(), &source());
        assert_eq!(get(&o, "hwdec"), vec!["auto-safe"]);
        assert!(get(&o, "vo").is_empty() && get(&o, "gpu-api").is_empty());
        // A chosen decoder, renderer and API are used; switching hardware decoding off still wins.
        let mut src = source();
        src.tuning.video = VideoTuning {
            decoder: "d3d11va-copy".into(),
            renderer: "gpu-next".into(),
            graphics_api: "vulkan".into(),
            ..Default::default()
        };
        let o = base_options(&MpvConfig::default(), &src);
        assert_eq!(
            (get(&o, "hwdec"), get(&o, "vo"), get(&o, "gpu-api")),
            (vec!["d3d11va-copy".to_owned()], vec!["gpu-next,gpu".to_owned()], vec!["vulkan".to_owned()])
        );
        let off = MpvConfig { hardware_decoding: false, ..Default::default() };
        assert_eq!(get(&base_options(&off, &src), "hwdec"), vec!["no"]);
        // Anything not on the lists is dropped to the default, never passed on.
        src.tuning.video = VideoTuning {
            decoder: "auto-safe,vo=null".into(),
            renderer: "gpu --script=x".into(),
            graphics_api: "x".into(),
            ..Default::default()
        };
        let o = base_options(&MpvConfig::default(), &src);
        assert_eq!(get(&o, "hwdec"), vec!["auto-safe"]);
        assert!(get(&o, "vo").is_empty() && get(&o, "gpu-api").is_empty());
        // Runtime choices.
        let p = |v: &VideoTuning, k: &str| video_properties(v).into_iter().find(|(n, _)| *n == k).map(|(_, x)| x).unwrap();
        let high = VideoTuning { quality: "high".into(), deinterlace: true, tone_mapping: "hable".into(), ..Default::default() };
        assert_eq!(
            (p(&high, "scale").as_str(), p(&high, "deband").as_str(), p(&high, "deinterlace").as_str(), p(&high, "tone-mapping").as_str()),
            ("ewa_lanczossharp", "yes", "yes", "hable")
        );
        assert_eq!((p(&VideoTuning::default(), "scale").as_str(), p(&VideoTuning::default(), "dscale").as_str()), ("lanczos", "hermite"));
        let fast = VideoTuning { quality: "fast".into(), ..Default::default() };
        assert_eq!(p(&fast, "scale"), "bilinear");
        // HDR output is off unless chosen, and choosing it asks for the newer renderer.
        assert_eq!(colorspace_hint(&VideoTuning::default()), "no");
        let hdr = VideoTuning { hdr_output: true, ..Default::default() };
        assert_eq!(colorspace_hint(&hdr), "yes");
        src.tuning.video = hdr;
        assert_eq!(get(&base_options(&MpvConfig::default(), &src), "vo"), vec!["gpu-next,gpu"]);
        // A Dolby Vision source asks for it too, unless the classic renderer was chosen on purpose.
        let mut dv = source();
        dv.dolby_vision = true;
        assert_eq!(get(&base_options(&MpvConfig::default(), &dv), "vo"), vec!["gpu-next,gpu"]);
        dv.tuning.video = VideoTuning { renderer: "gpu".into(), ..Default::default() };
        assert_eq!(get(&base_options(&MpvConfig::default(), &dv), "vo"), vec!["gpu"]);
        assert!(get(&base_options(&MpvConfig::default(), &source()), "vo").is_empty());
    }

    #[test]
    fn audio_choices_map_to_mpv_properties() {
        let get = |a: &AudioTuning, k: &str| audio_properties(a).into_iter().find(|(n, _)| *n == k).map(|(_, v)| v).unwrap();
        let d = AudioTuning::default();
        assert_eq!(
            (
                get(&d, "audio-channels").as_str(),
                get(&d, "af").as_str(),
                get(&d, "audio-device").as_str(),
                get(&d, "audio-spdif").as_str(),
                get(&d, "audio-exclusive").as_str(),
            ),
            ("auto-safe", "", "auto", "", "no")
        );
        let night = AudioTuning { downmix: true, processing: AudioProcessing::Night, device: "wasapi/{x}".into(), ..Default::default() };
        assert_eq!(get(&night, "audio-channels"), "stereo");
        assert!(get(&night, "af").starts_with("lavfi=[acompressor=") && get(&night, "af").contains("alimiter"));
        assert_eq!(get(&night, "audio-device"), "wasapi/{x}");
        assert!(get(&AudioTuning { processing: AudioProcessing::Normalize, ..Default::default() }, "af").contains("dynaudnorm"));
        // Bitstream passthrough bypasses incompatible PCM lavfi filters and stereo downmix.
        let hd = AudioTuning {
            downmix: true,
            processing: AudioProcessing::Night,
            passthrough: nimbus_playback::AudioPassthrough::AllHd,
            device: "wasapi/{avr}".into(),
        };
        assert_eq!(get(&hd, "audio-spdif"), "ac3,eac3,dts,dts-hd,truehd");
        assert_eq!(get(&hd, "audio-exclusive"), "yes");
        assert_eq!(get(&hd, "audio-channels"), "auto-safe");
        assert_eq!(get(&hd, "af"), "");
        let dd = AudioTuning {
            processing: AudioProcessing::Normalize,
            passthrough: nimbus_playback::AudioPassthrough::Ac3Eac3,
            ..Default::default()
        };
        assert_eq!(get(&dd, "audio-spdif"), "ac3,eac3");
        assert_eq!(get(&dd, "audio-exclusive"), "no");
        assert_eq!(get(&dd, "af"), "");
        // A device name with a line break never reaches mpv.
        assert_eq!(get(&AudioTuning { device: "a\nb".into(), ..Default::default() }, "audio-device"), "auto");
    }

    #[test]
    fn surface_mode_uses_the_render_api_and_ignores_the_renderer_choice() {
        struct Nop;
        impl crate::render::VideoSurface for Nop {
            fn attach(&self, _: crate::render::RenderTarget) -> Result<(), String> {
                Ok(())
            }
            fn detach(&self) -> bool {
                true
            }
        }
        let cfg = MpvConfig { surface: Some(crate::render::SurfaceHandle(std::sync::Arc::new(Nop))), ..Default::default() };
        let mut src = source();
        src.dolby_vision = true;
        src.tuning.video.graphics_api = "vulkan".into();
        let o = base_options(&cfg, &src);
        let get = |o: &[(String, String)], k: &str| o.iter().filter(|(a, _)| a == k).map(|(_, b)| b.clone()).collect::<Vec<_>>();
        assert_eq!(get(&o, "vo"), vec!["libmpv"]);
        assert!(get(&o, "wid").is_empty() && get(&o, "gpu-api").is_empty() && get(&o, "force-window").is_empty());
        assert_eq!(get(&o, "osc"), vec!["no"]);
        assert_eq!(get(&o, "input-default-bindings"), vec!["no"]);
    }

    #[test]
    fn embedded_mode_draws_video_only() {
        let cfg = MpvConfig { embed_window: Some(0x1234), ..Default::default() };
        let o = base_options(&cfg, &source());
        let get = |k: &str| o.iter().filter(|(a, _)| a == k).map(|(_, b)| b.as_str()).collect::<Vec<_>>();
        assert_eq!(get("wid"), vec!["4660"]);
        assert_eq!(get("osc"), vec!["no"]);
        assert_eq!(get("input-default-bindings"), vec!["no"]);
        assert!(get("title").is_empty(), "no separate window to title");
        // Hardening is unchanged in embedded mode.
        assert_eq!(get("ytdl"), vec!["no"]);
        // Headless wins over embedding (tests, CI).
        let headless = MpvConfig { headless: true, embed_window: Some(1), ..Default::default() };
        assert!(base_options(&headless, &source()).iter().all(|(k, _)| k != "wid"));
    }

    #[test]
    fn android_gets_the_same_source_options_and_the_video_settings() {
        let mut src = source();
        src.tuning.video = VideoTuning { quality: "fast".into(), deinterlace: true, ..Default::default() };
        src.tuning.audio.device = "wasapi/{x}".into();
        let o = mpv_options(&MpvTarget::Android, &src);
        let get = |k: &str| o.iter().filter(|(a, _)| a == k).map(|(_, b)| b.as_str()).collect::<Vec<_>>();
        for (k, v) in HARDENED {
            assert!(o.iter().any(|(ok, ov)| ok == k && ov == v), "{k}");
        }
        assert_eq!((get("start"), get("hr-seek")), (vec!["65.500"], vec!["no"]));
        assert_eq!((get("scale"), get("deinterlace")), (vec!["bilinear"], vec!["yes"]));
        assert_eq!((get("demuxer-max-bytes"), get("keep-open")), (vec!["48MiB"], vec!["yes"]));
        assert_eq!(get("sub-font"), vec!["Roboto"]);
        assert!(get("audio-device").is_empty() && get("title").is_empty() && get("stop-screensaver").is_empty());
    }
}
