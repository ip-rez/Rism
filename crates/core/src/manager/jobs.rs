//! Running jobs: the glue between download items and the engines that execute them
//! (`rism-engine` for HTTP/FTP/HLS/DASH, `rism-video` for yt-dlp/ffmpeg, `rism-torrent`).

use super::Core;
use super::capture::NewItem;
use crate::events::CoreEvent;
use crate::model::*;
use crate::settings::{self, ConflictAction, HttpVersion, ProxyMode, Settings};
use anyhow::{Context, Result, anyhow};
use parking_lot::Mutex;
use rism_engine::{
    ConflictPolicy, Credentials, DownloadEvent, DownloadHandle, DownloadRequest, DownloadState,
    EngineConfig, EngineError, ExpectedChecksum, HttpPreference, MediaKind, MediaRequest,
    ProxyConfig, ResumeState, SegmentStatus, Url, VariantSelection,
};
use rism_video::{
    AudioFormat, Choice, ChoiceKind, Container, OutputOptions, Plan, Probe, RequestContext,
    SponsorBlockMode, Stage, StreamRole, SubtitleFiles, VideoOptions, YtProgress,
};
use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;

/// Details window payload.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemDetails {
    pub item: DownloadItem,
    pub segments: Vec<SegmentInfo>,
    pub progress: Option<Progress>,
    pub speed_history: Vec<u64>,
    /// A running torrent's pieces and peers, shown in place of segments and connections.
    pub torrent: Option<TorrentDetails>,
}

/// What the details show for a torrent: it has no segments, its pieces come from many peers at
/// once (#176).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TorrentDetails {
    /// None until the torrent's metadata is in and its data on disk checked.
    pub pieces: Option<rism_torrent::TorrentPieces>,
    /// The connected peers, the ones that sent the most first.
    pub peers: Vec<PeerInfo>,
    /// How many peers the torrent knows of, connected or not.
    pub known: u32,
    /// Bytes uploaded to other peers so far (the ratio is this over the downloaded bytes).
    pub uploaded: u64,
    /// Bytes per second uploaded right now.
    pub upload_speed: u64,
    /// Connected peers that sent data (what other clients call seeds).
    pub seeds: u32,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PeerInfo {
    pub address: String,
    pub client: Option<String>,
    pub downloaded: u64,
    /// Bytes per second, measured between two reads of the details.
    pub speed: u64,
}

/// Runs of pieces in a torrent's file map.
const PIECE_RUNS: usize = 160;

/// What a video job says on Android when the bundled yt-dlp runtime is not there yet: the
/// payload is still being unpacked on this device's very first launch, or the APK was built
/// without it. Said in words a person can act on, never as a raw tool error.
pub(crate) const NO_EMBEDDED_RUNTIME: &str =
    "The video engine isn't ready on this device yet. Wait a moment and try again; if it keeps happening, reinstall Rism.";

pub(crate) struct JobOutcome {
    pub id: String,
    pub result: JobResult,
}

pub(crate) enum JobResult {
    Completed {
        path: PathBuf,
        size: u64,
    },
    Paused {
        resume: Option<serde_json::Value>,
    },
    Cancelled,
    Failed {
        error: String,
        resume: Option<serde_json::Value>,
        resumable: Option<bool>,
    },
}

/// A running job (cheap to clone).
#[derive(Clone)]
pub(crate) enum Job {
    Engine(Arc<EngineJob>),
    Video(Arc<VideoJob>),
    Torrent(Arc<TorrentJob>),
}
pub(crate) struct EngineJob {
    handle: DownloadHandle,
    /// Status detail shown in the list ("Retrying in 4 s", "Server allows 4 connections").
    detail: Mutex<Option<String>>,
}

impl Job {
    pub fn progress(&self, item: &DownloadItem) -> Progress {
        match self {
            Job::Engine(j) => {
                let s = j.handle.snapshot();
                let status = match s.state {
                    DownloadState::Probing => Status::Connecting,
                    DownloadState::Downloading if s.active_connections == 0 && s.downloaded > 0 => {
                        Status::Retrying
                    }
                    DownloadState::Downloading => Status::Downloading,
                    DownloadState::Finalizing | DownloadState::Merging => Status::Processing,
                    _ => Status::Downloading,
                };
                let detail = match s.state {
                    DownloadState::Merging => Some("Remuxing with ffmpeg".to_string()),
                    DownloadState::Finalizing => Some("Finishing".to_string()),
                    _ => j.detail.lock().clone(),
                };
                Progress {
                    id: item.id.clone(),
                    status,
                    downloaded: s.downloaded,
                    size: s.total.or(item.size),
                    speed: s.speed,
                    eta_secs: s.eta.map(|d| d.as_secs()),
                    connections: s.active_connections,
                    detail,
                    fraction: None,
                }
            }
            Job::Video(j) => j.progress(item),
            Job::Torrent(j) => j.progress(item),
        }
    }

    pub fn segments(&self) -> Vec<SegmentInfo> {
        match self {
            Job::Engine(j) => j
                .handle
                .snapshot()
                .segments
                .iter()
                .map(segment_info)
                .collect(),
            Job::Video(j) => j.segments(),
            Job::Torrent(_) => Vec::new(),
        }
    }

    pub fn torrent_details(&self, core: &Core) -> Option<TorrentDetails> {
        match self {
            Job::Torrent(j) => j.details(core),
            _ => None,
        }
    }

    pub fn pause(&self) {
        match self {
            Job::Engine(j) => j.handle.request_pause(),
            Job::Video(j) => j.stop(StopKind::Pause),
            Job::Torrent(j) => j.stop(StopKind::Pause),
        }
    }

    pub fn cancel(&self, delete_files: bool) {
        match self {
            Job::Engine(j) => j.handle.cancel(delete_files),
            Job::Video(j) => j.stop(if delete_files {
                StopKind::CancelDelete
            } else {
                StopKind::Cancel
            }),
            Job::Torrent(j) => j.stop(StopKind::Cancel),
        }
    }

    pub fn set_speed_limit(&self, bps: u64) {
        match self {
            Job::Engine(j) => j.handle.set_speed_limit(bps),
            Job::Video(j) => {
                for h in j.handles.lock().iter() {
                    h.set_speed_limit(bps);
                }
            }
            Job::Torrent(_) => {}
        }
    }

    pub fn set_connections(&self, n: u8) {
        match self {
            Job::Engine(j) => j.handle.set_connections(n),
            Job::Video(j) => {
                for h in j.handles.lock().iter() {
                    h.set_connections(n);
                }
            }
            Job::Torrent(_) => {}
        }
    }

    pub fn change_url(&self, url: Url) {
        if let Job::Engine(j) = self {
            let handle = j.handle.clone();
            tokio::spawn(async move {
                if let Err(e) = handle.change_url(url).await {
                    tracing::warn!("change url: {}", e.user_message());
                }
            });
        }
    }

    /// Durable resume state (flushes and fsyncs data first).
    pub async fn checkpoint(&self) -> Option<serde_json::Value> {
        match self {
            Job::Engine(j) => j
                .handle
                .checkpoint()
                .await
                .and_then(|s| serde_json::to_value(s).ok()),
            Job::Video(j) => j.checkpoint().await,
            Job::Torrent(_) => None,
        }
    }
}

fn segment_info(s: &rism_engine::SegmentView) -> SegmentInfo {
    SegmentInfo {
        start: s.start,
        pos: s.pos,
        end: s.end,
        speed: s.speed,
        state: match s.status {
            SegmentStatus::Active => "active",
            SegmentStatus::Idle => "idle",
            SegmentStatus::Done => "done",
            SegmentStatus::Retrying => "retrying",
            SegmentStatus::Failed => "failed",
        }
        .into(),
    }
}

/// Segment layout of a paused item, from its stored resume state.
pub(crate) fn stored_segments(item: &DownloadItem) -> Vec<SegmentInfo> {
    let Some(state) = item
        .resume
        .as_ref()
        .and_then(|v| serde_json::from_value::<ResumeState>(v.clone()).ok())
    else {
        return Vec::new();
    };
    state
        .segments
        .iter()
        .map(|s| SegmentInfo {
            start: s.start,
            pos: s.pos,
            end: s.end,
            speed: 0,
            state: if s.pos >= s.end { "done" } else { "idle" }.into(),
        })
        .collect()
}

// ----- configuration mapping ----------------------------------------------------------------

pub(crate) fn proxy_config(s: &Settings) -> ProxyConfig {
    let p = &s.proxy;
    let creds = |v: &str| (!v.is_empty()).then(|| v.to_string());
    let with_scheme = |addr: &str, scheme: &str| {
        if addr.contains("://") {
            addr.to_string()
        } else {
            format!("{scheme}://{addr}")
        }
    };
    match p.mode {
        ProxyMode::None => ProxyConfig::None,
        ProxyMode::System => ProxyConfig::System,
        ProxyMode::Http if !p.address.trim().is_empty() => ProxyConfig::Http {
            url: with_scheme(p.address.trim(), "http"),
            username: creds(&p.username),
            password: creds(&p.password),
        },
        ProxyMode::Socks5 if !p.address.trim().is_empty() => ProxyConfig::Socks5 {
            url: with_scheme(p.address.trim(), "socks5h"),
            username: creds(&p.username),
            password: creds(&p.password),
        },
        _ => ProxyConfig::System,
    }
}

/// The proxy for a request to `url`: none for a host on the bypass list (#262). The system
/// proxy keeps its own exceptions.
pub(crate) fn proxy_for(s: &Settings, url: &Url) -> ProxyConfig {
    match proxy_config(s) {
        ProxyConfig::Http { .. } | ProxyConfig::Socks5 { .. }
            if url
                .host_str()
                .is_some_and(|h| rism_video::proxy_bypassed(h, &s.proxy.bypass)) =>
        {
            ProxyConfig::None
        }
        p => p,
    }
}

/// The proxy for the torrent session's connections to peers (#363): a SOCKS5 proxy when
/// Settings › Proxy says so, as the `socks5://` URL librqbit takes.
pub(crate) fn torrent_proxy_url(s: &Settings) -> Option<String> {
    if !s.proxy.torrents || !matches!(proxy_config(s), ProxyConfig::Socks5 { .. }) {
        return None;
    }
    let mut url = Url::parse(&proxy_url(s)?).ok()?;
    if url.scheme() == "socks5h" {
        url.set_scheme("socks5").ok()?;
    }
    (url.scheme() == "socks5" && url.host_str().is_some() && url.port().is_some())
        .then(|| url.to_string())
}

/// The proxy as one URL, for yt-dlp and the tool downloads: its user name and password go
/// inside, percent-encoded (#262: SOCKS5 with a password failed for videos without them).
fn proxy_url(s: &Settings) -> Option<String> {
    let (url, username, password) = match proxy_config(s) {
        ProxyConfig::Http {
            url,
            username,
            password,
        }
        | ProxyConfig::Socks5 {
            url,
            username,
            password,
        } => (url, username, password),
        _ => return None,
    };
    let Some(user) = username else {
        return Some(url);
    };
    let Ok(mut parsed) = Url::parse(&url) else {
        return Some(url);
    };
    if parsed.set_username(&user).is_err()
        || parsed
            .set_password(Some(password.as_deref().unwrap_or("")))
            .is_err()
    {
        return Some(url);
    }
    // `Url` adds a "/" path to http URLs; yt-dlp takes the proxy either way.
    Some(parsed.to_string())
}

pub(crate) fn engine_config(s: &Settings) -> EngineConfig {
    let user_agent = if s.connection.user_agent.trim().is_empty() {
        crate::DEFAULT_USER_AGENT.to_string()
    } else {
        s.connection.user_agent.clone()
    };
    #[cfg(target_os = "android")]
    let (write_buffer, memory_budget, initial_connections) = (
        256 * 1024,
        32 << 20,
        s.downloads.default_connections.clamp(1, 8),
    );
    #[cfg(not(target_os = "android"))]
    let (write_buffer, memory_budget, initial_connections) = {
        let d = EngineConfig::default();
        (d.write_buffer, d.memory_budget, d.initial_connections)
    };
    EngineConfig {
        user_agent,
        max_connections_cap: s.downloads.max_connections.clamp(1, 32),
        default_connections: s.downloads.default_connections.clamp(1, 32),
        initial_connections,
        write_buffer,
        memory_budget,
        connect_timeout: Duration::from_secs(s.connection.connect_timeout_secs.max(3)),
        read_timeout: Duration::from_secs(s.connection.read_timeout_secs.max(5)),
        max_retries: s.downloads.max_retries.max(1),
        default_proxy: proxy_config(s),
        max_connections_per_host: (s.connection.max_connections_per_host > 0)
            .then(|| s.connection.max_connections_per_host.min(u16::MAX as u32) as u16),
        ffmpeg_path: (!s.video.ffmpeg_path.trim().is_empty())
            .then(|| PathBuf::from(s.video.ffmpeg_path.trim())),
        ..EngineConfig::default()
    }
}

pub(crate) fn video_options(s: &Settings) -> VideoOptions {
    let path = |p: &str| (!p.trim().is_empty()).then(|| PathBuf::from(p.trim()));
    VideoOptions {
        ytdlp_path: path(&s.video.ytdlp_path),
        ffmpeg_path: path(&s.video.ffmpeg_path),
        cookies_from_browser: (!s.video.cookies_from_browser.is_empty())
            .then(|| s.video.cookies_from_browser.clone()),
        proxy: proxy_url(s),
        proxy_bypass: s.proxy.bypass.clone(),
        preferred_codec: (!s.video.preferred_codec.is_empty())
            .then(|| s.video.preferred_codec.clone()),
        ..VideoOptions::default()
    }
}

pub(crate) fn http_preference(s: &Settings) -> HttpPreference {
    match s.connection.http_version {
        HttpVersion::Http1 => HttpPreference::Http1Only,
        HttpVersion::Auto => HttpPreference::Auto,
        HttpVersion::Http3 => HttpPreference::Http3Experimental,
    }
}

fn parse_checksum(s: &str) -> Option<ExpectedChecksum> {
    let (algo, hex) = s.split_once(':').unwrap_or_else(|| {
        // Bare hex: infer the algorithm from its length.
        match s.trim().len() {
            32 => ("md5", s),
            40 => ("sha1", s),
            _ => ("sha256", s),
        }
    });
    let algo = match algo.trim().to_ascii_lowercase().as_str() {
        "md5" => rism_engine::ChecksumAlgo::Md5,
        "sha1" | "sha-1" => rism_engine::ChecksumAlgo::Sha1,
        "sha256" | "sha-256" => rism_engine::ChecksumAlgo::Sha256,
        _ => return None,
    };
    let hex = hex.trim().to_ascii_lowercase();
    (!hex.is_empty() && hex.chars().all(|c| c.is_ascii_hexdigit()))
        .then_some(ExpectedChecksum { algo, hex })
}

/// Serialized `DownloadRequest` for a new item (destination is filled in at start).
pub(crate) fn request_json(n: &NewItem, _settings: &Settings) -> serde_json::Value {
    let Ok(url) = Url::parse(n.url.trim()) else {
        return serde_json::json!({"url": n.url});
    };
    let mut req = DownloadRequest::new(url, n.save_dir.clone().unwrap_or_default());
    req.mirrors = n
        .mirrors
        .iter()
        .filter_map(|m| Url::parse(m).ok())
        .collect();
    if n.method
        .as_deref()
        .is_some_and(|m| m.eq_ignore_ascii_case("POST"))
    {
        req.method = rism_engine::HttpMethod::Post;
        req.body = n.post_data.clone();
    }
    req.headers = n
        .headers
        .iter()
        .filter(|(k, _)| {
            // The engine manages these itself.
            !matches!(
                k.to_ascii_lowercase().as_str(),
                "range"
                    | "if-range"
                    | "host"
                    | "content-length"
                    | "accept-encoding"
                    | "connection"
                    | "cookie"
                    | "referer"
                    | "user-agent"
            )
        })
        .cloned()
        .collect();
    req.cookies = n.cookies.clone().filter(|c| !c.is_empty());
    req.referer = n.referer.clone();
    req.user_agent = n.user_agent.clone();
    if let Some(user) = n.username.clone().filter(|u| !u.is_empty()) {
        req.auth = Some(Credentials {
            username: user,
            password: n.password.clone().unwrap_or_default(),
            scheme: Default::default(),
        });
    }
    req.destination.file_name = n.file_name.clone();
    req.destination.conflict = match n.conflict {
        Some(ConflictAction::Overwrite) => ConflictPolicy::Overwrite,
        _ => ConflictPolicy::Rename,
    };
    req.checksum = n.checksum.as_deref().and_then(parse_checksum);
    serde_json::to_value(&req).unwrap_or_default()
}

pub(crate) fn set_request_url(item: &mut DownloadItem, url: &str) {
    if let Some(req) = item.request.as_mut().and_then(|r| r.as_object_mut()) {
        req.insert("url".into(), serde_json::json!(url));
    }
    if let (Some(state), Ok(u)) = (item.resume.take(), Url::parse(url)) {
        item.resume = serde_json::from_value::<ResumeState>(state)
            .ok()
            .map(|s| s.with_url(u))
            .and_then(|s| serde_json::to_value(s).ok());
    }
}

pub(crate) fn set_request_auth(item: &mut DownloadItem, username: String, password: String) {
    if let Some(req) = item.request.as_mut().and_then(|r| r.as_object_mut()) {
        let auth = if username.is_empty() {
            serde_json::Value::Null
        } else {
            serde_json::json!({"username": username, "password": password})
        };
        req.insert("auth".into(), auth);
    }
}

/// Where a torrent item's torrent comes from: the magnet or `.torrent` it was added with.
pub(crate) fn torrent_source(item: &DownloadItem) -> Result<rism_torrent::TorrentSource> {
    let spec = item.request.as_ref();
    match spec.and_then(|s| s.get("source")).filter(|s| !s.is_null()) {
        Some(s) => serde_json::from_value(s.clone()).context("unreadable torrent source"),
        // A link to a .torrent file added as a download had no torrent of its own (#20): the
        // torrent engine reads it from the link.
        None if super::capture::is_torrent_link(&item.url) => Ok(
            rism_torrent::TorrentSource::Url(item.url.trim().to_string()),
        ),
        None => anyhow::bail!("missing torrent source"),
    }
}

/// The files a torrent item downloads (indexes), when not all of them.
fn only_files(spec: &serde_json::Value) -> Option<Vec<usize>> {
    spec.get("onlyFiles")
        .cloned()
        .and_then(|v| serde_json::from_value(v).ok())
}

pub(crate) fn torrent_hash(item: &DownloadItem) -> Option<String> {
    item.request
        .as_ref()?
        .get("infoHash")?
        .as_str()
        .map(String::from)
}

pub(crate) fn video_temp_dir(item: &DownloadItem) -> PathBuf {
    item.save_dir
        .join(format!(".rism-{}", &item.id[..item.id.len().min(12)]))
}

/// Removes a video's work folder. Windows can hold a file in it for a moment after its stream
/// is done (an antivirus scan, the search indexer), and a folder that stays shows up next to the
/// video (#108): a few tries before giving up.
async fn remove_temp_dir(dir: &Path) {
    for attempt in 1..=5u64 {
        match tokio::fs::remove_dir_all(dir).await {
            Ok(()) => return,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
            Err(e) if attempt == 5 => {
                tracing::warn!("couldn't remove {}: {e}", dir.display());
            }
            Err(_) => tokio::time::sleep(Duration::from_millis(250 * attempt)).await,
        }
    }
}

