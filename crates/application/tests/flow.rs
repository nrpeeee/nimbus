//! End-to-end use cases against the mock provider, with a fake player.

mod common;

use common::*;
use nimbus_application::views::EpisodeOutcome;
use nimbus_application::{CastPlayback, ErrorCode};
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

    // 4. The player gets a loopback policy-proxy capability URL; cast_target keeps the redirect-resolved upstream URL.
    let redirect_id = sv.streams[redirect].id.clone();
    core.play(&redirect_id, false).await.unwrap();
    let src = fake.prepared.lock().unwrap().last().cloned().unwrap();
    assert!(src.url.starts_with("http://127.0.0.1:") && src.url.contains("/s/") && src.url.ends_with("/sample.mp4"), "{}", src.url);
    assert!(src.headers.is_empty(), "upstream headers stay inside the policy proxy");
    let cast = core.cast_target().unwrap();
    assert!(cast.url.contains("/media/1080/sample.mp4") && cast.url.contains("via=redirect"), "{}", cast.url);
    assert_eq!(src.start_ms, None);
    assert!(src.audio_languages.contains(&"eng".to_string()));

    // Stream headers are stripped from StreamsView IPC so secrets never leak to the webview,
    // while validated provider headers (like User-Agent) are still preserved internally for playback/casting.
    assert!(sv.streams.iter().all(|s| s.stream.headers.is_empty()), "StreamsView IPC must strip stream headers");
    let with_headers = sv.streams.iter().find(|s| s.stream.name.as_deref().unwrap_or("").contains("720p")).unwrap();
    core.play(&with_headers.id, true).await.unwrap();
    let cast_headers = core.cast_target().unwrap().headers;
    assert_eq!(cast_headers.len(), 1);
    assert!(cast_headers.contains_key("user-agent"), "{cast_headers:?}");
    // Restore playback of the redirect stream so the progress assertions below run unchanged.
    core.play(&redirect_id, false).await.unwrap();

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
    let top_src = fake.prepared.lock().unwrap().last().unwrap().clone();
    assert_eq!(top_src.start_ms, Some(40_000));
    assert_eq!(top_src.subtitles.len(), 3, "2 stream subs + 1 from the subtitles resource");
    for sub in &top_src.subtitles {
        assert!(
            sub.url.starts_with("http://127.0.0.1:") && sub.url.contains("/s/"),
            "external Media3 subtitles must be proxied via StreamProxy: {}",
            sub.url
        );
    }
    core.play(&top.id, true).await.unwrap();
    assert_eq!(fake.prepared.lock().unwrap().last().unwrap().start_ms, None);

    // Watching on a TV counts too, and only for the title it was cast from.
    let playback = core.cast_media().await.unwrap().playback;
    core.cast_progress(playback + 1, 80_000, 90_000, CastPlayback::Paused).await;
    core.cast_progress(playback, 50_000, 90_000, CastPlayback::Paused).await;
    assert_eq!(core.library().await.unwrap().continue_watching[0].progress.position_ms, 50_000);
    // A stream that breaks off halfway is not the end of the film.
    core.cast_progress(playback, 0, 0, CastPlayback::Finished).await;
    assert_eq!(core.library().await.unwrap().continue_watching.len(), 1);
    core.cast_progress(playback, 85_000, 90_000, CastPlayback::Paused).await;
    core.cast_progress(playback, 0, 0, CastPlayback::Finished).await;
    assert!(core.library().await.unwrap().continue_watching.is_empty());
    core.play(&top.id, true).await.unwrap();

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
async fn the_next_episode_keeps_the_binge_group_and_gives_way_to_a_stop() {
    let addr = mock().await;
    let (core, fake) = core_with_fake().await;
    core.approve_host(&addr.to_string()).await.unwrap();
    core.install_provider(&format!("http://{addr}/custom/v1/manifest")).await.unwrap();
    let id = MediaId::new("nmock", "101").unwrap();
    let videos = core.details(MediaType::Series, &id, None).await.unwrap().details.videos.clone();
    let first = PlayableRef { media_type: MediaType::Series, id: id.clone(), video_id: Some(videos[0].id.clone()) };
    let sources = core.streams(first).await.unwrap();
    core.play(&sources.streams[0].id, false).await.unwrap();

    core.prefetch_next_episode().await;
    let next = core.play_episode(None).await.unwrap();
    assert_eq!(next.outcome, EpisodeOutcome::Started);
    let playing = next.player.now_playing.unwrap();
    assert_eq!(playing.video_id.as_deref(), Some(videos[1].id.as_str()));
    assert_eq!(playing.binge_group.as_deref(), Some("mock-1080"));

    // The player is closed while the sources are being looked up: nothing starts afterwards.
    let prepared = fake.prepared.lock().unwrap().len();
    let (episode, stopped) = tokio::join!(core.play_episode(Some(videos[3].id.clone())), core.stop());
    stopped.unwrap();
    assert_eq!(episode.unwrap().outcome, EpisodeOutcome::Superseded);
    assert_eq!(fake.prepared.lock().unwrap().len(), prepared);
}

#[tokio::test]
async fn home_comes_in_the_saved_order_with_hidden_rows_marked() {
    let addr = mock().await;
    let (core, _) = core_with_fake().await;
    core.approve_host(&addr.to_string()).await.unwrap();
    core.install_provider(&format!("http://{addr}/custom/v1/manifest")).await.unwrap();
    let usual: Vec<String> = core.home().await.unwrap().rows.into_iter().map(|r| r.key).collect();
    assert!(usual.len() >= 2);

    let mut settings = core.settings().await.unwrap();
    let last = usual.last().unwrap().clone();
    settings.home_row_order = vec!["gone/movie/x".into(), last.clone()];
    settings.home_rows_hidden = vec![usual[0].clone()];
    core.set_settings(settings).await.unwrap();

    let rows = core.home().await.unwrap().rows;
    let mut expected = vec![last];
    expected.extend(usual[..usual.len() - 1].iter().cloned());
    assert_eq!(rows.iter().map(|r| r.key.clone()).collect::<Vec<_>>(), expected);
    assert!(rows.iter().all(|r| r.hidden == (r.key == usual[0])));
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
    let first_cast = core.cast_target().unwrap().url;
    let first_stream = core.player_view().now_playing.unwrap().stream_id;
    let prepared = || fake.prepared.lock().unwrap().len();
    let url_of = |i: usize| fake.prepared.lock().unwrap()[i].url.clone();
    assert_eq!(prepared(), 1);
    assert!(url_of(0).starts_with("http://127.0.0.1:") && url_of(0).contains("/s/"));

    // It plays for a while, then the player reports a failure: the same source is tried again, from just before where it stopped.
    fake.emit(PlayerEvent::StateChanged { state: PlaybackState::Playing });
    fake.emit(PlayerEvent::Position { position_ms: 40_000, duration_ms: 90_000 });
    fake.emit(PlayerEvent::StateChanged { state: PlaybackState::Failed });
    eventually(|| async { prepared() == 2 }).await;
    assert_eq!(core.cast_target().unwrap().url, first_cast, "same upstream source");
    assert_eq!(core.player_view().now_playing.unwrap().stream_id, first_stream, "same stream id");
    assert_ne!(url_of(1), url_of(0), "retry mints a fresh capability token");
    assert_eq!(fake.prepared.lock().unwrap()[1].start_ms, Some(38_000));

    // It fails again without ever getting going: no second retry, a different source instead.
    fake.emit(PlayerEvent::StateChanged { state: PlaybackState::Failed });
    eventually(|| async { prepared() == 3 }).await;
    assert_ne!(core.cast_target().unwrap().url, first_cast, "switched to another source");
    assert_ne!(core.player_view().now_playing.unwrap().stream_id, first_stream, "switched stream id");
}

