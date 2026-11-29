//! A deterministic mock provider for tests and local development.
//!
//! One server, two protocols, the same catalog:
//!
//! * `/stremio/manifest.json` — a Stremio-compatible add-on
//! * `/custom/v1/manifest`    — the Nimbus custom provider API
//! * `/media/{variant}/sample.mp4` — a 90-second test video (two audio tracks)
//! * `/subs/{lang}.vtt`, `/poster/{id}.svg` — subtitles and generated artwork
//!
//! Every title is fictional and every stream points at the bundled test video.
//!
//! [`oidc`] is a separate test identity provider for the sync service.

pub mod oidc;

use axum::extract::{Path, Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use tower_http::services::ServeFile;

pub const STREMIO_ID: &str = "dev.nimbus.mock";
pub const CUSTOM_ID: &str = "dev.nimbus.mock-custom";

#[derive(Clone)]
struct Ctx {
    base: Arc<String>,
}

// ───────────────────────────── catalog data ─────────────────────────────

struct Title {
    id: &'static str,
    kind: &'static str,
    name: &'static str,
    year: &'static str,
    genres: &'static [&'static str],
    rating: f32,
    runtime: &'static str,
    blurb: &'static str,
    cast: &'static [&'static str],
    director: &'static str,
    /// (season, episodes) for series
    seasons: &'static [(u32, u32)],
}

const TITLES: &[Title] = &[
    Title {
        id: "nmock:1",
        kind: "movie",
        name: "Signal Garden",
        year: "2021",
        genres: &["Sci-Fi", "Drama"],
        rating: 7.8,
        runtime: "1h 52m",
        blurb: "A radio astronomer tending an abandoned listening station starts receiving messages that answer questions she hasn't asked yet.",
        cast: &["Mara Ellison", "Tobias Renn", "Kay Oduya"],
        director: "Ines Whitcombe",
        seasons: &[],
    },
    Title {
        id: "nmock:2",
        kind: "movie",
        name: "The Long Static",
        year: "2019",
        genres: &["Thriller"],
        rating: 6.9,
        runtime: "1h 41m",
        blurb: "Snowed in at a mountain relay station, two engineers realize the storm outside is the least of their problems.",
        cast: &["Daniel Okafor", "Petra Lindqvist"],
        director: "Sam Arkwright",
        seasons: &[],
    },
    Title {
        id: "nmock:3",
        kind: "movie",
        name: "Harbor Lights",
        year: "2023",
        genres: &["Drama", "Romance"],
        rating: 7.2,
        runtime: "2h 04m",
        blurb: "A ferry pilot and a lighthouse keeper trade letters across one winter on a fogbound coast.",
        cast: &["Lucia Ferrante", "Ewan Price"],
        director: "Hana Moreau",
        seasons: &[],
    },
    Title {
        id: "nmock:4",
        kind: "movie",
        name: "Paper Satellites",
        year: "2018",
        genres: &["Comedy", "Family"],
        rating: 6.4,
        runtime: "1h 33m",
        blurb: "Three kids build a space program out of a garage, a kite and an unreasonable amount of tinfoil.",
        cast: &["Rio Tanaka", "Bea Lowell", "Theo Grant"],
        director: "Marcus Hale",
        seasons: &[],
    },
    Title {
        id: "nmock:5",
        kind: "movie",
        name: "Night Shift at Orbit 9",
        year: "2024",
        genres: &["Sci-Fi", "Mystery"],
        rating: 8.1,
        runtime: "1h 58m",
        blurb: "The only person awake on a sleeping colony ship has eight hours to work out who rerouted it.",
        cast: &["Adaeze Nwosu", "Felix Brandt"],
        director: "Ines Whitcombe",
        seasons: &[],
    },
    Title {
        id: "nmock:6",
        kind: "movie",
        name: "Copper Valley",
        year: "2016",
        genres: &["Western", "Drama"],
        rating: 7.0,
        runtime: "2h 11m",
        blurb: "A surveyor arrives in a mining town that has quietly stopped appearing on maps.",
        cast: &["Wes Carrow", "June Halvorsen"],
        director: "Ruth Calder",
        seasons: &[],
    },
    Title {
        id: "nmock:101",
        kind: "series",
        name: "Cold Relay",
        year: "2022–",
        genres: &["Sci-Fi", "Thriller"],
        rating: 8.4,
        runtime: "50m",
        blurb: "An arctic data-relay crew loses contact with the outside world, then starts losing time.",
        cast: &["Noor Haddad", "Callum Reyes", "Ilse Varga"],
        director: "Ben Asante",
        seasons: &[(1, 3), (2, 3)],
    },
    Title {
        id: "nmock:102",
        kind: "series",
        name: "Lantern District",
        year: "2020",
        genres: &["Mystery", "Crime"],
        rating: 7.6,
        runtime: "44m",
        blurb: "A night-market food critic keeps stumbling onto crimes nobody else seems to notice.",
        cast: &["Mei Lin Zhou", "Oscar Bell"],
        director: "Priya Natarajan",
        seasons: &[(1, 4)],
    },
    Title {
        id: "nmock:201",
        kind: "tv",
        name: "Orbit News 24",
        year: "Live",
        genres: &["News"],
        rating: 0.0,
        runtime: "",
        blurb: "Round-the-clock coverage from the outer colonies.",
        cast: &[],
        director: "",
        seasons: &[],
    },
    Title {
        id: "nmock:202",
        kind: "tv",
        name: "Harbor Live Cam",
        year: "Live",
        genres: &["Nature"],
        rating: 0.0,
        runtime: "",
        blurb: "The fogbound harbour, live, all night.",
        cast: &[],
        director: "",
        seasons: &[],
    },
    Title {
        id: "nmock:203",
        kind: "tv",
        name: "Signal Sports",
        year: "Live",
        genres: &["Sports"],
        rating: 0.0,
        runtime: "",
        blurb: "Zero-gravity league highlights and replays.",
        cast: &[],
        director: "",
        seasons: &[],
    },
];

