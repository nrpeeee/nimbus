//! Subtitle files the user picks from their own disk.
//!
//! The UI sends the file's bytes (it can't hand the player a path), the core
//! converts the text to UTF-8, saves it under the app's data folder and asks the
//! player to load and select it. Converting here means files saved as UTF-16 or in
//! a Western code page (old `.srt` files often are) display correctly on every
//! player, instead of depending on what the engine can guess.

use crate::{AppCore, AppError, AppResult, ErrorCode};
use base64::Engine as _;
use nimbus_playback::PlaybackState;
use std::path::PathBuf;

const MAX_BYTES: usize = 5 * 1024 * 1024;
const EXTENSIONS: &[&str] = &["srt", "ass", "ssa", "vtt", "sub", "idx"];
/// A VobSub `.sub` holds the actual pictures, so it is much bigger than a text subtitle; its `.idx` index is small.
const VOBSUB_SUB_MAX_BYTES: usize = 32 * 1024 * 1024;
const VOBSUB_IDX_MAX_BYTES: usize = 1024 * 1024;
const DIR: &str = "subtitle-imports";
const KEEP: usize = 10;

/// Windows-1252 for the bytes 0x80–0x9F, where it differs from Latin-1. (0 = undefined, shown as-is.)
const CP1252_HIGH: [u16; 32] = [
    0x20AC, 0, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160, 0x2039, 0x0152, 0, 0x017D, 0, 0, 0x2018, 0x2019,
    0x201C, 0x201D, 0x2022, 0x2013, 0x2014, 0x02DC, 0x2122, 0x0161, 0x203A, 0x0153, 0, 0x017E, 0x0178,
];

/// Text of a subtitle file as UTF-8, whatever it was saved as: UTF-8 (with or without a byte-order
/// mark), UTF-16 with a mark, or otherwise Windows-1252.
// `as_chunks` would need a newer Rust than this workspace's minimum.
// `unknown_lints`: older and newer clippy versions don't all have this lint.
#[allow(unknown_lints, clippy::chunks_exact_to_as_chunks)]
pub(crate) fn decode_subtitle_text(bytes: &[u8]) -> String {
    let utf16 = |rest: &[u8], le: bool| {
        let units: Vec<u16> =
            rest.chunks_exact(2).map(|c| if le { u16::from_le_bytes([c[0], c[1]]) } else { u16::from_be_bytes([c[0], c[1]]) }).collect();
        String::from_utf16_lossy(&units)
    };
    match bytes {
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        [0xFF, 0xFE, rest @ ..] => utf16(rest, true),
        [0xFE, 0xFF, rest @ ..] => utf16(rest, false),
        _ => match std::str::from_utf8(bytes) {
            Ok(s) => s.to_owned(),
            Err(_) => bytes
                .iter()
                .map(|&b| match b {
                    0x80..=0x9F => {
                        char::from_u32(u32::from(CP1252_HIGH[usize::from(b - 0x80)])).filter(|c| *c != '\0').unwrap_or(char::from(b))
                    }
                    _ => char::from(b),
                })
                .collect(),
        },
    }
}

/// Picture-based subtitles (VobSub: an `.idx` index plus a binary `.sub`) can't go through text conversion, and a
/// lone `.sub` of that kind is useless to the player anyway. Text `.sub` files (MicroDVD) are fine.
pub(crate) fn looks_binary(bytes: &[u8]) -> bool {
    let has_mark = matches!(bytes, [0xEF, 0xBB, 0xBF, ..] | [0xFF, 0xFE, ..] | [0xFE, 0xFF, ..]);
    // An MPEG program stream starts with 00 00 01 BA; any other file with NUL bytes up front isn't text (UTF-16 has a mark).
    bytes.starts_with(&[0, 0, 1, 0xBA]) || (!has_mark && bytes.iter().take(4096).any(|&b| b == 0))
}

const VOBSUB_MESSAGE: &str = "That looks like a VobSub subtitle (picture-based). Choose its .idx and .sub files together (select both at once), or use an .srt, .ass, .ssa or .vtt file";

