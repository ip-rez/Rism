//! The resolver server (Rism 0.4; resolver-only for its sites since 0.5): a small service of
//! ours that reads a video page with the site's cookies (which live only on the server) and
//! answers with the formats the app then downloads itself. For YouTube and Instagram the app
//! asks the resolver FIRST and ONLY: the device's own yt-dlp is never run for those pages, so
//! its "sign in to confirm you're not a bot" is a thing of the past. The user never sees the
//! resolver and never signs in anywhere.
//!
//! The deployed contract (REZ-RESOLVER-API-20261224, resolver 0.2.0):
//!
//! * `POST /quick {"url": …}` always comes first. It answers in about a second. For YouTube that
//!   is the quality MENU (`status:"quick"`, `full_status:"pending"`, a `job_url` to poll; its
//!   formats carry no download link yet), unless a cached full result exists — then that one
//!   (`status:"ready"`). For Instagram `/quick` answers the full result itself.
//! * `GET <job_url>` (`/job/<job_id>`) answers `202 {"status":"pending"}` until the background
//!   extract lands, then the full payload (the same shape `/resolve` answers with).
//! * Each format of a full payload says where its bytes are: `download_url` is the address to
//!   use. For YouTube that is always the server's `/stream/<token>` (the CDN's own links are
//!   bound to the server's address; a phone gets 403 from them). Instagram's direct link stays
//!   usable.
//! * A video-only format names the audio it pairs with (`recommended_audio_*`) and the
//!   container they merge into (`merge_container`, `merge_needs_conversion:false`).
//! * Errors are `{"ok":false,"error":"…"}` with 400/429/502/503/504. The server's words go to the
//!   log, never to the user.
//!
//! Parsing is tolerant: a field this client does not know is ignored, a missing optional one
//! defaults, and an answer from an older server (no `status`, a `direct_url` and nothing else)
//! still reads.
//!
//! Security posture: only https to the one configured host; the response body is size-capped;
//! every request has a short timeout, so a dead server can never hang a download. The cookies
//! live on the server and never come back over this API, and never go into the app.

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

/// One attempt is short. `/quick` answers in about a second; `/resolve` runs the whole extract
/// (five to eight seconds on a cold cache) and is given a little longer.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(8);
const QUICK_TIMEOUT: Duration = Duration::from_secs(12);
const TOTAL_TIMEOUT: Duration = Duration::from_secs(40);
/// The resolver allows 30 resolve+quick requests a minute per address: a client that stays
/// far below it never meets it.
const RATE_LIMIT: Duration = Duration::from_millis(1200);
/// An answer carries formats, not media: anything bigger is not an answer. (`all_formats` of a
/// long video is a few hundred kilobytes.)
const MAX_RESPONSE_BYTES: usize = 4 << 20; // 4 MiB
/// How long the job of a quick menu may be polled before the menu is said to be still
/// preparing (a ceiling, so a poll never runs forever); the gap between two polls grows from
/// [`POLL_FIRST`] to [`POLL_MAX`].
pub const POLL_DEADLINE: Duration = Duration::from_secs(60);
const POLL_FIRST: Duration = Duration::from_millis(700);
const POLL_MAX: Duration = Duration::from_secs(3);
/// A cached full answer is reused for this long when the server did not say (its cache is
/// ten minutes).
pub const ANSWER_TTL: Duration = Duration::from_secs(600);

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
    /// The resolver is busy (429: too many requests from this address).
    #[error("the resolver is busy right now")]
    Busy,
    /// The quick menu came, but the full answer behind it did not land in time.
    #[error("the link is still being prepared")]
    Preparing,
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
            ResolveError::Busy => "resolver:busy",
            ResolveError::Preparing => "resolver:preparing",
        }
    }
}

/// Whether an answer is the whole result or only the quick menu.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AnswerStatus {
    /// Every format says where its bytes are.
    #[default]
    Ready,
    /// The menu, read from a cheap first pass: the formats are listed, their download links
    /// are not there yet (the background extract fills them in).
    Quick,
}

impl AnswerStatus {
    /// The status word on the wire, unknown ones read as [`AnswerStatus::Ready`] (an older
    /// server that answers the whole result without saying so).
    pub fn parse(s: Option<&str>) -> AnswerStatus {
        match s {
            Some("quick") => AnswerStatus::Quick,
            _ => AnswerStatus::Ready,
        }
    }
}