/// A film that has been playing for a while, whose connection then drops. Returns the ids of the playing source and of
/// another one, with the retry pause under way.
async fn dropped_connection() -> (std::sync::Arc<nimbus_application::AppCore>, std::sync::Arc<FakePlayer>, String, String) {
    let addr = mock().await;
    let (core, fake) = core_with_fake().await;
    core.approve_host(&addr.to_string()).await.unwrap();
    core.install_provider(&format!("http://{addr}/stremio/manifest.json")).await.unwrap();
    let id = MediaId::new("nmock", "1").unwrap();
    let sv = core.streams(PlayableRef { media_type: MediaType::Movie, id, video_id: None }).await.unwrap();
    let playable: Vec<_> = sv.streams.iter().filter(|s| s.playable).map(|s| s.id.clone()).collect();
    core.play(&playable[0], false).await.unwrap();
    fake.emit(PlayerEvent::StateChanged { state: PlaybackState::Playing });
    fake.emit(PlayerEvent::Position { position_ms: 40_000, duration_ms: 90_000 });
    fake.emit(PlayerEvent::StateChanged { state: PlaybackState::Failed });
    // Well inside the 1.5 s pause before the retry.
    tokio::time::sleep(std::time::Duration::from_millis(400)).await;
    assert_eq!(fake.prepared.lock().unwrap().len(), 1, "the retry is still waiting");
    (core, fake, playable[0].clone(), playable[1].clone())
}

#[tokio::test]
async fn while_offline_nothing_is_tried_and_the_same_source_carries_on_afterwards() {
    let addr = mock().await;
    let (core, fake) = core_with_fake().await;
    core.approve_host(&addr.to_string()).await.unwrap();
    core.install_provider(&format!("http://{addr}/stremio/manifest.json")).await.unwrap();
    let id = MediaId::new("nmock", "1").unwrap();
    let sv = core.streams(PlayableRef { media_type: MediaType::Movie, id, video_id: None }).await.unwrap();
    let playing = sv.streams.iter().find(|s| s.playable).unwrap().id.clone();
    core.play(&playing, false).await.unwrap();
    fake.emit(PlayerEvent::StateChanged { state: PlaybackState::Playing });
    fake.emit(PlayerEvent::Position { position_ms: 40_000, duration_ms: 90_000 });
    core.network_changed(false);
    fake.emit(PlayerEvent::StateChanged { state: PlaybackState::Failed });
    tokio::time::sleep(std::time::Duration::from_millis(2_500)).await;
    assert_eq!(fake.prepared.lock().unwrap().len(), 1, "no retry and no switch without a network");

    core.network_changed(true);
    eventually_within(5, || async { fake.prepared.lock().unwrap().len() == 2 }).await;
    assert_eq!(core.player_view().now_playing.unwrap().stream_id, playing);
    assert_eq!(fake.prepared.lock().unwrap()[1].start_ms, Some(38_000));
}

#[tokio::test]
async fn a_video_stuck_after_changing_networks_connects_again() {
    let addr = mock().await;
    let (core, fake) = core_with_fake().await;
    core.approve_host(&addr.to_string()).await.unwrap();
    core.install_provider(&format!("http://{addr}/stremio/manifest.json")).await.unwrap();
    let id = MediaId::new("nmock", "1").unwrap();
    let sv = core.streams(PlayableRef { media_type: MediaType::Movie, id, video_id: None }).await.unwrap();
    let first = sv.streams.iter().find(|s| s.playable).unwrap().id.clone();
    core.play(&first, false).await.unwrap();
    fake.emit(PlayerEvent::StateChanged { state: PlaybackState::Playing });
    fake.emit(PlayerEvent::Position { position_ms: 40_000, duration_ms: 90_000 });
    eventually(|| async { core.player_view().now_playing.is_some() }).await;
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    core.network_changed(true);
    fake.emit(PlayerEvent::StateChanged { state: PlaybackState::Buffering });
    eventually_within(12, || async { fake.prepared.lock().unwrap().len() == 2 }).await;
    assert_eq!(core.player_view().now_playing.unwrap().stream_id, first, "the same source");
}

#[tokio::test]
async fn stop_during_the_retry_pause_keeps_the_film_from_starting_again() {
    let (core, fake, ..) = dropped_connection().await;
    core.stop().await.unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(2_000)).await;
    assert_eq!(fake.prepared.lock().unwrap().len(), 1, "nothing started after Stop");
    assert!(core.player_view().now_playing.is_none());
}

#[tokio::test]
async fn a_source_picked_during_the_retry_pause_is_not_replaced_by_the_failed_one() {
    let (core, fake, _, other) = dropped_connection().await;
    core.play(&other, false).await.unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(2_000)).await;
    assert_eq!(fake.prepared.lock().unwrap().len(), 2, "the failed source was not tried again");
    assert_eq!(core.player_view().now_playing.unwrap().stream_id, other);
}

