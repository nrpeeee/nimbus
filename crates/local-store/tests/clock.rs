//! Changes made on a device whose clock is wrong. In a file of its own because the clock is the whole process's.

use chrono::{DateTime, Duration, Utc};
use nimbus_domain::{MediaId, MediaSummary, MediaType};
use nimbus_local_store::{Store, set_clock_offset};
use nimbus_sync_protocol::{Record, SyncMedia};

fn at_of(s: &Store) -> DateTime<Utc> {
    let last = s.pending_outbox(100).unwrap().pop().unwrap();
    DateTime::parse_from_rfc3339(last.payload["at"].as_str().unwrap()).unwrap().to_utc()
}

#[test]
fn a_change_always_sorts_after_what_it_replaced() {
    let mut s = Store::open_in_memory().unwrap();
    let id: MediaId = "nmock:1".parse().unwrap();
    let media = SyncMedia {
        id: id.clone(),
        media_type: MediaType::Movie,
        name: "Film".into(),
        poster: None,
        poster_shape: Default::default(),
        release_info: None,
    };
    let film: MediaSummary = media.to_summary();
    // This device's clock is ten minutes slow, so what other devices just did seems to come from the future.
    let theirs = Utc::now() + Duration::minutes(10);
    let records = [
        Record::Favorite { media: media.clone(), favorite: true, at: theirs, revision: 1, profile: None },
        Record::Progress {
            media,
            video_id: String::new(),
            video_title: None,
            position_ms: 10_000,
            duration_ms: 100_000,
            completed: false,
            at: theirs,
            hidden_at: Some(theirs + Duration::seconds(1)),
            revision: 1,
            profile: None,
        },
        Record::Preference { key: "settings.theme".into(), value: "light".into(), at: theirs, revision: 1, profile: None },
    ];
    s.apply_sync_records(&records, "settings").unwrap();

    s.set_favorite(&film, false).unwrap();
    assert!(at_of(&s) > theirs);
    s.save_progress(&film, "", None, 20_000, 100_000).unwrap();
    let watched = at_of(&s);
    assert!(watched > theirs + Duration::seconds(1), "watching on brings it back after their hide");
    s.hide_from_continue_watching(&id).unwrap();
    assert!(at_of(&s) > watched);
    s.set_pref_fields("settings", Default::default(), &[("theme".into(), "dark".into())], |_| true).unwrap();
    assert!(at_of(&s) > theirs);
    // Their older records don't undo any of it.
    assert_eq!(s.apply_sync_records(&records, "settings").unwrap().applied, 0);
    assert!(!s.is_favorite(&id).unwrap());

    // Once the server's clock is known, even something new is dated by it.
    set_clock_offset(Duration::minutes(10));
    let other = MediaSummary { id: "nmock:2".parse().unwrap(), ..film };
    s.set_favorite(&other, true).unwrap();
    assert!((at_of(&s) - Utc::now() - Duration::minutes(10)).abs() < Duration::seconds(5));
}