fn find(id: &str) -> Option<&'static Title> {
    TITLES.iter().find(|t| t.id == id)
}

const PALETTES: &[(&str, &str)] =
    &[("#53D9FF", "#B57BFF"), ("#FF6D91", "#FFC861"), ("#5EE6B0", "#53D9FF"), ("#B57BFF", "#FF6D91"), ("#FFC861", "#5EE6B0")];

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn poster_svg(t: &Title, wide: bool) -> String {
    let n: usize = t.id.bytes().map(usize::from).sum();
    let (a, b) = PALETTES[n % PALETTES.len()];
    let (w, h) = if wide { (1280, 720) } else { (400, 600) };
    let words: Vec<&str> = t.name.split(' ').collect();
    let lines: Vec<String> = words.chunks(2).map(|c| c.join(" ")).collect();
    let fs = if wide { 64 } else { 40 };
    let mut text = String::new();
    for (i, l) in lines.iter().enumerate() {
        let y = if wide { 560 } else { 430 } + i as i32 * (fs + 8);
        text.push_str(&format!(
            r##"<text x="{x}" y="{y}" font-family="Inter,Segoe UI,sans-serif" font-weight="800" font-size="{fs}" fill="#fff">{}</text>"##,
            xml_escape(l),
            x = if wide { 80 } else { 32 }
        ));
    }
    let rings: String = (0..6)
        .map(|i| {
            format!(
                r##"<circle cx="{}" cy="{}" r="{}" fill="none" stroke="#fff" stroke-opacity="{:.2}" stroke-width="2"/>"##,
                w * 7 / 10,
                h / 3,
                40 + i * 38 + (n % 17) as i32,
                0.35 - i as f32 * 0.05
            )
        })
        .collect();
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}"><defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="{a}"/><stop offset="1" stop-color="{b}"/></linearGradient><linearGradient id="s" x1="0" y1="0" x2="0" y2="1"><stop offset=".35" stop-color="#070B16" stop-opacity="0"/><stop offset="1" stop-color="#070B16" stop-opacity=".9"/></linearGradient></defs><rect width="{w}" height="{h}" fill="#0F1729"/><rect width="{w}" height="{h}" fill="url(#g)" opacity=".55"/>{rings}<rect width="{w}" height="{h}" fill="url(#s)"/>{text}<text x="{x}" y="{y2}" font-family="Inter,Segoe UI,sans-serif" font-size="{fs2}" fill="#fff" fill-opacity=".75">{year} · {g}</text></svg>"##,
        x = if wide { 80 } else { 32 },
        y2 = if wide { 660 } else { 560 },
        fs2 = if wide { 28 } else { 18 },
        year = xml_escape(t.year),
        g = xml_escape(t.genres.join(" / ").as_str()),
    )
}

