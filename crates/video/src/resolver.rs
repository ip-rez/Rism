//! The resolver server (Rism 0.4; resolver-only for its sites since 0.5): a small service of
//! ours that reads a video page with the site's cookies (which live only on the server) and
//! answers with the formats the app then downloads itself, straight from the site's CDN.
//! For YouTube and Instagram the app asks the resolver FIRST and ONLY: the device's own
//! yt-dlp is never run for those pages, so its "sign in to confirm you're not a bot" is a
//! thing of the past. The user never sees the resolver and never signs in anywhere.
//!
//! The contract (`POST /resolve` with `{"url": …}`) answers
//! `{"ok":true, "site","title","duration","thumbnail","formats":[…]}` where each format is
//! `{"id","label","height","ext","filesize_approx","has_video","has_audio","needs_merge",
//! "direct_url","stream_token"}`; errors come back as `{"ok":false,"error":"…"}`. A
//! `stream_token` format has no usable direct link: the bytes go through the server's
//! `GET /stream/<token>` endpoint, which supports `Range` (resume and multi-connection).
//!
//! Security posture: only https to the one configured host; the response body is size-capped;
//! every request has a short timeout, so a dead server can never hang a download. The cookies
//! live on the server and never come back over this API.

use std::time::Duration;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::error::{Result, VideoError};

/// The resolver the app ships with (the owner's server; see the phase report). Overridable
/// for tests with `RISM_RESOLVER_URL`.
pub const DEFAULT_RESOLVER_URL: &str = "https://rism.52hrez.kdns.fr";

/// Only these sites may go to the resolver — the app checks first, so an arbitrary link is
/// never sent anywhere. The resolver enforces the same list again (its rule, not ours).
/// These are also the sites the app reads ONLY through the resolver (never with its own
/// yt-dlp): see [`site_of`].
pub const ALLOWED_SITES: [&str; 2] = ["youtube", "instagram"];

/// One attempt is short: the resolver itself runs yt-dlp, and a slow answer is one the
/// download would refuse anyway.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(8);
const TOTAL_TIMEOUT: Duration = Duration::from_secs(25);
/// A resolve answer carries formats, not media: anything bigger is not an answer.
const MAX_RESPONSE_BYTES: usize = 2 << 20; // 2 MiB

/// Why a resolve did not answer. Each variant is one thing the user can be told in so many
/// words (the app translates [`code`] into its languages); the technical detail stays in the
/// log. A resolver failure is NEVER turned into a local probe: for these sites the resolver
/// is the only reader.
///
/// [`code`]: ResolveError::code
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum ResolveError {
    /// Nothing answered at the resolver's address (DNS, connection refused, route).
    #[error("the resolver is unreachable")]
    Unreachable,
    /// The resolver took too long to answer.
    #[error("the resolver timed out")]
    Timeout,
    /// The secure connection could not be made (certificate or handshake).
    #[error("the resolver's secure connection failed")]
    Tls,
    /// The client itself could not be built (no TLS roots): never on a sane build.
    #[error("the resolver client could not be built")]
    NoClient,
    /// The resolver answered with a non-success status.
    #[error("the resolver answered {0}")]
    Server(u16),
    /// The answer was not an answer (too large, not JSON, missing what it needs).
    #[error("the resolver's answer was unreadable")]
    BadAnswer,
    /// The resolver read the page and has nothing for it (removed, private, not a video):
    /// its own words are kept for the log, never shown raw.
    #[error("the resolver could not read this link")]
    Refused,
}

impl ResolveError {
    /// A stable code for the UI, one per cause: `resolver:offline`, `resolver:timeout`, …
    /// The app shows its own translated sentence for it; the sentence never contains the
    /// resolver's raw text.
    pub fn code(&self) -> &'static str {
        match self {
            ResolveError::Unreachable => "resolver:unreachable",
            ResolveError::Timeout => "resolver:timeout",
            ResolveError::Tls => "resolver:tls",
            ResolveError::NoClient => "resolver:no_client",
            ResolveError::Server(_) => "resolver:server",
            ResolveError::BadAnswer => "resolver:bad_answer",
            ResolveError::Refused => "resolver:refused",
        }
    }
}