/// One format the resolver answered with. Field names are the wire contract's snake_case.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ResolverFormat {
    pub id: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub height: Option<u32>,
    #[serde(default)]
    pub width: Option<u32>,
    #[serde(default)]
    pub ext: String,
    #[serde(default)]
    pub container: Option<String>,
    #[serde(default)]
    pub filesize_approx: Option<u64>,
    /// Video-only formats: the video plus the audio it is merged with (what the menu shows as
    /// the download's size).
    #[serde(default)]
    pub combined_size_approx: Option<u64>,
    #[serde(default)]
    pub has_video: bool,
    #[serde(default)]
    pub has_audio: bool,
    /// True for video-only renditions: the app must download the best audio too and put the
    /// two together (it does this itself, in the engine; see `crates/engine/src/media/mp4mux`).
    #[serde(default)]
    pub needs_merge: bool,
    /// `avc1.64002A`, `vp9`, … as the site names it; absent when the server did not read it.
    #[serde(default)]
    pub vcodec: Option<String>,
    /// `mp4a.40.2`, `opus`, …
    #[serde(default)]
    pub acodec: Option<String>,
    #[serde(default)]
    pub fps: Option<f64>,
    /// kbit/s
    #[serde(default)]
    pub tbr_kbps: Option<f64>,
    #[serde(default)]
    pub vbr_kbps: Option<f64>,
    #[serde(default)]
    pub abr_kbps: Option<f64>,
    /// The site's own CDN link. For YouTube it is bound to the server's address and is never
    /// downloaded from the phone (see [`format_source`]).
    #[serde(default)]
    pub direct_url: Option<String>,
    /// `GET /stream/<token>` on the resolver: the bytes, with exact `Range` support, until
    /// the CDN link behind it expires.
    #[serde(default)]
    pub stream_token: Option<String>,
    /// The same as an absolute address, when the server sends one.
    #[serde(default)]
    pub stream_url: Option<String>,
    /// The address to download from: what the server says works for a phone.
    #[serde(default)]
    pub download_url: Option<String>,
    #[serde(default)]
    pub direct_usable: Option<bool>,
    /// `stream` or `direct` (or `resolve` on a quick menu: nothing to download yet).
    #[serde(default)]
    pub recommended_download: Option<String>,
    /// How the server says this format's bytes are had: `stream` (its own `/stream/<token>`),
    /// `direct` (the site's link), or `resolve` (a quick menu: nothing to download yet).
    #[serde(default)]
    pub download_via: Option<String>,
    /// Epoch seconds: the CDN link behind the format expires.
    #[serde(default)]
    pub expires_at: Option<i64>,
    #[serde(default)]
    pub stream_token_expires_at: Option<i64>,
    /// Video-only formats: the audio the server pairs them with.
    #[serde(default)]
    pub recommended_audio_format_id: Option<String>,
    #[serde(default)]
    pub recommended_audio_stream_token: Option<String>,
    #[serde(default)]
    pub recommended_audio_stream_url: Option<String>,
    #[serde(default)]
    pub recommended_audio_ext: Option<String>,
    #[serde(default)]
    pub recommended_audio_acodec: Option<String>,
    /// `mp4` for H.264 + AAC, `webm` for VP9 + Opus: the pair is put together by copying the
    /// bytes, nothing is converted.
    #[serde(default)]
    pub merge_container: Option<String>,
    #[serde(default)]
    pub merge_needs_conversion: Option<bool>,
}

/// One page's answer: the quick menu and the full result share this shape.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ResolveAnswer {
    pub ok: bool,
    #[serde(default)]
    pub site: String,
    /// The video's id on its site (`aqz-KE-bpKQ4`).
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub duration: Option<f64>,
    #[serde(default)]
    pub thumbnail: Option<String>,
    #[serde(default)]
    pub uploader: Option<String>,
    /// The menu: one video per height plus the audio tracks.
    #[serde(default)]
    pub formats: Vec<ResolverFormat>,
    /// Every file format the site has (manifests excluded).
    #[serde(default)]
    pub all_formats: Vec<ResolverFormat>,
    #[serde(default)]
    pub recommended_audio: Option<ResolverFormat>,
    #[serde(default)]
    pub error: Option<String>,
    /// `ready` or `quick`; absent on an older server.
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub full_status: Option<String>,
    #[serde(default)]
    pub quick: Option<bool>,
    #[serde(default)]
    pub job_id: Option<String>,
    /// Where the full result is polled (`/job/<id>`).
    #[serde(default)]
    pub job_url: Option<String>,
    #[serde(default)]
    pub resolve_url: Option<String>,
    #[serde(default)]
    pub cache_hit: Option<bool>,
    #[serde(default)]
    pub resolve_ms: Option<u64>,
    #[serde(default)]
    pub version: Option<String>,
}

impl ResolveAnswer {
    pub fn status(&self) -> AnswerStatus {
        AnswerStatus::parse(self.status.as_deref())
    }

    /// The path to poll for the full result, when this answer is only the menu. Only a path on
    /// our own server is followed: one that starts with `/` and carries no scheme or host.
    pub fn job_path(&self) -> Option<&str> {
        let p = self.job_url.as_deref().map(str::trim)?;
        if p.is_empty() || self.status() != AnswerStatus::Quick {
            return None;
        }
        let relative = p.starts_with('/') && !p.starts_with("//");
        (relative && !p.contains("://")).then_some(p)
    }

    /// True while the full answer still has to arrive.
    pub fn is_menu(&self) -> bool {
        self.status() == AnswerStatus::Quick
    }
}

/// Where the bytes of a format are downloaded from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FormatSource {
    /// The server's `/stream/<token>` (the format's `download_url` or `stream_url`, or built
    /// from its token).
    Stream(String),
    /// The site's own link, as the server says a phone can use it; `fallback` is the server's
    /// stream for the same bytes, tried once when the direct link fails.
    Direct {
        url: String,
        fallback: Option<String>,
    },
}

