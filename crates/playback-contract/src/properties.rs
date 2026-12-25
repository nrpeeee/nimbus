//! The mpv properties behind the user-facing tuning (subtitle style, audio, video). Pure functions shared by the
//! desktop player and the Android bridge, so both apply exactly the same values.

use super::*;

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
///
/// When HDMI / S/PDIF bitstream passthrough is active, PCM `lavfi` filters and stereo downmix are bypassed so hardware
/// receivers decode the raw bitstream cleanly.
pub fn audio_properties(audio: &AudioTuning) -> Vec<(&'static str, String)> {
    let a = audio.clamped();
    let passthrough = a.passthrough;
    let af = if passthrough.is_active() {
        // Bitstream passthrough cannot pass through PCM audio filters.
        String::new()
    } else {
        match a.processing {
            AudioProcessing::Off => String::new(),
            AudioProcessing::Normalize => "lavfi=[dynaudnorm=f=250:g=15:m=8]".to_owned(),
            AudioProcessing::Night => {
                "lavfi=[acompressor=threshold=0.05:ratio=6:attack=20:release=300:makeup=2,alimiter=limit=0.95]".to_owned()
            }
        }
    };
    let channels = if passthrough.is_active() || !a.downmix { "auto-safe" } else { "stereo" };
    vec![
        ("audio-spdif", passthrough.spdif_value().to_owned()),
        ("audio-exclusive", if passthrough.requires_exclusive() { "yes" } else { "no" }.to_owned()),
        ("audio-channels", channels.to_owned()),
        ("af", af),
        ("audio-device", if a.device.is_empty() { "auto".to_owned() } else { a.device }),
    ]
}

/// `target-colorspace-hint`: tell the display about the video's color space (HDR passthrough) only when asked.
pub fn colorspace_hint(video: &VideoTuning) -> &'static str {
    if video.clamped().hdr_output { "yes" } else { "no" }
}

/// Video choices, for the start of playback and for changes while it runs. Set one at a time and never fatally, like the subtitle and audio ones.
pub fn video_properties(video: &VideoTuning) -> Vec<(&'static str, String)> {
    let v = video.clamped();
    let mut p = vec![("tone-mapping", v.tone_mapping.clone()), ("deinterlace", if v.deinterlace { "yes" } else { "no" }.to_owned())];
    // "balanced" (the wildcard arm) sets mpv's own defaults explicitly, so choosing it at runtime undoes "high".
    let scalers: &[(&'static str, &str)] = match v.quality.as_str() {
        "fast" => &[("scale", "bilinear"), ("cscale", "bilinear"), ("dscale", "bilinear"), ("deband", "no")],
        "high" => &[("scale", "ewa_lanczossharp"), ("cscale", "ewa_lanczossharp"), ("dscale", "mitchell"), ("deband", "yes")],
        _ => &[("scale", "lanczos"), ("cscale", "lanczos"), ("dscale", "hermite"), ("deband", "no")],
    };
    p.extend(scalers.iter().map(|(k, val)| (*k, (*val).to_owned())));
    p
}
