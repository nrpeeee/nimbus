//! Reading mpv's track and audio-device lists, and choosing an audio track in the preferred languages.

use super::*;

fn language_word(code: &str) -> Option<&'static str> {
    Some(match code {
        "en" => "english",
        "es" => "spanish",
        "fr" => "french",
        "de" => "german",
        "it" => "italian",
        "pt" => "portuguese",
        "ja" => "japanese",
        "ko" => "korean",
        "zh" => "chinese",
        "ru" => "russian",
        "hi" => "hindi",
        "ar" => "arabic",
        "nl" => "dutch",
        "pl" => "polish",
        "tr" => "turkish",
        "sv" => "swedish",
        _ => return None,
    })
}

/// A track is in a preferred language by its language tag, or, when the tag is missing or odd, by its title ("English 5.1").
fn track_in_languages(t: &Track, prefs: &[String]) -> bool {
    let lang = t.lang.as_deref().unwrap_or("").to_ascii_lowercase();
    if !lang.is_empty() && prefs.iter().any(|p| lang == *p || lang.starts_with(&format!("{p}-"))) {
        return true;
    }
    let title = t.title.as_deref().unwrap_or("").to_ascii_lowercase();
    prefs.iter().filter(|p| p.len() == 2).filter_map(|p| language_word(p)).any(|w| title.contains(w))
}

/// The audio track to switch to, if mpv's choice isn't in a preferred language but another track is.
pub fn prefer_audio_track(tracks: &[Track], prefs: &[String]) -> Option<i64> {
    let audio: Vec<&Track> = tracks.iter().filter(|t| t.kind == TrackKind::Audio).collect();
    tracing::info!(
        tracks = ?audio.iter().map(|t| format!("#{} {} {:?}{}", t.id, t.lang.as_deref().unwrap_or("?"), t.title.as_deref().unwrap_or(""), if t.selected { " (playing)" } else { "" })).collect::<Vec<_>>(),
        "audio tracks"
    );
    if audio.len() < 2 || prefs.is_empty() || audio.iter().any(|t| t.selected && track_in_languages(t, prefs)) {
        return None;
    }
    let better = audio.iter().find(|t| track_in_languages(t, prefs))?;
    tracing::info!(track = better.id, "switching audio to a preferred language");
    Some(better.id)
}

/// Parse mpv's `audio-device-list` (a JSON array of `{name, description}`).
pub fn parse_audio_devices(json: &str) -> Vec<AudioDevice> {
    let Ok(serde_json::Value::Array(items)) = serde_json::from_str::<serde_json::Value>(json) else { return vec![] };
    items
        .iter()
        .filter_map(|d| {
            let name = d.get("name")?.as_str()?.to_owned();
            let description = d.get("description").and_then(|v| v.as_str()).unwrap_or(&name).to_owned();
            // `auto` is the "system default" entry the settings screen already offers.
            (name != "auto" && !name.is_empty()).then_some(AudioDevice { name, description })
        })
        .collect()
}

/// Parse mpv's `track-list` (returned as JSON when read as a string).
pub fn parse_tracks(json: &str) -> Vec<Track> {
    let Ok(serde_json::Value::Array(items)) = serde_json::from_str::<serde_json::Value>(json) else { return vec![] };
    items
        .iter()
        .filter_map(|t| {
            let kind = match t.get("type")?.as_str()? {
                "video" => TrackKind::Video,
                "audio" => TrackKind::Audio,
                "sub" => TrackKind::Subtitle,
                _ => return None,
            };
            Some(Track {
                id: t.get("id")?.as_i64()?,
                kind,
                title: t.get("title").and_then(|v| v.as_str()).map(str::to_owned),
                lang: t.get("lang").and_then(|v| v.as_str()).map(str::to_owned),
                codec: t.get("codec").and_then(|v| v.as_str()).map(str::to_owned),
                selected: t.get("selected").and_then(|v| v.as_bool()).unwrap_or(false),
                external: t.get("external").and_then(|v| v.as_bool()).unwrap_or(false),
                source: t.get("external-filename").and_then(|v| v.as_str()).map(str::to_owned),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_a_preferred_language_when_mpv_did_not() {
        let track = |id: i64, lang: Option<&str>, title: Option<&str>, selected: bool| Track {
            id,
            kind: TrackKind::Audio,
            title: title.map(str::to_owned),
            lang: lang.map(str::to_owned),
            codec: None,
            selected,
            external: false,
            source: None,
        };
        let prefs: Vec<String> = vec!["en".into(), "eng".into()];
        // Japanese is playing and English is tagged: switch to English.
        let t = vec![track(1, Some("jpn"), None, true), track(2, Some("eng"), None, false)];
        assert_eq!(prefer_audio_track(&t, &prefs), Some(2));
        // English is untagged but named in the title.
        let t = vec![track(1, Some("jpn"), None, true), track(2, None, Some("English 5.1"), false)];
        assert_eq!(prefer_audio_track(&t, &prefs), Some(2));
        // Already English: leave it alone. No English at all: leave it alone.
        let t = vec![track(1, Some("eng"), None, true), track(2, Some("jpn"), None, false)];
        assert_eq!(prefer_audio_track(&t, &prefs), None);
        let t = vec![track(1, Some("jpn"), None, true), track(2, Some("zho"), None, false)];
        assert_eq!(prefer_audio_track(&t, &prefs), None);
    }

    #[test]
    fn audio_device_list_parsing() {
        let d = parse_audio_devices(
            r#"[{"name":"auto","description":"Autoselect device"},{"name":"wasapi/{1}","description":"Speakers (Realtek)"},{"name":"wasapi/{2}"},{"description":"no name"}]"#,
        );
        assert_eq!(d.len(), 2);
        assert_eq!((d[0].name.as_str(), d[0].description.as_str()), ("wasapi/{1}", "Speakers (Realtek)"));
        assert_eq!(d[1].description, "wasapi/{2}", "falls back to the name");
        assert!(parse_audio_devices("nope").is_empty());
    }

    #[test]
    fn track_parsing() {
        let t = parse_tracks(
            r#"[{"id":1,"type":"video","codec":"h264","selected":true},{"id":2,"type":"audio","lang":"spa","title":"Español"},{"id":1,"type":"sub","external":true,"lang":"eng"},{"type":"audio"}]"#,
        );
        assert_eq!(t.len(), 3);
        assert_eq!(t[1].kind, TrackKind::Audio);
        assert_eq!(t[1].lang.as_deref(), Some("spa"));
        assert!(t[2].external);
        assert!(parse_tracks("not json").is_empty());
    }
}