/// Which address the phone downloads `format` of `site` from (the download rules of 0.6):
///
/// * YouTube: the server's stream, first and only. The CDN's `direct_url` is bound to the
///   server's address — a phone gets 403 from it — so it is never used: not first, not as a
///   fallback, not for speed.
/// * Instagram: `download_url` as the server gives it (its direct link while it works), and the
///   server's stream once as the fallback when the direct link fails.
/// * Either: a format with only one of the two links downloads from the one it has.
pub fn format_source(site: &str, f: &ResolverFormat, base: &str) -> Option<FormatSource> {
    let http = |u: &str| u.starts_with("https://") || u.starts_with("http://");
    // The stream's address: the server's own `stream_url`, else one on our resolver named as
    // the download, else one built from the token.
    let stream: Option<String> = f
        .stream_url
        .as_deref()
        .or(f.download_url.as_deref().filter(|u| is_stream_address(u, base)))
        .filter(|u| http(u))
        .map(str::to_string)
        .or_else(|| f.stream_token.as_deref().map(|t| stream_url(base, t)));
    // The site's own link: only when the server does not say a phone cannot use it.
    let direct: Option<String> = f
        .direct_url
        .as_deref()
        .filter(|_| f.direct_usable != Some(false))
        .filter(|u| http(u))
        .map(str::to_string);
    // What the server tells a phone to download, when it says, and whether that is the stream.
    let download: Option<(bool, String)> = f
        .download_url
        .as_deref()
        .filter(|u| http(u))
        .map(|u| (is_stream_address(u, base) || stream.as_deref() == Some(u), u.to_string()));
    match site {
        // YouTube: the stream, first and only — whatever `download_url` says when it is not
        // the stream (a CDN link there is bound to the server's address: a phone gets 403).
        "youtube" => stream.map(FormatSource::Stream),
        _ => match download {
            // The server chose the stream: that is what is downloaded.
            Some((true, url)) => Some(FormatSource::Stream(url)),
            // The server chose the site's link: it goes first, the stream is the fallback.
            Some((false, url)) => Some(FormatSource::Direct { url, fallback: stream }),
            None => match (direct, stream) {
                (Some(url), fallback) => Some(FormatSource::Direct { url, fallback }),
                (None, Some(url)) => Some(FormatSource::Stream(url)),
                (None, None) => None,
            },
        },
    }
}

/// Whether `url` is a `/stream/…` address of our own resolver.
fn is_stream_address(url: &str, base: &str) -> bool {
    let Some(rest) = url.strip_prefix(base) else {
        return false;
    };
    rest.starts_with("/stream/")
}

/// Whether `url` points at the resolver itself (so a test's stand-in, or a server on another
/// host named by `base`, is recognised too).
pub fn is_resolver_address(url: &str, base: &str) -> bool {
    url.starts_with(&format!("{base}/"))
}

/// The video codec family of a format whose codec string is missing: from what the file is.
/// An MP4 picture from these sites is H.264 (H.264 is the one codec every phone plays), a WebM
/// picture is VP9. Anything else is left unknown.
pub fn guess_vcodec(f: &ResolverFormat) -> Option<String> {
    match f.ext.trim_start_matches('.').to_ascii_lowercase().as_str() {
        "mp4" | "m4v" | "mov" => Some("avc1".into()),
        "webm" => Some("vp9".into()),
        _ => None,
    }
}

/// The audio codec family of a format whose codec string is missing: an `.m4a` carries AAC, a
/// WebM track carries Opus.
pub fn guess_acodec(f: &ResolverFormat) -> Option<String> {
    match f.ext.trim_start_matches('.').to_ascii_lowercase().as_str() {
        "m4a" | "mp4" | "aac" => Some("mp4a.40.2".into()),
        "webm" | "opus" | "ogg" => Some("opus".into()),
        _ => None,
    }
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

/// Builds the resolver client: https only, both timeouts short, redirects followed (the server
/// is behind one domain, but its TLS may end at a proxy). No cookies of our own ever ride on
/// it — everything the resolver needs stays on the server.
///
/// The TLS roots are the engine's ([`rism_engine::https_builder`]): a bare
/// `reqwest::Client` builder builds the platform verifier, which panics on Android's first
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

/// The last request a client made, so two requests never follow each other faster than the
/// resolver's rate limit allows (per client, in its own process).
static LAST_REQUEST: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);

/// Waits until another resolver request may be sent.
pub async fn respect_rate_limit() {
    let wait = {
        let mut last = LAST_REQUEST.lock().unwrap_or_else(|e| e.into_inner());
        let since = last.map(|at| at.elapsed()).unwrap_or(RATE_LIMIT);
        let wait = RATE_LIMIT.saturating_sub(since);
        *last = Some(std::time::Instant::now());
        wait
    };
    if !wait.is_zero() {
        tokio::time::sleep(wait).await;
    }
}

fn transport(url: &str) -> impl Fn(reqwest::Error) -> ResolveError + '_ {
    move |e: reqwest::Error| {
        tracing::info!("resolver: request failed for {url}: {e}");
        match rism_engine::classify_transport_error(&e) {
            rism_engine::TransportFailure::Unreachable => ResolveError::Unreachable,
            rism_engine::TransportFailure::Timeout => ResolveError::Timeout,
            rism_engine::TransportFailure::Tls => ResolveError::Tls,
            rism_engine::TransportFailure::Other => ResolveError::Unreachable,
        }
    }
}