#[tokio::test]
async fn what_keeps_playing_after_a_choice_that_failed_is_still_recovered() {
    let addr = mock().await;
    let (core, fake) = core_with_fake().await;
    core.approve_host(&addr.to_string()).await.unwrap();
    core.install_provider(&format!("http://{addr}/stremio/manifest.json")).await.unwrap();
    let id = MediaId::new("nmock", "1").unwrap();
    let sv = core.streams(PlayableRef { media_type: MediaType::Movie, id, video_id: None }).await.unwrap();
    core.play(&sv.streams.iter().find(|s| s.playable).unwrap().id, false).await.unwrap();
    assert!(core.play("no-such-source", false).await.is_err());
    fake.emit(PlayerEvent::StateChanged { state: PlaybackState::Playing });
    fake.emit(PlayerEvent::Position { position_ms: 40_000, duration_ms: 90_000 });
    fake.emit(PlayerEvent::StateChanged { state: PlaybackState::Failed });
    eventually_within(5, || async { fake.prepared.lock().unwrap().len() == 2 }).await;
}

#[tokio::test]
async fn two_plays_at_once_start_one_player_and_the_newer_choice_wins() {
    let addr = mock().await;
    let (core, fake) = core_with_fake().await;
    core.approve_host(&addr.to_string()).await.unwrap();
    core.install_provider(&format!("http://{addr}/stremio/manifest.json")).await.unwrap();
    let home = core.home().await.unwrap();
    let movie = home.rows[0].items.iter().find(|m| m.name == "Signal Garden").unwrap().clone();
    let target = PlayableRef { media_type: MediaType::Movie, id: movie.id.clone(), video_id: None };
    let sv = core.streams(target).await.unwrap();
    let playable: Vec<_> = sv.streams.iter().filter(|s| s.playable).collect();
    assert!(playable.len() >= 2, "the mock offers several playable sources");
    let (first, second) = (playable[0].id.clone(), playable[1].id.clone());

    // Clicked one after the other, the first still starting (its link check) when the second comes in.
    let (a, b) = tokio::join!(core.play(&first, false), core.play(&second, false));
    a.unwrap();
    b.unwrap();

    let prepared = fake.prepared.lock().unwrap().clone();
    assert_eq!(prepared.len(), 1, "only one player was started, not one per click");
    assert_eq!(core.player_view().now_playing.unwrap().stream_id, second, "the later choice is the one playing");
}

#[tokio::test]
async fn stop_while_a_source_is_starting_keeps_it_from_playing() {
    let addr = mock().await;
    let (core, fake) = core_with_fake().await;
    core.approve_host(&addr.to_string()).await.unwrap();
    core.install_provider(&format!("http://{addr}/stremio/manifest.json")).await.unwrap();
    let home = core.home().await.unwrap();
    let movie = home.rows[0].items.iter().find(|m| m.name == "Signal Garden").unwrap().clone();
    let target = PlayableRef { media_type: MediaType::Movie, id: movie.id.clone(), video_id: None };
    let sv = core.streams(target).await.unwrap();
    let id = sv.streams.iter().find(|s| s.playable).unwrap().id.clone();

    let (played, stopped) = tokio::join!(core.play(&id, false), async {
        tokio::task::yield_now().await; // let the play reach its link check first
        core.stop().await
    });
    played.unwrap();
    stopped.unwrap();
    assert!(fake.prepared.lock().unwrap().is_empty(), "nothing started after Stop");
    assert!(core.player_view().now_playing.is_none());
}

/// A core with the mock add-on, a source of it that plays, and the address of a server that accepts connections and
/// never answers.
async fn with_a_hanging_server() -> (
    std::sync::Arc<nimbus_application::AppCore>,
    std::sync::Arc<FakePlayer>,
    Vec<nimbus_stream_resolver::RankedStream>,
    tokio::net::TcpListener,
) {
    let addr = mock().await;
    let (core, fake) = core_with_fake().await;
    let hanging = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    core.set_torrent_backend(std::sync::Arc::new(NoPeers::default())); // before the lookup, which leaves torrents out without one
    core.set_approved_hosts(vec![addr.to_string(), hanging.local_addr().unwrap().to_string()]).await.unwrap();
    core.install_provider(&format!("http://{addr}/stremio/manifest.json")).await.unwrap();
    let id = MediaId::new("nmock", "1").unwrap();
    let sv = core.streams(PlayableRef { media_type: MediaType::Movie, id, video_id: None }).await.unwrap();
    (core, fake, sv.streams.iter().filter(|s| s.playable).cloned().collect(), hanging)
}

fn is_torrent(s: &nimbus_stream_resolver::RankedStream) -> bool {
    matches!(s.stream.source, nimbus_domain::StreamSource::Torrent { .. })
}

const SOON: std::time::Duration = std::time::Duration::from_secs(5);

#[tokio::test]
async fn a_newer_choice_does_not_wait_for_a_dead_link_to_time_out() {
    let (core, fake, mut good, hanging) = with_a_hanging_server().await;
    good.retain(|s| !is_torrent(s));
    let dead = format!("http://{}/a.mp4", hanging.local_addr().unwrap());
    let c = core.clone();
    let stuck = tokio::spawn(async move { c.play_direct(&dead).await });
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    assert!(!stuck.is_finished());

    tokio::time::timeout(SOON, core.play(&good[0].id, false)).await.expect("starts at once").unwrap();
    tokio::time::timeout(SOON, stuck).await.expect("the older request gives way").unwrap().unwrap();
    assert_eq!(fake.prepared.lock().unwrap().len(), 1);
    assert_eq!(core.player_view().now_playing.unwrap().stream_id, good[0].id);
}

/// Never finds any peers, until told to give up.
#[derive(Default)]
struct NoPeers {
    cancelled: tokio::sync::Notify,
    closed: std::sync::atomic::AtomicBool,
}

impl nimbus_application::TorrentBackend for NoPeers {
    fn open<'a>(
        &'a self,
        _: nimbus_application::TorrentRequest,
    ) -> futures::future::BoxFuture<'a, Result<nimbus_application::TorrentStream, String>> {
        Box::pin(async {
            self.cancelled.notified().await;
            Err("called off".into())
        })
    }
    fn cancel_open(&self) {
        self.cancelled.notify_one();
    }
    fn close<'a>(&'a self) -> futures::future::BoxFuture<'a, ()> {
        self.closed.store(true, std::sync::atomic::Ordering::SeqCst);
        Box::pin(async {})
    }
}

