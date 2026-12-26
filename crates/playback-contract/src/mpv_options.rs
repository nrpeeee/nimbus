//! The mpv options a playback is started with, worked out from the settings and the source, for both apps. Pure
//! functions, so the hardening (no scripts, no config, network protocols only) is tested without libmpv.

use super::*;

const NETWORK_PROTOCOLS: &str = "protocol_whitelist=[http,https,tcp,tls,crypto,hls,data]";

/// What every mpv instance Nimbus creates starts with, the playing one and the throwaway one that lists audio devices:
/// no user config or scripts, no youtube-dl hook, no terminal, no IPC socket, nothing found next to the media, TLS
/// verification enabled, and only network protocols. One list, so a new instance can't be made without it.
pub const HARDENED: &[(&str, &str)] = &[
    ("config", "no"),
    ("load-scripts", "no"),
    ("ytdl", "no"),
    ("terminal", "no"),
    ("input-ipc-server", ""),
    ("sub-auto", "no"),
    ("audio-file-auto", "no"),
    ("cover-art-auto", "no"),
    ("load-unsafe-playlists", "no"),
    ("tls-verify", "yes"),
    ("stream-lavf-o", NETWORK_PROTOCOLS),
    ("demuxer-lavf-o", NETWORK_PROTOCOLS),
];

/// Where mpv is going to run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MpvTarget {
    Desktop {
        /// No window and no audio output (tests, CI).
        headless: bool,
        /// Native window to draw into; the app's UI is layered above it.
        embed_window: Option<i64>,
        /// The app draws into its own GL surface with the render API. Takes precedence over `embed_window`.
        own_surface: bool,
        hardware_decoding: bool,
    },
    /// Android TV and phones, drawing into the app's `Surface`.
    Android,
}

/// Options applied before `mpv_initialize`.
pub fn mpv_options(target: &MpvTarget, source: &MediaSource) -> Vec<(String, String)> {
    let mut o: Vec<(String, String)> = Vec::new();
    let mut set = |k: &str, v: &str| o.push((k.to_owned(), v.to_owned()));
    for (k, v) in HARDENED {
        set(k, v);
    }
    set("cache", "yes");
    set("sid", "no");
    // After running dry, wait for a few seconds of video before resuming, so a slow server
    // gives one longer pause instead of a stutter every few seconds. All three are user
    // settings (Settings → Playback → Advanced); the values are forced into safe ranges here.
    let buffer = source.tuning.buffer.clamped();
    set("cache-pause-wait", &buffer.resume_after_secs.to_string());
    set("network-timeout", &buffer.network_timeout_secs.to_string());
    match *target {
        MpvTarget::Android => android_options(&mut set, source),
        MpvTarget::Desktop { headless, embed_window, own_surface, hardware_decoding } => {
            set("idle", "yes");
            set("keep-open", "no");
            // Sleep/idle inhibition is managed explicitly by the desktop shell across platforms.
            set("stop-screensaver", "no");
            set("demuxer-max-bytes", &format!("{}MiB", buffer.cache_mib));
            if headless {
                set("vo", "null");
                set("ao", "null");
                set("force-window", "no");
            } else if embed_window.is_some() || own_surface {
                // Embedded: the app draws every control, so mpv shows only video and
                // takes no input (the webview above it receives mouse and keyboard).
                if own_surface {
                    // Drawn by the app into its own GL surface through the render API.
                    set("vo", "libmpv");
                } else if let Some(wid) = embed_window {
                    set("wid", &wid.to_string());
                    set("force-window", "yes");
                }
                set("osc", "no");
                set("osd-level", "0");
                set("input-default-bindings", "no");
                set("input-vo-keyboard", "no");
                set("input-cursor", "no");
                set("cursor-autohide", "no");
                // (A black background is set after start, where an older libmpv without `background-color` can ignore it.)
            } else {
                set("force-window", "yes");
                set("osc", "yes");
                set("input-default-bindings", "yes");
                set("input-vo-keyboard", "yes");
                set("autofit-larger", "80%x80%");
                set("title", &format!("{} — Nimbus", source.title.replace('$', "")));
            }
            // Expert video choices. They come from fixed lists (see `VideoTuning::clamped`), and are only sent when
            // changed from the defaults, so a normal install behaves exactly as before they existed.
            let video = source.tuning.video.clamped();
            set("hwdec", if hardware_decoding { &video.decoder } else { "no" });
            if !headless && !own_surface {
                // (With the app's own surface the render API decides: it always uses the `gpu` renderer over OpenGL.)
                // HDR output and Dolby Vision both need the newer renderer; an explicit choice in Settings still wins.
                let renderer = if (video.hdr_output || source.dolby_vision) && video.renderer == "auto" {
                    "gpu-next"
                } else {
                    video.renderer.as_str()
                };
                match renderer {
                    "gpu-next" => set("vo", "gpu-next,gpu"), // falls back to gpu on a libmpv without gpu-next
                    "gpu" => set("vo", "gpu"),
                    _ => {}
                }
                if video.graphics_api != "auto" {
                    set("gpu-api", &video.graphics_api);
                }
            }
        }
    }
    // Blank entries and commas inside an entry would corrupt mpv's comma-separated list.
    let langs = |v: &[String]| -> Vec<String> { v.iter().map(|l| l.trim().replace(',', "")).filter(|l| !l.is_empty()).collect() };
    let audio_langs = langs(&source.audio_languages);
    if !audio_langs.is_empty() {
        set("alang", &audio_langs.join(","));
    }
    let sub_langs = langs(&source.subtitle_languages);
    if !sub_langs.is_empty() {
        set("slang", &sub_langs.join(","));
        set("sid", "auto");
    }
    if let Some(ms) = source.start_ms.filter(|ms| *ms > 0) {
        set("start", &format!("{:.3}", ms as f64 / 1000.0));
        // Jumping to the resume point lands on the keyframe just before it, not on the exact frame:
        // an exact jump has to download and decode everything in between, which is seconds on a
        // slow link. (Resume already rewinds 5 s.) Put back to normal once playback has started.
        set("hr-seek", "no");
    }
    let mut extra_headers: Vec<String> = Vec::new();
    for h in &source.headers {
        // A header value must stay on one line.
        let value = h.value.replace(['\r', '\n', '\0'], " ");
        let value = value.trim().to_string();
        // A name that isn't a plain token (or an empty one) would break the header line.
        let name = h.name.trim();
        if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b)) {
            continue;
        }
        match name {
            "user-agent" => set("user-agent", &value),
            "referer" => set("referrer", &value),
            _ => extra_headers.push(format!("{}: {value}", canonical_header(name))),
        }
    }
    if !extra_headers.is_empty() {
        // One list option, each entry prefixed with its length (`%len%`) so commas inside a value stay
        // literal. (The `-append` form isn't accepted when options are set through the client API.)
        set("http-header-fields", &extra_headers.iter().map(|h| format!("%{}%{h}", h.len())).collect::<Vec<_>>().join(","));
    }
    o
}

