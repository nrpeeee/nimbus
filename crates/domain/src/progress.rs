//! Playback progress and the rules that decide when something counts as watched.
//!
//! Positions and durations are integer milliseconds everywhere; floating-point
//! seconds only exist at the player boundary.

use crate::MediaId;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// Identifies one playable thing: a movie, or one episode of a series.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProgressKey {
    pub media_id: MediaId,
    /// Empty string for a movie, the video id for an episode.
    pub video_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackProgress {
    pub key: ProgressKey,
    pub position_ms: i64,
    pub duration_ms: i64,
    pub completed: bool,
    pub updated_at: DateTime<Utc>,
    /// Bumped on every local write; used by sync to order updates.
    pub revision: i64,
}

impl PlaybackProgress {
    /// Fraction watched in `0.0..=1.0`.
    pub fn fraction(&self) -> f64 {
        if self.duration_ms <= 0 {
            return 0.0;
        }
        (self.position_ms as f64 / self.duration_ms as f64).clamp(0.0, 1.0)
    }

    /// Where to resume, or `None` to start from the beginning.
    pub fn resume_position_ms(&self) -> Option<i64> {
        if self.completed || self.position_ms < MIN_RESUME_MS {
            None
        } else {
            // A position past the end (bad data) resumes at the end, not beyond it.
            let pos = if self.duration_ms > 0 { self.position_ms.min(self.duration_ms) } else { self.position_ms };
            // Step back a few seconds so the viewer regains context.
            Some(pos.saturating_sub(RESUME_REWIND_MS).max(0))
        }
    }
}

/// Below this, resuming isn't worth it.
pub const MIN_RESUME_MS: i64 = 30_000;
pub const RESUME_REWIND_MS: i64 = 5_000;

/// The share of a title that has to play before it counts as watched, unless the setting says otherwise.
pub const DEFAULT_WATCHED_PERCENT: u32 = 92;

/// Something counts as watched once 92% has played, or when less than two
/// minutes remain of anything longer than ten minutes (end credits).
pub fn is_completed(position_ms: i64, duration_ms: i64) -> bool {
    is_completed_at(position_ms, duration_ms, DEFAULT_WATCHED_PERCENT)
}

/// [`is_completed`] with the share chosen by the user (kept between 50 and 100). At 100 only the very end counts,
/// so the end-credits shortcut is off.
pub fn is_completed_at(position_ms: i64, duration_ms: i64, percent: u32) -> bool {
    if duration_ms <= 0 || position_ms <= 0 {
        return false;
    }
    let percent = i128::from(percent.clamp(50, 100));
    let remaining = duration_ms.saturating_sub(position_ms);
    // Widened so absurd values from a synced record can't overflow.
    i128::from(position_ms) * 100 >= i128::from(duration_ms) * percent || (percent < 100 && duration_ms > 600_000 && remaining <= 120_000)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_watched_share_can_be_chosen() {
        // 80% setting: 80 of 100 counts, 79 does not (short title, so no end-credits shortcut).
        assert!(is_completed_at(80_000, 100_000, 80));
        assert!(!is_completed_at(79_000, 100_000, 80));
        // 100%: only the very end; the two-minutes-left shortcut is off.
        assert!(!is_completed_at(7_200_000 - 119_000, 7_200_000, 100));
        assert!(is_completed_at(7_200_000, 7_200_000, 100));
        // Out-of-range values are corrected, and the default matches the old fixed rule.
        assert!(is_completed_at(50_000, 100_000, 10));
        assert!(!is_completed_at(91_000, 100_000, DEFAULT_WATCHED_PERCENT));
        assert!(is_completed_at(92_000, 100_000, DEFAULT_WATCHED_PERCENT));
    }

    #[test]
    fn huge_values_do_not_overflow_and_a_resume_never_passes_the_end() {
        assert!(is_completed_at(i64::MAX, i64::MAX, 92));
        assert!(!is_completed_at(1, i64::MAX, 92));
        let key = ProgressKey { media_id: MediaId::imdb("tt1").unwrap(), video_id: String::new() };
        let p = PlaybackProgress { key, position_ms: 500_000, duration_ms: 100_000, completed: false, updated_at: Utc::now(), revision: 1 };
        assert_eq!(p.resume_position_ms(), Some(95_000));
    }

    #[test]
    fn completion_rules() {
        assert!(!is_completed(0, 0));
        assert!(!is_completed(50_000, 100_000));
        assert!(is_completed(92_000, 100_000));
        // 2h film, 1:59 left → done
        assert!(is_completed(7_200_000 - 119_000, 7_200_000));
        // 5 min clip with 1 min left → not done (short content uses the % rule)
        assert!(!is_completed(240_000, 300_000));
    }

    #[test]
    fn resume_position() {
        let key = ProgressKey { media_id: MediaId::imdb("tt1").unwrap(), video_id: String::new() };
        let mut p =
            PlaybackProgress { key, position_ms: 10_000, duration_ms: 100_000, completed: false, updated_at: Utc::now(), revision: 1 };
        assert_eq!(p.resume_position_ms(), None);
        p.position_ms = 60_000;
        assert_eq!(p.resume_position_ms(), Some(55_000));
        p.completed = true;
        assert_eq!(p.resume_position_ms(), None);
    }
}