#[tokio::test]
async fn a_newer_choice_does_not_wait_for_a_torrent_without_peers() {
    let (core, fake, good, _hanging) = with_a_hanging_server().await;
    let torrent = good.iter().find(|s| is_torrent(s)).unwrap().id.clone();
    let direct = good.iter().find(|s| !is_torrent(s)).unwrap().id.clone();
    let c = core.clone();
    let stuck = tokio::spawn(async move { c.play(&torrent, false).await });
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    assert!(!stuck.is_finished());

    tokio::time::timeout(SOON, core.play(&direct, false)).await.expect("starts at once").unwrap();
    tokio::time::timeout(SOON, stuck).await.expect("the older request gives way").unwrap().expect("quietly, not with an error");
    assert_eq!(fake.prepared.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn stop_while_the_player_is_opening_a_source_leaves_nothing_playing() {
    let (core, fake, good, _hanging) = with_a_hanging_server().await;
    fake.prepare_ms.store(600, std::sync::atomic::Ordering::SeqCst);
    let (c, id) = (core.clone(), good.iter().find(|s| !is_torrent(s)).unwrap().id.clone());
    let starting = tokio::spawn(async move { c.play(&id, false).await });
    eventually(|| async { core.player_view().now_playing.is_some() }).await;
    core.stop().await.unwrap();
    starting.await.unwrap().unwrap();
    assert_eq!(fake.prepared.lock().unwrap().len(), 1, "the player did get the source, after Stop");
    let view = core.player_view();
    assert!(view.now_playing.is_none());
    assert_eq!(view.snapshot.state, PlaybackState::Idle, "and was stopped again");
}

#[tokio::test]
async fn stop_cleans_up_even_when_the_player_reports_an_error() {
    let (core, fake, good, _hanging) = with_a_hanging_server().await;
    let torrents = std::sync::Arc::new(NoPeers::default());
    core.set_torrent_backend(torrents.clone());
    core.play(&good.iter().find(|s| !is_torrent(s)).unwrap().id, false).await.unwrap();
    torrents.closed.store(false, std::sync::atomic::Ordering::SeqCst);
    fake.stop_fails.store(true, std::sync::atomic::Ordering::SeqCst);
    assert!(core.stop().await.is_err(), "the error is still reported");
    assert!(core.player_view().now_playing.is_none());
    assert!(torrents.closed.load(std::sync::atomic::Ordering::SeqCst), "torrents are closed too");
}

#[tokio::test]
async fn late_events_from_the_previous_title_do_not_touch_the_next_one() {
    let addr = mock().await;
    let (core, fake) = core_with_fake().await;
    core.approve_host(&addr.to_string()).await.unwrap();
    core.install_provider(&format!("http://{addr}/stremio/manifest.json")).await.unwrap();
    let source_of = async |id: &str| {
        let id = MediaId::new("nmock", id).unwrap();
        let sv = core.streams(PlayableRef { media_type: MediaType::Movie, id, video_id: None }).await.unwrap();
        sv.streams.iter().find(|s| s.playable).unwrap().id.clone()
    };
    let (first, second) = (source_of("1").await, source_of("2").await);
    core.play(&first, false).await.unwrap();
    let old = fake.prepared.lock().unwrap()[0].session;
    core.play(&second, false).await.unwrap();

    // The first film's last words arrive after the second one started.
    fake.emit_about(old, PlayerEvent::Position { position_ms: 89_000, duration_ms: 90_000 });
    fake.emit_about(old, PlayerEvent::StateChanged { state: PlaybackState::Ended });
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    let np = core.player_view().now_playing.expect("still playing");
    assert_eq!(np.stream_id, second);
    assert!(core.library().await.unwrap().history.is_empty(), "nothing was saved for a film that has only just started");

    // Its own events count.
    fake.emit(PlayerEvent::Position { position_ms: 30_000, duration_ms: 90_000 });
    fake.emit(PlayerEvent::StateChanged { state: PlaybackState::Ended });
    eventually(|| async { core.player_view().now_playing.is_none() }).await;
    eventually(|| async { core.library().await.unwrap().history.len() == 1 }).await;
}

/// A film with subtitles in several languages, for a player that takes them while playing.
async fn film_with_subtitles() -> (std::sync::Arc<nimbus_application::AppCore>, std::sync::Arc<FakePlayer>, String) {
    let (core, fake, sources, _hanging) = with_a_hanging_server().await;
    fake.subtitles_later.store(true, std::sync::atomic::Ordering::SeqCst);
    let id = sources.iter().find(|s| s.stream.subtitles.len() == 2 && !is_torrent(s)).unwrap().id.clone();
    let mut settings = core.settings().await.unwrap();
    settings.subtitle_languages = vec!["es".into(), "en".into()];
    core.set_settings(settings).await.unwrap();
    (core, fake, id)
}

#[tokio::test]
async fn subtitles_follow_as_files_with_the_preferred_language_first() {
    let (core, fake, id) = film_with_subtitles().await;
    core.play(&id, false).await.unwrap();
    let source = fake.prepared.lock().unwrap()[0].clone();
    assert!(source.subtitles.is_empty(), "the video didn't wait for them");
    eventually_within(5, || async { fake.subtitles.lock().unwrap().len() == 3 }).await;
    let subs = fake.subtitles.lock().unwrap().clone();
    let order: Vec<_> = subs.iter().map(|s| (s.lang.as_str(), s.select)).collect();
    assert_eq!(order, [("spa", true), ("eng", true), ("fre", false)]);
    assert!(subs.iter().all(|s| s.session == source.session));
    assert!(std::fs::read_to_string(&subs[0].path).unwrap().starts_with("WEBVTT"));
}

/// An add-on with one film that needs a login, and two subtitles: Spanish, which only arrives once `release` is
/// notified, and English. Keeps the head of every request it got.
async fn addon_with_a_slow_subtitle(
    release: std::sync::Arc<tokio::sync::Notify>,
) -> (String, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let heads = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let (b, h) = (base.clone(), heads.clone());
    tokio::spawn(async move {
        while let Ok((mut sock, _)) = listener.accept().await {
            let (base, heads, release) = (b.clone(), h.clone(), release.clone());
            tokio::spawn(async move {
                let mut buf = vec![0u8; 8192];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let head = String::from_utf8_lossy(&buf[..n]).to_lowercase();
                let path = head.split(' ').nth(1).unwrap_or_default().to_owned();
                heads.lock().unwrap().push(head);
                let body = if path.starts_with("/manifest.json") {
                    r#"{"id":"slow","name":"Slow","version":"1.0.0","resources":["meta","stream"],"types":["movie"],"idPrefixes":["nmock"],"catalogs":[]}"#.to_owned()
                } else if path.starts_with("/meta/") {
                    r#"{"meta":{"id":"nmock:1","type":"movie","name":"Film"}}"#.to_owned()
                } else if path.starts_with("/stream/") {
                    format!(
                        r#"{{"streams":[{{"url":"{base}/film.mp4","name":"Film","behaviorHints":{{"notWebReady":true,"proxyHeaders":{{"request":{{"Authorization":"Bearer secret"}}}}}},
                        "subtitles":[{{"id":"es","url":"{base}/es.srt","lang":"spa"}},{{"id":"en","url":"{base}/en.srt","lang":"eng"}}]}}]}}"#
                    )
                } else {
                    if path == "/es.srt" {
                        release.notified().await;
                    }
                    "1\n00:00:01,000 --> 00:00:02,000\nHi\n".to_owned()
                };
                let answer = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = sock.write_all(answer.as_bytes()).await;
            });
        }
    });
    (base, heads)
}