pub(crate) fn choice_is_audio(choice: &serde_json::Value) -> bool {
    choice.get("kind").and_then(|k| k.as_str()) == Some("audio")
}

/// The format the picker asked for EXPLICITLY: the Audio · Convert chip, sent as the
/// download's own `options.audioFormat` (1.0). Never a settings default — Settings › Audio
/// format is what the sheet's chip starts from, not what a download is told to do.
pub(crate) fn requested_format(options: &serde_json::Value) -> Option<AudioFormat> {
    let fmt = options.get("audioFormat").and_then(|v| v.as_str())?;
    match fmt {
        "mp3" => Some(AudioFormat::Mp3),
        "opus" => Some(AudioFormat::Opus),
        "flac" => Some(AudioFormat::Flac),
        "wav" => Some(AudioFormat::Wav),
        // The engine names its M4A row `m4a`; older stored decisions may say `aac`.
        "m4a" | "aac" => Some(AudioFormat::M4a),
        _ => None,
    }
}

/// Extension of the final file for a video choice.
pub(crate) fn video_ext(
    choice: &serde_json::Value,
    options: &serde_json::Value,
    settings: &Settings,
) -> String {
    if choice_is_audio(choice) {
        // The choice a sound-only download really saves (1.0): the Original row plus the
        // picker's chip is a conversion to that chip — named after it from the first moment.
        let effective = effective_choice_json(choice, options);
        // Saved as it is (0.6): the track's real file type, else the format it is converted to.
        if effective.get("needsEncode") != Some(&serde_json::Value::Bool(true))
            && let Some(ext) = effective.get("sourceExt").and_then(|v| v.as_str()).filter(|e| !e.is_empty())
        {
            return ext.to_string();
        }
        let fmt = effective
            .get("audioFormat")
            .and_then(|v| v.as_str())
            .unwrap_or(&settings.video.audio_format);
        return fmt.to_string();
    }
    options
        .get("container")
        .and_then(|v| v.as_str())
        .or_else(|| choice.get("container").and_then(|v| v.as_str()))
        .unwrap_or(&settings.video.container)
        .to_string()
}

/// [`rism_video::choices::effective_choice`] on the stored JSON of a choice: the picker's
/// explicit `options.audioFormat` turns a sound row that needs no encode into a real
/// conversion. A choice that does not parse (an older stored decision) is returned as it is.
pub(crate) fn effective_choice_json(
    choice: &serde_json::Value,
    options: &serde_json::Value,
) -> serde_json::Value {
    let Some(requested) = requested_format(options) else {
        return choice.clone();
    };
    let Ok(parsed) = serde_json::from_value::<Choice>(choice.clone()) else {
        return choice.clone();
    };
    serde_json::to_value(rism_video::choices::effective_choice(&parsed, Some(requested)))
        .unwrap_or_else(|_| choice.clone())
}

// ----- probing ------------------------------------------------------------------------------

pub(crate) struct ProbeResult {
    pub final_url: String,
    pub file_name: String,
    pub size: Option<u64>,
    pub mime: Option<String>,
    pub resumable: bool,
}

pub(crate) struct ProbeFailure {
    pub message: String,
    pub needs_auth: bool,
    /// The site lets only a browser download it (a bot check, or a web page instead of the file).
    pub browser_only: bool,
}

/// The request a capture's link is tried with (and its "What's inside" read): the link's own
/// headers, cookies, referer, user agent and credentials, with the proxy and HTTP version from
/// the settings. `None` for an address that isn't one.
pub(crate) fn capture_request(n: &NewItem, settings: &Settings) -> Option<DownloadRequest> {
    let mut req: DownloadRequest = serde_json::from_value(request_json(n, settings)).ok()?;
    req.proxy = Some(proxy_for(settings, &req.url));
    req.http = http_preference(settings);
    crate::huggingface::authorize(&mut req, settings);
    Some(req)
}

pub(crate) async fn probe(
    core: &Core,
    n: &NewItem,
    settings: &Settings,
) -> std::result::Result<ProbeResult, ProbeFailure> {
    let mut req = capture_request(n, settings).ok_or_else(|| ProbeFailure {
        message: "Invalid address".into(),
        needs_auth: false,
        browser_only: false,
    })?;
    req.expect_file = n
        .file_name
        .as_deref()
        .is_some_and(crate::categories::is_binary_file_name);
    match tokio::time::timeout(Duration::from_secs(20), core.0.engine.probe(&req)).await {
        Ok(Ok(p)) => Ok(ProbeResult {
            final_url: p.final_url.to_string(),
            file_name: p.file_name,
            size: p.size,
            mime: p.mime,
            resumable: p.resumable,
        }),
        Ok(Err(e)) => Err(ProbeFailure {
            needs_auth: matches!(e, EngineError::AuthRequired),
            // A 403 for a link the browser just downloaded means the server lets only the browser
            // in (a bot check by browser fingerprint, like Cloudflare's on softpedia.com).
            browser_only: matches!(
                e,
                EngineError::BrowserCheck
                    | EngineError::WebPage
                    | EngineError::Http { status: 403 }
            ),
            message: e.user_message(),
        }),
        Err(_) => Err(ProbeFailure {
            message: "The server did not answer in time".into(),
            needs_auth: false,
            browser_only: false,
        }),
    }
}

// ----- spawning -----------------------------------------------------------------------------

pub(crate) fn spawn(core: &Core, item: &DownloadItem) -> Result<Job> {
    match item.kind {
        ItemKind::Http | ItemKind::Ftp => spawn_engine(core, item, false),
        ItemKind::Hls | ItemKind::Dash => spawn_engine(core, item, true),
        ItemKind::Video => Ok(VideoJob::spawn(core, item)),
        ItemKind::Torrent => Ok(TorrentJob::spawn(core, item)),
    }
}

fn limiters_for(core: &Core, item: &DownloadItem) -> Vec<Arc<rism_engine::RateLimiter>> {
    item.queue_id
        .as_deref()
        .map(|q| vec![core.queue_limiter(q)])
        .unwrap_or_default()
}

fn build_request(item: &DownloadItem, settings: &Settings) -> Result<DownloadRequest> {
    let value = item
        .request
        .clone()
        .ok_or_else(|| anyhow!("missing request"))?;
    let mut req: DownloadRequest =
        serde_json::from_value(value).context("invalid stored request")?;
    req.destination.dir = item.save_dir.clone();
    // The file name is fixed once known (dialog, probe, or a previous run).
    if !item.file_name.is_empty()
        && (req.destination.file_name.is_some() || item.downloaded > 0 || item.final_url.is_some())
    {
        req.destination.file_name = Some(item.file_name.clone());
    }
    req.expect_file = crate::categories::is_binary_file_name(&item.file_name);
    req.connections = item.connections.max(1);
    req.speed_limit = item.speed_limit;
    req.proxy = Some(proxy_for(settings, &req.url));
    req.http = http_preference(settings);
    req.max_retries = Some(settings.downloads.max_retries);
    req.use_server_timestamp = settings.downloads.use_server_timestamp;
    req.mark_of_the_web = settings.downloads.mark_of_the_web;
    if let Some(c) = item.checksum.as_deref().and_then(parse_checksum) {
        req.checksum = Some(c);
    }
    // Gated and private Hugging Face models: the token is added now, not stored with the item.
    crate::huggingface::authorize(&mut req, settings);
    if req.user_agent.is_none() && !settings.connection.user_agent.is_empty() {
        req.user_agent = Some(settings.connection.user_agent.clone());
    }
    Ok(req)
}

