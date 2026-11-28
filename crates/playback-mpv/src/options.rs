//! The mpv options and properties a playback is started with, worked out from the settings and the source. Pure
//! functions, so the hardening (no scripts, no config, network protocols only) is tested without libmpv.

use super::*;

const NETWORK_PROTOCOLS: &str = "protocol_whitelist=[http,https,tcp,tls,crypto,hls,data,httpproxy]";

/// Options applied before `mpv_initialize`.
pub fn base_options(config: &MpvConfig, source: &MediaSource) -> Vec<(String, String)> {
    let mut o: Vec<(String, String)> = vec![
        ("config", "no"),
        ("load-scripts", "no"),
        ("ytdl", "no"),
        ("terminal", "no"),
        ("input-ipc-server", ""),
        ("sub-auto", "no"),
        ("audio-file-auto", "no"),
        ("cover-art-auto", "no"),
        ("load-unsafe-playlists", "no"),
        ("stream-lavf-o", NETWORK_PROTOCOLS),
        ("demuxer-lavf-o", NETWORK_PROTOCOLS),
        ("idle", "yes"),
        ("keep-open", "no"),
        ("cache", "yes"),
        ("sid", "no"),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v.to_owned()))
    .collect();
    // After running dry, wait for a few seconds of video before resuming, so a slow server
    // gives one longer pause instead of a stutter every few seconds. All three are user
    // settings (Settings → Playback → Advanced); the values are forced into safe ranges here.
    let buffer = source.tuning.buffer.clamped();
    o.push(("cache-pause-wait".into(), buffer.resume_after_secs.to_string()));
    o.push(("demuxer-max-bytes".into(), format!("{}MiB", buffer.cache_mib)));
    o.push(("network-timeout".into(), buffer.network_timeout_secs.to_string()));
    if config.headless {
        o.push(("vo".into(), "null".into()));
        o.push(("ao".into(), "null".into()));
        o.push(("force-window".into(), "no".into()));
    } else if config.embed_window.is_some() || config.surface.is_some() {
        // Embedded: the app draws every control, so mpv shows only video and
        // takes no input (the webview above it receives mouse and keyboard).
        if config.surface.is_some() {
            // Drawn by the app into its own GL surface through the render API.
            o.push(("vo".into(), "libmpv".into()));
        } else if let Some(wid) = config.embed_window {
            o.push(("wid".into(), wid.to_string()));
            o.push(("force-window".into(), "yes".into()));
        }
        o.push(("osc".into(), "no".into()));
        o.push(("osd-level".into(), "0".into()));
        o.push(("input-default-bindings".into(), "no".into()));
        o.push(("input-vo-keyboard".into(), "no".into()));
        o.push(("input-cursor".into(), "no".into()));
        o.push(("cursor-autohide".into(), "no".into()));
        // (A black background is set after start, where an older libmpv without `background-color` can ignore it.)
    } else {
        o.push(("force-window".into(), "yes".into()));
        o.push(("osc".into(), "yes".into()));
        o.push(("input-default-bindings".into(), "yes".into()));
        o.push(("input-vo-keyboard".into(), "yes".into()));
        o.push(("autofit-larger".into(), "80%x80%".into()));
        o.push(("title".into(), format!("{} — Nimbus", source.title.replace('$', ""))));
    }
    // Expert video choices. They come from fixed lists (see `VideoTuning::clamped`), and are only sent when changed
    // from the defaults, so a normal install behaves exactly as before they existed.
    let video = source.tuning.video.clamped();
    o.push(("hwdec".into(), if config.hardware_decoding { video.decoder.clone() } else { "no".to_owned() }));
    if !config.headless && config.surface.is_none() {
        // (With the app's own surface the render API decides: it always uses the `gpu` renderer over OpenGL.)
        // HDR output and Dolby Vision both need the newer renderer; an explicit choice in Settings still wins.
        let renderer =
            if (video.hdr_output || source.dolby_vision) && video.renderer == "auto" { "gpu-next" } else { video.renderer.as_str() };
        match renderer {
            "gpu-next" => o.push(("vo".into(), "gpu-next,gpu".into())), // falls back to gpu on a libmpv without gpu-next
            "gpu" => o.push(("vo".into(), "gpu".into())),
            _ => {}
        }
        if video.graphics_api != "auto" {
            o.push(("gpu-api".into(), video.graphics_api.clone()));
        }
    }
    if !source.audio_languages.is_empty() {
        o.push(("alang".into(), source.audio_languages.join(",")));
    }
    if !source.subtitle_languages.is_empty() {
        o.push(("slang".into(), source.subtitle_languages.join(",")));
        o.push(("sid".into(), "auto".into()));
    }
    if let Some(ms) = source.start_ms.filter(|ms| *ms > 0) {
        o.push(("start".into(), format!("{:.3}", ms as f64 / 1000.0)));
        // Jumping to the resume point lands on the keyframe just before it, not on the exact frame:
        // an exact jump has to download and decode everything in between, which is seconds on a
        // slow link. (Resume already rewinds 5 s.) Put back to normal once playback has started.
        o.push(("hr-seek".into(), "no".into()));
    }
    let mut extra_headers: Vec<String> = Vec::new();
    for h in &source.headers {
        // A header value must stay on one line.
        let value = h.value.replace(['\r', '\n'], " ");
        match h.name.as_str() {
            "user-agent" => o.push(("user-agent".into(), value)),
            "referer" => o.push(("referrer".into(), value)),
            _ => extra_headers.push(format!("{}: {value}", canonical_header(&h.name))),
        }
    }
    if !extra_headers.is_empty() {
        // One list option, each entry prefixed with its length (`%len%`) so commas inside a value stay
        // literal. (The `-append` form isn't accepted when options are set through the client API.)
        o.push(("http-header-fields".into(), extra_headers.iter().map(|h| format!("%{}%{h}", h.len())).collect::<Vec<_>>().join(",")));
    }
    o
}