#[tokio::test]
async fn a_dead_subtitle_host_holds_nothing_up_gets_no_login_and_cannot_undo_the_users_choice() {
    let release = std::sync::Arc::new(tokio::sync::Notify::new());
    let (base, heads) = addon_with_a_slow_subtitle(release.clone()).await;
    let (core, fake) = core_with_fake().await;
    fake.subtitles_later.store(true, std::sync::atomic::Ordering::SeqCst);
    core.approve_host(base.trim_start_matches("http://")).await.unwrap();
    core.install_provider(&format!("{base}/manifest.json")).await.unwrap();
    let mut settings = core.settings().await.unwrap();
    settings.subtitle_languages = vec!["es".into(), "en".into()];
    core.set_settings(settings).await.unwrap();
    let id = MediaId::new("nmock", "1").unwrap();
    let sv = core.streams(PlayableRef { media_type: MediaType::Movie, id, video_id: None }).await.unwrap();

    tokio::time::timeout(SOON, core.play(&sv.streams[0].id, false)).await.expect("doesn't wait for the subtitle").unwrap();
    assert_eq!(fake.prepared.lock().unwrap().len(), 1);
    core.select_subtitle_track(None).unwrap(); // the user wants none
    release.notify_one();
    eventually_within(5, || async { fake.subtitles.lock().unwrap().len() == 2 }).await;
    assert!(fake.subtitles.lock().unwrap().iter().all(|s| !s.select), "added to the list, but not turned on");

    let heads = heads.lock().unwrap();
    let asked = |path: &str| heads.iter().filter(|h| h.starts_with(&format!("get {path} "))).cloned().collect::<Vec<_>>();
    assert!(asked("/film.mp4").iter().any(|h| h.contains("authorization: bearer secret")), "the video gets its login");
    assert!(asked("/es.srt").iter().chain(&asked("/en.srt")).all(|h| !h.contains("authorization")), "the subtitles don't");
}

#[tokio::test]
async fn player_events_are_handled_while_a_retry_is_under_way() {
    let (core, fake, ..) = dropped_connection().await;
    // The retry is in its pause. What the player says meanwhile reaches the screen, and progress is saved.
    let mut events = core.subscribe();
    fake.emit(PlayerEvent::Position { position_ms: 41_000, duration_ms: 90_000 });
    let seen = tokio::time::timeout(std::time::Duration::from_millis(500), async {
        loop {
            if let nimbus_application::AppEvent::Player { event: PlayerEvent::Position { position_ms: 41_000, .. } } =
                events.recv().await.unwrap()
            {
                break;
            }
        }
    });
    seen.await.expect("not held up by the retry");
    assert_eq!(fake.prepared.lock().unwrap().len(), 1, "the retry is still waiting");
}

/// Records what it was asked to open, and pretends to stream it.
#[derive(Default)]
struct RecordingTorrents {
    opened: std::sync::Mutex<Vec<nimbus_application::TorrentRequest>>,
}

impl nimbus_application::TorrentBackend for RecordingTorrents {
    fn open<'a>(
        &'a self,
        request: nimbus_application::TorrentRequest,
    ) -> futures::future::BoxFuture<'a, Result<nimbus_application::TorrentStream, String>> {
        self.opened.lock().unwrap().push(request);
        Box::pin(async { Ok(nimbus_application::TorrentStream { url: "http://127.0.0.1:9/t/x/video.mkv".into(), title: None }) })
    }
    fn close<'a>(&'a self) -> futures::future::BoxFuture<'a, ()> {
        Box::pin(async {})
    }
}

#[tokio::test]
async fn torrent_trackers_inside_the_network_never_reach_the_engine() {
    let addr = mock().await;
    let (core, _) = core_with_fake().await;
    let engine = std::sync::Arc::new(RecordingTorrents::default());
    core.set_torrent_backend(engine.clone());
    core.approve_host(&addr.to_string()).await.unwrap();
    core.install_provider(&format!("http://{addr}/stremio/manifest.json")).await.unwrap();
    let home = core.home().await.unwrap();
    let movie = home.rows[0].items.iter().find(|m| m.name == "Signal Garden").unwrap().clone();
    let sv = core.streams(PlayableRef { media_type: MediaType::Movie, id: movie.id.clone(), video_id: None }).await.unwrap();
    let torrent = sv.streams.iter().find(|s| s.stream.name.as_deref().unwrap_or("").contains("Torrent")).unwrap();
    assert!(torrent.playable, "playable with an engine and torrents on");

    core.play(&torrent.id, false).await.unwrap();
    let opened = engine.opened.lock().unwrap().clone();
    assert_eq!(opened.len(), 1);
    assert_eq!(opened[0].trackers, vec!["udp://93.184.216.34:1337/announce"], "only the public tracker");
}