fn spawn_engine(core: &Core, item: &DownloadItem, media: bool) -> Result<Job> {
    let settings = core.settings();
    let mut req = build_request(item, &settings)?;
    if let Err(err) = std::fs::create_dir_all(&item.save_dir) {
        // On Android 11+ without All Files Access, /storage/emulated/0/Download/Rism rejects
        // direct mkdir with EACCES/EROFS. Stage in app-private storage and publish to MediaStore
        // Downloads/Rism/<Category>/ on completion.
        let denied = matches!(
            err.kind(),
            std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::ReadOnlyFilesystem
        ) || matches!(err.raw_os_error(), Some(13 | 30));
        if denied && let Some(staging_root) = crate::paths::staging_dir() {
            let sub = item
                .save_dir
                .to_string_lossy()
                .rsplit_once("/Download/Rism")
                .map(|(_, rest)| rest.trim_start_matches(['/', '\\']).to_string())
                .unwrap_or_default();
            let staged = if sub.is_empty() {
                staging_root
            } else {
                staging_root.join(sub)
            };
            std::fs::create_dir_all(&staged)
                .with_context(|| format!("create staging {}", staged.display()))?;
            req.destination.dir = staged;
        } else {
            return Err(err).with_context(|| format!("create {}", item.save_dir.display()));
        }
    }
    let resume = item
        .resume
        .clone()
        .and_then(|v| serde_json::from_value::<ResumeState>(v).ok());
    let limiters = limiters_for(core, item);
    let handle = if media {
        let mut m = MediaRequest::new(req.url.clone(), req.destination.dir.clone());
        m.kind = if item.kind == ItemKind::Dash {
            MediaKind::Dash
        } else {
            MediaKind::Hls
        };
        m.headers = req.headers;
        m.cookies = req.cookies;
        m.referer = req.referer;
        m.user_agent = req.user_agent;
        m.proxy = req.proxy;
        m.destination = req.destination;
        m.connections = req.connections;
        m.speed_limit = req.speed_limit;
        m.max_retries = req.max_retries;
        // The quality picked from the page menu (`NewItem::variant`), stored next to the
        // request: `DownloadRequest` has no such field.
        if let Some(sel) = item
            .request
            .as_ref()
            .and_then(|r| r.get("variant"))
            .and_then(|v| serde_json::from_value::<VariantSelection>(v.clone()).ok())
        {
            m.variant = sel;
        }
        core.0.engine.start_media(m, resume, limiters)
    } else {
        core.0.engine.start(req, resume, limiters)
    };
    let job = Arc::new(EngineJob {
        handle: handle.clone(),
        detail: Mutex::new(None),
    });

    // Event listener: keep the item in sync with what the engine learns.
    let mut events = handle.events();
    let core2 = core.clone();
    let id = item.id.clone();
    let job2 = job.clone();
    tokio::spawn(async move {
        while let Ok(ev) = events.recv().await {
            match ev {
                DownloadEvent::Probed(p) => {
                    core2.with_item(&id, |i| {
                        i.final_url = Some(p.final_url.to_string());
                        i.size = p.size.or(i.size);
                        i.resumable = Some(p.resumable);
                    });
                }
                DownloadEvent::Retrying { reason, delay, .. } => {
                    *job2.detail.lock() = Some(format!(
                        "{reason} — retrying in {} s",
                        delay.as_secs().max(1)
                    ));
                }
                DownloadEvent::ServerLimitDetected { connections } => {
                    *job2.detail.lock() = Some(format!("Server allows {connections} connections"));
                }
                DownloadEvent::LinkExpired => {
                    *job2.detail.lock() = Some("Link expired — use Refresh address".into());
                }
                DownloadEvent::StateChanged {
                    state: DownloadState::Downloading,
                } => {
                    *job2.detail.lock() = None;
                }
                _ => {}
            }
        }
    });

    // Outcome reporter.
    let core3 = core.clone();
    let id = item.id.clone();
    tokio::spawn(async move {
        let result = handle.wait().await;
        // Learn the real file name (Content-Disposition) before reporting.
        if let Some(name) = handle.snapshot().file_name {
            core3.with_item(&id, |i| {
                if i.file_name != name {
                    i.file_name = name.clone();
                }
            });
        }
        let resume = || {
            handle
                .resume_state()
                .and_then(|s| serde_json::to_value(s).ok())
        };
        let result = match result {
            Ok(done) => JobResult::Completed {
                path: done.path,
                size: done.size,
            },
            Err(EngineError::Paused) => JobResult::Paused { resume: resume() },
            Err(EngineError::Cancelled) => JobResult::Cancelled,
            Err(e) => JobResult::Failed {
                error: e.user_message(),
                resume: resume(),
                resumable: matches!(e, EngineError::RangeNotSupported).then_some(false),
            },
        };
        let _ = core3.0.outcomes.send(JobOutcome { id, result });
    });
    Ok(Job::Engine(job))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StopKind {
    Pause,
    Cancel,
    CancelDelete,
}

// ----- video --------------------------------------------------------------------------------

#[derive(Default)]
struct VideoState {
    status: Status,
    detail: Option<String>,
    downloaded: u64,
    total: Option<u64>,
    /// Share done while the total isn't known (a part of a video).
    fraction: Option<f64>,
    speed: u64,
    eta: Option<u64>,
}

pub(crate) struct VideoJob {
    state: Mutex<VideoState>,
    /// Engine handles of the accelerated streams currently downloading.
    handles: Mutex<Vec<DownloadHandle>>,
    cancel: CancellationToken,
    stop: Mutex<Option<StopKind>>,
    /// Which allowed second ways a stream already used (0.6), by its key: each is tried once.
    recovered: Mutex<HashMap<String, StreamRecovery>>,
}

/// The second ways one stream may be tried by, each once (see `VideoJob::recover_stream`).
#[derive(Debug, Default, Clone, Copy)]
struct StreamRecovery {
    /// The server's stream behind a failed direct link (Instagram).
    fallback: bool,
    /// A fresh token behind an expired one (YouTube).
    refresh: bool,
    /// The same address again after a cut-off body.
    again: bool,
}

impl VideoJob {
    fn spawn(core: &Core, item: &DownloadItem) -> Job {
        let job = Arc::new(VideoJob {
            state: Mutex::new(VideoState {
                status: Status::Connecting,
                detail: Some("Resolving formats".into()),
                ..Default::default()
            }),
            handles: Mutex::new(Vec::new()),
            cancel: CancellationToken::new(),
            stop: Mutex::new(None),
            recovered: Mutex::new(HashMap::new()),
        });
        let core = core.clone();
        let item = item.clone();
        let j = job.clone();
        tokio::spawn(async move {
            let result = j.run(&core, &item).await;
            let stop = *j.stop.lock();
            let resume = j.resume_json();
            let result = match (result, stop) {
                (_, Some(StopKind::Pause)) => JobResult::Paused { resume },
                (_, Some(StopKind::Cancel | StopKind::CancelDelete)) => {
                    if stop == Some(StopKind::CancelDelete) {
                        let _ = tokio::fs::remove_dir_all(video_temp_dir(&item)).await;
                    }
                    JobResult::Cancelled
                }
                (Ok((path, size)), None) => JobResult::Completed { path, size },
                (Err(e), None) => JobResult::Failed {
                    error: format!("{e:#}"),
                    resume,
                    resumable: None,
                },
            };
            let _ = core.0.outcomes.send(JobOutcome {
                id: item.id.clone(),
                result,
            });
        });
        Job::Video(job)
    }

    fn set(&self, f: impl FnOnce(&mut VideoState)) {
        f(&mut self.state.lock());
    }

    /// The finishing stage begins (1.3): the download is whole, so the bytes read the whole
    /// file from here on — never the "0 B" of a share the core never updated.
    fn begin_converting(&self, input_bytes: u64) {
        self.set(|s| {
            s.status = Status::Processing;
            s.speed = 0;
            s.downloaded = input_bytes;
            s.total = Some(input_bytes);
            s.fraction = None;
        });
    }

    /// One report of the finishing stage: the text line, and — for a conversion — the share
    /// the bar follows (the one reading every view shows, 1.3).
    fn apply_post_progress(&self, p: &YtProgress) {
        self.set(|s| {
            s.fraction = conversion_share(p.stage, p.percent);
            let pct = p.percent.map(|v| format!(" {v:.0}%")).unwrap_or_default();
            s.detail = Some(format!("{}{pct}", stage_label(p.stage)));
        });
    }

    fn stop(&self, kind: StopKind) {
        *self.stop.lock() = Some(kind);
        for h in self.handles.lock().iter() {
            if kind == StopKind::Pause {
                h.request_pause()
            } else {
                h.cancel(kind == StopKind::CancelDelete)
            }
        }
        self.cancel.cancel();
    }

    fn progress(&self, item: &DownloadItem) -> Progress {
        let handles = self.handles.lock();
        let st = self.state.lock();
        // Accelerated: aggregate the engine handles; yt-dlp: use parsed progress.
        let (downloaded, total, speed, conns) = if handles.is_empty() {
            (st.downloaded, st.total, st.speed, 0)
        } else {
            let snaps: Vec<_> = handles.iter().map(|h| h.snapshot()).collect();
            let total = snaps.iter().map(|s| s.total).sum::<Option<u64>>();
            (
                snaps.iter().map(|s| s.downloaded).sum(),
                total,
                snaps.iter().map(|s| s.speed).sum(),
                snaps.iter().map(|s| s.active_connections).sum(),
            )
        };
        let eta = if handles.is_empty() {
            st.eta
        } else {
            total
                .filter(|_| speed > 0)
                .map(|t| t.saturating_sub(downloaded) / speed.max(1))
        };
        // A part cut by ffmpeg has no size until it's done (not an earlier attempt's either).
        let fraction = st.fraction.filter(|_| handles.is_empty());
        Progress {
            id: item.id.clone(),
            status: st.status,
            downloaded,
            size: total.or(item.size).filter(|_| fraction.is_none()),
            speed,
            eta_secs: eta,
            connections: conns,
            detail: st.detail.clone(),
            fraction,
        }
    }

    fn segments(&self) -> Vec<SegmentInfo> {
        self.handles
            .lock()
            .iter()
            .flat_map(|h| {
                h.snapshot()
                    .segments
                    .iter()
                    .map(segment_info)
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    fn resume_json(&self) -> Option<serde_json::Value> {
        let handles = self.handles.lock();
        let states: HashMap<String, ResumeState> = handles
            .iter()
            .filter_map(|h| h.resume_state())
            .filter_map(|s| {
                s.final_path
                    .file_name()
                    .map(|n| (n.to_string_lossy().into_owned(), s.clone()))
            })
            .collect();
        (!states.is_empty()).then(|| serde_json::json!({ "streams": states }))
    }

    async fn checkpoint(&self) -> Option<serde_json::Value> {
        let handles: Vec<DownloadHandle> = self.handles.lock().clone();
        let mut states = serde_json::Map::new();
        for h in handles {
            if let Some(s) = h.checkpoint().await
                && let Some(name) = s.final_path.file_name()
            {
                states.insert(
                    name.to_string_lossy().into_owned(),
                    serde_json::to_value(&s).ok()?,
                );
            }
        }
        (!states.is_empty()).then(|| serde_json::json!({ "streams": states }))
    }

    async fn run(&self, core: &Core, item: &DownloadItem) -> Result<(PathBuf, u64)> {
        let settings = core.settings();
        let spec = item.request.clone().unwrap_or_default();
        let page_url = spec
            .get("pageUrl")
            .and_then(|v| v.as_str())
            .unwrap_or(&item.url)
            .to_string();
        let ctx: RequestContext = spec
            .get("context")
            .cloned()
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_default();
        let video = &core.0.video;

        // A page the resolver serves is read by the resolver and downloaded by the engine
        // from the answer's own links: the device's own yt-dlp has no part in it, so none is
        // prepared for it (CI run #26: a resolver-read job with no runtime bundled went to
        // "Preparing yt-dlp" first, and on a failed download fell back to running it).
        let via_resolver = resolver_site(&page_url).is_some();
        if video.is_embedded() || cfg!(target_os = "android") {
            self.set(|s| s.detail = Some("Preparing the video engine".into()));
            if !video.wait_embedded_ready(std::time::Duration::from_secs(20)).await {
                return Err(anyhow!(NO_EMBEDDED_RUNTIME));
            }
        } else if via_resolver {
            // The bundled tools (the app's own muxer) are all a resolver-read job needs.
        } else {
            self.set(|s| s.detail = Some("Preparing yt-dlp".into()));
            prepare_video_tools(core)
                .await
                .context("installing yt-dlp")?;
        }
        if self.cancel.is_cancelled() {
            return Err(anyhow!("stopped"));
        }

        self.set(|s| s.detail = Some("Resolving formats".into()));
        // YouTube and Instagram are read by the resolver ONLY (0.5): the device's own yt-dlp
        // is never run for them — not first, not after a failure — so a sign-in / bot-check
        // error cannot reach the user, and a resolver failure is said as what it is.
        let mut info = if via_resolver {
            match resolve_page(core, &page_url, &self.cancel).await {
                Ok(info) => info,
                Err(e) => return Err(anyhow!("{e}")),
            }
        } else {
            let probed = tokio::select! {
                r = video.probe(&page_url, &ctx) => r,
                _ = self.cancel.cancelled() => return Err(anyhow!("stopped")),
            };
            match probed {
                Ok(Probe::Video(info)) => info,
                Ok(Probe::Playlist(_)) => {
                    return Err(anyhow!(
                        "This address is a playlist; pick its videos in the video dialog"
                    ));
                }
                Err(local_err) => return Err(anyhow!("{local_err}")),
            }
        };
        // The formats for the container asked for (the dialog's, else Settings › Video): the
        // choice's container is what the file is merged into.
        info.choices = video.choices(&info, wanted_container(spec.get("options"), &settings));
        let renamed = adopt_name(core, item, &info, &settings, &page_url);
        let stored_choice: Option<Choice> = spec
            .get("choice")
            .cloned()
            .and_then(|v| serde_json::from_value(v).ok());
        let choice = pick_choice(&info.choices, stored_choice.as_ref(), &settings)
            .ok_or_else(|| anyhow!("No downloadable format (DRM-protected or unsupported)"))?;
        // 1.0: the Original row plus the picker's chip (the download's own `options.audioFormat`)
        // is a conversion to that chip. `pick_choice` hands back the engine's fresh row — the
        // no-encode one, whose `audio_format` only says what the track IS — so the rule is
        // applied HERE, once, above everything that reads the choice: the final name, the
        // category, the plan's conversion and the finisher.
        let choice = rism_video::choices::effective_choice(
            &choice,
            requested_format(spec.get("options").unwrap_or(&serde_json::Value::Null)),
        );

        // The category follows the FINAL FILE's type (Rez's rule): a video goes to Video, sound
        // only to Music — whatever the site, whatever the address. Decided here, once the
        // choice is known and before anything is written, so the file lands in its folder.
        // The name itself stays the one `adopt_name` made from the template; only the
        // extension follows the format actually downloaded. The item is changed in place: it
        // is running, and the public "rename/move" guard is for the user, not for the job
        // that is about to write the file.
        let kind = super::media_sort::MediaKind::of_choice(choice.kind);
        let ext = super::media_sort::final_ext(&choice);
        let stem = Path::new(&renamed.file_name)
            .file_stem()
            .map(|x| x.to_string_lossy().into_owned())
            .unwrap_or_else(|| renamed.file_name.clone());
        let final_name = format!("{stem}.{ext}");
        let categories = core.0.state.lock().categories.clone();
        let category = super::media_sort::media_category(&categories, kind, &final_name);
        // A folder the user picked by hand is kept; the category's own folder follows it.
        let picked_dir = core.resolve_save_dir(&settings, &renamed.category) != renamed.save_dir;
        let save_dir = if picked_dir {
            renamed.save_dir.clone()
        } else {
            core.resolve_save_dir(&settings, &category)
        };
        let item: DownloadItem = core
            .with_item(&renamed.id, |i| {
                i.category = category.clone();
                i.file_name = final_name.clone();
                i.save_dir = save_dir.clone();
            })
            .and_then(|_| core.item(&renamed.id))
            .unwrap_or(renamed);
        let item = &item;

        let opts = output_options(&spec, item, &settings);
        // The video got shorter since the part was picked: don't save the whole one under its name.
        if let (Some(s), Some(d)) = (opts.section, info.duration)
            && s.start + rism_video::section::MIN_LENGTH > d
        {
            return Err(anyhow!("The chosen part starts after the end of the video"));
        }

        // On Android the engine downloads every stream itself and no ffmpeg is shipped, so
        // there is no "hand it all to yt-dlp" fallback: the plan is the accelerated one, and a
        // job that needs ffmpeg (a separate video + audio track to merge) is refused honestly.
        // A page the resolver serves is always the accelerated plan (the engine downloads the
        // answer's links itself): the "accelerate off" setting means yt-dlp, and yt-dlp is
        // not run for it. If the plan still comes out as a yt-dlp one, it is refused as such.
        let plan = if video.is_embedded() || via_resolver || settings.video.accelerate {
            video.plan(&info, &choice, &opts, &ctx)
        } else {
            Plan::YtDlp(video.plan_ytdlp_forced(&info, &choice, &opts, &ctx))
        };
        match plan {
            Plan::Accelerated(plan) => {
                // Nothing is downloaded before the job can be finished on this device (0.7):
                // on Android there is no ffmpeg to fall back on, so a plan the bundled
                // runtime cannot finish (a separate pair the muxer cannot take, an encode it
                // cannot do) is refused HERE, in the plan's own words — the user never pays
                // for a whole file only to watch it fail at the last step (the shape of the
                // 0.6 phone bug).
                if video.is_embedded() {
                    if let Err(e) = finishable_before_download(&plan.post, &video) {
                        return Err(e);
                    }
                }
                match self.run_accelerated(core, item, plan).await {
                    Ok(done) => Ok(done),
                    // Not enough room to put the video together: yt-dlp would download it all again
                    // and fill the disk (#49).
                    Err(e) if e.downcast_ref::<NotEnoughSpace>().is_some() => Err(e),
                    Err(e) if via_resolver => {
                        // Resolver-only (0.5): the device's yt-dlp is not run for this page, not
                        // even now. The failure is the download's own, and it is returned as is.
                        Err(e)
                    }
                    Err(e) if self.stop.lock().is_none() && !video.is_embedded() => {
                        tracing::warn!(
                            "accelerated video download failed ({e:#}); falling back to yt-dlp"
                        );
                        self.handles.lock().clear();
                        let job = video.plan_ytdlp_forced(&info, &choice, &opts, &ctx);
                        let done = self.run_ytdlp(core, job).await;
                        // yt-dlp saved the video by itself: what the first try downloaded is of no
                        // use now, and its folder would stay next to the video (#108).
                        if done.is_ok() {
                            remove_temp_dir(&video_temp_dir(item)).await;
                        }
                        done
                    }
                    Err(e) => Err(e),
                }
            }
            Plan::YtDlp(job) if video.is_embedded() || via_resolver => {
                let _ = job;
                Err(anyhow!(NO_EMBEDDED_RUNTIME))
            }
            Plan::YtDlp(job) => self.run_ytdlp(core, job).await,
        }
    }

    async fn run_accelerated(
        &self,
        core: &Core,
        item: &DownloadItem,
        mut plan: rism_video::AcceleratedPlan,
    ) -> Result<(PathBuf, u64)> {
        // A page the resolver read (0.6): its finished file is real media, checked as such.
        let via_resolver = item
            .request
            .as_ref()
            .and_then(|r| r.get("pageUrl"))
            .and_then(|v| v.as_str())
            .is_some_and(|p| resolver_site(p).is_some());
        let temp = video_temp_dir(item);
        tokio::fs::create_dir_all(&temp).await?;
        hide_dir(&temp);
        let stored: HashMap<String, ResumeState> = item
            .resume
            .as_ref()
            .and_then(|v| v.get("streams").cloned())
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_default();
        // googlevideo throttles many parallel ranges per URL; stay polite there.
        let youtube = plan
            .streams
            .iter()
            .any(|s| s.url.contains("googlevideo.com"));
        let connections = if youtube {
            item.connections.clamp(1, 4)
        } else {
            item.connections.max(1)
        };

        // Only a part: each stream's pieces around it, found in the index at its start.
        let pieces = match plan.post.cut.clone() {
            Some(cut) => {
                self.set(|s| s.detail = Some("Finding the part".into()));
                let found = tokio::select! {
                    r = find_part(core, &plan, &cut, &temp) => r?,
                    _ = self.cancel.cancelled() => return Err(anyhow!("stopped")),
                };
                let offset = |role: StreamRole| {
                    plan.streams
                        .iter()
                        .find(|s| s.role == role)
                        .and_then(|s| found.get(&s.file_name))
                        .map(|p| (cut.start - p.start).max(0.0))
                };
                let (video, audio, muxed) = (
                    offset(StreamRole::Video),
                    offset(StreamRole::Audio),
                    offset(StreamRole::Muxed),
                );
                let audio_only = plan.post.audio_conversion.is_some();
                if let Some(c) = plan.post.cut.as_mut() {
                    if audio_only {
                        c.main_offset = audio.or(muxed).or(video).unwrap_or(0.0);
                    } else {
                        c.main_offset = video.or(muxed).unwrap_or(0.0);
                        c.audio_offset = audio.unwrap_or(0.0);
                    }
                }
                found
            }
            None => HashMap::new(),
        };

        // Every media stream, to the end: a failed direct link falls back to the server's
        // stream once (Instagram), an expired stream token is refreshed once (YouTube), a
        // short track is fetched again — and no file that is not whole reaches the merge.
        self.download_streams(core, item, &plan, &stored, &pieces, &temp, connections)
            .await?;
        self.handles.lock().clear();

        // Each part's stream file: the stream's header, then its pieces.
        for (name, p) in &pieces {
            join_piece(&temp, name, p)
                .await
                .with_context(|| format!("assembling {name}"))?;
        }

        // Before anything is put together: every media track must be whole (a short track
        // made a 26 KB "video" on the phone). An incomplete one is fetched again once; a
        // track that stays incomplete fails the download with a way forward.
        self.ensure_whole_tracks(core, item, &plan, &stored, &pieces, &temp, connections)
            .await?;

        plan.post.set_input_dir(&temp);
        check_room_to_merge(&plan.post)?;
        // How much media went in, read before the post-process may consume the inputs: the
        // finished file is weighed against it.
        let inputs_len: u64 = plan
            .post
            .inputs
            .iter()
            .filter_map(|i| i.path.as_ref())
            .filter(|p| p.is_file())
            .filter_map(|p| std::fs::metadata(p).ok())
            .map(|m| m.len())
            .sum();
        // 1.3: the download is whole from here — the bytes read the whole file, and the
        // converter's percent becomes the bar's share for every view (see `apply_post_progress`).
        self.begin_converting(inputs_len);
        self.set(|s| s.detail = Some(post_stage_label(&plan.post, !pieces.is_empty()).to_string()));
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<YtProgress>();
        let post = core
            .0
            .video
            .postprocess(&plan.post, Some(tx), self.cancel.clone());
        tokio::pin!(post);
        let out = loop {
            tokio::select! {
                r = &mut post => break r.map_err(|e| anyhow!("{e}"))?,
                Some(p) = rx.recv() => {
                    self.apply_post_progress(&p);
                }
            }
        };
        // The finished file is checked too: it is called a success only when it is whole and
        // of the kind its name says.
        if let Err(e) = final_file_is_whole(&out, inputs_len, via_resolver) {
            let _ = tokio::fs::remove_file(&out).await;
            remove_temp_dir(&temp).await;
            return Err(e);
        }
        remove_temp_dir(&temp).await;
        let size = tokio::fs::metadata(&out)
            .await
            .map(|m| m.len())
            .unwrap_or(0);
        Ok((out, size))
    }

    /// Downloads every stream of the plan to the end, each with the fallbacks the resolver's
    /// contract allows (see [`VideoJob::recover_stream`]).
    #[allow(clippy::too_many_arguments)]
    async fn download_streams(
        &self,
        core: &Core,
        item: &DownloadItem,
        plan: &rism_video::AcceleratedPlan,
        stored: &HashMap<String, ResumeState>,
        pieces: &HashMap<String, PartPiece>,
        temp: &Path,
        connections: u8,
    ) -> Result<()> {
        let settings = core.settings();
        // Every stream of the plan, in the plan's order; one that an earlier run finished is
        // already in place (a finished download keeps no resume state, and starting it again
        // overwrote it from the first byte, #270).
        let mut pending: Vec<(&rism_video::StreamSpec, Option<DownloadHandle>)> = Vec::new();
        for s in &plan.streams {
            let Ok(url) = Url::parse(&s.url) else {
                continue;
            };
            let key = stream_key(s, pieces);
            let resume = stored.get(key).cloned().map(|st| st.with_url(url.clone()));
            if resume.is_none() && temp.join(key).is_file() {
                pending.push((s, None));
                continue;
            }
            let req = stream_request(s, &url, pieces, temp, connections, item, &settings);
            let h = core.0.engine.start(req, resume, limiters_for(core, item));
            pending.push((s, Some(h)));
        }
        *self.handles.lock() = pending.iter().filter_map(|(_, h)| h.clone()).collect();
        self.set(|s| {
            s.status = Status::Downloading;
            s.detail = None;
        });
        let mut failure: Option<anyhow::Error> = None;
        for (s, h) in &pending {
            let Some(h) = h else { continue };
            let outcome = match h.wait().await {
                Ok(_) => Ok(()),
                Err(e) if s.optional => {
                    tracing::info!("optional stream skipped: {}", e.user_message());
                    Ok(())
                }
                Err(EngineError::Paused) | Err(EngineError::Cancelled) => {
                    // The resume state is read once this returns: let the other streams finish
                    // stopping first, or theirs is lost and they start over (#270).
                    for (_, other) in &pending {
                        if let Some(other) = other {
                            let _ = other.wait().await;
                        }
                    }
                    return Err(anyhow!("stopped"));
                }
                Err(e) => {
                    // 0.6: the failure is acted on once — the server's stream behind a failed
                    // direct link (Instagram), a fresh token behind an expired one (YouTube),
                    // or the same address again for a cut-off body — each continuing from the
                    // bytes already on disk.
                    self.recover_stream(core, item, plan, s, h, &e, stored, pieces, temp, connections)
                        .await
                }
            };
            if let Err(e) = outcome {
                for (_, other) in &pending {
                    if let Some(other) = other {
                        other.cancel(false);
                    }
                }
                failure = Some(e);
                break;
            }
        }
        if let Some(e) = failure {
            self.handles.lock().clear();
            return Err(e);
        }
        self.handles.lock().clear();
        Ok(())
    }

    /// A stream that did not get to its end: the same bytes are taken from the server's
    /// stream behind a failed direct link (Instagram, once), from a fresh token behind an
    /// expired one (YouTube, once), or from the same address again (once) — each continuing
    /// from the bytes already on disk, so nothing that was downloaded is thrown away. When
    /// every allowed way is used up, the failure is said as what it is.
    #[allow(clippy::too_many_arguments)]
    async fn recover_stream(
        &self,
        core: &Core,
        item: &DownloadItem,
        _plan: &rism_video::AcceleratedPlan,
        s: &rism_video::StreamSpec,
        h: &DownloadHandle,
        error: &EngineError,
        _stored: &HashMap<String, ResumeState>,
        pieces: &HashMap<String, PartPiece>,
        temp: &Path,
        connections: u8,
    ) -> Result<()> {
        let key = stream_key(s, pieces).to_string();
        // Which second ways this stream still has (each is tried once). Read and let go of
        // the lock before anything is awaited.
        let used = {
            let mut recovered = self.recovered.lock();
            *recovered.entry(key.clone()).or_default()
        };
        let url = Url::parse(&s.url)?;
        let resume = h.resume_state().map(|st| st.with_url(url));
        // Instagram: the site's own link failed, the server's stream for the same bytes is
        // tried once, from the byte the direct link stopped at.
        if direct_failure(error) && !used.fallback {
            if let Some(fb) = s.fallback_url.as_deref().and_then(|u| Url::parse(u).ok()) {
                self.mark_recovered(&key, |u| u.fallback = true);
                tracing::info!("stream {} on the direct link ({}); continuing on the server's stream", s.file_name, error.user_message());
                let settings = core.settings();
                let mut again = s.clone();
                again.url = fb.to_string();
                again.fallback_url = None;
                let req = stream_request(&again, &fb, pieces, temp, connections, item, &settings);
                let h = core.0.engine.start(req, resume.clone().map(|st| st.with_url(fb.clone())), limiters_for(core, item));
                *self.handles.lock() = vec![h.clone()];
                self.set(|st| st.detail = Some(stream_detail(s.role)));
                return match h.wait().await {
                    Ok(_) => Ok(()),
                    Err(EngineError::Paused) | Err(EngineError::Cancelled) => Err(anyhow!("stopped")),
                    Err(e) => Err(anyhow!(
                        "instagram:both_failed: the site's link ({}) and the server's stream ({}) both failed",
                        error.user_message(),
                        e.user_message()
                    )),
                };
            }
        }
        // YouTube: the stream token is no longer accepted. A fresh answer for the page gives a
        // fresh token for the same format (once per stream), and the bytes already on disk stay.
        if token_expired(error) && !used.refresh {
            if let Some(r) = s.refresh.as_ref() {
                self.mark_recovered(&key, |u| u.refresh = true);
                tracing::info!("stream {} was refused ({}); asking the resolver for a fresh token", s.file_name, error.user_message());
                self.set(|st| st.detail = Some("Refreshing the link".into()));
                invalidate_page(core, &r.page_url);
                let info = resolve_page(core, &r.page_url, &self.cancel).await?;
                if let Some((url, again)) = refreshed_stream(&info, r, s) {
                    let settings = core.settings();
                    let req = stream_request(&again, &url, pieces, temp, connections, item, &settings);
                    let h = core.0.engine.start(
                        req,
                        resume.clone().map(|st| st.with_url(url.clone())),
                        limiters_for(core, item),
                    );
                    *self.handles.lock() = vec![h.clone()];
                    self.set(|st| st.detail = Some(stream_detail(s.role)));
                    return match h.wait().await {
                        Ok(_) => Ok(()),
                        Err(EngineError::Paused) | Err(EngineError::Cancelled) => Err(anyhow!("stopped")),
                        Err(e) => Err(anyhow!("stream:expired: {}", e.user_message())),
                    };
                }
                return Err(anyhow!("stream:expired: the fresh answer has no format {}", r.format_id));
            }
        }
        // A body cut off, a connection dropped: the same address again, from where it stopped
        // (the stream supports exact ranges), once.
        if cut_off(error) && !used.again {
            self.mark_recovered(&key, |u| u.again = true);
            tracing::info!("stream {} was cut off ({}); continuing", s.file_name, error.user_message());
            let settings = core.settings();
            let url = Url::parse(&s.url)?;
            let req = stream_request(s, &url, pieces, temp, connections, item, &settings);
            let h = core.0.engine.start(req, resume, limiters_for(core, item));
            *self.handles.lock() = vec![h.clone()];
            self.set(|st| st.detail = Some(stream_detail(s.role)));
            return match h.wait().await {
                Ok(_) => Ok(()),
                Err(EngineError::Paused) | Err(EngineError::Cancelled) => Err(anyhow!("stopped")),
                // Cut off twice by the same address, or not allowed to continue: the track
                // cannot be had whole from it.
                Err(e) if cut_off(&e) || matches!(e, EngineError::RangeNotSupported) => Err(anyhow!(
                    "video:track_incomplete: the server could not deliver the track whole ({})",
                    e.user_message()
                )),
                Err(e) => Err(anyhow!("{}", e.user_message())),
            };
        }
        // The server would not let the download continue from where it stopped: the track
        // could not be had whole, which is what the user is told.
        if matches!(error, EngineError::RangeNotSupported) {
            return Err(anyhow!(
                "video:track_incomplete: the server would not let the track be continued ({})",
                error.user_message()
            ));
        }
        Err(anyhow!("{}", error.user_message()))
    }

    /// Notes that a stream used one of its second ways (each is allowed once).
    fn mark_recovered(&self, key: &str, mark: impl FnOnce(&mut StreamRecovery)) {
        if let Some(used) = self.recovered.lock().get_mut(key) {
            mark(used);
        }
    }

    /// Every media track is checked before anything is put together (a track the server cut
    /// short must never become a tiny "finished" file). One that is not whole is fetched again
    /// — from the server's stream, from a fresh token, or from the first byte — once; a track
    /// that stays short fails the download.
    #[allow(clippy::too_many_arguments)]
    async fn ensure_whole_tracks(
        &self,
        core: &Core,
        item: &DownloadItem,
        plan: &rism_video::AcceleratedPlan,
        _stored: &HashMap<String, ResumeState>,
        pieces: &HashMap<String, PartPiece>,
        temp: &Path,
        connections: u8,
    ) -> Result<()> {
        let settings = core.settings();
        let duration = plan.post.duration;
        // A part is assembled from its pieces (`join_piece`) and weighed by the muxer; the
        // size check is for whole tracks.
        if !pieces.is_empty() {
            return Ok(());
        }
        for s in plan.streams.iter().filter(|s| !s.optional) {
            let key = stream_key(s, pieces);
            let path = temp.join(key);
            let len = tokio::fs::metadata(&path).await.map(|m| m.len()).unwrap_or(0);
            if let Some(why) = track_is_whole(&path, len, s.size, duration).err() {
                tracing::warn!("stream {} is not whole ({}); fetching it again", s.file_name, why);
                self.set(|st| st.detail = Some("Fetching a missing piece".into()));
                let _ = tokio::fs::remove_file(&path).await;
                let url = Url::parse(&s.url)?;
                let req = stream_request(s, &url, pieces, temp, connections, item, &settings);
                let h = core.0.engine.start(req, None, limiters_for(core, item));
                *self.handles.lock() = vec![h.clone()];
                let waited = h.wait().await;
                self.handles.lock().clear();
                if !matches!(&waited, Err(EngineError::Paused) | Err(EngineError::Cancelled)) {
                    let len = tokio::fs::metadata(&path).await.map(|m| m.len()).unwrap_or(0);
                    if track_is_whole(&path, len, s.size, duration).is_ok() {
                        continue;
                    }
                }
                let _ = tokio::fs::remove_file(&path).await;
                remove_temp_dir(temp).await;
                let e = waited.err().map(|e| e.user_message()).unwrap_or_default();
                return Err(anyhow!("video:track_incomplete: {e}"));
            }
        }
        Ok(())
    }

    async fn run_ytdlp(&self, core: &Core, job: rism_video::YtDlpJob) -> Result<(PathBuf, u64)> {
        self.set(|s| {
            s.status = Status::Downloading;
            s.detail = Some(format!("yt-dlp: {}", job.reason));
        });
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<YtProgress>();
        let video = core.0.video.clone();
        let cancel = self.cancel.clone();
        let run = tokio::spawn(async move { video.run_ytdlp(&job, tx, cancel).await });
        while let Some(p) = rx.recv().await {
            self.apply_yt_progress(&p);
        }
        let out = run
            .await
            .map_err(|e| anyhow!("{e}"))?
            .map_err(|e| anyhow!("{e}"))?;
        let size = tokio::fs::metadata(&out)
            .await
            .map(|m| m.len())
            .unwrap_or(0);
        Ok((out, size))
    }

    fn apply_yt_progress(&self, p: &YtProgress) {
        self.set(|s| match p.stage {
            Stage::Downloading => {
                s.status = Status::Downloading;
                s.detail = p
                    .fragment_count
                    .map(|n| format!("Fragment {} of {n}", p.fragment_index.unwrap_or(0)));
                if let Some(d) = p.downloaded {
                    s.downloaded = d;
                }
                if p.total.is_some() {
                    s.total = p.total;
                }
                // Without a size (a part cut by ffmpeg) the reported share is the progress.
                s.fraction = match p.total {
                    Some(_) => None,
                    None => p.percent.map(|v| (v / 100.0).clamp(0.0, 1.0)),
                };
                s.speed = p.speed.unwrap_or(0.0).max(0.0) as u64;
                s.eta = p.eta;
            }
            Stage::Starting => s.detail = Some("Starting".into()),
            Stage::Finished => {}
            other => {
                s.status = Status::Processing;
                s.speed = 0;
                // 1.3: a share belongs to a download with no size or to a conversion's own
                // reports; a finishing stage that arrives here (a merge, a move on the
                // yt-dlp route) must not keep the cut's share behind as a wrong percent.
                s.fraction = None;
                s.detail = Some(stage_label(other).into());
            }
        });
    }
}

/// The file a stream is downloaded to (a part's piece file, else the stream's own name).
fn stream_key<'a>(s: &'a rism_video::StreamSpec, pieces: &'a HashMap<String, PartPiece>) -> &'a str {
    pieces.get(&s.file_name).map_or(s.file_name.as_str(), |p| p.body.as_str())
}

/// What the engine is asked for one stream of a plan.
#[allow(clippy::too_many_arguments)]
fn stream_request(
    s: &rism_video::StreamSpec,
    url: &Url,
    pieces: &HashMap<String, PartPiece>,
    temp: &Path,
    connections: u8,
    item: &DownloadItem,
    settings: &Settings,
) -> DownloadRequest {
    let piece = pieces.get(&s.file_name);
    let mut req = DownloadRequest::new(url.clone(), temp.to_path_buf());
    req.headers = s.headers.clone();
    req.destination.file_name = Some(piece.map_or_else(|| s.file_name.clone(), |p| p.body.clone()));
    req.destination.conflict = ConflictPolicy::Overwrite;
    req.window = piece.map(|p| (p.from, p.to));
    req.connections = if matches!(s.role, StreamRole::Subtitle | StreamRole::Thumbnail) {
        1
    } else {
        connections
    };
    req.max_request_size = s.chunk_size;
    req.speed_limit = item.speed_limit;
    req.proxy = Some(proxy_for(settings, url));
    // The user's own retry count, as for every other download.
    req.max_retries = Some(settings.downloads.max_retries.max(1));
    req
}

/// What the list says while a stream is downloading.
fn stream_detail(role: StreamRole) -> String {
    match role {
        StreamRole::Audio => "Downloading sound".into(),
        StreamRole::Video => "Downloading video".into(),
        _ => "Downloading".into(),
    }
}

/// Whether a stream failed the way a site's direct link does (Instagram): the link was
/// refused or is gone, the connection dropped, it stalled, or a web page came instead of the
/// file. The server's stream for the same bytes is the one fallback.
pub(crate) fn direct_failure(e: &EngineError) -> bool {
    matches!(
        e,
        EngineError::Http { status: 403 | 404 | 410 }
            | EngineError::Network { .. }
            | EngineError::Timeout
            | EngineError::WebPage
            | EngineError::LinkExpired
            | EngineError::BrowserCheck
    )
}

/// Whether a stream token is no longer accepted (YouTube): one fresh token is asked for.
pub(crate) fn token_expired(e: &EngineError) -> bool {
    matches!(
        e,
        EngineError::Http { status: 401 | 403 | 410 } | EngineError::LinkExpired
    )
}

/// Whether a stream's body was cut off before its end: the same address is tried again, from
/// the byte it stopped at.
pub(crate) fn cut_off(e: &EngineError) -> bool {
    matches!(e, EngineError::Network { .. } | EngineError::Timeout)
}

/// The smallest share of an expected size a whole track can be: the server's size is an
/// estimate, so a track a few percent short is still whole, while one that is mostly missing
/// is not.
const TRACK_TOLERANCE: u64 = 5;
/// A track the server said was bigger than this, that came out smaller than that, is not a
/// whole track whatever its expected size said (the 26 KB "video" of the phone test).
const TRACK_MIN_ABSOLUTE: u64 = 64 << 10;
/// Below this expected size a track is not judged by `TRACK_MIN_ABSOLUTE` (a short clip's
/// sound track is legitimately small).
const TRACK_JUDGED_FROM: u64 = 128 << 10;

/// Why a downloaded track is not whole.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TrackFlaw {
    /// The file is not there at all.
    Missing,
    /// It is smaller than the server's size allows (in bytes: what there is, what was expected).
    TooShort { have: u64, expected: u64 },
    /// A file the server said was a real track came out tiny.
    Tiny { have: u64 },
}

impl std::fmt::Display for TrackFlaw {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TrackFlaw::Missing => write!(f, "the file is missing or empty"),
            TrackFlaw::TooShort { have, expected } => {
                write!(f, "{have} bytes of about {expected}")
            }
            TrackFlaw::Tiny { have } => write!(f, "only {have} bytes of a full track"),
        }
    }
}

/// Whether a downloaded track may go into the finished file: it is there, not much smaller
/// than the server's size for it, and not tiny when it should be a real track. The server's
/// size is an estimate (`filesize_approx`), so the check tolerates [`TRACK_TOLERANCE`] percent;
/// with no size to compare it is not judged by size (the muxer reads it and says if it is broken).
pub(crate) fn track_is_whole(
    path: &Path,
    have: u64,
    expected: Option<u64>,
    _duration: Option<f64>,
) -> std::result::Result<(), TrackFlaw> {
    if !path.is_file() || have == 0 {
        return Err(TrackFlaw::Missing);
    }
    if let Some(expected) = expected.filter(|e| *e > 0) {
        let tolerance = (expected / 100).saturating_mul(TRACK_TOLERANCE).max(256 << 10);
        let floor = expected.saturating_sub(tolerance);
        if have < floor {
            return Err(TrackFlaw::TooShort { have, expected });
        }
        // A real track (the server says it is a substantial file) that came out tiny was cut
        // off whatever its exact size: no such file is ever handed over as finished.
        if expected >= TRACK_JUDGED_FROM && have < TRACK_MIN_ABSOLUTE.min(expected) {
            return Err(TrackFlaw::Tiny { have });
        }
    }
    Ok(())
}

/// Whether the finished file is whole: it is there, it is not tiny when its tracks were not,
/// and — for a page the resolver read, whose files are real media — its first bytes are of
/// the kind its name says (an MP4 or WebM, never a web page an expired link answered). A file
/// that fails this is removed by the caller and never reported as a success.
pub(crate) fn final_file_is_whole(
    out: &Path,
    inputs_len: u64,
    check_kind: bool,
) -> Result<()> {
    let len = std::fs::metadata(out).map(|m| m.len()).unwrap_or(0);
    if len == 0 {
        return Err(anyhow!("video:track_incomplete: the finished file is empty"));
    }
    // The kind its name says, read from the file's first bytes: an MP4/M4A, a WebM/MKV.
    let kind = out
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    let mut head = [0u8; 12];
    let read = std::fs::File::open(out)
        .and_then(|mut f| std::io::Read::read_exact(&mut f, &mut head))
        .is_ok();
    if !read {
        return Err(anyhow!("video:track_incomplete: the finished file cannot be read"));
    }
    let mp4 = matches!(
        head[4..8],
        [b'f', b't', b'y', b'p']
            | [b'm', b'o', b'o', b'v']
            | [b'm', b'd', b'a', b't']
            | [b'f', b'r', b'e', b'e']
            | [b'w', b'i', b'd', b'e']
            | [b's', b'k', b'i', b'p']
    );
    let webm = head[..4] == [0x1A, 0x45, 0xDF, 0xA3];
    let ok = match kind.as_str() {
        "mp4" | "m4a" | "m4v" | "mov" => mp4,
        "webm" | "mkv" => webm,
        _ => true,
    };
    if check_kind && !ok {
        return Err(anyhow!("video:track_incomplete: the finished file is not the {kind} it is named as"));
    }
    // Tiny although its tracks were substantial: no such file is a success.
    if inputs_len >= TRACK_JUDGED_FROM && len < TRACK_MIN_ABSOLUTE {
        return Err(anyhow!("video:track_incomplete: the finished file is {len} bytes"));
    }
    Ok(())
}

/// The fresh address of a stream whose token expired: the same format, in the same role, from
/// the page's new answer (and the stream spec to download it with).
fn refreshed_stream(
    info: &rism_video::VideoInfo,
    r: &rism_video::StreamRefresh,
    s: &rism_video::StreamSpec,
) -> Option<(Url, rism_video::StreamSpec)> {
    let f = info.formats.iter().find(|f| f.format_id == r.format_id)?;
    let url = Url::parse(f.url.as_deref()?).ok()?;
    let mut again = s.clone();
    again.url = url.to_string();
    Some((url, again))
}

/// Forgets a page's remembered whole result, so the next read is a request (a stream token
/// behind it was refused: the answer is stale).
pub(crate) fn invalidate_page(core: &Core, page_url: &str) {
    let mut st = core.0.state.lock();
    st.resolver_answers.remove(page_url);
    st.video_probes.remove(page_url);
}

/// There isn't room on the disk to put a video together (#49). The downloaded streams stay, so a
/// retry after making room only puts them together.
#[derive(Debug)]
pub(crate) struct NotEnoughSpace {
    needed: u64,
    free: u64,
}

impl std::fmt::Display for NotEnoughSpace {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let gb = |b: u64| b as f64 / 1e9;
        write!(
            f,
            "Not enough free disk space to put the video together: it needs about {:.1} GB, \
             {:.1} GB is free",
            gb(self.needed),
            gb(self.free)
        )
    }
}

