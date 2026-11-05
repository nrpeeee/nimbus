//! End-to-end use cases against the mock provider, with a fake player.

mod common;

use common::*;
use nimbus_application::ErrorCode;
use nimbus_domain::{MediaId, MediaType, PlayableRef};
use nimbus_playback::{PlaybackState, PlayerEvent};

#[tokio::test]
async fn local_provider_needs_approval_then_installs() {
    let addr = mock().await;
    let (core, _) = core_with_fake().await;
    let url = format!("http://{addr}/stremio/manifest.json");

    let err = core.preview_provider(&url).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::LocalNeedsApproval);
    assert_eq!(err.host.as_deref(), Some("127.0.0.1"));

    core.approve_host(&addr.to_string()).await.unwrap();
    let preview = core.preview_provider(&url).await.unwrap();
    assert_eq!(preview.manifest.id, nimbus_test_fixtures::STREMIO_ID);
    assert!(!preview.already_installed);

    core.install_provider(&url).await.unwrap();
    // Protocol detection from a bare base URL picks the custom API.
    let custom = core.install_provider(&format!("http://{addr}/custom")).await.unwrap();
    assert_eq!(custom.manifest.id, nimbus_test_fixtures::CUSTOM_ID);
    assert_eq!(custom.manifest_url, format!("http://{addr}/custom/v1/manifest"));
    assert_eq!(core.list_providers().len(), 2);
    assert!(core.preview_provider(&url).await.unwrap().already_installed);

    core.set_provider_enabled(nimbus_test_fixtures::CUSTOM_ID, false).await.unwrap();
    assert_eq!(core.discover_catalogs().len(), 3, "disabled provider hidden");
    core.move_provider(nimbus_test_fixtures::CUSTOM_ID, true).await.unwrap();
    assert_eq!(core.list_providers()[0].manifest.id, nimbus_test_fixtures::CUSTOM_ID);
    core.remove_provider(nimbus_test_fixtures::CUSTOM_ID).await.unwrap();
    assert_eq!(core.list_providers().len(), 1);
}