#[tokio::test]
async fn a_source_list_still_on_screen_keeps_working_after_many_other_lookups() {
    let addr = mock().await;
    let (core, fake) = core_with_fake().await;
    core.approve_host(&addr.to_string()).await.unwrap();
    core.install_provider(&format!("http://{addr}/stremio/manifest.json")).await.unwrap();
    let series = MediaId::new("nmock", "101").unwrap();
    let episode =
        |s: u32, e: u32| PlayableRef { media_type: MediaType::Series, id: series.clone(), video_id: Some(format!("nmock:101:{s}:{e}")) };

    // Browse a lot of episodes: just short of the number of sources kept in memory...
    let mut seen = std::collections::HashSet::new();
    let (first, second) = (core.streams(episode(1, 1)).await.unwrap(), core.streams(episode(1, 2)).await.unwrap());
    assert_ne!(first.streams[0].id, second.streams[0].id, "every episode has sources of its own");
    seen.extend(first.streams.iter().chain(&second.streams).map(|s| s.id.clone()));
    let mut e = 3;
    while seen.len() + first.streams.len() <= 1_000 {
        seen.extend(core.streams(episode(1, e)).await.unwrap().streams.into_iter().map(|s| s.id));
        e += 1;
    }
    // ...then open one episode's sources, and keep browsing while that list stays open.
    let open = core.streams(episode(9, 1)).await.unwrap();
    seen.extend(open.streams.iter().map(|s| s.id.clone()));
    for e in 1..=40 {
        seen.extend(core.streams(episode(2, e)).await.unwrap().streams.into_iter().map(|s| s.id));
    }
    assert!(seen.len() > 1_100, "well past the limit, so some sources were forgotten ({} distinct)", seen.len());

    // A source from the open list still plays (before, the whole map was emptied when full, taking this list with it).
    let pick = open.streams.iter().find(|s| s.playable).unwrap();
    core.play(&pick.id, false).await.unwrap();
    assert_eq!(fake.prepared.lock().unwrap().len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn profile_edits_at_the_same_time_all_survive() {
    let (core, _fake) = core_with_fake().await;
    let mut ids = vec![];
    for n in 0..4 {
        ids.push(core.create_profile(&format!("P{n}"), None, None).await.unwrap().id);
    }
    for round in 0..40 {
        let ask = round % 2 == 0;
        let mut edits = tokio::task::JoinSet::new();
        for (n, id) in ids.iter().cloned().enumerate() {
            let core = core.clone();
            edits.spawn(async move { core.update_profile(&id, Some(format!("P{n} v{round}")), None).await.map(|_| ()) });
        }
        let c = core.clone();
        edits.spawn(async move { c.set_ask_at_launch(ask).await.map(|_| ()) });
        while let Some(done) = edits.join_next().await {
            done.unwrap().unwrap();
        }
        let view = core.profiles_view();
        let names: Vec<_> = view.profiles.iter().filter(|p| !p.is_default).map(|p| p.name.clone()).collect();
        assert_eq!(names, (0..4).map(|n| format!("P{n} v{round}")).collect::<Vec<_>>());
        assert_eq!(view.ask_at_launch, ask);
    }
    for id in ids {
        core.delete_profile(&id, None).await.unwrap();
    }
}

#[tokio::test]
async fn quick_skips_add_up_before_the_player_catches_up() {
    let (core, fake, good, _hanging) = with_a_hanging_server().await;
    core.play(&good.iter().find(|s| !is_torrent(s)).unwrap().id, false).await.unwrap();
    let at = |position_ms| {
        let mut s = fake.snap.lock().unwrap();
        s.position_ms = position_ms;
        s.duration_ms = 100_000;
    };
    let headed = || core.player_view().snapshot.position_ms;
    at(20_000);
    core.seek_by(10_000).unwrap();
    // The player still reports the old place.
    at(20_000);
    core.seek_by(10_000).unwrap();
    assert_eq!(headed(), 40_000);
    // It has arrived and played on: count from where it is.
    at(41_000);
    core.seek_by(-10_000).unwrap();
    assert_eq!(headed(), 31_000);
    // Never past the ends.
    core.seek_by(500_000).unwrap();
    assert_eq!(headed(), 99_000);
    core.seek_by(-500_000).unwrap();
    assert_eq!(headed(), 0);
}

#[tokio::test]
async fn a_checkpoint_while_playing_does_not_make_every_screen_reload() {
    use nimbus_application::AppEvent;
    let (core, fake, good, _hanging) = with_a_hanging_server().await;
    core.play(&good.iter().find(|s| !is_torrent(s)).unwrap().id, false).await.unwrap();
    let mut events = core.subscribe();
    let mut next_save = async || loop {
        let e = tokio::time::timeout(SOON, events.recv()).await.expect("saved").unwrap();
        if matches!(e, AppEvent::LibraryChanged | AppEvent::ProgressChanged) {
            return e;
        }
    };
    fake.emit(PlayerEvent::Position { position_ms: 20_000, duration_ms: 90_000 });
    assert!(matches!(next_save().await, AppEvent::ProgressChanged));
    fake.emit(PlayerEvent::StateChanged { state: PlaybackState::Paused });
    assert!(matches!(next_save().await, AppEvent::LibraryChanged));
}

#[derive(Default)]
struct ScriptedTorrents {
    fail_open: std::sync::atomic::AtomicBool,
    free_bytes: std::sync::Mutex<Option<u64>>,
    swarm: std::sync::Mutex<Option<nimbus_application::SwarmStats>>,
    last_open_timeout: std::sync::Mutex<Option<std::time::Duration>>,
    closed_count: std::sync::atomic::AtomicUsize,
}

impl nimbus_application::TorrentBackend for ScriptedTorrents {
    fn open<'a>(
        &'a self,
        request: nimbus_application::TorrentRequest,
    ) -> futures::future::BoxFuture<'a, Result<nimbus_application::TorrentStream, String>> {
        *self.last_open_timeout.lock().unwrap() = request.open_timeout;
        if self.fail_open.load(std::sync::atomic::Ordering::SeqCst) {
            Box::pin(async { Err("Couldn't find any peers for this torrent".to_owned()) })
        } else {
            Box::pin(async { Ok(nimbus_application::TorrentStream { url: "http://127.0.0.1:9/t/x/video.mkv".into(), title: None }) })
        }
    }
    fn free_disk_bytes(&self) -> Option<u64> {
        *self.free_bytes.lock().unwrap()
    }
    fn swarm_stats(&self) -> Option<nimbus_application::SwarmStats> {
        *self.swarm.lock().unwrap()
    }
    fn close<'a>(&'a self) -> futures::future::BoxFuture<'a, ()> {
        self.closed_count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Box::pin(async {})
    }
}