impl std::error::Error for NotEnoughSpace {}

/// Putting a video's streams together writes a file about as big as they are, next to them;
/// with less room ffmpeg filled the disk to the last byte (#49). Checked before it starts.
fn check_room_to_merge(post: &rism_video::PostProcess) -> Result<()> {
    // Room for ffmpeg's own files and the file system; small streams always fit in it.
    const MARGIN: u64 = 64 << 20;
    let streams: u64 = post
        .inputs
        .iter()
        .filter_map(|i| i.path.as_ref())
        .filter_map(|p| std::fs::metadata(p).ok())
        .map(|m| m.len())
        .sum();
    let dir = post.output_path.parent().unwrap_or(Path::new("."));
    room_to_merge(streams + MARGIN, crate::platform::available_space(dir))?;
    Ok(())
}

/// Whether this device can finish the plan's post-process step at all. `video.is_embedded()`
/// says the bundled runtime is in place; on it there is no ffmpeg to download, so the only
/// finishers are the runtime's own (save the track, the engine's MP4 muxer, and — 0.7 — the
/// bundled audio converter). A plan none of them can finish is refused before the download.
fn finishable_before_download(
    post: &rism_video::PostProcess,
    video: &rism_video::VideoService,
) -> Result<()> {
    if rism_video::embedded::finishable_on_device(
        post,
        video.embedded_runtime().and_then(|rt| rt.ffmpeg).as_ref(),
    ) {
        return Ok(());
    }
    // Not a finish this device can do (the same words the post-process step would say,
    // said BEFORE any byte is fetched): one finished file / Audio · Original.
    let err = rism_video::embedded::unfinishable_error(post);
    Err(anyhow!("{}", err))
}

/// `needed` bytes against what's `free` (unknown: assumed enough).
fn room_to_merge(needed: u64, free: Option<u64>) -> std::result::Result<(), NotEnoughSpace> {
    match free {
        Some(free) if free < needed => Err(NotEnoughSpace { needed, free }),
        _ => Ok(()),
    }
}

/// Installs yt-dlp and deno on first use, and Rism's own yt-dlp when the system's is too old for
/// YouTube (#43). Offline, an old yt-dlp still works for other sites, so only a tool that is
/// still missing is an error.
async fn prepare_video_tools(core: &Core) -> Result<()> {
    let video = &core.0.video;
    // Android runs the runtime bundled in the APK: there is nothing to download, and no
    // deno or ffmpeg download could be used there anyway.
    if video.is_embedded() {
        return Ok(());
    }
    if !video.needs_tools().await {
        return Ok(());
    }
    let c = core.clone();
    let installed = video
        .ensure_tools(move |p| {
            c.emit(CoreEvent::ToolsProgress {
                tool: format!("{:?}", p.tool).to_lowercase(),
                downloaded: p.downloaded,
                total: p.total,
            })
        })
        .await;
    if let Err(e) = installed {
        let status = video.tool_status().await;
        if status.yt_dlp.path.is_none() || status.deno.path.is_none() {
            return Err(anyhow!("{e}"));
        }
        tracing::warn!("{e}; using the yt-dlp that is there");
    }
    Ok(())
}

/// A part's piece of one stream: the bytes around the part, and the stream's header that makes
/// them a playable file.
struct PartPiece {
    /// The stream's header (see [`rism_video::index::MediaIndex::init`]).
    init: Vec<u8>,
    /// Bytes `[from, to)` of the stream.
    from: u64,
    to: u64,
    /// Seconds at which the pieces start (on a keyframe, at or before the part).
    start: f64,
    /// The temp file the bytes are downloaded to (named after the range, so a resumed download
    /// only continues the same bytes).
    body: String,
}

/// Where the part sits in each media stream of the plan, by the stream's file name. A stream
/// without an index at its start is an error: the caller goes back to yt-dlp.
async fn find_part(
    core: &Core,
    plan: &rism_video::AcceleratedPlan,
    cut: &rism_video::Cut,
    temp: &Path,
) -> Result<HashMap<String, PartPiece>> {
    use rism_video::index::{self, IndexError};
    let settings = core.settings();
    let engine_err = |e: EngineError| anyhow!("{}", e.user_message());
    let mut out = HashMap::new();
    for s in &plan.streams {
        if !matches!(
            s.role,
            StreamRole::Video | StreamRole::Audio | StreamRole::Muxed
        ) {
            continue;
        }
        let url = Url::parse(&s.url).context("stream URL")?;
        let mut req = DownloadRequest::new(url, temp.to_path_buf());
        req.headers = s.headers.clone();
        req.proxy = Some(proxy_for(&settings, &req.url));
        let mut file = core.0.engine.remote_file(&req).map_err(engine_err)?;
        let mut head = file.read(0, index::HEAD).await.map_err(engine_err)?;
        let ix = loop {
            match index::parse(&head, file.size()) {
                Ok(ix) => break ix,
                Err(IndexError::NeedMore(n)) if n <= index::MAX_HEAD && n > head.len() as u64 => {
                    let more = file
                        .read(head.len() as u64, n - head.len() as u64)
                        .await
                        .map_err(engine_err)?;
                    if more.is_empty() {
                        return Err(anyhow!("the stream ends before its index"));
                    }
                    head.extend_from_slice(&more);
                }
                Err(e) => return Err(anyhow!("{e}")),
            }
        };
        let span = ix
            .span(cut.start, cut.start + cut.length)
            .ok_or_else(|| anyhow!("the part is not in the stream's index"))?;
        tracing::info!(
            "part {:.2}-{:.2} s: {} bytes {}-{} ({:.1} of {:.1} MB), from {:.2} s",
            cut.start,
            cut.start + cut.length,
            s.file_name,
            span.from,
            span.to,
            (span.to - span.from) as f64 / 1e6,
            file.size().unwrap_or(0) as f64 / 1e6,
            span.start
        );
        out.insert(
            s.file_name.clone(),
            PartPiece {
                init: ix.init,
                from: span.from,
                to: span.to,
                start: span.start,
                body: format!("{}.{}-{}.piece", s.file_name, span.from, span.to),
            },
        );
    }
    if out.is_empty() {
        return Err(anyhow!("no stream to cut the part from"));
    }
    Ok(out)
}