/// A VobSub `.sub` is a dump of DVD subtitle packets in an MPEG program stream: pack headers (00 00 01 BA) around
/// private-stream-1 packets (00 00 01 BD). Most start with a pack header, but some rips begin with padding or a
/// stray packet and the index points past it, or carry bare packets, so look for either marker in the first 64 KiB. A text subtitle that
/// also uses the `.sub` extension (MicroDVD, SubViewer) gets its own explanation.
pub(crate) fn check_vobsub_pictures(bytes: &[u8]) -> Result<(), &'static str> {
    if bytes.is_empty() {
        return Err("That .sub file is empty");
    }
    if bytes[..bytes.len().min(64 * 1024)].windows(4).any(|w| w[..3] == [0, 0, 1] && (w[3] == 0xBA || w[3] == 0xBD)) {
        return Ok(());
    }
    if !bytes.iter().take(4096).any(|&b| b == 0) {
        return Err("That .sub file is a text subtitle, not VobSub picture data. Add it on its own, without the .idx");
    }
    Err("That .sub file isn't VobSub picture data (it may be damaged or cut short)")
}

/// A VobSub index is text, and its first line says what it is: `# VobSub index file, v7 (do not modify this line!)`.
pub(crate) fn looks_like_vobsub_index(bytes: &[u8]) -> bool {
    let head = &bytes[..bytes.len().min(256)];
    String::from_utf8_lossy(head).to_ascii_lowercase().contains("vobsub index file")
}

/// A file name that is safe to create on disk: no folders, no odd characters, and an extension we accept.
pub(crate) fn safe_file_name(name: &str) -> Option<String> {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name).trim();
    let (stem, ext) = base.rsplit_once('.')?;
    let ext = ext.to_ascii_lowercase();
    if !EXTENSIONS.contains(&ext.as_str()) {
        return None;
    }
    let stem: String = stem
        .chars()
        .map(|c| if c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.' | '(' | ')') { c } else { '_' })
        .take(80)
        .collect();
    let stem = stem.trim().trim_matches('.');
    Some(format!("{}.{ext}", if stem.is_empty() { "subtitles" } else { stem }))
}

/// Save imported files side by side under the data folder, then drop the oldest imports beyond `KEEP`.
async fn store_import(dir: PathBuf, files: Vec<(PathBuf, Vec<u8>)>) -> AppResult<()> {
    tokio::task::spawn_blocking(move || -> std::io::Result<()> {
        std::fs::create_dir_all(&dir)?;
        for (path, bytes) in &files {
            std::fs::write(path, bytes)?;
        }
        // Old imports are only needed while their playback lasts. Files sharing a name (a VobSub .idx and its .sub) are
        // one import and go together, so a .sub is never left without its index.
        let mut groups: std::collections::HashMap<std::ffi::OsString, (std::time::SystemTime, Vec<PathBuf>)> =
            std::collections::HashMap::new();
        for entry in std::fs::read_dir(&dir)?.flatten() {
            let path = entry.path();
            let Some(stem) = path.file_stem().map(|s| s.to_os_string()) else { continue };
            let Ok(modified) = entry.metadata().and_then(|m| m.modified()) else { continue };
            let g = groups.entry(stem).or_insert_with(|| (modified, Vec::new()));
            if modified > g.0 {
                g.0 = modified;
            }
            g.1.push(path);
        }
        let mut ordered: Vec<(std::time::SystemTime, Vec<PathBuf>)> = groups.into_values().collect();
        ordered.sort_by_key(|(t, _)| *t);
        while ordered.len() > KEEP {
            for path in ordered.remove(0).1 {
                let _ = std::fs::remove_file(path);
            }
        }
        Ok(())
    })
    .await
    .map_err(|e| AppError::new(ErrorCode::Storage, e.to_string()))?
    .map_err(|e| AppError::new(ErrorCode::Storage, format!("couldn't save the subtitle file: {e}")))
}