#[tokio::test]
async fn startup_falls_back_from_a_dead_torrent_to_an_http_source_with_a_short_timeout() {
    let addr = mock().await;
    let (core, fake) = core_with_fake().await;
    let backend = std::sync::Arc::new(ScriptedTorrents::default());
    backend.fail_open.store(true, std::sync::atomic::Ordering::SeqCst);
    core.set_torrent_backend(backend.clone());
    core.approve_host(&addr.to_string()).await.unwrap();
    core.install_provider(&format!("http://{addr}/stremio/manifest.json")).await.unwrap();

    let id = MediaId::new("nmock", "1").unwrap();
    let sv = core.streams(PlayableRef { media_type: MediaType::Movie, id, video_id: None }).await.unwrap();
    let torrent = sv.streams.iter().find(|s| is_torrent(s)).unwrap();
    assert!(torrent.playable);

    let mut events = core.subscribe();
    let view = core.play(&torrent.id, false).await.unwrap();
    assert_eq!(backend.last_open_timeout.lock().unwrap().map(|d| d.as_secs()), Some(15));
    assert_ne!(view.now_playing.unwrap().stream_id, torrent.id, "fell back to a working HTTP source");
    assert!(!fake.prepared.lock().unwrap()[0].url.starts_with("http://127.0.0.1:9/"));
    let noticed = tokio::time::timeout(SOON, async {
        loop {
            if let nimbus_application::AppEvent::Notice { message } = events.recv().await.unwrap() {
                return message;
            }
        }
    })
    .await
    .expect("notice emitted");
    assert!(noticed.contains("switched to another"), "{noticed}");
}

#[tokio::test]
async fn mid_playback_torrent_failure_switches_to_another_source_and_closes_when_auto_switch_is_off() {
    let addr = mock().await;
    let (core, fake) = core_with_fake().await;
    let backend = std::sync::Arc::new(ScriptedTorrents::default());
    core.set_torrent_backend(backend.clone());
    core.approve_host(&addr.to_string()).await.unwrap();
    core.install_provider(&format!("http://{addr}/stremio/manifest.json")).await.unwrap();

    let id = MediaId::new("nmock", "1").unwrap();
    let sv = core.streams(PlayableRef { media_type: MediaType::Movie, id, video_id: None }).await.unwrap();
    let torrent = sv.streams.iter().find(|s| is_torrent(s)).unwrap();
    core.play(&torrent.id, false).await.unwrap();
    // Pretend it played, then failed twice: the first retries the same torrent, the second switches to HTTP.
    fake.emit(PlayerEvent::StateChanged { state: PlaybackState::Playing });
    fake.emit(PlayerEvent::Position { position_ms: 40_000, duration_ms: 90_000 });
    fake.emit(PlayerEvent::StateChanged { state: PlaybackState::Failed });
    eventually_within(5, || async { fake.prepared.lock().unwrap().len() == 2 }).await;
    assert_eq!(fake.prepared.lock().unwrap()[1].start_ms, Some(38_000));

    fake.emit(PlayerEvent::StateChanged { state: PlaybackState::Failed });
    eventually_within(5, || async { fake.prepared.lock().unwrap().len() == 3 }).await;
    assert_ne!(core.player_view().now_playing.unwrap().stream_id, torrent.id);
    assert_eq!(fake.prepared.lock().unwrap()[2].start_ms, Some(36_000));

    // With auto_switch_source disabled, a failed torrent is still cleaned up via close().
    let mut settings = core.settings().await.unwrap();
    settings.auto_switch_source = false;
    core.set_settings(settings).await.unwrap();
    core.play(&torrent.id, false).await.unwrap();
    let before_close = backend.closed_count.load(std::sync::atomic::Ordering::SeqCst);
    fake.emit(PlayerEvent::StateChanged { state: PlaybackState::Failed });
    eventually_within(5, || async { backend.closed_count.load(std::sync::atomic::Ordering::SeqCst) > before_close }).await;
}

#[tokio::test]
async fn preflight_disk_space_and_live_swarm_stats_are_exposed_to_clients() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        while let Ok((mut sock, _)) = listener.accept().await {
            tokio::spawn(async move {
                let mut buf = vec![0u8; 4096];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let head = String::from_utf8_lossy(&buf[..n]);
                let path = head.split(' ').nth(1).unwrap_or_default();
                let body = if path.starts_with("/manifest.json") {
                    r#"{"id":"disktest","name":"DiskTest","version":"1.0.0","resources":["meta","stream"],"types":["movie"],"idPrefixes":["nmock"],"catalogs":[]}"#.to_owned()
                } else if path.starts_with("/meta/") {
                    r#"{"meta":{"id":"nmock:1","type":"movie","name":"Film"}}"#.to_owned()
                } else {
                    r#"{"streams":[
                        {"infoHash":"1111111111111111111111111111111111111111","name":"Huge\n1080p","description":"Film.1080p 10.0 GB 👤 80"},
                        {"infoHash":"2222222222222222222222222222222222222222","name":"Small\n1080p","description":"Film.1080p 0.5 GB 👤 50"}
                    ]}"#.to_owned()
                };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
            });
        }
    });

    let (core, _) = core_with_fake().await;
    let backend = std::sync::Arc::new(ScriptedTorrents::default());
    *backend.free_bytes.lock().unwrap() = Some(2u64 << 30);
    *backend.swarm.lock().unwrap() =
        Some(nimbus_application::SwarmStats { connected_peers: 18, seen_peers: 64, download_bytes_per_sec: 4_500_000 });
    core.set_torrent_backend(backend);
    core.approve_host(base.trim_start_matches("http://")).await.unwrap();
    core.install_provider(&format!("{base}/manifest.json")).await.unwrap();

    // Auto mode (default): bounded ring storage keeps the 10 GB torrent playable with 2 GB free.
    let sv_auto =
        core.streams(PlayableRef { media_type: MediaType::Movie, id: MediaId::new("nmock", "1").unwrap(), video_id: None }).await.unwrap();
    let huge_auto = sv_auto.streams.iter().find(|s| s.stream.name.as_deref().unwrap_or("").contains("Huge")).unwrap();
    assert!(huge_auto.playable, "Auto bounded ring storage keeps 10 GB torrent playable on 2 GB free");

    // Full-file mode (Some(0)): 10 GB torrent with 2 GB free must be marked unplayable.
    let mut s = core.settings().await.unwrap();
    s.torrent_cache_budget_mb = Some(0);
    core.set_settings(s).await.unwrap();
    let sv =
        core.streams(PlayableRef { media_type: MediaType::Movie, id: MediaId::new("nmock", "1").unwrap(), video_id: None }).await.unwrap();
    let huge = sv.streams.iter().find(|s| s.stream.name.as_deref().unwrap_or("").contains("Huge")).unwrap();
    let small = sv.streams.iter().find(|s| s.stream.name.as_deref().unwrap_or("").contains("Small")).unwrap();
    assert!(!huge.playable, "10 GB torrent with 2 GB free must be marked unplayable in Full file mode");
    assert!(huge.unsupported_reason.as_deref().unwrap_or("").contains("10.0 GB"));
    assert!(small.playable);

    let mut events = core.subscribe();
    core.play(&small.id, false).await.unwrap();
    let pv = core.player_view();
    assert_eq!(pv.snapshot.swarm_peers, Some(18));
    assert_eq!(pv.snapshot.swarm_seen_peers, Some(64));
    assert_eq!(pv.snapshot.net_bytes_per_sec, 4_500_000);

    let swarm_ev = tokio::time::timeout(std::time::Duration::from_secs(3), async {
        loop {
            if let nimbus_application::AppEvent::Player { event: PlayerEvent::SwarmStats { connected_peers, seen_peers, bytes_per_sec } } =
                events.recv().await.unwrap()
            {
                return (connected_peers, seen_peers, bytes_per_sec);
            }
        }
    })
    .await
    .expect("swarmStats emitted on tick");
    assert_eq!(swarm_ev, (18, 64, 4_500_000));
}