/// One format the resolver answered with. Field names are the wire contract's snake_case.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ResolverFormat {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub height: Option<u32>,
    #[serde(default)]
    pub ext: String,
    #[serde(default)]
    pub filesize_approx: Option<u64>,
    #[serde(default)]
    pub has_video: bool,
    #[serde(default)]
    pub has_audio: bool,
    /// True for video-only renditions: the app must download the best audio too and put the
    /// two together (it does this itself, in the engine; see `crates/engine/src/media/mp4mux`).
    #[serde(default)]
    pub needs_merge: bool,
    /// The site's own CDN link, when the server got one the phone can use directly.
    #[serde(default)]
    pub direct_url: Option<String>,
    /// `Some` when there is no usable direct link: fetch the bytes from the server instead,
    /// with `Range` support (`GET /stream/<token>`).
    #[serde(default)]
    pub stream_token: Option<String>,
}

/// One page's resolve answer.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ResolveAnswer {
    pub ok: bool,
    #[serde(default)]
    pub site: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub duration: Option<f64>,
    #[serde(default)]
    pub thumbnail: Option<String>,
    #[serde(default)]
    pub formats: Vec<ResolverFormat>,
    #[serde(default)]
    pub error: Option<String>,
}

/// Whether `url` is a link the resolver may ever see: an http(s) scheme and the host (and,
/// for YouTube, its common short forms) decide, never the path.
pub fn site_of(url: &str) -> Option<&'static str> {
    let u = url::Url::parse(url).ok()?;
    if u.scheme() != "https" && u.scheme() != "http" {
        return None;
    }
    let host = u.host_str()?.to_ascii_lowercase();
    let host = host.trim_start_matches("www.");
    // YouTube's own domains plus the short ones people paste.
    for yt in [
        "youtube.com",
        "m.youtube.com",
        "music.youtube.com",
        "youtu.be",
        "youtube-nocookie.com",
    ] {
        if host == yt || host.ends_with(&format!(".{yt}")) {
            return Some("youtube");
        }
    }
    for ig in ["instagram.com", "instagr.am", "ddinstagram.com"] {
        if host == ig || host.ends_with(&format!(".{ig}")) {
            return Some("instagram");
        }
    }
    None
}

/// The base URL the resolver calls: `RISM_RESOLVER_URL` when set (tests, staging), else the
/// default. Always https; a plain-http value is refused.
pub fn resolver_base() -> Result<String> {
    let base = std::env::var("RISM_RESOLVER_URL")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_RESOLVER_URL.to_string());
    let base = base.trim_end_matches('/').to_string();
    let u = url::Url::parse(&base)
        .map_err(|e| VideoError::Other(format!("resolver url {base:?}: {e}")))?;
    if u.scheme() != "https" {
        return Err(VideoError::Other(format!(
            "resolver url must be https, got {base:?}"
        )));
    }
    Ok(base)
}

/// Builds the resolve client: https only, both timeouts short, redirects followed (the server
/// is behind one domain, but its TLS may end at a proxy). No cookies of our own ever ride on
/// it — everything the resolver needs stays on the server.
///
/// The TLS roots are the engine's ([`rism_engine::https_builder`]): a bare
/// A bare `reqwest::Client` builder builds the platform verifier, which panics on Android's first
/// handshake (see `rism_engine::app_tls_config`). This client is built on a worker thread,
/// before the first request, and must never be able to take the process down.
pub fn resolver_client() -> std::result::Result<reqwest::Client, ResolveError> {
    rism_engine::https_builder()
        .map_err(|e| {
            tracing::warn!("resolver client could not be built: {e}");
            ResolveError::NoClient
        })?
        .user_agent(concat!("Rism/", env!("CARGO_PKG_VERSION"), " (resolver client)"))
        .https_only(true)
        .connect_timeout(CONNECT_TIMEOUT)
        .read_timeout(TOTAL_TIMEOUT)
        .timeout(TOTAL_TIMEOUT)
        .build()
        .map_err(|e| {
            tracing::warn!("resolver client could not be built: {e}");
            ResolveError::NoClient
        })
}