/// Reads one answer off a response: the status, the size cap, the JSON, and the server's own
/// `ok:false` (its words go to the log).
async fn read_answer(
    resp: reqwest::Response,
    url: &str,
) -> std::result::Result<ResolveAnswer, ResolveError> {
    let status = resp.status();
    if !status.is_success() {
        // The server's sentence is for the log only (it may carry the extractor's raw words).
        let body = resp.text().await.unwrap_or_default();
        tracing::info!("resolver: answered {status} for {url}: {}", body.trim());
        return Err(match status.as_u16() {
            429 => ResolveError::Busy,
            code => ResolveError::Server(code),
        });
    }
    // A size cap before parsing: the answer is metadata, never media.
    if let Some(len) = resp
        .headers()
        .get(reqwest::header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<usize>().ok())
        && len > MAX_RESPONSE_BYTES
    {
        return Err(ResolveError::BadAnswer);
    }
    let body = resp.bytes().await.map_err(transport(url))?;
    if body.len() > MAX_RESPONSE_BYTES {
        return Err(ResolveError::BadAnswer);
    }
    let answer: ResolveAnswer = serde_json::from_slice(&body).map_err(|e| {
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

/// Asks for the quick menu (always the first request for a page): the menu in about a second,
/// or the whole result when the server has it cached.
pub async fn quick(
    client: &reqwest::Client,
    base: &str,
    url: &str,
) -> std::result::Result<ResolveAnswer, ResolveError> {
    let endpoint = format!("{base}/quick");
    respect_rate_limit().await;
    let resp = client
        .post(&endpoint)
        .timeout(QUICK_TIMEOUT)
        .json(&serde_json::json!({ "url": url }))
        .send()
        .await
        .map_err(transport(&endpoint))?;
    read_answer(resp, &endpoint).await
}

/// Asks for the whole result (the full extract; it joins the page's background job when one
/// is running).
pub async fn resolve(
    client: &reqwest::Client,
    base: &str,
    url: &str,
) -> std::result::Result<ResolveAnswer, ResolveError> {
    let endpoint = format!("{base}/resolve");
    respect_rate_limit().await;
    let resp = client
        .post(&endpoint)
        .json(&serde_json::json!({ "url": url }))
        .send()
        .await
        .map_err(transport(&endpoint))?;
    read_answer(resp, &endpoint).await
}

/// What polling a quick menu's job answered.
#[derive(Clone, Debug, PartialEq)]
pub enum Poll {
    /// `202`: the background extract is still running.
    Pending,
    /// The full result.
    Ready(ResolveAnswer),
}

/// Polls the job behind a quick menu (its `job_url`, a path on our own server).
pub async fn poll(
    client: &reqwest::Client,
    base: &str,
    path: &str,
) -> std::result::Result<Poll, ResolveError> {
    let endpoint = format!("{base}{path}");
    respect_rate_limit().await;
    let resp = client
        .get(&endpoint)
        .timeout(QUICK_TIMEOUT)
        .send()
        .await
        .map_err(transport(&endpoint))?;
    if resp.status().as_u16() == 202 {
        return Ok(Poll::Pending);
    }
    // The job's answer is the full payload, or the server's "pending"/failure in a 200 body.
    let answer = read_answer(resp, &endpoint).await?;
    Ok(match answer.is_menu() {
        true => Poll::Pending,
        false => Poll::Ready(answer),
    })
}

/// How long to wait before the next poll of a job: a gentle backoff from [`POLL_FIRST`] to
/// [`POLL_MAX`].
pub fn poll_delay(attempt: u32) -> Duration {
    POLL_FIRST.saturating_mul(1 << attempt.min(4).saturating_sub(1)).min(POLL_MAX)
}

/// The address the bytes of a `stream_token` format are fetched from.
pub fn stream_url(base: &str, token: &str) -> String {
    format!("{base}/stream/{}", crate::template::sanitize_component(token))
}

/// The resolver's answer as a `VideoInfo` the rest of the pipeline already understands: every
/// format becomes an engine-downloadable plain HTTP file — from the address
/// [`format_source`] names, never a YouTube CDN link. `choices` are computed the same way as
/// after a local probe, so the picker and the plan work unchanged; the stored choice keeps
/// `needs_merge` flowing through `plan_accelerated`, which already downloads video and audio
/// separately and (0.4) merges them in the engine.
///
/// `kind` is derived from what the file carries (`has_video`/`has_audio`), so a stream-only
/// answer still classifies right. Every synthesized format is `usable`, progressive http, and
/// carries the resolver's id (the stored choice's ids match on retry).
pub fn answer_to_video_info(answer: &ResolveAnswer, page_url: &str, base: &str) -> crate::model::VideoInfo {
    answer_to_info(answer, page_url, base, true)
}

/// [`answer_to_video_info`] for the sheet's quick menu: the qualities are listed (with their
/// sizes) although their download addresses are not there yet, so the menu can be shown the
/// moment the quick answer lands. Such a format has no `url`: a download waits for the whole
/// answer instead.
pub fn answer_to_menu(answer: &ResolveAnswer, page_url: &str, base: &str) -> crate::model::VideoInfo {
    answer_to_info(answer, page_url, base, false)
}

fn answer_to_info(
    answer: &ResolveAnswer,
    page_url: &str,
    base: &str,
    needs_address: bool,
) -> crate::model::VideoInfo {
    use crate::model::{Format, FormatKind};

    let site = answer.site.as_str();
    let mut formats = answer
        .formats
        .iter()
        .filter_map(|f| {
            // Byte source: the server's own address for a YouTube format, the site's link
            // (with the stream as its fallback) for Instagram. A quick menu lists its formats
            // but has nothing to download yet: they are listed without an address.
            let source = format_source(site, f, base);
            if needs_address && source.is_none() {
                return None;
            }
            let (url, fallback) = match &source {
                Some(FormatSource::Stream(u)) => (Some(u.clone()), None),
                Some(FormatSource::Direct { url, fallback }) => (Some(url.clone()), fallback.clone()),
                None => (None, None),
            };
            if url.as_deref() == Some("") {
                return None;
            }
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
            Some(Format {
                format_id: f.id.clone(),
                ext: f.ext.clone(),
                kind,
                // The codec the answer names, else the family the file type says.
                vcodec: if has_video {
                    f.vcodec.clone().or_else(|| guess_vcodec(f))
                } else {
                    None
                },
                acodec: if has_audio {
                    f.acodec.clone().or_else(|| guess_acodec(f))
                } else {
                    None
                },
                height: f.height,
                width: f.width,
                fps: f.fps,
                filesize: None,
                filesize_approx: f.filesize_approx.or(f.combined_size_approx),
                tbr: f.tbr_kbps,
                vbr: f.vbr_kbps,
                abr: f.abr_kbps,
                container: f.container.clone(),
                protocol: match url.as_deref() {
                    Some(u) if u.starts_with("http://") => "http",
                    Some(_) => "https",
                    None => "https",
                }
                .to_string(),
                url,
                // The stream the direct link falls back to (Instagram).
                fallback_url: fallback,
                usable: true,
                ..Format::default()
            })
        })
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
        id: if answer.id.is_empty() {
            answer.site.clone()
        } else {
            answer.id.clone()
        },
        title: if answer.title.is_empty() {
            "Video".to_string()
        } else {
            answer.title.clone()
        },
        duration: answer.duration,
        thumbnail: answer.thumbnail.clone(),
        webpage_url: page_url.to_string(),
        uploader: answer.uploader.clone(),
        extractor: format!("resolver:{}", answer.site),
        formats,
        ..crate::model::VideoInfo::default()
    };
    // The resolver's pairing rule: one codec family per pair, in its own container.
    info.choices = crate::choices::compute_choices_pairing(&info, crate::model::Container::Mp4);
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
        // YouTube's formats come off the server's stream (the CDN link is the server's own);
        // the menu's sizes are the formats' own.
        let a: ResolveAnswer = serde_json::from_str(
            r#"{"ok":true,"site":"youtube","title":"Big Buck Bunny","duration":596.0,
                "thumbnail":"https://i.test/t.jpg","formats":[
                {"id":"137","label":"1080p","height":1080,"ext":"mp4","vcodec":"avc1.640028","filesize_approx":412000000,"has_video":true,"has_audio":false,"needs_merge":true,"direct_url":"https://c/v.mp4","stream_token":"tok-v"},
                {"id":"140","label":"Audio","ext":"m4a","has_video":false,"has_audio":true,"stream_token":"tok-1"},
                {"id":"18","label":"360p","height":360,"ext":"mp4","vcodec":"avc1.42001E","acodec":"mp4a.40.2","has_video":true,"has_audio":true,"stream_token":"tok-18"}]}"#,
        )
        .unwrap();
        let info = answer_to_video_info(&a, "https://www.youtube.com/watch?v=1", "https://r.test");
        assert_eq!(info.title, "Big Buck Bunny");
        assert_eq!(info.webpage_url, "https://www.youtube.com/watch?v=1");
        assert_eq!(info.formats.len(), 3);
        let v = info.formats.iter().find(|f| f.format_id == "137").unwrap();
        assert!(matches!(v.kind, FormatKind::Video));
        assert_eq!(v.url.as_deref(), Some("https://r.test/stream/tok-v"), "never the CDN link");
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
        assert_eq!(best.audio_format_id.as_deref(), Some("140"));
        // The pair the menu offers is the same family: H.264 with AAC, into an MP4.
        assert_eq!(best.container, Container::Mp4);
        assert!(best.est_size.unwrap_or(0) > 0);
        let _ = Container::default();
    }

    #[test]
    fn an_answer_without_any_audio_never_offers_a_soundless_video() {
        // A malformed answer with only video-only formats: the guard drops them instead of
        // producing a silent file presented as complete (the plan would have nothing to pair).
        let a: ResolveAnswer = serde_json::from_str(
            r#"{"ok":true,"site":"youtube","title":"Silent","formats":[
                {"id":"137","label":"1080p","height":1080,"ext":"mp4","has_video":true,"has_audio":false,"needs_merge":true,"stream_token":"tok-v"}]}"#,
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

    // ---- 0.6: the quick menu, its job poll, and where the bytes come from ----------------------

    const BASE: &str = "https://r.test";

    /// One format of the deployed contract (resolver 0.2.0), as the full payload sends it.
    fn video_format(json: &str) -> serde_json::Value {
        let mut f = serde_json::json!({
            "id": "137", "label": "1080p60", "height": 1080, "width": 1920, "ext": "mp4", "container": "mp4",
            "filesize_approx": 257619653, "combined_size_approx": 288387264,
            "has_video": true, "has_audio": false, "needs_merge": true,
            "vcodec": "avc1.64002A", "acodec": null, "fps": 60,
            "direct_url": "https://rr1---sn-x.googlevideo.com/videoplayback?signature=server-bound",
            "direct_usable": false, "recommended_download": "stream",
            "expires_at": 1798086838, "stream_token_expires_at": 1798086778,
            "recommended_audio_format_id": "140", "recommended_audio_stream_token": "tok-a",
            "recommended_audio_stream_url": "https://r.test/stream/tok-a",
            "recommended_audio_ext": "m4a", "recommended_audio_acodec": "mp4a.40.2",
            "merge_container": "mp4", "merge_needs_conversion": false
        });
        f.as_object_mut().unwrap().extend(serde_json::from_str::<serde_json::Value>(json).unwrap().as_object().unwrap().clone());
        f
    }

    fn parse(json: &serde_json::Value) -> ResolveAnswer {
        serde_json::from_value(json.clone()).unwrap()
    }

    #[test]
    fn the_quick_menu_is_read_as_a_menu_with_its_job_and_no_download_links() {
        // The cold `/quick` answer of a YouTube link, as the deployed server sends it.
        let a = parse(&serde_json::json!({
            "ok": true, "site": "youtube", "id": "9bZkp7q19f0", "title": "M/V", "duration": 252,
            "thumbnail": "https://i.ytimg.com/vi/x/hq.jpg", "uploader": "u",
            "formats": [video_format(r#"{"stream_token": null, "download_via": "resolve"}"#),
                {"id": "140", "label": "Audio 130k", "ext": "m4a", "acodec": "mp4a.40.2",
                 "has_video": false, "has_audio": true, "filesize_approx": 4083640,
                 "direct_url": null, "stream_token": null, "download_url": null, "download_via": "resolve"}],
            "recommended_audio": {"id": "140", "label": "Audio 130k", "ext": "m4a", "acodec": "mp4a.40.2",
                "has_video": false, "has_audio": true, "filesize_approx": 4083640,
                "direct_url": null, "stream_token": null, "download_url": null, "download_via": "resolve"},
            "status": "quick", "quick": true, "resolve_ms": 574, "cache_hit": false,
            "cookie_mode": false, "version": "0.2.0", "job_id": "QQUVPVs3h8j5As0a",
            "full_status": "pending", "resolve_url": "/resolve", "job_url": "/job/QQUVPVs3h8j5As0a"
        }));
        assert_eq!(a.status(), AnswerStatus::Quick);
        assert!(a.is_menu());
        assert_eq!(a.job_path(), Some("/job/QQUVPVs3h8j5As0a"), "the job is polled where the server says");
        assert_eq!(a.id, "9bZkp7q19f0");
        assert_eq!(a.recommended_audio.as_ref().map(|r| r.id.as_str()), Some("140"));
        // Its formats have no address yet: nothing is downloaded from a menu.
        let f = &a.formats[0];
        assert_eq!(f.download_via.as_deref(), Some("resolve"));
        assert!(format_source("youtube", f, BASE).is_none(), "a menu format has no bytes yet");
        // For a download such a format has nothing: it is left out.
        assert!(answer_to_video_info(&a, "https://www.youtube.com/watch?v=9bZkp7q19f0", BASE)
            .formats
            .is_empty());
        // For the menu it is listed, with its size, and no address.
        let menu = answer_to_menu(&a, "https://www.youtube.com/watch?v=9bZkp7q19f0", BASE);
        assert_eq!(menu.formats.len(), 2, "the menu lists the picture and its sound");
        assert!(menu.formats.iter().all(|f| f.url.is_none()), "…with no address to download from yet");
        let videos: Vec<_> = menu.choices.iter().filter(|c| c.kind == crate::model::ChoiceKind::Video).collect();
        assert_eq!(videos.len(), 1, "so the sheet has a quality to show and to pick");
        assert_eq!(videos[0].height, Some(1080));
        // The menu's size for a picture with separate sound is the pair's (video + audio).
        assert_eq!(videos[0].est_size, Some(257_619_653 + 4_083_640), "the size the menu shows");
        let json = serde_json::to_value(crate::model::Probe::Video(Box::new(menu))).unwrap();
        assert_eq!(json["formats"][0]["url"], serde_json::Value::Null, "said as null on the wire");
    }

    #[test]
    fn the_full_payload_is_read_as_ready_with_every_named_field() {
        let a = parse(&serde_json::json!({
            "ok": true, "site": "youtube", "id": "aqz-KE-bpKQ", "title": "Big Buck Bunny", "duration": 635,
            "thumbnail": "https://i.ytimg.com/vi_webp/aqz-KE-bpKQ/maxres.webp", "uploader": "Blender",
            "formats": [video_format(r#"{"stream_token": "tok-v", "stream_url": "https://r.test/stream/tok-v",
                "download_url": "https://r.test/stream/tok-v", "download_via": "stream"}"#)],
            "all_formats": [], "recommended_audio": null, "status": "ready", "quick": false,
            "full_status": "ready", "cache_hit": true, "coalesced": false, "resolve_ms": 1,
            "cookie_mode": false, "version": "0.2.0"
        }));
        assert_eq!(a.status(), AnswerStatus::Ready);
        assert!(!a.is_menu());
        assert!(a.job_path().is_none(), "a full answer has no job to poll");
        let f = &a.formats[0];
        assert_eq!(f.vcodec.as_deref(), Some("avc1.64002A"));
        assert_eq!(f.fps, Some(60.0));
        assert_eq!(f.combined_size_approx, Some(288387264));
        assert_eq!(f.merge_container.as_deref(), Some("mp4"));
        assert_eq!(f.merge_needs_conversion, Some(false));
        assert_eq!(f.recommended_audio_stream_token.as_deref(), Some("tok-a"));
        assert_eq!(f.expires_at, Some(1798086838));
    }

    #[test]
    fn an_older_server_s_answer_without_status_still_reads_as_ready() {
        // No `status`, no `job_url`: an answer that is complete. Nothing in it is missing.
        let a: ResolveAnswer = serde_json::from_str(
            r#"{"ok":true,"site":"youtube","title":"Old","formats":[
                {"id":"18","label":"360p","height":360,"ext":"mp4","has_video":true,"has_audio":true,"direct_url":"https://c/360.mp4"}]}"#,
        )
        .unwrap();
        assert_eq!(a.status(), AnswerStatus::Ready);
        assert!(a.job_path().is_none());
        assert!(a.formats[0].vcodec.is_none() && a.formats[0].acodec.is_none());
    }

    #[test]
    fn a_failed_answer_is_never_ok_and_keeps_the_server_s_words_for_the_log() {
        let bad: ResolveAnswer = serde_json::from_str(r#"{"ok":false,"error":"ERROR: raw words"}"#).unwrap();
        assert!(!bad.ok);
        assert_eq!(bad.error.as_deref(), Some("ERROR: raw words"));
    }

    #[test]
    fn the_job_path_is_only_ever_a_path_on_our_own_server() {
        let mut a: ResolveAnswer =
            serde_json::from_str(r#"{"ok":true,"status":"quick","job_url":"/job/abc"}"#).unwrap();
        assert_eq!(a.job_path(), Some("/job/abc"));
        // An absolute address, another host, or a scheme-relative one is never followed.
        for bad in ["https://evil.test/steal", "//evil.test/job", "http://r.test/job/x", "job/abc", ""] {
            a.job_url = Some(bad.into());
            assert!(a.job_path().is_none(), "{bad:?} must not be polled");
        }
        // A ready answer never polls, whatever it carries.
        a.job_url = Some("/job/abc".into());
        a.status = Some("ready".into());
        assert!(a.job_path().is_none());
        // The status words: "quick" is the menu; anything else (absent included) is the result.
        assert_eq!(AnswerStatus::parse(Some("quick")), AnswerStatus::Quick);
        assert_eq!(AnswerStatus::parse(Some("ready")), AnswerStatus::Ready);
        assert_eq!(AnswerStatus::parse(Some("something-new")), AnswerStatus::Ready);
        assert_eq!(AnswerStatus::parse(None), AnswerStatus::Ready);
    }

    #[test]
    fn the_poll_backs_off_gently_between_two_requests() {
        assert_eq!(poll_delay(1), Duration::from_millis(700));
        assert_eq!(poll_delay(2), Duration::from_millis(1400));
        assert_eq!(poll_delay(3), Duration::from_millis(2800));
        assert_eq!(poll_delay(4), POLL_MAX, "and never waits longer than the ceiling");
        assert_eq!(poll_delay(50), POLL_MAX);
        assert_eq!(poll_delay(0), Duration::from_millis(700), "no zero-length spin");
    }

    #[test]
    fn youtube_downloads_from_the_stream_even_when_the_answer_carries_a_direct_link() {
        // The rule of 0.6: for YouTube the bytes go through the server's stream, first and
        // only. The CDN link is bound to the server's address (a phone gets 403): it is never
        // used — not first, not as a fallback, not for speed.
        let f: ResolverFormat = serde_json::from_value(video_format(r#"{
            "stream_token": "tok-v", "stream_url": "https://r.test/stream/tok-v",
            "download_url": "https://r.test/stream/tok-v", "download_via": "stream"}"#)).unwrap();
        assert_eq!(
            format_source("youtube", &f, BASE),
            Some(FormatSource::Stream("https://r.test/stream/tok-v".into()))
        );
        // Without a `download_url`: the stream address, else the token.
        let mut g = f.clone();
        g.download_url = None;
        assert_eq!(format_source("youtube", &g, BASE), Some(FormatSource::Stream("https://r.test/stream/tok-v".into())));
        g.stream_url = None;
        assert_eq!(format_source("youtube", &g, BASE), Some(FormatSource::Stream("https://r.test/stream/tok-v".into())));
        g.stream_token = None;
        assert_eq!(format_source("youtube", &g, BASE), None, "no stream, nothing to download: never the CDN link");
    }

    #[test]
    fn youtube_never_downloads_a_direct_link_however_the_server_names_it() {
        // Even when `download_url` is the CDN's own link, or the answer says the direct link
        // is usable: for YouTube it is not (it is bound to the server's address).
        let f: ResolverFormat = serde_json::from_value(video_format(r#"{
            "stream_token": "tok-v", "download_url": "https://rr1---sn-x.googlevideo.com/videoplayback?sig=1",
            "direct_usable": true, "recommended_download": "direct"}"#)).unwrap();
        assert_eq!(
            format_source("youtube", &f, BASE),
            Some(FormatSource::Stream("https://r.test/stream/tok-v".into())),
            "the token is what is downloaded from"
        );
        // And through `answer_to_video_info` the URL a stream is given is the stream's. (The
        // page has its sound track too: a page with no sound anywhere offers no video-only
        // quality at all — the guard of 0.5 — which is not this test's question.)
        let sound: ResolverFormat = serde_json::from_value(serde_json::json!({
            "id": "140", "label": "Audio 130k", "ext": "m4a", "acodec": "mp4a.40.2",
            "has_video": false, "has_audio": true, "filesize_approx": 4083640,
            "direct_url": "https://rr1---sn-x.googlevideo.com/videoplayback?sig=server-bound",
            "direct_usable": false, "stream_token": "tok-a",
            "stream_url": "https://r.test/stream/tok-a", "download_via": "stream"
        }))
        .unwrap();
        let a = ResolveAnswer {
            ok: true,
            site: "youtube".into(),
            formats: vec![f, sound],
            ..Default::default()
        };
        let info = answer_to_video_info(&a, "https://www.youtube.com/watch?v=1", BASE);
        let video = info.formats.iter().find(|x| x.format_id == "137").expect("the picture is offered");
        assert_eq!(video.url.as_deref(), Some("https://r.test/stream/tok-v"));
        assert!(!video.url.as_deref().unwrap().contains("googlevideo"));
        for format in &info.formats {
            assert!(!format.url.as_deref().unwrap_or("").contains("googlevideo"), "no YouTube format is downloaded from the CDN: {:?}", format.url);
        }
    }

    #[test]
    fn instagram_downloads_what_the_server_says_and_falls_back_to_the_stream_once() {
        // Instagram's direct link stays usable: the server's `download_url` is used as it is.
        let f: ResolverFormat = serde_json::from_value(video_format(r#"{
            "id": "v", "has_video": true, "has_audio": true, "needs_merge": false,
            "direct_url": "https://scontent.cdninstagram.com/v.mp4", "direct_usable": true,
            "download_url": "https://scontent.cdninstagram.com/v.mp4", "stream_token": "tok-ig",
            "stream_url": "https://r.test/stream/tok-ig", "recommended_download": "direct"}"#)).unwrap();
        assert_eq!(
            format_source("instagram", &f, BASE),
            Some(FormatSource::Direct {
                url: "https://scontent.cdninstagram.com/v.mp4".into(),
                fallback: Some("https://r.test/stream/tok-ig".into()),
            })
        );
        // The server preferring its stream: that is what is downloaded, no fallback needed.
        let mut s = f.clone();
        s.download_url = Some("https://r.test/stream/tok-ig".into());
        assert_eq!(format_source("instagram", &s, BASE), Some(FormatSource::Stream("https://r.test/stream/tok-ig".into())));
        // A direct link with no token at all: the direct link is all there is.
        let mut d = f.clone();
        d.download_url = d.direct_url.clone();
        d.stream_token = None;
        d.stream_url = None;
        assert_eq!(
            format_source("instagram", &d, BASE),
            Some(FormatSource::Direct { url: "https://scontent.cdninstagram.com/v.mp4".into(), fallback: None })
        );
        // Neither: nothing to download.
        d.direct_url = None;
        d.download_url = None;
        assert_eq!(format_source("instagram", &d, BASE), None);
    }

    #[test]
    fn the_codecs_the_answer_names_are_kept_and_missing_ones_are_guessed_from_the_file_type() {
        use crate::choices::{AudioCodec, VideoCodec};
        let a: ResolveAnswer = serde_json::from_str(
            r#"{"ok":true,"site":"youtube","formats":[
                {"id":"137","ext":"mp4","vcodec":"avc1.640028","acodec":null,"has_video":true,"has_audio":false,"stream_token":"t"},
                {"id":"140","ext":"m4a","has_video":false,"has_audio":true,"stream_token":"t"},
                {"id":"251","ext":"webm","has_video":false,"has_audio":true,"stream_token":"t"},
                {"id":"248","ext":"webm","height":1080,"has_video":true,"has_audio":false,"stream_token":"t"},
                {"id":"136","ext":"mp4","height":720,"has_video":true,"has_audio":false,"stream_token":"t"}]}"#,
        )
        .unwrap();
        let info = answer_to_video_info(&a, "https://www.youtube.com/watch?v=x", BASE);
        let f = |id: &str| info.formats.iter().find(|f| f.format_id == id).unwrap();
        assert_eq!(f("137").vcodec.as_deref(), Some("avc1.640028"));
        assert!(f("137").acodec.is_none(), "a video-only track has no audio codec");
        assert_eq!(AudioCodec::from_codec(f("140").acodec.as_deref()), AudioCodec::Aac, "an .m4a carries AAC");
        assert_eq!(AudioCodec::from_codec(f("251").acodec.as_deref()), AudioCodec::Opus, "a WebM track carries Opus");
        assert_eq!(VideoCodec::from_codec(f("248").vcodec.as_deref()), VideoCodec::Vp9, "a WebM picture is VP9");
        assert_eq!(VideoCodec::from_codec(f("136").vcodec.as_deref()), VideoCodec::H264, "an MP4 picture is H.264");
        // The sizes the menu shows: a video-only format's own size, never the merged pair's.
        assert_eq!(f("137").filesize_approx, None);
    }

    #[test]
    fn a_full_answer_names_the_site_s_id_and_its_uploader() {
        let a = parse(&serde_json::json!({"ok": true, "site": "youtube", "id": "aqz-KE-bpKQ", "title": "T",
            "uploader": "Blender", "formats": []}));
        let info = answer_to_video_info(&a, "https://www.youtube.com/watch?v=aqz-KE-bpKQ", BASE);
        assert_eq!(info.id, "aqz-KE-bpKQ");
        assert_eq!(info.uploader.as_deref(), Some("Blender"));
        // The page address is the one the user gave, never something built from the id.
        assert_eq!(info.webpage_url, "https://www.youtube.com/watch?v=aqz-KE-bpKQ");
    }
}
