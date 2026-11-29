//! The `nimbus-art` URL scheme: the web view asks for artwork here, and the core fetches it under the network policy,
//! so an add-on can't make the web view request a loopback, LAN or cloud-metadata address on its own.
//!
//! The page asks for `nimbus-art://localhost/<percent-encoded artwork URL>` (`http://nimbus-art.localhost/…` on
//! Windows), which is what `convertFileSrc(url, 'nimbus-art')` builds.

use nimbus_application::AppCore;
use std::sync::Arc;
use tauri::http::{HeaderValue, Response, StatusCode};
use tauri::{Manager, UriSchemeContext, UriSchemeResponder};

pub const SCHEME: &str = "nimbus-art";

fn percent_decode(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let hex = std::str::from_utf8(b.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn status(code: StatusCode) -> Response<Vec<u8>> {
    Response::builder().status(code).header("Access-Control-Allow-Origin", "*").body(Vec::new()).expect("static response")
}

pub fn handle<R: tauri::Runtime>(ctx: UriSchemeContext<'_, R>, request: tauri::http::Request<Vec<u8>>, responder: UriSchemeResponder) {
    let target = percent_decode(request.uri().path().trim_start_matches('/'));
    let core = ctx.app_handle().try_state::<Arc<AppCore>>().map(|c| c.inner().clone());
    tauri::async_runtime::spawn(async move {
        let (Some(core), Some(url)) = (core, target) else {
            return responder.respond(status(StatusCode::BAD_REQUEST));
        };
        match core.fetch_artwork(&url).await {
            Ok(art) => {
                // A provider's odd Content-Type (control bytes, non-ASCII) must not make the response builder fail.
                let content_type =
                    HeaderValue::from_str(&art.content_type).unwrap_or_else(|_| HeaderValue::from_static("application/octet-stream"));
                responder.respond(
                    Response::builder()
                        .status(StatusCode::OK)
                        .header("Content-Type", content_type)
                        // Readable by the page's canvas, which samples posters for their tint.
                        .header("Access-Control-Allow-Origin", "*")
                        .header("Cache-Control", "private, max-age=86400, immutable")
                        .header("X-Content-Type-Options", "nosniff")
                        // An SVG shown as an image can't run script anyway; this keeps it that way if it's ever opened directly.
                        .header("Content-Security-Policy", "default-src 'none'; style-src 'unsafe-inline'; sandbox")
                        .body(art.bytes)
                        .expect("static response"),
                )
            }
            Err(e) => {
                tracing::debug!(code = ?e.code, "artwork not fetched: {}", e.message);
                responder.respond(status(StatusCode::FORBIDDEN))
            }
        }
    });
}