/// Asks the resolver for `url`. Every way it can fail is one [`ResolveError`] the UI can name;
/// the server's own words (and the transport's) go to the log, never to the user.
pub async fn resolve(
    client: &reqwest::Client,
    base: &str,
    url: &str,
) -> std::result::Result<ResolveAnswer, ResolveError> {
    use rism_engine::TransportFailure;
    let transport = |e: reqwest::Error| {
        tracing::info!("resolver: request failed for {url}: {e}");
        match rism_engine::classify_transport_error(&e) {
            TransportFailure::Unreachable => ResolveError::Unreachable,
            TransportFailure::Timeout => ResolveError::Timeout,
            TransportFailure::Tls => ResolveError::Tls,
            TransportFailure::Other => ResolveError::Unreachable,
        }
    };
    let endpoint = format!("{base}/resolve");
    let resp = client
        .post(&endpoint)
        .json(&serde_json::json!({ "url": url }))
        .send()
        .await
        .map_err(transport)?;
    if !resp.status().is_success() {
        return Err(ResolveError::Server(resp.status().as_u16()));
    }
    // A size cap before parsing: the answer is metadata, never media.
    let headers = resp.headers().clone();
    if let Some(len) = headers
        .get(reqwest::header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<usize>().ok())
    {
        if len > MAX_RESPONSE_BYTES {
            return Err(ResolveError::BadAnswer);
        }
    }
    let body = resp
        .bytes()
        .await
        .map_err(transport)?;
    if body.len() > MAX_RESPONSE_BYTES {
        return Err(ResolveError::BadAnswer);
    }
    let answer: ResolveAnswer = serde_json::from_slice(&body)
        .map_err(|e| {
            tracing::info!("resolver: answer unreadable: {e}");
            ResolveError::BadAnswer
        })?;
    if !answer.ok {
        // The server's own sentence (yt-dlp's words, a site's message) is for the log. The
        // user is told that the link could not be read — never shown raw text to act on.
        tracing::info!(
            "resolver: refused {url}: {}",
            answer.error.clone().unwrap_or_else(|| "no reason given".into())
        );
        return Err(ResolveError::Refused);
    }
    Ok(answer)
}

/// The address the bytes of a `stream_token` format are fetched from.
pub fn stream_url(base: &str, token: &str) -> String {
    format!("{base}/stream/{}", crate::template::sanitize_component(token))
}