/// What only the Android app needs: its video and audio outputs, a smaller cache, and the settings the desktop applies
/// after starting mpv.
fn android_options(set: &mut impl FnMut(&str, &str), source: &MediaSource) {
    for (k, v) in [
        // Pause at the end instead of closing, so the end of a file is told apart from a failure.
        ("keep-open", "yes"),
        // A TV keeps a much smaller cache than the computer setting allows.
        ("demuxer-max-bytes", "48MiB"),
        ("demuxer-max-back-bytes", "24MiB"),
        // Video out: the Surface from the UI, hardware decoding where the TV supports it.
        ("vo", "gpu"),
        ("gpu-context", "android"),
        ("opengl-es", "yes"),
        ("hwdec", "mediacodec,mediacodec-copy"),
        ("hwdec-codecs", "h264,hevc,mpeg4,mpeg2video,vp8,vp9,av1"),
        ("ao", "audiotrack,opensles"),
        // The app draws every control; mpv shows only video.
        ("osc", "no"),
        ("osd-level", "0"),
        ("input-default-bindings", "no"),
        ("background-color", "#000000"),
        // Subtitle fonts come from the system.
        ("sub-fonts-dir", "/system/fonts"),
        ("sub-font", "Roboto"),
    ] {
        set(k, v);
    }
    let style = source.tuning.subtitles.clone().clamped();
    // With no font chosen, Roboto stays: Android has no "sans-serif" font file for mpv to find.
    let own_font = !style.font.is_empty();
    for (k, v) in subtitle_style_properties(style) {
        if k != "sub-font" || own_font {
            set(k, &v);
        }
    }
    // (The audio device is a desktop choice; Android picks its own.)
    for (k, v) in audio_properties(&source.tuning.audio).into_iter().chain(video_properties(&source.tuning.video)) {
        if k != "audio-device" {
            set(k, &v);
        }
    }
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