fn episode_title(s: u32, e: u32) -> String {
    const NAMES: &[&str] =
        &["Whiteout", "Carrier Wave", "Dead Air", "Handshake", "Echo Chamber", "Loss of Signal", "Night Market", "Paper Trail"];
    NAMES[((s * 3 + e) as usize) % NAMES.len()].to_owned()
}

/// The same data, expressed per protocol.
fn summary(ctx: &Ctx, t: &Title, custom: bool) -> Value {
    // Live channels use wide artwork, like most live-TV add-ons.
    let live = t.kind == "tv";
    let poster = format!("{}/poster/{}{}.svg", ctx.base, t.id, if live { "-wide" } else { "" });
    let mut v = if custom {
        json!({"id": t.id, "type": t.kind, "name": t.name, "poster": poster, "releaseInfo": t.year, "rating": t.rating, "genres": t.genres, "description": t.blurb})
    } else {
        json!({"id": t.id, "type": t.kind, "name": t.name, "poster": poster, "releaseInfo": t.year, "imdbRating": format!("{:.1}", t.rating), "genres": t.genres, "description": t.blurb})
    };
    let o = v.as_object_mut().expect("object");
    if live {
        o.remove("rating");
        o.remove("imdbRating");
        o.insert("posterShape".into(), json!("landscape"));
    }
    v
}

fn videos(t: &Title) -> Vec<Value> {
    let mut out = Vec::new();
    for &(season, count) in t.seasons {
        for ep in 1..=count {
            out.push(json!({
                "id": format!("{}:{season}:{ep}", t.id),
                "title": episode_title(season, ep),
                "season": season, "episode": ep,
                "released": format!("202{}-0{}-1{}T00:00:00.000Z", season, ep, ep),
                "overview": format!("Season {season}, episode {ep} of {}.", t.name),
            }));
        }
    }
    out
}

fn details(ctx: &Ctx, t: &Title, custom: bool) -> Value {
    let mut v = summary(ctx, t, custom);
    let o = v.as_object_mut().expect("object");
    o.insert("background".into(), json!(format!("{}/poster/{}-wide.svg", ctx.base, t.id)));
    o.insert("runtime".into(), json!(t.runtime));
    o.insert("cast".into(), json!(t.cast));
    o.insert(if custom { "directors" } else { "director" }.into(), json!([t.director]));
    o.insert("videos".into(), json!(videos(t)));
    v
}