/// The mpv properties that make up a subtitle style. Applied one by one and never fatal: an
/// older libmpv without one of them just keeps its default for that.
pub fn subtitle_style_properties(style: SubtitleStyle) -> Vec<(&'static str, String)> {
    let s = style.clamped();
    vec![
        ("sub-scale", format!("{:.2}", f64::from(s.size_percent) / 100.0)),
        ("sub-pos", s.position.to_string()),
        ("sub-outline-size", s.outline.to_string()),
        ("sub-shadow-offset", s.shadow.to_string()),
        ("sub-border-style", if s.background { "background-box" } else { "outline-and-shadow" }.into()),
        ("sub-back-color", if s.background { "#A0000000" } else { "#00000000" }.into()),
        ("sub-font", if s.font.is_empty() { "sans-serif".to_owned() } else { s.font.clone() }),
        ("sub-color", s.color.clone()),
    ]
}

/// The mpv properties for the audio choices. Filter chains use FFmpeg's documented option names; they are set
/// one at a time and never fatally, so a filter this libmpv lacks leaves sound unprocessed rather than breaking playback.
pub fn audio_properties(audio: &AudioTuning) -> Vec<(&'static str, String)> {
    let a = audio.clamped();
    let af = match a.processing {
        AudioProcessing::Off => String::new(),
        AudioProcessing::Normalize => "lavfi=[dynaudnorm=f=250:g=15:m=8]".to_owned(),
        AudioProcessing::Night => {
            "lavfi=[acompressor=threshold=0.05:ratio=6:attack=20:release=300:makeup=2,alimiter=limit=0.95]".to_owned()
        }
    };
    vec![
        ("audio-channels", if a.downmix { "stereo" } else { "auto-safe" }.to_owned()),
        ("af", af),
        ("audio-device", if a.device.is_empty() { "auto".to_owned() } else { a.device }),
    ]
}

/// `target-colorspace-hint`: tell the display about the video's color space (HDR passthrough) only when asked.
pub fn colorspace_hint(video: &VideoTuning) -> &'static str {
    if video.clamped().hdr_output { "yes" } else { "no" }
}

/// Runtime-changeable video choices. Set one at a time and never fatally, like the subtitle and audio ones.
pub fn video_properties(video: &VideoTuning) -> Vec<(&'static str, String)> {
    let v = video.clamped();
    let mut p = vec![("tone-mapping", v.tone_mapping.clone()), ("deinterlace", if v.deinterlace { "yes" } else { "no" }.to_owned())];
    // "balanced" is mpv's own default and sets nothing, so it can also be chosen to undo the others.
    let scalers: &[(&'static str, &str)] = match v.quality.as_str() {
        "fast" => &[("scale", "bilinear"), ("cscale", "bilinear"), ("dscale", "bilinear"), ("deband", "no")],
        "high" => &[("scale", "ewa_lanczossharp"), ("cscale", "ewa_lanczossharp"), ("dscale", "mitchell"), ("deband", "yes")],
        _ => &[("scale", "bilinear"), ("cscale", "bilinear"), ("dscale", "bilinear"), ("deband", "no")],
    };
    p.extend(scalers.iter().map(|(k, val)| (*k, (*val).to_owned())));
    p
}

fn canonical_header(lower: &str) -> String {
    lower
        .split('-')
        .map(|p| {
            let mut c = p.chars();
            c.next().map(|f| f.to_ascii_uppercase().to_string() + c.as_str()).unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join("-")
}

#[cfg(test)]
mod tests {
    use super::*;
    use nimbus_domain::HttpHeader;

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
        }
    }

    #[test]
    fn options_are_hardened() {
        let o = base_options(&MpvConfig::default(), &source());
        let get = |k: &str| o.iter().filter(|(a, _)| a == k).map(|(_, b)| b.as_str()).collect::<Vec<_>>();
        assert_eq!(get("ytdl"), vec!["no"]);
        assert_eq!(get("config"), vec!["no"]);
        assert_eq!(get("load-scripts"), vec!["no"]);
        assert!(get("demuxer-lavf-o")[0].contains("protocol_whitelist") && !get("demuxer-lavf-o")[0].contains("file"));
        assert_eq!(get("start"), vec!["65.500"]);
        assert_eq!(get("user-agent"), vec!["UA"]);
        assert_eq!(get("http-header-fields"), vec!["%16%Cookie: a=1, b=2"]);
        assert_eq!(get("title"), vec!["Film (rm -rf) — Nimbus"], "property expansion stripped");
        assert_eq!(get("alang"), vec!["en,eng"]);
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
        assert_eq!(p(&VideoTuning::default(), "scale"), "bilinear");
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
            (get(&d, "audio-channels").as_str(), get(&d, "af").as_str(), get(&d, "audio-device").as_str()),
            ("auto-safe", "", "auto")
        );
        let night = AudioTuning { downmix: true, processing: AudioProcessing::Night, device: "wasapi/{x}".into() };
        assert_eq!(get(&night, "audio-channels"), "stereo");
        assert!(get(&night, "af").starts_with("lavfi=[acompressor=") && get(&night, "af").contains("alimiter"));
        assert_eq!(get(&night, "audio-device"), "wasapi/{x}");
        assert!(get(&AudioTuning { processing: AudioProcessing::Normalize, ..Default::default() }, "af").contains("dynaudnorm"));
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
            fn detach(&self) {}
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
}