/// Writes `temp/name`: the stream's header followed by its downloaded pieces.
async fn join_piece(temp: &Path, name: &str, p: &PartPiece) -> Result<()> {
    use tokio::io::AsyncWriteExt;
    let body = temp.join(&p.body);
    let mut out = tokio::fs::File::create(temp.join(name)).await?;
    out.write_all(&p.init).await?;
    let mut src = tokio::fs::File::open(&body).await?;
    tokio::io::copy(&mut src, &mut out).await?;
    out.flush().await?;
    drop(src);
    let _ = tokio::fs::remove_file(&body).await;
    Ok(())
}

fn stage_label(stage: Stage) -> &'static str {
    match stage {
        Stage::Merging => "Merging video and audio",
        Stage::Cutting => "Cutting the part",
        Stage::ExtractingAudio => "Extracting audio",
        Stage::Converting => "Converting",
        Stage::EmbeddingSubtitles => "Embedding subtitles",
        Stage::EmbeddingThumbnail => "Embedding thumbnail",
        Stage::EmbeddingMetadata => "Writing metadata",
        Stage::SponsorBlock => "Applying SponsorBlock",
        Stage::Moving => "Moving file",
        _ => "Post-processing",
    }
}

/// The first line of the finishing stage, before the finisher reports its own progress (1.0).
/// A sound-only job that is really converted (the chip differs from the track's own file
/// type) says "Converting" from its first moment — never "Muxing", a word for a video whose
/// two tracks are put together. The 0.9 phone never saw a Converting stage at all.
pub(crate) fn post_stage_label(post: &rism_video::PostProcess, cutting: bool) -> &'static str {
    if cutting {
        return "Cutting the part";
    }
    match post.audio_conversion.as_ref() {
        Some(conv) => {
            let have = post
                .inputs
                .iter()
                .find(|i| matches!(i.role, StreamRole::Audio | StreamRole::Muxed))
                .map(|i| i.ext.as_str())
                .unwrap_or_default();
            // The same file type: the finish is a rename, nothing an encoder does.
            if rism_video::choices::saves_as_is(conv.format, have, conv.bitrate_kbps) {
                "Moving file"
            } else {
                "Converting"
            }
        }
        None => "Muxing with ffmpeg",
    }
}

/// How far a conversion is, as the share the progress bar follows (1.3). The core used to say
/// the percent only in the text (`detail = "Converting 22%"`), and the card — which reads the
/// share, not the text — stayed on "Processing · 0.0 % · 0 B" while the sheet parsed 22 % out
/// of that text (Rez's 1.2 phone). One reading for every view: the converter's percent goes
/// into `fraction` as well. `None` for any other stage (a merge, a cut) and until the encoder
/// reports a percent.
fn conversion_share(stage: Stage, percent: Option<f64>) -> Option<f64> {
    if stage != Stage::Converting {
        return None;
    }
    percent.map(|v| (v / 100.0).clamp(0.0, 1.0))
}

/// Mark a temp folder hidden on Windows (dot-folders are hidden elsewhere already).
fn hide_dir(_path: &Path) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = std::process::Command::new("attrib")
            .arg("+h")
            .arg(_path)
            .creation_flags(0x0800_0000)
            .status();
    }
}

fn output_options(
    spec: &serde_json::Value,
    item: &DownloadItem,
    settings: &Settings,
) -> OutputOptions {
    let v = &settings.video;
    let mut o = OutputOptions {
        container: match v.container.as_str() {
            "mkv" => Container::Mkv,
            "webm" => Container::Webm,
            _ => Container::Mp4,
        },
        audio_format: match v.audio_format.as_str() {
            "mp3" => AudioFormat::Mp3,
            "opus" => AudioFormat::Opus,
            "flac" => AudioFormat::Flac,
            "wav" => AudioFormat::Wav,
            _ => AudioFormat::M4a,
        },
        embed_subtitles: v.embed_subtitles,
        write_subtitles: v.write_subtitles,
        subtitle_format: if v.subtitle_format == "original" {
            SubtitleFiles::Original
        } else {
            SubtitleFiles::Srt
        },
        sub_langs: v
            .subtitle_langs
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect(),
        auto_subtitles: v.auto_subtitles,
        embed_thumbnail: v.embed_thumbnail,
        embed_metadata: v.embed_metadata,
        embed_chapters: v.embed_chapters,
        output_dir: item.save_dir.clone(),
        ..OutputOptions::default()
    };
    o.sponsorblock.mode = match v.sponsorblock {
        settings::SponsorBlock::Off => SponsorBlockMode::Off,
        settings::SponsorBlock::Mark => SponsorBlockMode::Mark,
        settings::SponsorBlock::Remove => SponsorBlockMode::Remove,
    };
    // Per-download overrides chosen in the video dialog.
    if let Some(overrides) = spec.get("options").filter(|o| o.is_object()) {
        let mut merged = serde_json::to_value(&o).unwrap_or_default();
        if let (Some(m), Some(over)) = (merged.as_object_mut(), overrides.as_object()) {
            for (k, val) in over {
                m.insert(k.clone(), val.clone());
            }
        }
        if let Ok(parsed) = serde_json::from_value::<OutputOptions>(merged) {
            o = parsed;
        }
        o.output_dir = item.save_dir.clone();
    }
    // Only a part of the video (picked in the video dialog; kept with the job for retries).
    o.section = spec
        .get("section")
        .cloned()
        .and_then(|v| serde_json::from_value(v).ok());
    // Name the output after the list entry so both stay in sync.
    let stem = Path::new(&item.file_name)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    if !stem.is_empty() {
        o.file_template = format!("{}.%(ext)s", stem.replace('%', "%%"));
    }
    o
}

/// The stored choice if its formats still exist, else the closest match by height/kind.
fn pick_choice(choices: &[Choice], stored: Option<&Choice>, settings: &Settings) -> Option<Choice> {
    if let Some(s) = stored {
        if let Some(c) = choices.iter().find(|c| c.id == s.id) {
            return Some(c.clone());
        }
        if s.kind == ChoiceKind::Audio {
            return choices
                .iter()
                .find(|c| c.kind == ChoiceKind::Audio && c.audio_format == s.audio_format)
                .or_else(|| choices.iter().find(|c| c.kind == ChoiceKind::Audio))
                .cloned()
                .or_else(|| Some(s.clone()));
        }
        let h = s.height.unwrap_or(u32::MAX);
        return choices
            .iter()
            .filter(|c| c.kind == ChoiceKind::Video && c.height.unwrap_or(0) <= h)
            .find(|c| c.hdr == s.hdr)
            .or_else(|| choices.iter().find(|c| c.kind == ChoiceKind::Video))
            .cloned()
            .or_else(|| Some(s.clone()));
    }
    let max = if settings.video.preferred_height == 0 {
        u32::MAX
    } else {
        settings.video.preferred_height
    };
    choices
        .iter()
        .filter(|c| c.kind == ChoiceKind::Video && !c.hdr && c.height.unwrap_or(0) <= max)
        .chain(choices.iter())
        .next()
        .cloned()
}

// ----- torrent ------------------------------------------------------------------------------

/// Whether a torrent item is finished and still seeding (so the session must keep it across a
/// restart, instead of forgetting it like a finished download). Only with the setting on.
pub(crate) fn seeds_after_complete(item: &DownloadItem, seed_after_complete: bool) -> bool {
    seed_after_complete && item.kind == ItemKind::Torrent && item.status == Status::Completed
}

/// Connected peers that have sent data: what other clients count as seeds.
pub(crate) fn count_seeds(peers: &[rism_torrent::TorrentPeer]) -> usize {
    peers.iter().filter(|p| p.downloaded > 0).count()
}

/// What happens to a torrent once it finished downloading.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PostComplete {
    /// Take it out of the session; the files stay as they are (the default).
    Stop,
    /// Leave it in the session so it uploads to peers (`downloads.seed_after_complete`).
    Seed,
}

/// The torrent job's decision when its torrent completes. Off by default: a finished torrent
/// leaves the session, which keeps the phone's battery and data plan untouched.
pub(crate) fn on_complete_action(seed_after_complete: bool) -> PostComplete {
    if seed_after_complete {
        PostComplete::Seed
    } else {
        PostComplete::Stop
    }
}

/// Files a finished torrent where each of its files belongs (see [`super::torrent_sort`]),
/// with the videos' subtitles embedded into them. Returns the item's new path. The work
/// runs off the async runtime's threads: a film is GBs, and embedding rewrites it.
pub(crate) async fn sort_torrent_files(core: &Core, id: &str, files: &[PathBuf]) -> Option<PathBuf> {
    let settings = core.settings();
    let categories = core.0.state.lock().categories.clone();
    let plan = super::torrent_sort::plan(
        files,
        &categories,
        &settings.downloads.default_dir,
        settings.downloads.use_category_folders,
    );
    let files: Vec<PathBuf> = files.to_vec();
    let outcome = tokio::task::spawn_blocking(move || {
        super::torrent_sort::apply(&plan, &|video, subs| {
            let tracks: Vec<rism_engine::mp4mux::SubtitleTrack> = subs
                .iter()
                .filter_map(|s| {
                    let bytes = std::fs::read(s).ok()?;
                    let cues = rism_engine::mp4mux::parse_srt_vtt(&bytes).ok()?;
                    Some(rism_engine::mp4mux::SubtitleTrack {
                        language: super::torrent_sort::subtitle_language(s),
                        cues,
                    })
                })
                .filter(|t| !t.cues.is_empty())
                .collect();
            if tracks.is_empty() {
                return Err("no readable subtitles".into());
            }
            // Styling tags (`<i>`, `{n8}`) are dropped when the text goes into the MP4: the
            // words and their timing are kept. Said once, when there was any to drop.
            if subs.iter().any(|f| {
                std::fs::read_to_string(f)
                    .map(|t| t.contains('<') || t.contains('{'))
                    .unwrap_or(false)
            }) {
                tracing::info!("subtitle styling tags were dropped while embedding");
            }
            let tmp = video.with_extension("rism-embed.mp4");
            let r = rism_engine::mp4mux::embed_subtitles(video, &tracks, &tmp);
            match r {
                Ok(()) => {
                    if std::fs::rename(&tmp, video).is_err() {
                        let _ = std::fs::remove_file(&tmp);
                        return Err("could not replace the video".into());
                    }
                    Ok(())
                }
                Err(e) => {
                    let _ = std::fs::remove_file(&tmp);
                    Err(e.to_string())
                }
            }
        })
    })
    .await;
    let outcome = match outcome {
        Ok(o) => o,
        Err(e) => {
            tracing::warn!(id, "filing the torrent's files panicked: {e}");
            return None;
        }
    };
    let main = outcome.path.clone();
    let categories = core.0.state.lock().categories.clone();
    core.with_item(id, |i| {
        if let Some(p) = &outcome.path {
            let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            // The item is filed as what its main file is: a torrent of songs is Music.
            i.category = crate::categories::classify(&categories, &name);
            i.file_name = name;
            i.save_dir = p.parent().map(|d| d.to_path_buf()).unwrap_or_default();
        }
        // Every file with its category, for the platform to publish each one where it goes;
        // and what could not be done as asked, as information (the download did complete).
        let filed: Vec<serde_json::Value> = outcome
            .files
            .iter()
            .map(|(category, path)| serde_json::json!({ "category": category, "path": path }))
            .collect();
        if let Some(obj) = i.request.as_mut().and_then(|r| r.as_object_mut()) {
            obj.insert("filed".into(), serde_json::Value::Array(filed));
            if !outcome.notes.is_empty() {
                obj.insert("filedNotes".into(), serde_json::json!(outcome.notes));
            }
        }
    });
    for note in &outcome.notes {
        tracing::info!(id, "torrent filed: {note}");
    }
    if let Some(updated) = core.item(id) {
        core.emit(CoreEvent::ItemUpdated(updated));
    }
    main
}

pub(crate) struct TorrentJob {
    hash: Mutex<Option<String>>,
    stop: CancellationToken,
    last: Mutex<Option<rism_torrent::TorrentProgress>>,
    rates: Mutex<PeerRates>,
}

/// Bytes each peer had sent at the last measurement, and the speeds it gave.
#[derive(Default)]
struct PeerRates {
    at: Option<Instant>,
    bytes: HashMap<String, u64>,
    speed: HashMap<String, u64>,
}

impl PeerRates {
    /// Measures again when the last measurement is old enough to give a steady speed (the
    /// details are read by several views), then returns each peer's speed.
    fn update(&mut self, now: Instant, peers: &[rism_torrent::TorrentPeer]) {
        let elapsed = self.at.map(|at| now.duration_since(at).as_secs_f64());
        if elapsed.is_some_and(|e| e < 0.4) {
            return;
        }
        self.speed = match elapsed {
            Some(e) => peers
                .iter()
                .filter_map(|p| {
                    let before = *self.bytes.get(&p.address)?;
                    Some((
                        p.address.clone(),
                        (p.downloaded.saturating_sub(before) as f64 / e) as u64,
                    ))
                })
                .collect(),
            None => HashMap::new(),
        };
        self.bytes = peers
            .iter()
            .map(|p| (p.address.clone(), p.downloaded))
            .collect();
        self.at = Some(now);
    }
}
impl TorrentJob {
    fn spawn(core: &Core, item: &DownloadItem) -> Job {
        let job = Arc::new(TorrentJob {
            hash: Mutex::new(torrent_hash(item)),
            stop: CancellationToken::new(),
            last: Mutex::new(None),
            rates: Mutex::new(PeerRates::default()),
        });
        let j = job.clone();
        let core = core.clone();
        let item = item.clone();
        tokio::spawn(async move {
            let result = j.run(&core, &item).await;
            let result = match result {
                Ok(Some((path, size))) => JobResult::Completed { path, size },
                Ok(None) => JobResult::Paused { resume: None },
                Err(e) => JobResult::Failed {
                    error: format!("{e:#}"),
                    resume: None,
                    resumable: Some(true),
                },
            };
            let _ = core.0.outcomes.send(JobOutcome {
                id: item.id.clone(),
                result,
            });
        });
        Job::Torrent(job)
    }

    fn stop(&self, _kind: StopKind) {
        self.stop.cancel();
    }

    fn details(&self, core: &Core) -> Option<TorrentDetails> {
        let engine = core.0.torrent.get()?;
        let hash = self.hash.lock().clone()?;
        let peers = engine.peers(&hash);
        let seeds = count_seeds(&peers);
        let progress = engine.progress(&hash);
        let mut rates = self.rates.lock();
        rates.update(Instant::now(), &peers);
        Some(TorrentDetails {
            known: progress.as_ref().map_or(0, |p| p.peers_known),
            pieces: engine.pieces(&hash, PIECE_RUNS),
            uploaded: progress.as_ref().map_or(0, |p| p.uploaded),
            upload_speed: progress.as_ref().map_or(0, |p| p.upload_speed),
            seeds: seeds as u32,
            peers: peers
                .into_iter()
                .map(|p| PeerInfo {
                    speed: rates.speed.get(&p.address).copied().unwrap_or(0),
                    address: p.address,
                    client: p.client,
                    downloaded: p.downloaded,
                })
                .collect(),
        })
    }

    fn progress(&self, item: &DownloadItem) -> Progress {
        let last = self.last.lock().clone();
        match last {
            Some(p) => Progress {
                id: item.id.clone(),
                status: match p.state {
                    rism_torrent::TorrentState::Initializing => Status::Connecting,
                    _ => Status::Downloading,
                },
                downloaded: p.downloaded,
                size: Some(p.total).filter(|t| *t > 0).or(item.size),
                speed: p.download_speed,
                eta_secs: p.eta_secs,
                connections: p.peers,
                detail: Some(match p.state {
                    rism_torrent::TorrentState::Initializing => {
                        "Checking existing data".to_string()
                    }
                    _ => format!("{} peers", p.peers),
                }),
                fraction: None,
            },
            None => Progress {
                id: item.id.clone(),
                status: Status::Connecting,
                downloaded: item.downloaded,
                size: item.size,
                detail: Some("Fetching metadata".into()),
                ..Default::default()
            },
        }
    }