fn streams(ctx: &Ctx, video_id: &str, custom: bool) -> Vec<Value> {
    let label = if custom { "Mock Custom" } else { "Mock" };
    let media = |variant: &str| format!("{}/media/{variant}/sample.mp4?id={}", ctx.base, video_id.replace(':', "-"));
    let subs = json!([
        {"id": "en", "url": format!("{}/subs/en.vtt", ctx.base), "lang": "eng"},
        {"id": "es", "url": format!("{}/subs/es.vtt", ctx.base), "lang": "spa"}
    ]);
    let mut list = vec![
        json!({"url": media("1080"), "name": format!("{label}\n1080p"), "description": "Sample.1080p.WEB-DL.H264.AAC.MULTI\n💾 1.2 GB", "behaviorHints": {"bingeGroup": "mock-1080", "filename": "Sample.1080p.mp4"}, "subtitles": subs}),
        json!({"url": media("2160"), "name": format!("{label}\n4K HDR"), "description": "Sample.2160p.WEB-DL.HDR10.HEVC.Atmos\n💾 14.8 GB", "behaviorHints": {"bingeGroup": "mock-2160"}}),
        json!({"url": media("720"), "name": format!("{label}\n720p"), "description": "Sample.720p.WEBRip.x264 English\n💾 700 MB", "behaviorHints": {"proxyHeaders": {"request": {"User-Agent": "NimbusMock/1.0", "Host": "dropped.example"}}}}),
        json!({"url": format!("{}/redirect/{}", ctx.base, video_id.replace(':', "-")), "name": format!("{label}\nRedirect"), "description": "Redirects once before playing (tests redirect validation) 1080p"}),
        json!({"url": "http://169.254.169.254/latest/meta-data/", "name": format!("{label}\nBlocked"), "description": "Points at a cloud metadata address. Nimbus refuses to open it. 1080p"}),
        json!({"url": media("cam"), "name": format!("{label}\nCAM"), "description": "Sample.HDCAM.1080p.x264"}),
    ];
    if !custom {
        list.push(json!({
            "infoHash": "0123456789abcdef0123456789abcdef01234567", "name": "Mock\nTorrent", "title": "A torrent source (not supported) 1080p",
            // One public tracker, and two that point inside the network (which Nimbus must not hand to the engine).
            "sources": ["tracker:udp://93.184.216.34:1337/announce", "tracker:http://192.168.1.1/announce", "tracker:udp://127.0.0.1:6969/announce", "dht:0123456789abcdef0123456789abcdef01234567"],
        }));
        list.push(json!({"externalUrl": "https://example.com/", "name": "Mock\nWebsite", "title": "Opens in the browser"}));
    }
    if custom {
        // custom protocol: headers as a flat map, subtitles same
        for s in list.iter_mut() {
            let o = s.as_object_mut().expect("object");
            if let Some(h) = o.remove("behaviorHints") {
                if let Some(req) = h.get("proxyHeaders").and_then(|p| p.get("request")) {
                    o.insert("headers".into(), req.clone());
                }
                if let Some(b) = h.get("bingeGroup") {
                    o.insert("bingeGroup".into(), b.clone());
                }
                if let Some(f) = h.get("filename") {
                    o.insert("filename".into(), f.clone());
                }
            }
        }
    }
    list
}

// ───────────────────────────── stremio routes ─────────────────────────────

fn catalog_defs() -> Value {
    json!([
        {"type": "movie", "id": "featured", "name": "Featured", "extra": [{"name": "genre", "options": ["Sci-Fi", "Drama", "Thriller", "Comedy", "Mystery", "Western"]}, {"name": "skip"}, {"name": "search"}]},
        {"type": "series", "id": "featured", "name": "Featured series", "extra": [{"name": "search"}, {"name": "skip"}]},
        {"type": "tv", "id": "live", "name": "Live channels"}
    ])
}

async fn stremio_manifest() -> Json<Value> {
    Json(json!({
        "id": STREMIO_ID, "version": "1.0.0", "name": "Nimbus Mock",
        "description": "Fictional catalog and test streams for developing Nimbus.",
        "types": ["movie", "series", "tv"],
        "resources": ["catalog", "meta", "stream", "subtitles"],
        "idPrefixes": ["nmock:"],
        "catalogs": catalog_defs(),
    }))
}

fn parse_extra(extra: &str) -> HashMap<String, String> {
    extra.trim_end_matches(".json").split('&').filter_map(|kv| kv.split_once('=')).map(|(k, v)| (k.to_owned(), v.to_owned())).collect()
}

/// The catalogs the manifests declare, as (type, id).
fn valid_catalog(kind: &str, catalog_id: &str) -> bool {
    matches!((kind, catalog_id), ("movie", "featured") | ("series", "featured") | ("tv", "live"))
}

/// A title id, or one of its videos (`nmock:101:1:2`). Episode numbers aren't checked on purpose: tests browse far
/// more episodes than the catalog lists, to exercise how many sources the app keeps.
fn known_target(id: &str) -> bool {
    find(&id.split(':').take(2).collect::<Vec<_>>().join(":")).is_some()
}

fn filter_titles(kind: &str, search: Option<&str>, genre: Option<&str>) -> Vec<&'static Title> {
    TITLES
        .iter()
        .filter(|t| t.kind == kind)
        .filter(|t| search.is_none_or(|q| t.name.to_lowercase().contains(&q.to_lowercase())))
        .filter(|t| genre.is_none_or(|g| t.genres.contains(&g)))
        .collect()
}