fn decode_limited(data_base64: &str, max_bytes: usize, what: &str) -> AppResult<Vec<u8>> {
    let trimmed = data_base64.trim();
    // Check the size before decoding: base64 is 4 bytes for every 3.
    if trimmed.len() > max_bytes / 3 * 4 + 8 {
        return Err(AppError::invalid(format!("The {what} is too large")));
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(trimmed)
        .map_err(|_| AppError::invalid(format!("The {what} couldn't be read")))?;
    if bytes.is_empty() || bytes.len() > max_bytes {
        return Err(AppError::invalid(format!("The {what} is empty or too large")));
    }
    Ok(bytes)
}

impl AppCore {
    /// The checks that need no file content: something is playing, and the two names are right. Returns the index's
    /// safe name.
    fn vobsub_preflight(&self, idx_name: &str, sub_name: &str) -> AppResult<String> {
        if matches!(self.player.snapshot().state, PlaybackState::Idle | PlaybackState::Ended | PlaybackState::Failed) {
            return Err(AppError::invalid("Start playing something first, then add the subtitle files"));
        }
        let idx_safe =
            safe_file_name(idx_name).filter(|n| n.ends_with(".idx")).ok_or_else(|| AppError::invalid("The index file must end in .idx"))?;
        if !sub_name.to_ascii_lowercase().ends_with(".sub") {
            return Err(AppError::invalid("The picture file must end in .sub"));
        }
        Ok(idx_safe)
    }

    /// Load a VobSub subtitle (an `.idx` index and the `.sub` pictures that go with it) and select it. The two
    /// are saved next to each other under one shared name, which is how the player finds the pictures.
    /// This takes base64 text (the browser dev bridge); the desktop app sends the raw bytes to [`Self::add_vobsub_bytes`].
    pub async fn add_vobsub(&self, idx_name: &str, idx_base64: &str, sub_name: &str, sub_base64: &str) -> AppResult<()> {
        let idx_safe = self.vobsub_preflight(idx_name, sub_name)?;
        // Decoding tens of megabytes is CPU work: keep it off the async worker.
        let (idx_base64, sub_base64) = (idx_base64.to_owned(), sub_base64.to_owned());
        let (idx, pictures) = tokio::task::spawn_blocking(move || -> AppResult<(Vec<u8>, Vec<u8>)> {
            Ok((
                decode_limited(&idx_base64, VOBSUB_IDX_MAX_BYTES, ".idx file")?,
                decode_limited(&sub_base64, VOBSUB_SUB_MAX_BYTES, ".sub file (the limit is 32 MB)")?,
            ))
        })
        .await
        .map_err(|e| AppError::new(ErrorCode::Storage, e.to_string()))??;
        self.import_vobsub(&idx_safe, idx, pictures).await
    }

    /// The same as [`Self::add_vobsub`] from the files' raw bytes, which spares the base64 detour (a third larger
    /// and a second copy in memory) for files this big.
    pub async fn add_vobsub_bytes(&self, idx_name: &str, idx: Vec<u8>, sub_name: &str, pictures: Vec<u8>) -> AppResult<()> {
        let idx_safe = self.vobsub_preflight(idx_name, sub_name)?;
        if idx.is_empty() || idx.len() > VOBSUB_IDX_MAX_BYTES {
            return Err(AppError::invalid("The .idx file is empty or too large"));
        }
        if pictures.is_empty() || pictures.len() > VOBSUB_SUB_MAX_BYTES {
            return Err(AppError::invalid("The .sub file is empty or too large (the limit is 32 MB)"));
        }
        self.import_vobsub(&idx_safe, idx, pictures).await
    }

    /// Check the two files, save them side by side under one name and hand the index to the player.
    async fn import_vobsub(&self, idx_safe: &str, idx: Vec<u8>, pictures: Vec<u8>) -> AppResult<()> {
        // Scanning tens of megabytes is CPU work too.
        let (idx, pictures) = tokio::task::spawn_blocking(move || -> AppResult<(Vec<u8>, Vec<u8>)> {
            if !looks_like_vobsub_index(&idx) {
                return Err(AppError::invalid("That .idx file isn't a VobSub index"));
            }
            check_vobsub_pictures(&pictures).map_err(AppError::invalid)?;
            Ok((idx, pictures))
        })
        .await
        .map_err(|e| AppError::new(ErrorCode::Storage, e.to_string()))??;
        let stem = idx_safe.trim_end_matches(".idx");
        let base = format!("{}-{stem}", &uuid::Uuid::new_v4().simple().to_string()[..8]);
        let dir = self.data_dir.join(DIR);
        let idx_path = dir.join(format!("{base}.idx"));
        store_import(dir.clone(), vec![(dir.join(format!("{base}.sub")), pictures), (idx_path.clone(), idx)]).await?;
        let player = self.player.clone();
        tokio::task::spawn_blocking(move || player.add_subtitle_file(&idx_path))
            .await
            .map_err(|e| AppError::new(ErrorCode::Player, e.to_string()))??;
        Ok(())
    }

    /// Load a subtitle file the user chose and select it. `data_base64` is the file's content.
    pub async fn add_subtitle_file(&self, file_name: &str, data_base64: &str) -> AppResult<()> {
        if matches!(self.player.snapshot().state, PlaybackState::Idle | PlaybackState::Ended | PlaybackState::Failed) {
            return Err(AppError::invalid("Start playing something first, then add the subtitle file"));
        }
        if file_name.to_ascii_lowercase().ends_with(".idx") {
            return Err(AppError::invalid(VOBSUB_MESSAGE));
        }
        let name = safe_file_name(file_name).ok_or_else(|| AppError::invalid("Choose a subtitle file (.srt, .ass, .ssa, .vtt or .sub)"))?;
        // Decoding and converting up to 5 MB is CPU work: keep it off the async worker.
        let data_base64 = data_base64.to_owned();
        let text = tokio::task::spawn_blocking(move || -> AppResult<String> {
            let bytes = decode_limited(&data_base64, MAX_BYTES, "subtitle file (the limit is 5 MB)")?;
            if looks_binary(&bytes) {
                return Err(AppError::invalid(VOBSUB_MESSAGE));
            }
            Ok(decode_subtitle_text(&bytes))
        })
        .await
        .map_err(|e| AppError::new(ErrorCode::Storage, e.to_string()))??;
        let dir = self.data_dir.join(DIR);
        let path: PathBuf = dir.join(format!("{}-{name}", &uuid::Uuid::new_v4().simple().to_string()[..8]));
        store_import(dir, vec![(path.clone(), text.into_bytes())]).await?;
        let player = self.player.clone();
        tokio::task::spawn_blocking(move || player.add_subtitle_file(&path))
            .await
            .map_err(|e| AppError::new(ErrorCode::Player, e.to_string()))??;
        Ok(())
    }

    /// Forget imported subtitle files left from earlier sessions.
    pub(crate) fn clear_subtitle_imports(&self) {
        let _ = std::fs::remove_dir_all(self.data_dir.join(DIR));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_converted_to_utf8_whatever_it_was_saved_as() {
        assert_eq!(decode_subtitle_text("Héllo — ok".as_bytes()), "Héllo — ok");
        assert_eq!(decode_subtitle_text(&[0xEF, 0xBB, 0xBF, b'h', b'i']), "hi", "BOM dropped");
        // UTF-16 LE and BE with a mark.
        assert_eq!(decode_subtitle_text(&[0xFF, 0xFE, b'h', 0, 0xE9, 0]), "hé");
        assert_eq!(decode_subtitle_text(&[0xFE, 0xFF, 0, b'h', 0, 0xE9]), "hé");
        // Windows-1252: é is 0xE9, and the curly quotes / euro sign sit in 0x80–0x9F.
        assert_eq!(decode_subtitle_text(&[b'c', b'a', b'f', 0xE9, b' ', 0x93, b'x', 0x94, b' ', 0x80]), "café “x” €");
    }

    #[test]
    fn picture_based_subtitles_are_recognized_and_text_is_not() {
        assert!(looks_binary(&[0, 0, 1, 0xBA, 0x44, 0, 4, 0]), "VobSub .sub is an MPEG program stream");
        assert!(looks_binary(b"abc\0def"), "NUL bytes mean it isn't text");
        assert!(!looks_binary(b"1\n00:00:01,000 --> 00:00:02,000\nHello\n"), "SRT");
        assert!(!looks_binary(b"{25}{50}Hello|world\n"), "MicroDVD .sub is text");
        assert!(!looks_binary(&[0xFF, 0xFE, b'h', 0, b'i', 0]), "UTF-16 with a mark is text");
        assert!(!looks_binary(&[0xE9, b'a', b'f']), "Windows-1252 text");
    }

    #[test]
    fn a_vobsub_picture_file_is_checked_past_leading_padding_and_text_is_explained() {
        assert!(check_vobsub_pictures(&[0, 0, 1, 0xBA, 0x44, 0, 4, 0]).is_ok());
        let mut padded = vec![0u8; 100];
        padded.extend_from_slice(&[0, 0, 1, 0xBA, 0x44]);
        assert!(check_vobsub_pictures(&padded).is_ok(), "pack header after some padding");
        assert!(check_vobsub_pictures(&[0, 0, 1, 0xBD, 0x07, 0xEC, 0x81]).is_ok(), "a bare private-stream-1 packet");
        assert!(check_vobsub_pictures(b"{25}{50}Hello|world\n").unwrap_err().contains("text subtitle"));
        assert!(check_vobsub_pictures(&[0, 1, 2, 3, 4, 5]).unwrap_err().contains("damaged"));
        assert!(check_vobsub_pictures(b"").unwrap_err().contains("empty"));
    }

    #[test]
    fn vobsub_indexes_are_recognized_by_their_first_line() {
        assert!(looks_like_vobsub_index(
            b"# VobSub index file, v7 (do not modify this line!)
size: 720x480
"
        ));
        assert!(looks_like_vobsub_index(
            b"# vobsub INDEX FILE, v3
"
        ));
        assert!(!looks_like_vobsub_index(b"1\n00:00:01,000 --> 00:00:02,000\nHello\n"));
        assert!(!looks_like_vobsub_index(&[0, 0, 1, 0xBA, 0x44]));
        assert!(!looks_like_vobsub_index(b""));
    }

    #[test]
    fn idx_names_are_kept_and_other_names_still_checked() {
        assert_eq!(safe_file_name("Movie (2020).idx").as_deref(), Some("Movie (2020).idx"));
        assert_eq!(safe_file_name("..\\..\\evil.IDX").as_deref(), Some("evil.idx"));
    }

    #[test]
    fn size_limits_are_checked_before_decoding() {
        let big = "A".repeat(VOBSUB_IDX_MAX_BYTES / 3 * 4 + 100);
        assert!(decode_limited(&big, VOBSUB_IDX_MAX_BYTES, ".idx file").is_err());
        assert!(decode_limited("", VOBSUB_IDX_MAX_BYTES, ".idx file").is_err(), "empty");
        assert!(decode_limited("!!!", VOBSUB_IDX_MAX_BYTES, ".idx file").is_err(), "not base64");
        assert_eq!(decode_limited("aGk=", VOBSUB_IDX_MAX_BYTES, ".idx file").unwrap(), b"hi");
    }

    #[test]
    fn file_names_are_made_safe() {
        assert_eq!(safe_file_name("Movie (2020).en.srt").as_deref(), Some("Movie (2020).en.srt"));
        assert_eq!(safe_file_name("C:\\Users\\me\\Movie.ASS").as_deref(), Some("Movie.ass"));
        assert_eq!(safe_file_name("../../etc/passwd.srt").as_deref(), Some("passwd.srt"));
        assert_eq!(safe_file_name("a<b>:c|.vtt").as_deref(), Some("a_b__c_.vtt"));
        assert_eq!(safe_file_name(".srt").as_deref(), Some("subtitles.srt"), "nothing before the extension");
        assert!(safe_file_name("notes.txt").is_none());
        assert!(safe_file_name("noextension").is_none());
        assert!(safe_file_name("movie.exe").is_none());
    }
}