    /// Returns `Ok(Some(..))` when finished, `Ok(None)` when paused by the user.
    async fn run(&self, core: &Core, item: &DownloadItem) -> Result<Option<(PathBuf, u64)>> {
        let engine = core.torrent_engine().await?;
        let spec = item.request.clone().unwrap_or_default();
        let existing = self.hash.lock().clone();
        // The files the torrent downloads, as far as this job knows (`None`: not known, as
        // after a resume). A choice saved since (#314) is applied once the torrent runs.
        let mut applied: Option<Option<Vec<usize>>> = None;
        // A torrent that finished while seeding stayed in the session. Starting its item afresh
        // (Download again, or a resume after the files were removed) must really download again:
        // take the finished one out first so its files are released and it is added anew below.
        // A finished item being started (seeding resumed after a restart) keeps the session's.
        let existing = match existing.filter(|h| engine.is_managed(h)) {
            Some(h)
                if item.status != Status::Completed
                    && engine.progress(&h).is_some_and(|p| p.finished) =>
            {
                engine.remove(&h, false).await?;
                None
            }
            other => other,
        };
        let hash = match existing.filter(|h| engine.is_managed(h)) {
            Some(h) => {
                engine.resume(&h).await?;
                h
            }
            None => {
                let source = torrent_source(item)?;
                let only = only_files(&spec);
                applied = Some(only.clone());
                tokio::fs::create_dir_all(&item.save_dir).await?;
                let h = tokio::select! {
                    r = engine.add(&source, &item.save_dir, only, false) => r?,
                    _ = self.stop.cancelled() => return Ok(None),
                };
                core.with_item(&item.id, |i| {
                    if let Some(obj) = i.request.as_mut().and_then(|r| r.as_object_mut()) {
                        obj.insert("infoHash".into(), serde_json::json!(h));
                    }
                });
                h
            }
        };
        *self.hash.lock() = Some(hash.clone());
        let started = Instant::now();
        let mut stall = rism_torrent::StallWatch::new(started);
        let mut files_checked = started;
        loop {
            if let Some(p) = engine.progress(&hash) {
                if matches!(
                    p.state,
                    rism_torrent::TorrentState::Downloading | rism_torrent::TorrentState::Seeding
                ) && files_checked.elapsed() >= Duration::from_secs(2)
                {
                    files_checked = Instant::now();
                    let wanted = core
                        .item(&item.id)
                        .and_then(|i| i.request.as_ref().and_then(only_files));
                    if applied.as_ref() != Some(&wanted) {
                        let files = match &wanted {
                            Some(f) => f.clone(),
                            None => engine
                                .meta(&hash)
                                .map(|m| m.files.iter().map(|f| f.index).collect())
                                .unwrap_or_default(),
                        };
                        if files.is_empty() {
                            applied = Some(wanted);
                        } else {
                            match engine.set_only_files(&hash, &files).await {
                                Ok(()) => applied = Some(wanted),
                                Err(e) => tracing::debug!(id = %item.id, "torrent files: {e:#}"),
                            }
                        }
                    }
                }
                // The torrent's name is the sender's: as the item's file name it must be one
                // name, not a path (GHSA-p4jr-mgjh-7vfr).
                if let Some(name) = p.name.as_deref().map(super::sanitize_name)
                    && (item.file_name.starts_with("magnet") || item.file_name.is_empty())
                {
                    core.with_item(&item.id, |i| i.file_name = name.clone());
                }
                if p.finished {
                    let mut path = match engine.meta(&hash) {
                        Some(meta) => rism_torrent::content_path(&item.save_dir, &meta),
                        None => item.save_dir.join(super::sanitize_name(
                            p.name.as_deref().unwrap_or(&item.file_name),
                        )),
                    };
                    if on_complete_action(core.settings().downloads.seed_after_complete) == PostComplete::Stop {
                        // Default (off): stop seeding once complete. The torrent leaves the
                        // session (its files stay): only pausing it kept the files open, and the
                        // session loaded it again at the next start and brought deleted files
                        // back (#82).
                        // The torrent is out of the session and its files are free: file them
                        // where they belong (a song under Music, a film under Video with its
                        // subtitles inside). A torrent still seeding keeps them in place: the
                        // session holds them open.
                        let meta = engine.meta(&hash);
                        if engine.remove(&hash, false).await.is_ok()
                            && let Some(meta) = meta
                        {
                            let content = rism_torrent::content_path(&item.save_dir, &meta);
                            let files: Vec<PathBuf> = match meta.files.as_slice() {
                                [_single] => vec![content.clone()],
                                _ => meta.files.iter().map(|f| content.join(&f.path)).collect(),
                            };
                            if let Some(sorted) = sort_torrent_files(core, &item.id, &files).await {
                                path = sorted;
                            }
                        } else if engine.is_managed(&hash) {
                            let _ = engine.pause(&hash).await;
                        }
                    } else {
                        // Opt-in seeding: the torrent stays live in the session and uploads to
                        // peers. This job still ends here (the item is Completed, the foreground
                        // service may stop); the session owns the seeded torrent from now on.
                        tracing::info!(id = %item.id, "torrent complete; seeding (setting on)");
                    }
                    *self.hash.lock() = None;
                    return Ok(Some((path, p.total)));
                }
                if p.state == rism_torrent::TorrentState::Error {
                    return Err(anyhow!(p.error.unwrap_or_else(|| "torrent error".into())));
                }
                if stall.check(Instant::now(), &p) {
                    tracing::info!(id = %item.id, "torrent stalled; connecting to its peers again");
                    if let Err(e) = engine.restart(&hash).await {
                        tracing::warn!(id = %item.id, "could not restart a stalled torrent: {e:#}");
                    }
                }
                *self.last.lock() = Some(p);
            } else if started.elapsed() > Duration::from_secs(5) && !engine.is_managed(&hash) {
                return Err(anyhow!("the torrent was removed"));
            }
            tokio::select! {
                _ = tokio::time::sleep(Duration::from_millis(500)) => {}
                _ = self.stop.cancelled() => {
                    let _ = engine.pause(&hash).await;
                    return Ok(None);
                }
            }
        }
    }
}

// ----- video probing for the UI & tools -----------------------------------------------------

/// How long a page's probe answers new requests (the in-page menu opening again, the video
/// window); the download itself still probes fresh.
pub(crate) const PROBE_REUSE: Duration = Duration::from_secs(600);
/// How long a probe stays for a format picked later in the in-page menu.
pub(crate) const PROBE_KEEP: Duration = Duration::from_secs(1800);
/// Most probes kept at once. One YouTube probe holds every format and caption track (up to a
/// few MB), and resting the pointer on a video probes it, so browsing a feed kept adding them
/// (#186).
const PROBE_CACHE_MAX: usize = 16;

/// Keeps a page's probe for reuse, dropping expired ones and, past [`PROBE_CACHE_MAX`], the
/// oldest.
pub(crate) fn remember_probe(
    probes: &mut HashMap<String, (std::time::Instant, serde_json::Value)>,
    page_url: &str,
    probe: serde_json::Value,
) {
    probes.retain(|_, (at, _)| at.elapsed() < PROBE_KEEP);
    while probes.len() >= PROBE_CACHE_MAX && !probes.contains_key(page_url) {
        let Some(oldest) = probes
            .iter()
            .min_by_key(|(_, (at, _))| *at)
            .map(|(k, _)| k.clone())
        else {
            break;
        };
        probes.remove(&oldest);
    }
    probes.insert(page_url.to_string(), (std::time::Instant::now(), probe));
}

fn recent_probe(core: &Core, page_url: &str) -> Option<serde_json::Value> {
    let st = core.0.state.lock();
    st.video_probes
        .get(page_url)
        .filter(|(at, _)| at.elapsed() < PROBE_REUSE)
        .map(|(_, p)| p.clone())
}

/// The site the resolver reads `url` for (YouTube, Instagram), or `None` for any other page.
pub(crate) fn resolver_site(page_url: &str) -> Option<&'static str> {
    let site = rism_video::resolver::site_of(page_url)?;
    rism_video::resolver::ALLOWED_SITES
        .contains(&site)
        .then_some(site)
}

/// Why a page the resolver serves could not be read: the resolver's own error, or the
/// cancellation of the wait for it. One sentence each, to the user; the detail to the log.
#[derive(Debug)]
pub(crate) enum PageReadError {
    Resolver(rism_video::resolver::ResolveError),
    Cancelled,
}

impl From<rism_video::resolver::ResolveError> for PageReadError {
    fn from(e: rism_video::resolver::ResolveError) -> Self {
        PageReadError::Resolver(e)
    }
}

/// An error like any other, so `?` carries it into an `anyhow::Error` (the probe path) as
/// well as being formatted by hand (the job path). CI run #22: `Display` alone was not enough.
impl std::error::Error for PageReadError {}

impl std::fmt::Display for PageReadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            // The code is what the UI keys its own translated sentence on.
            PageReadError::Resolver(e) => write!(f, "{}", e.code()),
            PageReadError::Cancelled => write!(f, "cancelled"),
        }
    }
}

/// Sends one request to the resolver: a test's stand-in transport receives it where the
/// HTTPS client would make it; the app's client speaks the deployed contract (`/quick` first,
/// `GET <job path>` for a menu's background extract, `/resolve` for the whole result).
async fn ask_resolver(
    core: &Core,
    request: super::ResolverRequest,
) -> std::result::Result<super::ResolverReply, PageReadError> {
    core.0
        .resolver_calls
        .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let transport = core.0.resolver.lock().clone();
    match transport {
        Some(t) => Ok(t(request).await?),
        None => real_resolver(request).await,
    }
}

/// The resolver over HTTPS, exactly as the deployed contract has it.
async fn real_resolver(
    request: super::ResolverRequest,
) -> std::result::Result<super::ResolverReply, PageReadError> {
    use rism_video::resolver::{Poll, ResolveError};
    let base = rism_video::resolver::resolver_base().map_err(|e| {
        tracing::warn!("resolver base is unusable: {e}");
        ResolveError::NoClient
    })?;
    let client = rism_video::resolver::resolver_client()?;
    Ok(match request {
        super::ResolverRequest::Quick { url } => {
            super::ResolverReply::Answer(rism_video::resolver::quick(&client, &base, &url).await?)
        }
        super::ResolverRequest::Resolve { url } => {
            super::ResolverReply::Answer(rism_video::resolver::resolve(&client, &base, &url).await?)
        }
        super::ResolverRequest::Poll { path } => {
            match rism_video::resolver::poll(&client, &base, &path).await? {
                Poll::Pending => super::ResolverReply::Pending,
                Poll::Ready(a) => super::ResolverReply::Answer(a),
            }
        }
    })
}

/// The resolver's base address, as the video backend builds stream addresses from it. The
/// answer's own `download_url` is absolute, so only the shape matters when the configured
/// address is unusable.
fn resolver_base_or_default() -> String {
    rism_video::resolver::resolver_base()
        .unwrap_or_else(|_| rism_video::resolver::DEFAULT_RESOLVER_URL.to_string())
}

/// The resolver's whole answer, remembered as the page's result. It replaces the menu; a menu
/// never replaces it (that is [`keep_menu`]).
fn keep_full(
    core: &Core,
    page_url: &str,
    answer: &rism_video::resolver::ResolveAnswer,
) -> std::result::Result<Box<rism_video::VideoInfo>, PageReadError> {
    use rism_video::resolver::ResolveError;
    let base = resolver_base_or_default();
    let info = rism_video::resolver::answer_to_video_info(answer, page_url, &base);
    let probe = serde_json::to_value(Probe::Video(Box::new(info.clone())))
        .map_err(|_| ResolveError::BadAnswer)?;
    let mut st = core.0.state.lock();
    let entry = st.resolver_answers.entry(page_url.to_string()).or_default();
    entry.full = Some((std::time::Instant::now(), Box::new(info.clone())));
    entry.menu = None;
    entry.job_path = None;
    entry.polling = false;
    // The same probe cache the yt-dlp flow uses, so everything that reads a page's formats
    // (a retry, the IPC "video" handler) finds the whole result and never the menu.
    remember_probe(&mut st.video_probes, page_url, probe);
    Ok(Box::new(info))
}

/// A quick menu, remembered as exactly that — and only while nothing fuller is there.
fn keep_menu(
    core: &Core,
    page_url: &str,
    answer: &rism_video::resolver::ResolveAnswer,
) -> Box<rism_video::VideoInfo> {
    let base = resolver_base_or_default();
    // The menu lists its qualities; their addresses come with the whole answer.
    let info = rism_video::resolver::answer_to_menu(answer, page_url, &base);
    let mut st = core.0.state.lock();
    let entry = st.resolver_answers.entry(page_url.to_string()).or_default();
    if entry.full.is_none() {
        entry.menu = Some((std::time::Instant::now(), Box::new(info.clone())));
        entry.job_path = answer.job_path().map(str::to_string);
    }
    Box::new(info)
}

/// The page's remembered whole result, while it is fresh (the server keeps a page ten
/// minutes; a stream token behind it lives about as long).
fn fresh_full(core: &Core, page_url: &str) -> Option<Box<rism_video::VideoInfo>> {
    let st = core.0.state.lock();
    let (at, info) = st.resolver_answers.get(page_url)?.full.as_ref()?;
    (at.elapsed() < rism_video::resolver::ANSWER_TTL).then(|| info.clone())
}

/// The page's remembered menu, while it is fresh.
fn fresh_menu(core: &Core, page_url: &str) -> Option<Box<rism_video::VideoInfo>> {
    let st = core.0.state.lock();
    let (at, info) = st.resolver_answers.get(page_url)?.menu.as_ref()?;
    (at.elapsed() < rism_video::resolver::ANSWER_TTL).then(|| info.clone())
}

/// The job a page's menu is polled at, while only the menu is there.
fn menu_job(core: &Core, page_url: &str) -> Option<String> {
    let st = core.0.state.lock();
    st.resolver_answers
        .get(page_url)
        .filter(|a| a.menu.is_some() && a.full.is_none())
        .and_then(|a| a.job_path.clone())
}

/// Whether a background poll of a page's menu is running.
fn polling(core: &Core, page_url: &str) -> bool {
    core.0
        .state
        .lock()
        .resolver_answers
        .get(page_url)
        .is_some_and(|a| a.polling)
}

/// The page's read token: a fresh one for a request that starts now (an earlier one may have
/// been cancelled when the user backed out).
fn new_page_read(core: &Core, page_url: &str) -> CancellationToken {
    let cancel = CancellationToken::new();
    core.0.page_reads.lock().insert(page_url.to_string(), cancel.clone());
    cancel
}

/// Polls a quick menu's job in the background until the whole result lands (it replaces the
/// menu and the sheet is told through [`CoreEvent::PageResolved`]), the deadline passes, the
/// user backs out, or the resolver fails.
async fn poll_until_full(core: &Core, page_url: &str, job_path: String, cancel: CancellationToken) {
    use super::ResolverReply;
    use rism_video::resolver::{POLL_DEADLINE, poll_delay};
    let started = std::time::Instant::now();
    let mut attempt = 0u32;
    // `ready`: the whole answer the job gave; anything else is why the poll ended.
    let mut outcome: std::result::Result<rism_video::resolver::ResolveAnswer, &'static str> =
        Err("cancelled");
    loop {
        attempt += 1;
        let reply = tokio::select! {
            r = ask_resolver(core, super::ResolverRequest::Poll { path: job_path.clone() }) => r,
            _ = cancel.cancelled() => break,
        };
        match reply {
            Ok(ResolverReply::Answer(answer)) if !answer.is_menu() => {
                outcome = Ok(answer);
                break;
            }
            Ok(_) => {}
            Err(e) => {
                // A failed poll is not the page's failure: the menu stays, and a download
                // that needs the whole result asks again itself.
                tracing::info!("resolver: polling {job_path} stopped: {e}");
                break;
            }
        }
        if started.elapsed() >= POLL_DEADLINE {
            tracing::info!("resolver: polling {job_path} reached its deadline");
            outcome = Err("deadline");
            break;
        }
        tokio::select! {
            _ = tokio::time::sleep(poll_delay(attempt)) => {}
            _ = cancel.cancelled() => break,
        }
    }
    {
        let mut st = core.0.state.lock();
        if let Some(entry) = st.resolver_answers.get_mut(page_url) {
            entry.polling = false;
        }
    }
    let answer = match outcome {
        Ok(answer) => answer,
        Err(why) => {
            tracing::debug!("resolver: the poll of {job_path} ended ({why})");
            return;
        }
    };
    finish_page(core, page_url, &answer, started, attempt);
}

/// The page's whole answer arrived: it is remembered (it replaces the menu) and the sheet is
/// told, with how long the whole answer took from the first request and how many polls.
pub(crate) fn finish_page(
    core: &Core,
    page_url: &str,
    answer: &rism_video::resolver::ResolveAnswer,
    started: std::time::Instant,
    polls: u32,
) {
    let took_ms = started.elapsed().as_millis() as u64;
    let probe = match keep_full(core, page_url, answer) {
        Ok(info) => serde_json::to_value(Probe::Video(info)).ok(),
        Err(e) => {
            tracing::warn!("resolver: the full answer for {page_url} was unusable: {}", e);
            None
        }
    };
    tracing::info!("resolver: the full answer for {page_url} landed after {took_ms} ms ({polls} polls)");
    core.0.page_reads.lock().remove(page_url);
    if let Some(probe) = probe {
        let _ = core.0.events.send(CoreEvent::PageResolved {
            page_url: page_url.to_string(),
            probe: current_choices(core, probe),
            took_ms,
        });
    }
}

/// Starts the background poll of a quick menu's job, once per page.
fn start_background_poll(core: &Core, page_url: &str, job_path: &str) {
    if polling(core, page_url) || fresh_full(core, page_url).is_some() {
        return;
    }
    let cancel = new_page_read(core, page_url);
    {
        let mut st = core.0.state.lock();
        if let Some(entry) = st.resolver_answers.get_mut(page_url) {
            entry.polling = true;
        }
    }
    let core = core.clone();
    let page_url = page_url.to_string();
    let job_path = job_path.to_string();
    tokio::spawn(async move {
        poll_until_full(&core, &page_url, job_path, cancel).await;
    });
}

/// Reads a page the resolver serves — the ONLY way those pages are read (0.5, 0.6): the
/// device's own yt-dlp is never run for YouTube or Instagram, so its sign-in / bot-check
/// failures cannot reach the user. A download gets the WHOLE result from here: the quick menu
/// when that is all the page has is waited out (the background extract lands in a few
/// seconds), with a ceiling. One request per page is in flight at a time. Every failure is a
/// [`PageReadError`] the UI can name; a resolver failure never turns into a local probe.
pub(crate) async fn resolve_page(
    core: &Core,
    page_url: &str,
    cancel: &CancellationToken,
) -> std::result::Result<Box<rism_video::VideoInfo>, PageReadError> {
    use super::ResolverReply;
    use rism_video::resolver::{POLL_DEADLINE, ResolveError, poll_delay};
    if resolver_site(page_url).is_none() {
        // Not a page the resolver reads; the callers check first, so this is a programming
        // error and is said as one (never shown as "the link could not be read").
        return Err(ResolveError::Refused.into());
    }
    if let Some(info) = fresh_full(core, page_url) {
        return Ok(info);
    }
    // One flight per page: a second item with the same link waits for the first's answer.
    let lock = core
        .0
        .probe_locks
        .lock()
        .entry(format!("resolve:{page_url}"))
        .or_default()
        .clone();
    let _flight = tokio::select! {
        g = lock.lock() => g,
        _ = cancel.cancelled() => return Err(PageReadError::Cancelled),
    };
    if let Some(info) = fresh_full(core, page_url) {
        // The flight that just finished cached its answer.
        return Ok(info);
    }
    let started = std::time::Instant::now();
    let mut attempt = 0u32;
    // The menu may already be here (the sheet showed it): its job is polled, not asked anew.
    let mut job = menu_job(core, page_url);
    loop {
        if cancel.is_cancelled() {
            return Err(PageReadError::Cancelled);
        }
        let reply = if let Some(path) = job.clone() {
            attempt += 1;
            tokio::select! {
                r = ask_resolver(core, super::ResolverRequest::Poll { path }) => r?,
                _ = cancel.cancelled() => return Err(PageReadError::Cancelled),
            }
        } else {
            tokio::select! {
                r = ask_resolver(core, super::ResolverRequest::Quick { url: page_url.to_string() }) => r?,
                _ = cancel.cancelled() => return Err(PageReadError::Cancelled),
            }
        };
        match reply {
            // The whole result: remembered, and it is what the download plans from.
            ResolverReply::Answer(answer) if !answer.is_menu() => {
                finish_page(core, page_url, &answer, started, attempt);
                return fresh_full(core, page_url)
                    .ok_or(PageReadError::Resolver(ResolveError::BadAnswer));
            }
            // A menu with a job behind it: keep it, and poll the job (the user picked a quality
            // meanwhile; the download goes on by itself once the result lands).
            ResolverReply::Answer(answer) if answer.job_path().is_some() => {
                keep_menu(core, page_url, &answer);
                job = answer.job_path().map(str::to_string);
            }
            // A menu with no job to poll: there is nothing fuller to wait for.
            ResolverReply::Answer(_) => return Err(PageReadError::Resolver(ResolveError::Preparing)),
            ResolverReply::Pending => {}
        }
        if started.elapsed() >= POLL_DEADLINE {
            return Err(PageReadError::Resolver(ResolveError::Preparing));
        }
        tokio::select! {
            _ = tokio::time::sleep(poll_delay(attempt.max(1))) => {}
            _ = cancel.cancelled() => return Err(PageReadError::Cancelled),
        }
    }
}