#[tokio::test]
async fn browse_to_play_vertical_slice() {
    let addr = mock().await;
    let (core, fake) = core_with_fake().await;
    core.approve_host(&addr.to_string()).await.unwrap();
    core.install_provider(&format!("http://{addr}/stremio/manifest.json")).await.unwrap();

    // 1. A catalog item is displayed.
    let home = core.home().await.unwrap();
    assert_eq!(home.rows.len(), 3);
    assert!(home.rows.iter().all(|r| r.error.is_none()));
    // Live channels are requested as `tv` and keep their wide artwork.
    let live = home.rows.iter().find(|r| r.media_type == MediaType::Tv).unwrap();
    assert_eq!(live.items.len(), 3);
    assert!(live.items.iter().all(|i| i.poster_shape == nimbus_domain::PosterShape::Landscape));
    let movie = home.rows[0].items.iter().find(|m| m.name == "Signal Garden").unwrap().clone();
    let search = core.search("lantern").await.unwrap();
    assert_eq!(search.iter().flat_map(|g| &g.items).count(), 1);

    let view = core.details(MediaType::Movie, &movie.id, Some(&movie.provider_id)).await.unwrap();
    assert_eq!(view.details.cast.len(), 3);
    assert!(view.resume.is_none());

    // 2–3. Providers return sources; they're validated and ranked.
    let target = PlayableRef { media_type: MediaType::Movie, id: movie.id.clone(), video_id: None };
    let sv = core.streams(target.clone()).await.unwrap();
    assert!(sv.failures.is_empty());
    let top = &sv.streams[0];
    assert!(top.playable);
    assert_eq!(top.quality.resolution.unwrap().label(), "1080p", "preferred resolution ranks first");
    let blocked = sv.streams.iter().find(|s| s.stream.name.as_deref().unwrap_or("").contains("Blocked")).unwrap();
    assert!(!blocked.playable);
    assert!(blocked.unsupported_reason.as_deref().unwrap().contains("metadata"));
    let torrent = sv.streams.iter().find(|s| s.stream.name.as_deref().unwrap_or("").contains("Torrent")).unwrap();
    assert!(!torrent.playable);
    let cam = sv.streams.iter().position(|s| s.quality.source == Some(nimbus_stream_resolver::SourceKind::Cam)).unwrap();
    let redirect = sv.streams.iter().position(|s| s.stream.name.as_deref().unwrap_or("").contains("Redirect")).unwrap();
    assert!(cam > redirect, "CAM ranks below a normal 1080p source");
    assert!(core.play(&blocked.id, false).await.is_err());

    // 4. The player gets a validated, redirect-resolved source.
    let redirect_id = sv.streams[redirect].id.clone();
    core.play(&redirect_id, false).await.unwrap();
    let src = fake.prepared.lock().unwrap().last().cloned().unwrap();
    assert!(src.url.contains("/media/1080/sample.mp4") && src.url.contains("via=redirect"), "{}", src.url);
    assert_eq!(src.start_ms, None);
    assert!(src.audio_languages.contains(&"eng".to_string()));

    // Provider headers survive validation; disallowed ones are dropped.
    let with_headers = sv.streams.iter().find(|s| !s.stream.headers.is_empty()).unwrap();
    assert_eq!(with_headers.stream.headers.len(), 1);
    assert_eq!(with_headers.stream.headers[0].name, "user-agent");

    // 6. Progress is stored locally, throttled, and on pause.
    fake.emit(PlayerEvent::Position { position_ms: 30_000, duration_ms: 90_000 });
    fake.emit(PlayerEvent::Position { position_ms: 31_000, duration_ms: 90_000 });
    fake.emit(PlayerEvent::Position { position_ms: 45_000, duration_ms: 90_000 });
    fake.emit(PlayerEvent::StateChanged { state: PlaybackState::Paused });
    eventually(|| async { core.library().await.unwrap().continue_watching.len() == 1 }).await;
    let lib = core.library().await.unwrap();
    assert_eq!(lib.continue_watching[0].progress.position_ms, 45_000);
    let status = core.status().await.unwrap();
    assert!(status.outbox_pending >= 2, "progress queued for sync");

    // Resume picks up where we left off (minus a short rewind).
    let view = core.details(MediaType::Movie, &movie.id, None).await.unwrap();
    assert_eq!(view.resume.as_ref().unwrap().position_ms, 45_000);
    core.play(&top.id, false).await.unwrap();
    assert_eq!(fake.prepared.lock().unwrap().last().unwrap().start_ms, Some(40_000));
    assert_eq!(fake.prepared.lock().unwrap().last().unwrap().subtitles.len(), 3, "2 stream subs + 1 from the subtitles resource");
    core.play(&top.id, true).await.unwrap();
    assert_eq!(fake.prepared.lock().unwrap().last().unwrap().start_ms, None);

    // Ending marks it watched and clears Continue Watching.
    fake.emit(PlayerEvent::Position { position_ms: 89_000, duration_ms: 90_000 });
    fake.emit(PlayerEvent::StateChanged { state: PlaybackState::Ended });
    eventually(|| async { core.library().await.unwrap().continue_watching.is_empty() && core.player_view().now_playing.is_none() }).await;
    assert!(core.library().await.unwrap().history[0].progress.completed);
    assert!(core.player_view().now_playing.is_none());
}

#[tokio::test]
async fn series_resume_moves_to_next_episode_and_favorites() {
    let addr = mock().await;
    let (core, fake) = core_with_fake().await;
    core.approve_host(&addr.to_string()).await.unwrap();
    core.install_provider(&format!("http://{addr}/custom/v1/manifest")).await.unwrap();
    let id = MediaId::new("nmock", "101").unwrap();
    let view = core.details(MediaType::Series, &id, None).await.unwrap();
    assert_eq!(view.details.videos.len(), 6);
    let ep1 = view.details.videos[0].id.clone();

    let sv = core.streams(PlayableRef { media_type: MediaType::Series, id: id.clone(), video_id: Some(ep1.clone()) }).await.unwrap();
    assert!(sv.streams[0].stream.expires, "custom provider declares expiring URLs");
    core.play(&sv.streams[0].id, false).await.unwrap();
    assert!(fake.prepared.lock().unwrap()[0].title.contains("S1:E1"));
    let np = core.player_view().now_playing.unwrap();
    assert_eq!(np.next_video.as_ref().map(|v| v.id.as_str()), Some(view.details.videos[1].id.as_str()));
    assert_eq!(np.binge_group.as_deref(), Some("mock-1080"), "best source carries its binge group");
    fake.emit(PlayerEvent::Position { position_ms: 89_500, duration_ms: 90_000 });
    eventually(|| async { core.library().await.unwrap().history.len() == 1 }).await;
    core.stop().await.unwrap();

    let view = core.details(MediaType::Series, &id, None).await.unwrap();
    let hint = view.resume.unwrap();
    assert_eq!(hint.video_id.as_deref(), Some(view.details.videos[1].id.as_str()));
    assert!(hint.label.starts_with("Play S1:E2"));

    assert!(core.set_favorite(MediaType::Series, &id, true).await.unwrap());
    assert_eq!(core.library().await.unwrap().favorites.len(), 1);
    core.set_favorite(MediaType::Series, &id, false).await.unwrap();
    assert!(core.library().await.unwrap().favorites.is_empty());
}