/// The resolver's answer as a `VideoInfo` the rest of the pipeline already understands: every
/// format becomes an engine-downloadable plain HTTP file — the site's `direct_url` when there
/// is one, else the server's Range-capable `stream` endpoint. `choices` are computed the same
/// way as after a local probe, so the picker and the plan work unchanged; the stored choice
/// keeps `needs_merge` flowing through `plan_accelerated`, which already downloads video and
/// audio separately and (0.4) merges them in the engine.
///
/// `kind` is derived from what the file carries (`has_video`/`has_audio`), so a stream-only
/// answer still classifies right. Every synthesized format is `usable`, progressive http, and
/// carries the resolver's id (the stored choice's ids match on retry).
pub fn answer_to_video_info(answer: &ResolveAnswer, page_url: &str, base: &str) -> crate::model::VideoInfo {
    use crate::model::{Format, FormatKind};

    let mut formats = answer
        .formats
        .iter()
        .map(|f| {
            // Byte source: the CDN directly, else the server's stream endpoint.
            let url = f
                .direct_url
                .clone()
                .unwrap_or_else(|| match &f.stream_token {
                    Some(t) => stream_url(base, t),
                    None => String::new(),
                });
            let kind = match (f.has_video, f.has_audio) {
                (true, true) => FormatKind::Muxed,
                (true, false) => FormatKind::Video,
                (false, true) => FormatKind::Audio,
                // The server said neither: a label with "audio" in it is sound, else video.
                (false, false) if f.label.to_ascii_lowercase().contains("audio") => FormatKind::Audio,
                (false, false) => FormatKind::Video,
            };
            let has_video = matches!(kind, FormatKind::Video | FormatKind::Muxed);
            let has_audio = matches!(kind, FormatKind::Audio | FormatKind::Muxed);
            Format {
                format_id: f.id.clone(),
                ext: f.ext.clone(),
                kind,
                // The codec strings are what the answer carried (often absent); the muxer
                // reads the real ones from the file when it merges.
                vcodec: has_video.then(|| "unknown".to_string()),
                acodec: has_audio.then(|| "unknown".to_string()),
                height: f.height,
                filesize: None,
                filesize_approx: f.filesize_approx,
                protocol: if url.starts_with("http://") { "http" } else { "https" }.to_string(),
                url: (!url.is_empty()).then_some(url),
                usable: true,
                ..Format::default()
            }
        })
        .filter(|f: &Format| f.url.is_some())
        .collect::<Vec<_>>();
    // A page with NO sound at all: a video-only choice would download the picture and be
    // presented as a complete, silent file (the accelerated plan has nothing to pair). The
    // old yt-dlp flow always added bestaudio; the resolver contract lists Audio rows next to
    // every needs_merge row, so this only bites a malformed answer — and then the honest
    // result is "no usable quality", not a silent video.
    let any_audio = formats.iter().any(|f| f.has_audio());
    if !any_audio {
        formats.retain(|f| !matches!(f.kind, FormatKind::Video));
    }

    let mut info = crate::model::VideoInfo {
        id: answer.site.clone(),
        title: if answer.title.is_empty() {
            "Video".to_string()
        } else {
            answer.title.clone()
        },
        duration: answer.duration,
        thumbnail: answer.thumbnail.clone(),
        webpage_url: page_url.to_string(),
        extractor: format!("resolver:{}", answer.site),
        formats,
        ..crate::model::VideoInfo::default()
    };
    info.choices = crate::choices::compute_choices(&info, crate::model::Container::Mp4);
    info
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_allowed_sites_are_resolved() {
        for u in [
            "https://www.youtube.com/watch?v=xvT1jH8B9AM",
            "https://youtu.be/xvT1jH8B9AM",
            "https://m.youtube.com/watch?v=x",
            "https://music.youtube.com/watch?v=x",
            "https://www.instagram.com/reel/ABC123/",
        ] {
            assert!(site_of(u).is_some(), "{u} must be allowed");
        }
        for u in [
            "https://example.com/video",
            "https://vimeo.com/1",
            "https://youtube.com.evil.test/watch",
            "https://notinstagram.com/reel/x",
            "ftp://youtube.com/watch",
            "not a url",
        ] {
            assert!(site_of(u).is_none(), "{u} must be refused");
        }
    }

    #[test]
    fn the_resolver_url_is_https_and_trimmed() {
        // The default is a fixed https address; the env override must be https too.
        assert!(resolver_base().is_err() || resolver_base().unwrap().starts_with("https://"));
        // SAFETY: single-threaded env manipulation in this one test (the 2024 edition makes
        // it unsafe; the codebase's other env tests follow the same pattern).
        unsafe { std::env::set_var("RISM_RESOLVER_URL", "https://resolver.test/") };
        assert_eq!(resolver_base().unwrap(), "https://resolver.test");
        unsafe { std::env::set_var("RISM_RESOLVER_URL", "http://resolver.test") };
        assert!(resolver_base().is_err(), "plain http is refused");
        unsafe { std::env::remove_var("RISM_RESOLVER_URL") };
    }
    // NOTE: env-var tests share process state; each sets and removes its own value back to
    // back, and `resolver_base` is only ever read here.

    #[test]
    fn the_stream_url_is_built_from_the_token() {
        assert_eq!(
            stream_url("https://r.test", "abc123"),
            "https://r.test/stream/abc123"
        );
    }

    #[test]
    fn the_wire_answer_parses_with_defaults_for_new_fields() {
        // A server older than a field must not break the client: defaults fill in.
        let a: ResolveAnswer = serde_json::from_str(
            r#"{"ok":true,"site":"youtube","title":"T","formats":[
                {"id":"137","label":"1080p","height":1080,"ext":"mp4","has_video":true,"has_audio":false,"needs_merge":true,"direct_url":"https://c/v.mp4"}]}"#,
        )
        .unwrap();
        assert_eq!(a.formats.len(), 1);
        let f = &a.formats[0];
        assert!(f.needs_merge);
        assert!(f.stream_token.is_none());
        assert_eq!(f.direct_url.as_deref(), Some("https://c/v.mp4"));
    }

    #[test]
    fn the_answer_becomes_a_video_info_the_pipeline_plans_from() {
        use crate::model::{Container, FormatKind};
        let a: ResolveAnswer = serde_json::from_str(
            r#"{"ok":true,"site":"youtube","title":"Big Buck Bunny","duration":596.0,
                "thumbnail":"https://i.test/t.jpg","formats":[
                {"id":"137","label":"1080p","height":1080,"ext":"mp4","filesize_approx":412000000,"has_video":true,"has_audio":false,"needs_merge":true,"direct_url":"https://c/v.mp4"},
                {"id":"140","label":"Audio","ext":"m4a","has_video":false,"has_audio":true,"stream_token":"tok-1"},
                {"id":"18","label":"360p","height":360,"ext":"mp4","has_video":true,"has_audio":true,"direct_url":"https://c/360.mp4"}]}"#,
        )
        .unwrap();
        let info = answer_to_video_info(&a, "https://www.youtube.com/watch?v=1", "https://r.test");
        assert_eq!(info.title, "Big Buck Bunny");
        assert_eq!(info.webpage_url, "https://www.youtube.com/watch?v=1");
        assert_eq!(info.formats.len(), 3);
        let v = info.formats.iter().find(|f| f.format_id == "137").unwrap();
        assert!(matches!(v.kind, FormatKind::Video));
        assert_eq!(v.url.as_deref(), Some("https://c/v.mp4"));
        let s = info.formats.iter().find(|f| f.format_id == "140").unwrap();
        assert!(matches!(s.kind, FormatKind::Audio));
        assert_eq!(s.url.as_deref(), Some("https://r.test/stream/tok-1"));
        assert!(v.usable && v.is_progressive_http());
        // The picker computes real choices from it, with the sizes carried over.
        assert!(!info.choices.is_empty());
        let best = info
            .choices
            .iter()
            .find(|c| c.kind == crate::model::ChoiceKind::Video && c.height == Some(1080))
            .expect("a 1080p video choice is computed");
        assert_eq!(best.video_format_id.as_deref(), Some("137"));
        assert!(best.est_size.unwrap_or(0) > 0);
        let _ = Container::default();
    }

    #[test]
    fn an_answer_without_any_audio_never_offers_a_soundless_video() {
        // A malformed answer with only video-only formats: the guard drops them instead of
        // producing a silent file presented as complete (the plan would have nothing to pair).
        let a: ResolveAnswer = serde_json::from_str(
            r#"{"ok":true,"site":"youtube","title":"Silent","formats":[
                {"id":"137","label":"1080p","height":1080,"ext":"mp4","has_video":true,"has_audio":false,"needs_merge":true,"direct_url":"https://c/v.mp4"}]}"#,
        )
        .unwrap();
        let info = answer_to_video_info(&a, "https://www.youtube.com/watch?v=1", "https://r.test");
        assert!(
            info.formats.is_empty() && info.choices.is_empty(),
            "video-only formats with no audio anywhere are dropped"
        );
    }

    #[test]
    fn a_stream_only_answer_names_the_server_for_every_format() {
        let a: ResolveAnswer = serde_json::from_str(
            r#"{"ok":true,"site":"instagram","title":"Reel","formats":[
                {"id":"v","label":"720p","height":720,"ext":"mp4","has_video":true,"has_audio":true,"stream_token":"s7"}]}"#,
        )
        .unwrap();
        let info = answer_to_video_info(&a, "https://www.instagram.com/reel/x/", "https://r.test");
        let f = &info.formats[0];
        assert!(matches!(f.kind, crate::model::FormatKind::Muxed));
        assert_eq!(f.url.as_deref(), Some("https://r.test/stream/s7"));
        // One muxed choice: no merge needed, the file is complete as it downloads.
        assert!(info
            .choices
            .iter()
            .any(|c| c.kind == crate::model::ChoiceKind::Video && c.format_id.is_some()));
    }
}