/// Probe a video page for the quality picker: a recent result is reused and a probe of the
/// same page that is already running is waited for. The qualities follow the settings as they
/// are now, also for a reused result (a container or codec picked meanwhile, #152).
pub(crate) async fn probe_video(
    core: &Core,
    page_url: &str,
    ctx: RequestContext,
) -> Result<serde_json::Value> {
    let probe = probe_video_cached(core, page_url, ctx).await?;
    Ok(current_choices(core, probe))
}

/// A video's quality list for Settings › Video's container and preferred codec; a playlist (or
/// anything that isn't a probe) is returned as it is.
pub(crate) fn current_choices(core: &Core, probe: serde_json::Value) -> serde_json::Value {
    match serde_json::from_value::<Probe>(probe.clone()) {
        Ok(Probe::Video(mut info)) => {
            // The page's formats, for the container in Settings (a resolver page keeps its
            // same-family pairs; yt-dlp's result names its choices for MP4).
            info.choices = core
                .0
                .video
                .choices(&info, wanted_container(None, &core.settings()));
            serde_json::to_value(Probe::Video(info)).unwrap_or(probe)
        }
        _ => probe,
    }
}

async fn probe_video_cached(
    core: &Core,
    page_url: &str,
    ctx: RequestContext,
) -> Result<serde_json::Value> {
    // YouTube and Instagram: the resolver reads the page, and nothing else does. The
    // device's own yt-dlp is not run for them (not first, not in parallel, not after a
    // resolver failure): its "sign in to confirm you're not a bot" never reaches the user,
    // and a resolver error is said as what it is, with a retry that asks the resolver again.
    if resolver_site(page_url).is_some() {
        let info = read_resolver_page(core, page_url).await?;
        return Ok(serde_json::to_value(Probe::Video(info))?);
    }
    if let Some(p) = recent_probe(core, page_url) {
        return Ok(p);
    }
    let lock = core
        .0
        .probe_locks
        .lock()
        .entry(page_url.to_string())
        .or_default()
        .clone();
    let res = {
        let _same_page = lock.lock().await;
        match recent_probe(core, page_url) {
            Some(p) => Ok(p),
            None => {
                core.0
                    .local_probes
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let res = run_probe_video(core, page_url, ctx).await;
                if let Ok(p) = &res {
                    remember_probe(&mut core.0.state.lock().video_probes, page_url, p.clone());
                }
                res
            }
        }
    };
    let mut locks = core.0.probe_locks.lock();
    if locks
        .get(page_url)
        .is_some_and(|l| Arc::strong_count(l) <= 2)
    {
        locks.remove(page_url);
    }
    res
}

/// Reads a resolver page for the sheet (0.6): the whole result when it is remembered or the
/// server has it cached; else the quick menu, shown at once, with its job polled in the
/// background until the whole result lands (`CoreEvent::PageResolved`). Backing out
/// (`cancel_page_read`) ends the request and the poll, and forgets the menu.
async fn read_resolver_page(
    core: &Core,
    page_url: &str,
) -> std::result::Result<Box<rism_video::VideoInfo>, PageReadError> {
    use super::ResolverReply;
    use rism_video::resolver::ResolveError;
    let started = std::time::Instant::now();
    if let Some(info) = fresh_full(core, page_url) {
        return Ok(info);
    }
    if let Some(menu) = fresh_menu(core, page_url)
        && let Some(path) = menu_job(core, page_url)
    {
        // The menu is still all there is: its job is polled again (a new sheet, or the earlier
        // poll ended), so the sheet gets the whole result when it lands.
        start_background_poll(core, page_url, &path);
        return Ok(menu);
    }
    // A fresh read: a fresh token (an earlier one may have been cancelled).
    let cancel = new_page_read(core, page_url);
    let lock = core
        .0
        .probe_locks
        .lock()
        .entry(format!("resolve:{page_url}"))
        .or_default()
        .clone();
    let reply = {
        let _flight = tokio::select! {
            g = lock.lock() => g,
            _ = cancel.cancelled() => return Err(PageReadError::Cancelled),
        };
        if let Some(info) = fresh_full(core, page_url) {
            return Ok(info);
        }
        if let Some(menu) = fresh_menu(core, page_url) {
            return Ok(menu);
        }
        // 0.8 (bug 5): a TIMEOUT is asked once more, by the read itself. The first `/quick`
        // for a page the server has not extracted yet starts that extraction; the request
        // gives up at its own ceiling (12 s) while the server is still working — and 0.7
        // then failed the link, though Retry (the same ask, a moment later) answered at once.
        // One more ask finds the page ready. Only a timeout: any other failure is the
        // resolver's own answer, and asking again would only hear it again.
        let mut asks = 0u32;
        loop {
            asks += 1;
            let reply = tokio::select! {
                r = ask_resolver(core, super::ResolverRequest::Quick { url: page_url.to_string() }) => r,
                _ = cancel.cancelled() => return Err(PageReadError::Cancelled),
            };
            match reply {
                Err(PageReadError::Resolver(ResolveError::Timeout)) if asks < 2 => {
                    tracing::info!("resolver: {page_url}: the quick menu timed out; asking once more");
                }
                other => break other,
            }
        }
    }?;
    match reply {
        ResolverReply::Answer(answer) if !answer.is_menu() => {
            finish_page(core, page_url, &answer, started, 0);
            fresh_full(core, page_url).ok_or(PageReadError::Resolver(ResolveError::Preparing))
        }
        ResolverReply::Answer(answer) => {
            let info = keep_menu(core, page_url, &answer);
            tracing::info!(
                "resolver: {page_url} showed its menu in {} ms",
                started.elapsed().as_millis()
            );
            if let Some(path) = answer.job_path().map(str::to_string) {
                start_background_poll(core, page_url, &path);
            }
            Ok(info)
        }
        // A `202` to `/quick` itself: the server is still on it. Said as "still preparing".
        ResolverReply::Pending => Err(PageReadError::Resolver(ResolveError::Preparing)),
    }
}

/// Stops the resolver request for `page_url` that is in flight (the user closed the sheet
/// or pasted another link): the wait for it and the menu's background poll end at once, and a
/// menu that was not backed by the whole result is forgotten (the next read is a request).
pub(crate) fn cancel_page_read(core: &Core, page_url: &str) {
    if let Some(cancel) = core.0.page_reads.lock().remove(page_url) {
        cancel.cancel();
    }
    let mut st = core.0.state.lock();
    if let Some(entry) = st.resolver_answers.get_mut(page_url)
        && entry.full.is_none()
    {
        st.resolver_answers.remove(page_url);
    }
}

/// Resolve a page with yt-dlp for the quality picker (raw `rism_video::Probe` JSON). The
/// extension's cookies and User-Agent for the page come along in `ctx`.
async fn run_probe_video(
    core: &Core,
    page_url: &str,
    ctx: RequestContext,
) -> Result<serde_json::Value> {
    let video = &core.0.video;
    // Reading the formats needs yt-dlp and Deno, not ffmpeg: an ffmpeg download that broke off
    // made the window wait for all of ffmpeg again (#172). The download installs it.
    if video.needs_probe_tools().await {
        prepare_video_tools(core).await?;
    }
    // The qualities are listed by `current_choices`, for the settings at the time of asking.
    let probe = video
        .probe(page_url, &ctx)
        .await
        .map_err(|e| anyhow!("{e}"))?;
    Ok(serde_json::to_value(probe)?)
}

/// The container the user asked for: the video dialog's choice, else Settings › Video.
fn wanted_container(options: Option<&serde_json::Value>, settings: &Settings) -> Container {
    let name = options
        .and_then(|o| o.get("container"))
        .and_then(|v| v.as_str())
        .unwrap_or(&settings.video.container);
    match name {
        "mkv" => Container::Mkv,
        "webm" => Container::Webm,
        _ => Container::Mp4,
    }
}

/// A video is named from the name template when it is added, with what is known then (see
/// [`super::capture::known_fields`]): a playlist that didn't list its title gives "Video …", and
/// fields only its page has (`%(uploader)s`, `%(artist)s`, `%(upload_date)s`, …) are left out.
/// Now that the page is read, before anything is written, the name is made again with the
/// page's fields (#145) and its title when there was none. The title the item was added with
/// stays (it is what the list and the video window showed). A name typed or changed in the
/// meantime is kept; a playlist number in front and a part's range behind stay.
fn adopt_name(
    core: &Core,
    item: &DownloadItem,
    info: &rism_video::VideoInfo,
    settings: &Settings,
    page_url: &str,
) -> DownloadItem {
    let media = item.media.clone().unwrap_or_default();
    let untitled = media.title.is_none() && !info.title.trim().is_empty();
    let template = &settings.video.file_template;
    // Only a title and an id: what the address already gave (the id from the page would name
    // other sites' videos differently than before).
    let from_page = rism_video::template::template_fields(template)
        .iter()
        .any(|f| !matches!(*f, "title" | "fulltitle" | "id" | "ext"));
    if (!untitled && !from_page) || item.downloaded > 0 {
        return item.clone();
    }
    let place = item
        .request
        .as_ref()
        .and_then(|r| r.get("playlist"))
        .and_then(|p| serde_json::from_value(p.clone()).ok())
        .unwrap_or(super::capture::PlaylistPlace {
            index: media.playlist_index,
            ..Default::default()
        });
    let shown = media.title.clone().unwrap_or_else(|| "Video".into());
    let known = super::capture::known_fields(&shown, page_url, Some(&place));
    let file = Path::new(&item.file_name);
    let ext = file
        .extension()
        .map(|e| e.to_string_lossy().into_owned())
        .unwrap_or_default();
    let stem = file
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let render = |fields: &rism_video::VideoInfo| {
        super::sanitize_name(&rism_video::template::render_name(template, fields, &ext))
    };
    // Still the name it was given: `[NN - ]<template>[ (1m23s–2m45s)]`.
    let range = media
        .section
        .map(|s| s.file_suffix())
        .filter(|r| stem.ends_with(r.as_str()))
        .unwrap_or_default();
    let body = &stem[..stem.len() - range.len()];
    let Some(prefix) = body.strip_suffix(render(&known).as_str()) else {
        return item.clone();
    };
    let numbered = prefix
        .strip_suffix(" - ")
        .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()));
    if !prefix.is_empty() && !numbered {
        return item.clone();
    }
    let title = media.title.clone().unwrap_or_else(|| info.title.clone());
    let fields = if from_page {
        rism_video::VideoInfo {
            title,
            id: if info.id.is_empty() {
                known.id
            } else {
                info.id.clone()
            },
            playlist_title: known.playlist_title,
            playlist_index: known.playlist_index,
            last_playlist_index: known.last_playlist_index,
            ..info.clone()
        }
    } else {
        rism_video::VideoInfo { title, ..known }
    };
    let named = render(&fields);
    let name = if ext.is_empty() {
        format!("{prefix}{named}{range}")
    } else {
        format!("{prefix}{named}{range}.{ext}")
    };
    if name == item.file_name && !untitled {
        return item.clone();
    }
    core.with_item(&item.id, |i| {
        i.file_name = name.clone();
        if let Some(m) = i.media.as_mut() {
            if untitled {
                m.title = Some(info.title.clone());
            }
            m.thumbnail = m.thumbnail.take().or_else(|| info.thumbnail.clone());
            m.duration = m.duration.or(info.duration);
        }
    });
    core.item(&item.id).unwrap_or_else(|| item.clone())
}

impl Core {
    pub async fn tool_status(&self) -> serde_json::Value {
        serde_json::to_value(self.0.video.tool_status().await).unwrap_or_default()
    }

    pub async fn ensure_tools(&self) -> Result<serde_json::Value> {
        let c = self.clone();
        let status = self
            .0
            .video
            .ensure_tools(move |p| {
                c.emit(CoreEvent::ToolsProgress {
                    tool: format!("{:?}", p.tool).to_lowercase(),
                    downloaded: p.downloaded,
                    total: p.total,
                })
            })
            .await
            .map_err(|e| anyhow!("{e}"))?;
        self.sync_ffmpeg_path().await;
        Ok(serde_json::to_value(status)?)
    }

    pub async fn update_ytdlp(&self) -> Result<serde_json::Value> {
        let outcome = self
            .0
            .video
            .update_ytdlp()
            .await
            .map_err(|e| anyhow!("{e}"))?;
        Ok(serde_json::to_value(outcome)?)
    }

    /// Point the engine's HLS/DASH remuxer at the ffmpeg the video service resolved.
    pub async fn sync_ffmpeg_path(&self) {
        let status = self.0.video.tool_status().await;
        *self.0.ffmpeg_path.lock() = status.ffmpeg.path.clone();
        self.apply_engine_config();
    }