#[tokio::test]
async fn offline_falls_back_to_cache() {
    let addr = mock().await;
    let (core, _) = core_with_fake().await;
    core.approve_host(&addr.to_string()).await.unwrap();
    core.install_provider(&format!("http://{addr}/stremio/manifest.json")).await.unwrap();
    let id = MediaId::new("nmock", "1").unwrap();
    core.details(MediaType::Movie, &id, None).await.unwrap();
    core.home().await.unwrap();
    // Revoke the approval: every request is now refused, like being offline.
    core.set_approved_hosts(vec![]).await.unwrap();
    let home = core.home().await.unwrap();
    assert!(home.rows.iter().all(|r| !r.items.is_empty()), "fresh cache still served");
    let d = core.details(MediaType::Movie, &id, None).await.unwrap();
    assert_eq!(d.details.name, "Signal Garden");
}

#[tokio::test]
async fn settings_round_trip_and_validation() {
    let (core, _) = core_with_fake().await;
    let mut s = core.settings().await.unwrap();
    s.subtitle_languages = vec!["ES".into()];
    let saved = core.set_settings(s).await.unwrap();
    assert_eq!(saved.subtitle_languages, vec!["es"]);
    assert_eq!(core.settings().await.unwrap().subtitle_languages, vec!["es"]);
    assert!(core.set_approved_hosts(vec!["bad host/".into()]).await.is_err());
    let ns = core.set_approved_hosts(vec!["nas.lan:8096".into(), "[::1]".into()]).await.unwrap();
    assert_eq!(ns.approved_hosts, vec!["nas.lan:8096", "[::1]"]);
}

#[tokio::test]
async fn a_connection_that_drops_mid_playback_is_retried_once_before_switching_source() {
    let addr = mock().await;
    let (core, fake) = core_with_fake().await;
    core.approve_host(&addr.to_string()).await.unwrap();
    core.install_provider(&format!("http://{addr}/stremio/manifest.json")).await.unwrap();
    let id = MediaId::new("nmock", "1").unwrap();
    let sv = core.streams(PlayableRef { media_type: MediaType::Movie, id, video_id: None }).await.unwrap();
    let first = sv.streams.iter().find(|s| s.stream.name.as_deref().unwrap_or("").contains("Redirect")).unwrap();
    core.play(&first.id, false).await.unwrap();
    let prepared = || fake.prepared.lock().unwrap().len();
    let url_of = |i: usize| fake.prepared.lock().unwrap()[i].url.clone();
    assert_eq!(prepared(), 1);

    // It plays for a while, then the player reports a failure: the same source is tried again, from just before where it stopped.
    fake.emit(PlayerEvent::StateChanged { state: PlaybackState::Playing });
    fake.emit(PlayerEvent::Position { position_ms: 40_000, duration_ms: 90_000 });
    fake.emit(PlayerEvent::StateChanged { state: PlaybackState::Failed });
    eventually(|| async { prepared() == 2 }).await;
    assert_eq!(url_of(1), url_of(0), "same source");
    assert_eq!(fake.prepared.lock().unwrap()[1].start_ms, Some(38_000));

    // It fails again without ever getting going: no second retry, a different source instead.
    fake.emit(PlayerEvent::StateChanged { state: PlaybackState::Failed });
    eventually(|| async { prepared() == 3 }).await;
    assert_ne!(url_of(2), url_of(0), "switched to another source");
}