async fn stremio_resource(State(ctx): State<Ctx>, Path((resource, kind, file)): Path<(String, String, String)>) -> Response {
    let id = file.trim_end_matches(".json");
    stremio_dispatch(&ctx, &resource, &kind, id, &HashMap::new())
}

async fn stremio_resource_extra(
    State(ctx): State<Ctx>,
    Path((resource, kind, id, extra)): Path<(String, String, String, String)>,
) -> Response {
    stremio_dispatch(&ctx, &resource, &kind, &id, &parse_extra(&extra))
}

fn stremio_dispatch(ctx: &Ctx, resource: &str, kind: &str, id: &str, extra: &HashMap<String, String>) -> Response {
    match resource {
        "catalog" => {
            if !valid_catalog(kind, id) {
                return StatusCode::NOT_FOUND.into_response();
            }
            let skip: usize = extra.get("skip").and_then(|s| s.parse().ok()).unwrap_or(0);
            let metas: Vec<Value> = filter_titles(kind, extra.get("search").map(String::as_str), extra.get("genre").map(String::as_str))
                .into_iter()
                .skip(skip)
                .map(|t| summary(ctx, t, false))
                .collect();
            Json(json!({ "metas": metas })).into_response()
        }
        "meta" => Json(json!({ "meta": find(id).map(|t| details(ctx, t, false)) })).into_response(),
        "stream" => {
            let streams = if known_target(id) { streams(ctx, id, false) } else { vec![] };
            Json(json!({ "streams": streams })).into_response()
        }
        "subtitles" => {
            let subs = if known_target(id) {
                vec![json!({"id": "fr", "url": format!("{}/subs/fr.vtt", ctx.base), "lang": "fre"})]
            } else {
                vec![]
            };
            Json(json!({ "subtitles": subs })).into_response()
        }
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}

// ───────────────────────────── custom routes ─────────────────────────────

async fn custom_manifest() -> Json<Value> {
    Json(json!({
        "protocol": "nimbus-provider/1",
        "id": CUSTOM_ID, "name": "Nimbus Mock (custom API)", "version": "1.0.0",
        "description": "The same fictional catalog, served over the Nimbus v1 provider API.",
        "types": ["movie", "series", "tv"],
        "resources": ["catalog", "meta", "stream"],
        "idNamespaces": ["nmock"],
        "catalogs": [
            {"id": "featured", "type": "movie", "name": "Featured", "search": true, "genres": ["Sci-Fi", "Drama", "Thriller", "Comedy", "Mystery", "Western"]},
            {"id": "featured", "type": "series", "name": "Featured series", "search": true},
            {"id": "live", "type": "tv", "name": "Live channels"}
        ],
        "auth": {"required": false},
        "streams": {"expiringUrls": true}
    }))
}

async fn custom_items(State(ctx): State<Ctx>, Path(catalog): Path<String>, Query(q): Query<HashMap<String, String>>) -> Response {
    let kind = q.get("type").map(String::as_str).unwrap_or("movie");
    if !valid_catalog(kind, &catalog) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let skip: usize = q.get("skip").and_then(|s| s.parse().ok()).unwrap_or(0);
    let items: Vec<Value> = filter_titles(kind, q.get("search").map(String::as_str), q.get("genre").map(String::as_str))
        .into_iter()
        .skip(skip)
        .map(|t| summary(&ctx, t, true))
        .collect();
    Json(json!({ "items": items, "hasMore": false })).into_response()
}

async fn custom_media(State(ctx): State<Ctx>, Path(id): Path<String>) -> Json<Value> {
    Json(json!({ "media": find(&id).map(|t| details(&ctx, t, true)) }))
}

async fn custom_streams(State(ctx): State<Ctx>, Path(id): Path<String>, Query(q): Query<HashMap<String, String>>) -> Json<Value> {
    // A blank `?video=` is no video. Otherwise it must be this title's own id or one of its videos.
    let vid = q.get("video").map(String::as_str).map(str::trim).filter(|s| !s.is_empty()).unwrap_or(&id);
    let belongs = vid == id || vid.starts_with(&format!("{id}:"));
    let s = if find(&id).is_some() && belongs { streams(&ctx, vid, true) } else { vec![] };
    Json(json!({ "streams": s }))
}

// ───────────────────────────── media ─────────────────────────────

async fn poster(Path(file): Path<String>) -> Response {
    let stem = file.trim_end_matches(".svg");
    let (id, wide) = match stem.strip_suffix("-wide") {
        Some(s) => (s, true),
        None => (stem, false),
    };
    match find(id) {
        Some(t) => {
            ([(header::CONTENT_TYPE, "image/svg+xml"), (header::CACHE_CONTROL, "max-age=86400")], poster_svg(t, wide)).into_response()
        }
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn subtitles(Path(file): Path<String>) -> Response {
    let lang = file.trim_end_matches(".vtt");
    let line = match lang {
        "en" => "Nimbus test subtitle (English)",
        "es" => "Subtítulo de prueba de Nimbus (español)",
        "fr" => "Sous-titre de test Nimbus (français)",
        _ => return StatusCode::NOT_FOUND.into_response(),
    };
    let mut vtt = String::from("WEBVTT\n\n");
    for i in 0..30 {
        let s = i * 3;
        vtt.push_str(&format!("00:00:{:02}.000 --> 00:00:{:02}.500\n{line} · {}\n\n", s.min(59), (s + 2).min(59), i + 1));
        if s >= 57 {
            break;
        }
    }
    ([(header::CONTENT_TYPE, "text/vtt; charset=utf-8")], vtt).into_response()
}

async fn redirect(State(ctx): State<Ctx>, Path(id): Path<String>) -> Redirect {
    Redirect::temporary(&format!("{}/media/1080/sample.mp4?id={id}&via=redirect", ctx.base))
}

/// Locate the bundled test video.
pub fn default_media_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/media/sample.mp4")
}

pub fn router(base: String, media: PathBuf) -> Router {
    let ctx = Ctx { base: Arc::new(base) };
    Router::new()
        .route("/stremio/manifest.json", get(stremio_manifest))
        .route("/stremio/{resource}/{kind}/{file}", get(stremio_resource))
        .route("/stremio/{resource}/{kind}/{id}/{extra}", get(stremio_resource_extra))
        .route("/custom/v1/manifest", get(custom_manifest))
        .route("/custom/v1/catalogs/{catalog}/items", get(custom_items))
        .route("/custom/v1/media/{id}", get(custom_media))
        .route("/custom/v1/media/{id}/streams", get(custom_streams))
        .route("/poster/{file}", get(poster))
        .route("/subs/{file}", get(subtitles))
        .route("/redirect/{id}", get(redirect))
        .route_service("/media/{variant}/sample.mp4", ServeFile::new(media))
        .with_state(ctx)
}

/// Start the mock provider on `addr` (port 0 picks a free port).
pub async fn spawn(addr: SocketAddr, media: PathBuf) -> std::io::Result<SocketAddr> {
    spawn_with_public_host(addr, None, media).await
}

/// Like [`spawn`], but links in catalogs and streams use `public_host`
/// (e.g. the machine's LAN address when bound to `0.0.0.0`, so a TV on the
/// same network can follow them).
pub async fn spawn_with_public_host(
    addr: SocketAddr,
    public_host: Option<std::net::IpAddr>,
    media: PathBuf,
) -> std::io::Result<SocketAddr> {
    let listener = tokio::net::TcpListener::bind(addr).await?;
    let mut local = listener.local_addr()?;
    if let Some(ip) = public_host {
        local.set_ip(ip);
    }
    let app = router(format!("http://{local}"), media);
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    Ok(local)
}

#[cfg(test)]
mod tests {
    use super::{known_target, valid_catalog};

    #[test]
    fn only_declared_catalogs_exist() {
        assert!(valid_catalog("movie", "featured") && valid_catalog("series", "featured") && valid_catalog("tv", "live"));
        assert!(!valid_catalog("tv", "featured") && !valid_catalog("movie", "live") && !valid_catalog("movie", "nope"));
    }

    #[test]
    fn targets_resolve_to_their_title() {
        assert!(known_target("nmock:1") && known_target("nmock:101:1:2"));
        assert!(!known_target("nmock:999") && !known_target("nope"));
    }
}