    /// Engine settings from the user's settings plus the resolved ffmpeg (kept across changes).
    pub(crate) fn apply_engine_config(&self) {
        let mut cfg = engine_config(&self.settings());
        if cfg.ffmpeg_path.is_none() {
            cfg.ffmpeg_path = self.0.ffmpeg_path.lock().clone();
        }
        self.0.engine.update_config(cfg);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The Original sound row as the sheet sends it: an AAC track in an `.m4a`, needing no
    /// encode, its `audioFormat` only saying what the track is.
    fn original_m4a_json() -> serde_json::Value {
        serde_json::json!({
            "id": "a-m4a", "kind": "audio", "label": "Audio · M4A", "subLabel": "",
            "hdr": false, "container": "mp4", "audioFormat": "m4a",
            "needsEncode": false, "sourceExt": "m4a", "formatId": "140", "accelerable": true,
        })
    }

    #[test]
    fn the_original_row_with_a_chip_is_named_after_the_chip() {
        // 1.0, the 0.9 phone test: the FLAC chip saved "Title.m4a". The name follows the chip.
        let settings = Settings::default();
        for (chip, ext) in [("mp3", "mp3"), ("flac", "flac"), ("opus", "opus")] {
            let options = serde_json::json!({"audioFormat": chip});
            assert_eq!(
                video_ext(&original_m4a_json(), &options, &settings),
                ext,
                "chip {chip}"
            );
        }
        // No chip (Audio · Original): the track's own file type, whatever the setting says.
        let mut mp3_setting = Settings::default();
        mp3_setting.video.audio_format = "mp3".into();
        assert_eq!(video_ext(&original_m4a_json(), &serde_json::json!({}), &mp3_setting), "m4a");
        // The chip that IS the source's type: the same file.
        assert_eq!(
            video_ext(&original_m4a_json(), &serde_json::json!({"audioFormat": "m4a"}), &settings),
            "m4a"
        );
    }

    #[test]
    fn an_explicit_chip_makes_the_original_row_a_conversion_and_nothing_else_does() {
        let flac = effective_choice_json(&original_m4a_json(), &serde_json::json!({"audioFormat": "flac"}));
        assert_eq!(flac["audioFormat"], "flac");
        assert_eq!(flac["needsEncode"], true);
        assert_eq!(flac["sourceExt"], "m4a", "the track that is downloaded is still the M4A one");
        assert_eq!(flac["formatId"], "140", "the same stream is fetched");
        // A setting is not a request: with no override the row is saved as it is.
        let kept = effective_choice_json(&original_m4a_json(), &serde_json::json!({}));
        assert_eq!(kept, original_m4a_json());
        // The source's own type: no conversion.
        let same = effective_choice_json(&original_m4a_json(), &serde_json::json!({"audioFormat": "m4a"}));
        assert_eq!(same["needsEncode"], false);
        // A video quality is never touched.
        let video = serde_json::json!({"id": "v1080", "kind": "video", "container": "mp4", "hdr": false});
        assert_eq!(
            effective_choice_json(&video, &serde_json::json!({"audioFormat": "flac"})),
            video
        );
    }

    #[test]
    fn the_finishing_stage_says_converting_for_a_conversion_and_moving_for_a_rename() {
        let track = |ext: &str| rism_video::PostInput {
            role: StreamRole::Audio,
            file_name: "a.f140.m4a".into(),
            path: None,
            language: None,
            name: None,
            codec: Some("mp4a.40.2".into()),
            ext: ext.into(),
        };
        let post = |ext: &str, conv: Option<rism_video::AudioConversion>| rism_video::PostProcess {
            inputs: vec![track(ext)],
            output_path: PathBuf::from("/out/final"),
            container: Container::Mp4,
            audio_conversion: conv,
            metadata: None,
            chapters: Vec::new(),
            embed_subtitles: false,
            embed_thumbnail: false,
            embed_chapters: false,
            write_subtitles: false,
            subtitle_format: Default::default(),
            write_thumbnail: false,
            sponsorblock: None,
            duration: None,
            delete_inputs: true,
            cut: None,
        };
        let conversion = |fmt: AudioFormat| rism_video::AudioConversion {
            format: fmt,
            bitrate_kbps: None,
            source_codec: Some("mp4a.40.2".into()),
        };
        assert_eq!(post_stage_label(&post("m4a", Some(conversion(AudioFormat::Flac))), false), "Converting");
        assert_eq!(post_stage_label(&post("m4a", Some(conversion(AudioFormat::Mp3))), false), "Converting");
        // The track already is the target's file type: the finish is a move, not an encode.
        assert_eq!(post_stage_label(&post("m4a", Some(conversion(AudioFormat::M4a))), false), "Moving file");
        // A video's finishing (a merge, a rename): the words stay what they were.
        assert_eq!(post_stage_label(&post("mp4", None), false), "Muxing with ffmpeg");
        assert_eq!(post_stage_label(&post("m4a", Some(conversion(AudioFormat::Flac))), true), "Cutting the part");
    }

    /// A job the way it exists while the converter runs: the streams are all in (no engine
    /// handle is left), the item is `processing`, and the converter reports through here.
    fn converting_job() -> Arc<VideoJob> {
        Arc::new(VideoJob {
            state: Mutex::new(VideoState {
                status: Status::Processing,
                detail: Some("Converting".into()),
                ..Default::default()
            }),
            handles: Mutex::new(Vec::new()),
            cancel: CancellationToken::new(),
            stop: Mutex::new(None),
            recovered: Mutex::new(HashMap::new()),
        })
    }

    #[test]
    fn a_conversion_reports_its_percent_as_the_share_not_only_as_text() {
        // 1.3, Rez's 1.2 phone: the sheet said "Converting 22 %" and the card behind it said
        // "Processing · 0.0 % · 0 B / 35.9 MB". The percent lived only in the text, which the
        // card never reads. Now the same reading is the bar's share for every view.
        let job = converting_job();
        let item = DownloadItem { size: Some(37_626_060), ..Default::default() };
        job.begin_converting(37_626_060);
        for pct in [8.0, 16.0, 24.0] {
            job.apply_post_progress(&YtProgress { stage: Stage::Converting, percent: Some(pct), ..Default::default() });
            let p = job.progress(&item);
            let want = pct / 100.0;
            assert!((p.fraction.unwrap_or(-1.0) - want).abs() < 1e-9, "at {pct} % the share is {want}, got {:?}", p.fraction);
            let text = format!("Converting {pct:.0}%");
            assert_eq!(p.detail.as_deref(), Some(text.as_str()));
            // The download is whole: the bytes line reads the whole file, never "0 B".
            assert_eq!((p.downloaded, p.size), (37_626_060, None), "the bytes are the whole file and the bar follows the share");
        }
        // Any other finishing stage is not a conversion: no share, whatever it reports.
        job.apply_post_progress(&YtProgress { stage: Stage::Merging, percent: Some(50.0), ..Default::default() });
        assert_eq!(job.progress(&item).fraction, None);
        // The first line, before the encoder has a percent: the stage is named, no share yet.
        job.apply_post_progress(&YtProgress { stage: Stage::Converting, percent: None, ..Default::default() });
        assert_eq!(job.progress(&item).fraction, None);
        assert_eq!(job.progress(&item).detail.as_deref(), Some("Converting"));
    }

    #[test]
    fn the_conversion_share_ends_with_the_conversion() {
        let job = converting_job();
        let item = DownloadItem::default();
        job.begin_converting(1000);
        job.apply_post_progress(&YtProgress { stage: Stage::Converting, percent: Some(40.0), ..Default::default() });
        assert_eq!(job.progress(&item).fraction, Some(0.4));
        job.apply_post_progress(&YtProgress { stage: Stage::Finished, percent: Some(100.0), ..Default::default() });
        // The finished file is reported by its size, as every completed download is.
        assert_eq!(job.progress(&item).fraction, None);
        assert_eq!(job.progress(&item).status, Status::Processing);
    }

    #[test]
    fn the_video_window_chooses_subtitle_files_for_one_video() {
        // #108: Settings save none; the video window saves them, as SRT or as the site gives them.
        let settings = Settings::default();
        let item = DownloadItem::default();
        let o = output_options(&serde_json::json!({}), &item, &settings);
        assert!(!o.write_subtitles);
        assert_eq!(o.subtitle_format, SubtitleFiles::Srt);
        let spec =
            serde_json::json!({"options": {"writeSubtitles": true, "subtitleFormat": "original"}});
        let o = output_options(&spec, &item, &settings);
        assert!(o.write_subtitles);
        assert_eq!(o.subtitle_format, SubtitleFiles::Original);
    }

    #[test]
    fn auto_generated_subtitles_follow_the_setting_and_the_window() {
        // #257: YouTube's automatic captions were never asked for.
        let item = DownloadItem::default();
        let mut settings = Settings::default();
        assert!(!output_options(&serde_json::json!({}), &item, &settings).auto_subtitles);
        settings.video.auto_subtitles = true;
        assert!(output_options(&serde_json::json!({}), &item, &settings).auto_subtitles);
        let spec = serde_json::json!({"options": {"autoSubtitles": false}});
        assert!(!output_options(&spec, &item, &settings).auto_subtitles);
    }

    #[test]
    fn the_probe_cache_stays_small() {
        // #186: every probed page was kept for good.
        let mut probes = HashMap::new();
        for i in 0..100 {
            remember_probe(
                &mut probes,
                &format!("https://v/{i}"),
                serde_json::json!({ "i": i }),
            );
        }
        assert_eq!(probes.len(), PROBE_CACHE_MAX);
        assert!(probes.contains_key("https://v/99"), "the newest stays");
        assert!(!probes.contains_key("https://v/0"), "the oldest goes");
        // Probing a kept page again replaces it without evicting another.
        remember_probe(
            &mut probes,
            "https://v/99",
            serde_json::json!({ "i": "again" }),
        );
        assert_eq!(probes.len(), PROBE_CACHE_MAX);
        assert_eq!(probes["https://v/99"].1["i"], "again");
        // Expired ones go first.
        let old = std::time::Instant::now() - PROBE_KEEP - Duration::from_secs(1);
        probes.insert("https://old".into(), (old, serde_json::Value::Null));
        remember_probe(&mut probes, "https://new", serde_json::Value::Null);
        assert!(!probes.contains_key("https://old"));
    }

    #[test]
    fn a_playlist_quality_picks_that_height_or_the_closest_below() {
        // #99: playlists offer 480p and 360p too; each video gets the preset's height or less.
        let video = |id: &str, h: u32| Choice {
            id: id.into(),
            kind: ChoiceKind::Video,
            height: Some(h),
            ..Default::default()
        };
        let choices = [
            video("a", 1080),
            video("b", 720),
            video("c", 480),
            video("d", 240),
        ];
        let preset = |h: u32| video(&format!("v{h}"), h);
        let settings = Settings::default();
        let pick = |h: u32| {
            pick_choice(&choices, Some(&preset(h)), &settings)
                .unwrap()
                .id
        };
        assert_eq!(pick(1080), "a");
        assert_eq!(pick(720), "b");
        assert_eq!(pick(480), "c");
        assert_eq!(pick(360), "d");
    }

    #[test]
    fn a_video_is_put_together_only_with_room_for_it() {
        // #49: 8 GB of streams on a disk with 5 GB free stop before ffmpeg fills it.
        let e = room_to_merge(8_000_000_000, Some(5_000_000_000)).unwrap_err();
        assert_eq!(
            e.to_string(),
            "Not enough free disk space to put the video together: it needs about 8.0 GB, 5.0 GB is free"
        );
        // …and that error doesn't send the download to yt-dlp (which would fetch it all again).
        let any: anyhow::Error = e.into();
        assert!(any.downcast_ref::<NotEnoughSpace>().is_some());
        assert!(room_to_merge(8_000_000_000, Some(9_000_000_000)).is_ok());
        assert!(room_to_merge(8_000_000_000, None).is_ok());
    }

    // ---- 0.6: whole tracks only, and each failure gets its one second way ---------------------

    #[test]
    fn a_track_is_whole_only_when_it_is_not_much_smaller_than_the_server_said() {
        // Exactly the size, and a few percent short (the server's size is an estimate): whole.
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("t.bin");
        std::fs::write(&p, vec![7u8; 1_000_000]).unwrap();
        assert!(track_is_whole(&p, 1_000_000, Some(1_000_000), Some(600.0)).is_ok());
        assert!(track_is_whole(&p, 970_000, Some(1_000_000), Some(600.0)).is_ok());
        // A quarter missing: not whole.
        assert_eq!(
            track_is_whole(&p, 250_000, Some(1_000_000), Some(600.0)),
            Err(TrackFlaw::TooShort { have: 250_000, expected: 1_000_000 })
        );
        // The phone's 26 KB "video" of a 300 MB track: tiny, whatever the tolerance.
        assert_eq!(
            track_is_whole(&p, 26_000, Some(300_000_000), Some(213.0)),
            Err(TrackFlaw::TooShort { have: 26_000, expected: 300_000_000 })
        );
        // Just inside the tolerance but far below any real track: tiny.
        assert_eq!(
            track_is_whole(&p, 40_000, Some(140_000), Some(10.0)),
            Err(TrackFlaw::Tiny { have: 40_000 })
        );
        // No file, or an empty one: missing.
        let gone = Path::new("/nonexistent-dir-0.6/track.bin");
        assert_eq!(track_is_whole(gone, 0, Some(10), None), Err(TrackFlaw::Missing));
        let empty = dir.path().join("empty.bin");
        std::fs::write(&empty, b"").unwrap();
        assert_eq!(track_is_whole(&empty, 0, Some(10), None), Err(TrackFlaw::Missing));
    }

    #[test]
    fn a_small_track_with_no_size_to_compare_is_not_judged_by_size() {
        // A short clip's sound track is legitimately small, and a size the server did not
        // give is not invented: the muxer (which reads the file) says if it is broken.
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("t.bin");
        std::fs::write(&p, vec![7u8; 2_048]).unwrap();
        assert!(track_is_whole(&p, 2_048, Some(2_048), Some(4.0)).is_ok());
        assert!(track_is_whole(&p, 2_048, None, Some(4.0)).is_ok());
        assert!(track_is_whole(&p, 3_000, None, None).is_ok(), "no expected size: not judged");
    }

    #[test]
    fn each_failure_names_the_one_second_way_it_allows() {
        use EngineError::*;
        // Instagram's direct link: refused, gone, dropped, stalled, or a web page instead.
        for e in [
            Http { status: 403 },
            Http { status: 404 },
            Http { status: 410 },
            Network { message: "connection reset by peer".into() },
            Timeout,
            WebPage,
            LinkExpired,
        ] {
            assert!(direct_failure(&e), "{e:?} is a direct-link failure");
        }
        // A full disk, a bad address or a changed file is not the link's fault: no fallback.
        for e in [
            NoSpace { needed: 1, available: 0 },
            InvalidUrl { message: "x".into() },
            ValidatorMismatch,
            Http { status: 500 },
        ] {
            assert!(!direct_failure(&e), "{e:?} must not start the fallback");
        }
        // YouTube's stream token: refused as expired or not known.
        for e in [Http { status: 401 }, Http { status: 403 }, Http { status: 410 }, LinkExpired] {
            assert!(token_expired(&e), "{e:?} is an expired token");
        }
        assert!(!token_expired(&Http { status: 404 }), "a missing stream is not an expired token");
        assert!(!token_expired(&Network { message: "reset".into() }));
        // A body cut off before its end.
        assert!(cut_off(&Network { message: "unexpected eof".into() }));
        assert!(cut_off(&Timeout));
        assert!(!cut_off(&Http { status: 403 }));
    }

    #[test]
    fn a_finished_file_is_whole_only_when_it_exists_is_not_tiny_and_is_what_it_is_named() {
        let dir = tempfile::tempdir().unwrap();
        // A real MP4 header, a substantial size: whole.
        let mut mp4 = b"\0\0\0\x18ftypisom".to_vec();
        mp4.extend(std::iter::repeat(0u8).take(200_000));
        let out = dir.path().join("Movie.mp4");
        std::fs::write(&out, &mp4).unwrap();
        assert!(final_file_is_whole(&out, 200_000, true).is_ok());
        // Named an MP4, but its first bytes are not an MP4's (a web page came instead).
        std::fs::write(&out, b"<html><body>error</body></html>".to_vec()).unwrap();
        let e = final_file_is_whole(&out, 200_000, true).unwrap_err().to_string();
        assert!(e.starts_with("video:track_incomplete:"), "{e}");
        // Tiny although its tracks were substantial: the 26 KB file is never a success.
        std::fs::write(&out, &mp4[..26_000]).unwrap();
        let e = final_file_is_whole(&out, 300_000_000, true).unwrap_err().to_string();
        assert!(e.starts_with("video:track_incomplete:"), "{e}");
        // A small file whose tracks were small too (a short test clip): whole.
        assert!(final_file_is_whole(&out, 26_000, true).is_ok());
        // A WebM header where a WebM is named.
        let mut webm = vec![0x1A, 0x45, 0xDF, 0xA3];
        webm.extend(std::iter::repeat(0u8).take(200_000));
        let out = dir.path().join("Clip.webm");
        std::fs::write(&out, &webm).unwrap();
        assert!(final_file_is_whole(&out, 200_000, true).is_ok());
        std::fs::write(&out, &mp4).unwrap();
        assert!(final_file_is_whole(&out, 200_000, true).is_err());
        // A page read locally (a stand-in yt-dlp, test bytes): the file's kind is not judged.
        std::fs::write(&out, &mp4).unwrap();
        assert!(final_file_is_whole(&out, 200_000, false).is_ok(), "only a resolver page's file is judged by its header");
        // An unknown type is not judged by its header.
        let out = dir.path().join("Song.flac");
        std::fs::write(&out, b"not-a-container").unwrap();
        assert!(final_file_is_whole(&out, 16, false).is_ok());
        // Missing: never a success.
        let e = final_file_is_whole(&dir.path().join("gone.mp4"), 0, true).unwrap_err();
        assert!(e.to_string().starts_with("video:track_incomplete:"));
    }

    #[test]
    fn checksum_parsing() {
        assert!(matches!(
            parse_checksum("sha256:ABCDEF01").map(|c| c.algo),
            Some(rism_engine::ChecksumAlgo::Sha256)
        ));
        assert!(matches!(
            parse_checksum(&"a".repeat(32)).map(|c| c.algo),
            Some(rism_engine::ChecksumAlgo::Md5)
        ));
        assert!(parse_checksum("md5:not-hex").is_none());
    }

    #[test]
    fn request_json_roundtrips_into_engine_request() {
        let n = NewItem {
            url: "https://example.com/a.zip".into(),
            cookies: Some("a=b".into()),
            headers: vec![
                ("Range".into(), "bytes=0-".into()),
                ("X-Test".into(), "1".into()),
            ],
            username: Some("u".into()),
            password: Some("p".into()),
            checksum: Some("sha1:".to_string() + &"0".repeat(40)),
            ..Default::default()
        };
        let v = request_json(&n, &Settings::default());
        let req: DownloadRequest = serde_json::from_value(v).unwrap();
        assert_eq!(req.headers, vec![("X-Test".to_string(), "1".to_string())]);
        assert_eq!(req.cookies.as_deref(), Some("a=b"));
        assert!(req.auth.is_some());
        assert!(req.checksum.is_some());
    }

    #[test]
    fn proxy_mapping() {
        let mut s = Settings::default();
        s.proxy.mode = ProxyMode::Socks5;
        s.proxy.address = "127.0.0.1:1080".into();
        assert!(
            matches!(proxy_config(&s), ProxyConfig::Socks5 { url, .. } if url == "socks5h://127.0.0.1:1080")
        );
        s.proxy.mode = ProxyMode::None;
        assert_eq!(proxy_config(&s), ProxyConfig::None);
    }

    /// #363: the torrent session uses a SOCKS5 proxy only when asked, as `socks5://`.
    #[test]
    fn torrent_proxy_only_socks5_and_only_when_asked() {
        let mut s = Settings::default();
        s.proxy.mode = ProxyMode::Socks5;
        s.proxy.address = "proxy.example:1080".into();
        assert_eq!(torrent_proxy_url(&s), None);
        s.proxy.torrents = true;
        assert_eq!(
            torrent_proxy_url(&s).as_deref(),
            Some("socks5://proxy.example:1080")
        );
        s.proxy.username = "user".into();
        s.proxy.password = "secret".into();
        assert_eq!(
            torrent_proxy_url(&s).as_deref(),
            Some("socks5://user:secret@proxy.example:1080")
        );
        // No port: nothing librqbit could connect to.
        s.proxy.address = "proxy.example".into();
        assert_eq!(torrent_proxy_url(&s), None);
        // HTTP proxies don't carry BitTorrent.
        s.proxy.mode = ProxyMode::Http;
        s.proxy.address = "proxy.example:3128".into();
        assert_eq!(torrent_proxy_url(&s), None);
    }

    /// #262: yt-dlp gets the proxy's user name and password inside its URL, and a host on the
    /// bypass list connects directly (downloads and videos alike).
    #[test]
    fn proxy_login_and_bypass() {
        let mut s = Settings::default();
        s.proxy.mode = ProxyMode::Socks5;
        s.proxy.address = "proxy.example:1080".into();
        assert_eq!(
            video_options(&s).proxy.as_deref(),
            Some("socks5h://proxy.example:1080")
        );
        s.proxy.username = "user".into();
        s.proxy.password = "p@ss word".into();
        assert_eq!(
            video_options(&s).proxy.as_deref(),
            Some("socks5h://user:p%40ss%20word@proxy.example:1080")
        );
        s.proxy.mode = ProxyMode::Http;
        s.proxy.address = "http://proxy.example:3128".into();
        assert_eq!(
            video_options(&s).proxy.as_deref(),
            Some("http://user:p%40ss%20word@proxy.example:3128/")
        );

        s.proxy.bypass = vec!["*.lan".into(), "x.com".into()];
        assert_eq!(video_options(&s).proxy_bypass, s.proxy.bypass);
        let url = |u: &str| Url::parse(u).unwrap();
        assert_eq!(
            proxy_for(&s, &url("http://nas.lan/a.zip")),
            ProxyConfig::None
        );
        assert_eq!(
            proxy_for(&s, &url("https://video.x.com/v.mp4")),
            ProxyConfig::None
        );
        assert!(matches!(
            proxy_for(&s, &url("https://example.com/a.zip")),
            ProxyConfig::Http { .. }
        ));
        // The system proxy keeps its own exceptions.
        s.proxy.mode = ProxyMode::System;
        assert_eq!(
            proxy_for(&s, &url("http://nas.lan/a.zip")),
            ProxyConfig::System
        );
    }
    #[test]
    fn peer_speeds_come_from_two_measurements() {
        let peer = |address: &str, downloaded: u64| rism_torrent::TorrentPeer {
            address: address.into(),
            client: None,
            downloaded,
        };
        let t0 = Instant::now();
        let mut r = PeerRates::default();
        r.update(t0, &[peer("a:1", 1000)]);
        assert!(r.speed.is_empty());
        // Too soon after the last one: the speeds stay.
        r.update(t0 + Duration::from_millis(100), &[peer("a:1", 9000)]);
        assert!(r.speed.is_empty());
        r.update(
            t0 + Duration::from_secs(2),
            &[peer("a:1", 5000), peer("b:2", 700)],
        );
        assert_eq!(r.speed.get("a:1"), Some(&2000));
        // A peer seen for the first time has no speed yet.
        assert_eq!(r.speed.get("b:2"), None);
        r.update(
            t0 + Duration::from_secs(3),
            &[peer("a:1", 5000), peer("b:2", 1700)],
        );
        assert_eq!((r.speed["a:1"], r.speed["b:2"]), (0, 1000));
    }

    /// Roadmap 3/3: seeding after completion is opt-in. With the setting off (the default) the
    /// torrent leaves the session when it completes, as it always did; only with it on does it
    /// stay and upload.
    #[test]
    fn a_finished_torrent_seeds_only_when_asked_for() {
        assert_eq!(on_complete_action(false), PostComplete::Stop);
        assert_eq!(on_complete_action(true), PostComplete::Seed);
        // The default setting keeps the old behaviour.
        let s = Settings::default();
        assert_eq!(on_complete_action(s.downloads.seed_after_complete), PostComplete::Stop);
    }

    /// The seeds shown in the details are the connected peers that actually sent data.
    #[test]
    fn seeds_are_the_peers_that_sent_data() {
        let peer = |address: &str, downloaded: u64| rism_torrent::TorrentPeer {
            address: address.into(),
            client: None,
            downloaded,
        };
        assert_eq!(count_seeds(&[]), 0);
        assert_eq!(
            count_seeds(&[peer("a:1", 5000), peer("b:2", 0), peer("c:3", 12)]),
            2
        );
    }

    /// A finished torrent that is still seeding must survive a restart: the session loads it
    /// again (like one still downloading), instead of forgetting it like a finished download.
    #[test]
    fn a_seeding_torrent_is_kept_for_the_next_start_only_when_seeding_is_on() {
        let mut item = DownloadItem {
                id: "t".into(),
                kind: ItemKind::Torrent,
                url: "magnet:?xt=urn:btih:abc".into(),
                final_url: None,
                file_name: "x".into(),
                save_dir: PathBuf::from("/tmp"),
                size: None,
                downloaded: 0,
                status: Status::Completed,
                error: None,
                category: "other".into(),
                queue_id: None,
                description: String::new(),
                referer: None,
                added_at: 0,
                last_try_at: None,
                finished_at: None,
                resumable: None,
                connections: 1,
                speed_limit: 0,
                checksum: None,
                trashed: false,
                position: 0,
                mirrors: Vec::new(),
                grabber_project: None,
                request: Some(serde_json::json!({"infoHash": "ABC"})),
                resume: None,
                media: None,
                pinned: false,
            };
        assert!(seeds_after_complete(&item, true), "seeding on: the finished torrent stays in the session");
        assert!(!seeds_after_complete(&item, false), "seeding off: it is forgotten, as before");
        item.status = Status::Paused;
        assert!(!seeds_after_complete(&item, true), "an unfinished torrent is kept by its status, not by this");
    }
}