fn track(id: i64, kind: nimbus_playback::TrackKind) -> nimbus_playback::Track {
    nimbus_playback::Track { id, kind, title: None, lang: None, codec: None, selected: true, external: false, source: None }
}

/// A film that has started playing on its first playable source.
async fn film_playing() -> (std::sync::Arc<nimbus_application::AppCore>, std::sync::Arc<FakePlayer>) {
    let addr = mock().await;
    let (core, fake) = core_with_fake().await;
    core.approve_host(&addr.to_string()).await.unwrap();
    core.install_provider(&format!("http://{addr}/stremio/manifest.json")).await.unwrap();
    let id = MediaId::new("nmock", "1").unwrap();
    let sv = core.streams(PlayableRef { media_type: MediaType::Movie, id, video_id: None }).await.unwrap();
    let first = sv.streams.iter().find(|s| s.playable && !is_torrent(s)).unwrap().id.clone();
    core.play(&first, false).await.unwrap();
    fake.emit(PlayerEvent::StateChanged { state: PlaybackState::Playing });
    fake.emit(PlayerEvent::Position { position_ms: 20_000, duration_ms: 90_000 });
    (core, fake)
}

#[tokio::test]
async fn a_picture_with_no_audio_track_switches_to_the_next_source_after_three_seconds() {
    use nimbus_playback::TrackKind::{Audio, Video};
    let (core, fake) = film_playing().await;
    let first_url = fake.prepared.lock().unwrap()[0].url.clone();
    let mut events = core.subscribe();
    fake.emit(PlayerEvent::TracksChanged { tracks: vec![track(1, Video)] });
    tokio::time::sleep(std::time::Duration::from_millis(1_200)).await;
    assert_eq!(fake.prepared.lock().unwrap().len(), 1, "not before it has played for a few seconds");
    eventually_within(8, || async { fake.prepared.lock().unwrap().len() == 2 }).await;
    assert_ne!(fake.prepared.lock().unwrap()[1].url, first_url, "another source, not a retry of the silent one");
    assert_eq!(fake.prepared.lock().unwrap()[1].start_ms, Some(18_000), "from where it was");
    let message = tokio::time::timeout(SOON, async {
        loop {
            if let nimbus_application::AppEvent::Notice { message } = events.recv().await.unwrap() {
                return message;
            }
        }
    })
    .await
    .expect("notice emitted");
    assert!(message.contains("has no audio track"), "{message}");

    // The replacement has sound, so it is left alone.
    fake.emit(PlayerEvent::StateChanged { state: PlaybackState::Playing });
    fake.emit(PlayerEvent::TracksChanged { tracks: vec![track(1, Video), track(2, Audio)] });
    tokio::time::sleep(std::time::Duration::from_millis(4_500)).await;
    assert_eq!(fake.prepared.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn a_late_audio_track_or_a_muted_player_keeps_the_source() {
    use nimbus_playback::TrackKind::{Audio, Video};
    let (core, fake) = film_playing().await;
    let _ = &core;
    // The audio track turns up a moment after the picture's: nothing to do.
    fake.emit(PlayerEvent::TracksChanged { tracks: vec![track(1, Video)] });
    tokio::time::sleep(std::time::Duration::from_millis(1_500)).await;
    fake.emit(PlayerEvent::TracksChanged { tracks: vec![track(1, Video), track(2, Audio)] });
    tokio::time::sleep(std::time::Duration::from_millis(3_500)).await;
    assert_eq!(fake.prepared.lock().unwrap().len(), 1, "it has sound after all");

    // Someone who muted the player doesn't hear anything either way, so silence says nothing about the source.
    fake.emit(PlayerEvent::VolumeChanged { volume: 100.0, muted: true });
    fake.emit(PlayerEvent::TracksChanged { tracks: vec![track(1, Video)] });
    tokio::time::sleep(std::time::Duration::from_millis(4_500)).await;
    assert_eq!(fake.prepared.lock().unwrap().len(), 1, "muted: left alone");
}

#[tokio::test]
async fn silence_only_counts_while_playing_and_once_the_picture_exists() {
    use nimbus_playback::TrackKind::{Subtitle, Video};
    let (core, fake) = film_playing().await;
    let _ = &core;
    // No video track yet: the player is still opening the stream.
    fake.emit(PlayerEvent::TracksChanged { tracks: vec![track(1, Subtitle)] });
    // Paused, the clock doesn't run.
    fake.emit(PlayerEvent::StateChanged { state: PlaybackState::Paused });
    fake.emit(PlayerEvent::TracksChanged { tracks: vec![track(1, Video)] });
    tokio::time::sleep(std::time::Duration::from_millis(4_500)).await;
    assert_eq!(fake.prepared.lock().unwrap().len(), 1);
    // Playing again, it is still watched, and counts from now.
    fake.emit(PlayerEvent::StateChanged { state: PlaybackState::Playing });
    tokio::time::sleep(std::time::Duration::from_millis(1_200)).await;
    assert_eq!(fake.prepared.lock().unwrap().len(), 1);
    eventually_within(8, || async { fake.prepared.lock().unwrap().len() == 2 }).await;
}
