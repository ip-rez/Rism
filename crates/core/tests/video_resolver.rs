//! The resolver-only flow (0.5) on the deployed resolver contract (0.6, REZ-RESOLVER-API-20261224):
//! YouTube and Instagram pages are read by the resolver and by nothing else. Every test starts
//! from a FRESH link — nothing is seeded into any cache — and goes through the same functions
//! the sheet and the Download button call: `probe_video_for_window` (what `probe_video` runs),
//! then `confirm_video`.
//!
//! The resolver's transport is replaced at the one place the HTTPS request is made
//! (`Core::set_resolver_transport`): the stand-in sees the request the real client would have
//! sent (`/quick`, a job poll, `/resolve`) and answers it, counting every one. What is proved
//! here is the state machine around the wire:
//!
//! * a fresh link shows the quick MENU at once (the sheet opens on it), and the background
//!   poll of its job fills the whole answer in (`PageResolved`) — with ZERO local yt-dlp runs;
//! * a download picked from the menu waits for the whole answer by itself and goes on;
//! * YouTube is downloaded from the server's stream ONLY: a `direct_url` in the answer is used
//!   zero times, a refused stream token is refreshed once, and the bytes already on disk stay;
//! * Instagram goes to its direct link first and falls back to the stream exactly once;
//! * a track the server cut short is never handed over as a tiny file;
//! * every resolver failure is the error the user sees (by code, no engine text in it), and a
//!   retry asks the resolver again — still zero local probes;
//! * cancelling the read ends the wait and the menu's poll, and leaves nothing behind.
//!
//! What proves "zero local probes" is the core's own per-Core counter (`local_probe_count`)
//! next to the resolver's request count.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use rism_core::events::CoreEvent;
use rism_core::manager::{Core, CoreOptions, ResolverReply, ResolverRequest, ResolverTransport, VideoDecision};
use rism_core::model::Status;
use rism_video::resolver::ResolveAnswer;
use serde_json::json;

const YT: &str = "https://www.youtube.com/watch?v=fresh1";
const IG: &str = "https://www.instagram.com/reel/fresh1/";

/// The local yt-dlp stand-in: answers `--version`, writes a marker if it is asked for
/// anything else (a real probe), and then fails the way the phone did.
fn marking_ytdlp(dir: &Path, marker: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        let exe = dir.join("yt-dlp.cmd");
        let m = marker.to_string_lossy().replace('%', "%%");
        std::fs::write(
            &exe,
            format!(
                "@echo off\r\nif \"%1\"==\"--version\" (echo 2026.12.12& exit /b 0)\r\necho ran>{m}\r\necho ERROR: Sign in to confirm you're not a bot& exit /b 1\r\n"
            ),
        )
        .unwrap();
        exe
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let exe = dir.join("yt-dlp");
        std::fs::write(
            &exe,
            format!(
                "#!/bin/sh\n[ \"$1\" = --version ] && echo 2026.12.12 && exit 0\necho ran > '{}'\necho 'ERROR: Sign in to confirm you are not a bot' >&2\nexit 1\n",
                marker.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        exe
    }
}

/// An MP4's first bytes: a finished file is what its name says it is.
const MP4_HEAD: [u8; 12] = [0, 0, 0, 0x18, b'f', b't', b'y', b'p', b'i', b's', b'o', b'm'];

/// `len` bytes with an MP4's first bytes.
fn mp4_bytes(len: usize, fill: u8) -> Vec<u8> {
    let mut v = vec![fill; len];
    v[..MP4_HEAD.len()].copy_from_slice(&MP4_HEAD);
    v
}

/// One muxed 360p MP4, as the resolver sends a whole answer for a page: the bytes are at
/// `download` (the server's stream), and — as YouTube always sends it — a CDN `direct_url`
/// that is bound to the server's address and must never be downloaded from.
fn whole_answer(download: &str, direct: &str, bytes: u64) -> ResolveAnswer {
    serde_json::from_value(json!({
        "ok": true, "site": "youtube", "id": "fresh1", "title": "Via Resolver", "duration": 4.0,
        "thumbnail": "https://i.test/t.jpg", "uploader": "u",
        "formats": [{
            "id": "18", "label": "360p", "height": 360, "ext": "mp4", "container": "mp4",
            "vcodec": "avc1.42001E", "acodec": "mp4a.40.2", "filesize_approx": bytes,
            "has_video": true, "has_audio": true, "needs_merge": false,
            "direct_url": direct, "direct_usable": false, "recommended_download": "stream",
            "stream_token": "tok", "stream_url": download, "download_url": download, "download_via": "stream",
        }],
        "recommended_audio": null,
        "status": "ready", "quick": false, "full_status": "ready", "cache_hit": true, "resolve_ms": 1,
        "cookie_mode": false, "version": "0.2.0",
    }))
    .unwrap()
}

/// The quick menu of the same page: its quality is listed, with no address to download from.
fn menu_answer() -> ResolveAnswer {
    let mut menu = whole_answer("", "", 4096);
    {
        let f = &mut menu.formats[0];
        f.download_url = None;
        f.stream_url = None;
        f.stream_token = None;
    }
    menu.status = Some("quick".into());
    menu.quick = Some(true);
    menu.full_status = Some("pending".into());
    menu.cache_hit = Some(false);
    menu.job_id = Some("job-1".into());
    menu.job_url = Some("/job/job-1".into());
    menu.resolve_url = Some("/resolve".into());
    menu
}

/// The same whole answer, as an Instagram page: the site's own link is what is downloaded
/// (`direct`), and the server's stream (`download`) is the fallback behind it.
fn instagram_answer(direct: &str, download: &str) -> ResolveAnswer {
    let mut a = whole_answer(download, direct, 4096);
    a.site = "instagram".into();
    let f = &mut a.formats[0];
    f.direct_usable = Some(true);
    f.recommended_download = Some("direct".into());
    f.download_url = Some(direct.to_string());
    f.download_via = Some("direct".into());
    a
}

enum Step {
    /// Answer this request.
    Answer(ResolveAnswer),
    /// A poll's `202`: the job is still running.
    Pending,
    Fail(rism_video::resolver::ResolveError),
    /// Never answers: the caller must give up first.
    Hang,
}

/// A stand-in resolver: every request is recorded, and the n-th request is answered by the
/// n-th step of the script (a retry sees the next step; the last step repeats).
struct Scripted {
    requests: Arc<AtomicUsize>,
    seen: Arc<std::sync::Mutex<Vec<ResolverRequest>>>,
    steps: Vec<Step>,
}

impl Scripted {
    fn new(steps: Vec<Step>) -> (Arc<Scripted>, Arc<AtomicUsize>, Arc<std::sync::Mutex<Vec<ResolverRequest>>>, ResolverTransport) {
        let requests = Arc::new(AtomicUsize::new(0));
        let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
        let scripted = Arc::new(Scripted {
            requests: requests.clone(),
            seen: seen.clone(),
            steps,
        });
        let transport: ResolverTransport = {
            let scripted = scripted.clone();
            Arc::new(move |request: ResolverRequest| {
                let scripted = scripted.clone();
                Box::pin(async move {
                    let n = scripted.requests.fetch_add(1, Ordering::SeqCst);
                    scripted.seen.lock().unwrap().push(request);
                    // The script is read and dropped before anything is awaited, so the
                    // stand-in stays `Send` (it runs inside the probe's own task).
                    let step = match scripted.steps.get(n).unwrap_or(scripted.steps.last().unwrap()) {
                        Step::Answer(a) => Step::Answer(a.clone()),
                        Step::Pending => Step::Pending,
                        Step::Fail(e) => Step::Fail(e.clone()),
                        Step::Hang => Step::Hang,
                    };
                    match step {
                        Step::Answer(a) => Ok(ResolverReply::Answer(a)),
                        Step::Pending => Ok(ResolverReply::Pending),
                        Step::Fail(e) => Err(e),
                        Step::Hang => std::future::pending().await,
                    }
                })
            })
        };
        (scripted, requests, seen, transport)
    }
}

async fn core_with(dir: &Path, marker: &Path) -> Core {
    core_with_retries(dir, marker, 20).await
}

/// [`core_with`] with the user's retry count set: a test whose server always fails ends after
/// that many tries instead of the default twenty.
async fn core_with_retries(dir: &Path, marker: &Path, max_retries: u32) -> Core {
    use rism_video::EmbeddedRuntime;
    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let ytdlp = marking_ytdlp(&bin, marker);
    let data = dir.join("data");
    let tools = data.join("tools");
    std::fs::create_dir_all(&tools).unwrap();
    std::fs::write(tools.join(format!("deno{}", std::env::consts::EXE_SUFFIX)), b"").unwrap();
    let core = Core::start(CoreOptions {
        data_dir: data,
        ipc: false,
        clipboard: false,
    })
    .await
    .unwrap();
    core.video().set_embedded_runtime(EmbeddedRuntime {
        runner: ytdlp.clone(),
        ytdlp,
        js_runtime: None,
        ffmpeg: None,
        python_home: dir.join("py"),
        tmp_dir: dir.join("tmp"),
        updated_ytdlp: None,
        cookies_file: None,
    });
    core.update_settings(&json!({
        "downloads": {"defaultDir": dir.join("Rism"), "useCategoryFolders": true, "autoStart": true, "maxRetries": max_retries},
        "general": {"showCaptureDialog": false},
        "antivirus": {"enabled": false},
        "video": {"autoUpdate": false, "accelerate": true, "embedSubtitles": false, "embedThumbnail": false, "embedMetadata": false, "embedChapters": false, "writeSubtitles": false},
    }))
    .unwrap();
    core
}

fn decision(page_url: &str, choice: serde_json::Value) -> VideoDecision {
    serde_json::from_value(json!({
        "pageUrl": page_url, "title": null,
        "choice": choice, "options": {},
        "entries": [], "mode": {"type": "now"},
    }))
    .unwrap()
}

/// The one quality of the page, picked by id (as a stored choice names it).
fn muxed_choice() -> serde_json::Value {
    json!({"id": "v360p", "kind": "video", "height": 360, "formatId": "18"})
}

async fn wait_done(core: &Core, id: &str) -> rism_core::model::DownloadItem {
    for _ in 0..1200 {
        let item = core.item(id).unwrap();
        match item.status {
            Status::Completed | Status::Failed => return item,
            _ => {}
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
    panic!("the download never finished")
}

/// The page's whole answer as an event, within `secs`.
async fn wait_resolved(core: &Core, page_url: &str, secs: u64) -> Option<serde_json::Value> {
    let mut rx = core.subscribe();
    tokio::time::timeout(std::time::Duration::from_secs(secs), async {
        loop {
            let ev = rx.recv().await.expect("the core is alive");
            if let CoreEvent::PageResolved { page_url: p, probe, .. } = ev
                && p == page_url
            {
                return Some(probe);
            }
        }
    })
    .await
    .ok()
    .flatten()
}

/// Nothing about a resolver error may carry the engine's or the site's own words.
fn assert_no_engine_text(err: &str) {
    let e = err.to_lowercase();
    for raw in ["sign in", "not a bot", "cookie", "yt-dlp", "settings"] {
        assert!(!e.contains(raw), "the error carries engine text ({raw:?}): {err}");
    }
    assert!(err.starts_with("resolver:"), "the error is a resolver code: {err}");
}

/// Whether every request to `first` came before every request to `second` (no going back and
/// forth between the two): once the second way was taken, the first was never tried again.
fn first_then_second(server: &rism_testserver::TestServer, first: &str, second: &str) -> bool {
    let reqs = server.stats().requests;
    let last_first = reqs.iter().rposition(|r| r.uri.starts_with(first));
    let first_second = reqs.iter().position(|r| r.uri.starts_with(second));
    match (last_first, first_second) {
        (Some(a), Some(b)) => a < b,
        _ => false,
    }
}

/// A failed download delivers nothing: no file at all under the category folders.
fn assert_no_file_delivered(dir: &Path) {
    for category in ["Video", "Music"] {
        let folder = dir.join("Rism").join(category);
        let files: Vec<_> = std::fs::read_dir(&folder)
            .map(|rd| rd.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.is_file()).collect())
            .unwrap_or_default();
        assert!(files.is_empty(), "no (half) file is delivered in {category}: {files:?}");
    }
}

/// The kinds of request the stand-in saw, in order (`Q` quick, `P` poll, `R` resolve).
fn kinds(seen: &Arc<std::sync::Mutex<Vec<ResolverRequest>>>) -> String {
    seen.lock().unwrap().iter().map(|r| match r {
        ResolverRequest::Quick { .. } => 'Q',
        ResolverRequest::Poll { .. } => 'P',
        ResolverRequest::Resolve { .. } => 'R',
    }).collect()
}

// ---- the menu at once, the whole answer behind it -----------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_fresh_youtube_link_shows_the_quick_menu_at_once_and_the_whole_answer_fills_it_in() {
    let server = rism_testserver::TestServer::start(Default::default()).await.unwrap();
    server.put_blob("s.mp4", mp4_bytes(4096, 0xAB), "video/mp4");
    let full = whole_answer(&server.url("/blob/s.mp4"), "https://rr1.googlevideo.com/videoplayback?sig=server-bound", 4096);
    let (_, calls, seen, transport) = Scripted::new(vec![
        Step::Answer(menu_answer()),
        Step::Pending,
        Step::Pending,
        Step::Answer(full),
    ]);
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("yt");
    std::fs::create_dir_all(&dir).unwrap();
    let marker = dir.join("LOCAL-PROBE-RAN");
    let core = core_with(&dir, &marker).await;
    core.set_resolver_transport(transport);

    // Nothing is seeded: the very first thing that happens to a fresh YouTube link is ONE
    // request — `/quick` — and the sheet opens on its menu at once.
    let started = std::time::Instant::now();
    let probe = core.probe_video_for_window(YT).await.unwrap();
    let menu_after = started.elapsed();
    // One request made the menu; the background poll of the job may already have asked once.
    assert!(
        (1..=2).contains(&calls.load(Ordering::SeqCst)),
        "the menu opens on the first answer; nothing else is waited for ({} requests)",
        calls.load(Ordering::SeqCst)
    );
    // (The job's background poll may already have asked once by here: only the FIRST request
    // is asserted.)
    assert_eq!(kinds(&seen).chars().next(), Some('Q'), "the first request is /quick");
    assert_eq!(probe["title"], "Via Resolver", "the menu's data is the resolver's");
    let videos = probe["choices"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["kind"] == "video")
        .count();
    assert_eq!(videos, 1, "the menu lists its quality (the sound rows come with it)");
    assert!(menu_after < std::time::Duration::from_secs(2), "the menu is shown at once ({menu_after:?})");
    assert_eq!(core.local_probe_count(), 0, "the device's own yt-dlp never ran");
    assert!(!marker.exists());

    // The whole answer lands behind it, by polling the job the menu named.
    let whole = wait_resolved(&core, YT, 20).await.expect("the whole answer is announced");
    assert_eq!(whole["formats"][0]["url"], server.url("/blob/s.mp4"), "every quality now says where its bytes are");
    assert!(kinds(&seen).starts_with("QP"), "the job is polled after the menu: {}", kinds(&seen));
    assert!(!kinds(&seen).contains('R'), "/resolve is never needed: {}", kinds(&seen));
    assert_eq!(core.local_probe_count(), 0);
    assert!(!marker.exists());

    // Reading the page again is served from the whole answer: no request.
    let before = calls.load(Ordering::SeqCst);
    let again = core.probe_video_for_window(YT).await.unwrap();
    assert_eq!(again["formats"][0]["url"], server.url("/blob/s.mp4"));
    assert_eq!(calls.load(Ordering::SeqCst), before, "a whole answer is not fetched twice for one link");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_cached_page_answers_whole_at_once_with_nothing_polled() {
    // A link the server has in its cache: `/quick` answers the whole result, the sheet shows
    // the complete list at once, and no job is polled.
    let server = rism_testserver::TestServer::start(Default::default()).await.unwrap();
    server.put_blob("s.mp4", mp4_bytes(4096, 0xAB), "video/mp4");
    let (_, calls, seen, transport) = Scripted::new(vec![Step::Answer(whole_answer(
        &server.url("/blob/s.mp4"),
        "https://rr1.googlevideo.com/videoplayback?sig=server-bound",
        4096,
    ))]);
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("cached");
    std::fs::create_dir_all(&dir).unwrap();
    let marker = dir.join("LOCAL-PROBE-RAN");
    let core = core_with(&dir, &marker).await;
    core.set_resolver_transport(transport);

    let probe = core.probe_video_for_window(YT).await.unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_eq!(kinds(&seen), "Q");
    assert_eq!(probe["formats"][0]["url"], server.url("/blob/s.mp4"));
    assert_eq!(core.local_probe_count(), 0);
    assert!(!marker.exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_download_picked_from_the_menu_goes_on_by_itself_once_the_whole_answer_lands() {
    // The user picks a quality on the menu while the page is still being prepared: the
    // download waits for the whole answer (polling the same job) and finishes without the
    // user pressing anything again.
    let server = rism_testserver::TestServer::start(Default::default()).await.unwrap();
    server.put_blob("s.mp4", mp4_bytes(4096, 0xAB), "video/mp4");
    let full = whole_answer(&server.url("/blob/s.mp4"), "https://rr1.googlevideo.com/videoplayback?sig=server-bound", 4096);
    let (_, calls, seen, transport) = Scripted::new(vec![
        Step::Answer(menu_answer()),
        Step::Pending,
        Step::Answer(full),
    ]);
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("menu-dl");
    std::fs::create_dir_all(&dir).unwrap();
    let marker = dir.join("LOCAL-PROBE-RAN");
    let core = core_with(&dir, &marker).await;
    core.set_resolver_transport(transport);

    let probe = core.probe_video_for_window(YT).await.unwrap();
    let choice = probe["choices"].as_array().unwrap()[0].clone();
    assert_eq!(probe["formats"][0]["url"], serde_json::Value::Null, "the menu has no bytes yet");
    let items = core.confirm_video(decision(YT, choice)).unwrap();
    let item = wait_done(&core, &items[0].id).await;
    assert_eq!(item.status, Status::Completed, "{}", item.error.clone().unwrap_or_default());
    assert_eq!(item.category, "video");
    assert_eq!(std::fs::read(item.path()).unwrap(), mp4_bytes(4096, 0xAB), "the whole answer's bytes");
    assert!(kinds(&seen).starts_with("QP"), "the job is polled after the menu: {}", kinds(&seen));
    assert!(!kinds(&seen).contains('R'), "the whole result comes from the job: {}", kinds(&seen));
    assert!(calls.load(Ordering::SeqCst) <= 5, "no endless polling: {} requests", calls.load(Ordering::SeqCst));
    assert_eq!(core.local_probe_count(), 0);
    assert!(!marker.exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn cancelling_the_read_stops_the_menu_s_poll_and_forgets_the_menu() {
    // The sheet is closed while the page is still being prepared: the poll stops at once,
    // and the menu is not remembered as the page's answer.
    let (_, calls, _, transport) = Scripted::new(vec![
        Step::Answer(menu_answer()),
        Step::Pending,
        Step::Pending,
        Step::Pending,
        Step::Pending,
        Step::Pending,
    ]);
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("cancel-poll");
    std::fs::create_dir_all(&dir).unwrap();
    let marker = dir.join("LOCAL-PROBE-RAN");
    let core = core_with(&dir, &marker).await;
    core.set_resolver_transport(transport);

    let _ = core.probe_video_for_window(YT).await.unwrap();
    // Let the background poll get going, then back out.
    for _ in 0..100 {
        if calls.load(Ordering::SeqCst) >= 2 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    core.cancel_page_read(YT);
    let at_cancel = calls.load(Ordering::SeqCst);
    tokio::time::sleep(std::time::Duration::from_millis(3200)).await;
    assert!(
        calls.load(Ordering::SeqCst) <= at_cancel + 1,
        "the poll stops with the cancel ({} → {})",
        at_cancel,
        calls.load(Ordering::SeqCst)
    );
    assert_eq!(core.local_probe_count(), 0);
    assert!(!marker.exists());
}

// ---- YouTube: the server's stream only ------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn youtube_is_downloaded_from_the_stream_and_never_from_the_direct_link() {
    // The answer carries a CDN `direct_url` (bound to the server's address: a phone gets 403).
    // It is used ZERO times; the bytes come from `download_url`, the server's stream.
    let server = rism_testserver::TestServer::start(Default::default()).await.unwrap();
    server.put_blob("s.mp4", mp4_bytes(4096, 0xAB), "video/mp4");
    // The CDN's own link is a real address on the test server: if the app ever went there,
    // the request would be counted.
    let (_, calls, _, transport) = Scripted::new(vec![Step::Answer(whole_answer(
        &server.url("/blob/s.mp4"),
        &server.url("/status/403"),
        4096,
    ))]);
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("yt-stream");
    std::fs::create_dir_all(&dir).unwrap();
    let marker = dir.join("LOCAL-PROBE-RAN");
    let core = core_with(&dir, &marker).await;
    core.set_resolver_transport(transport);

    let probe = core.probe_video_for_window(YT).await.unwrap();
    let choice = probe["choices"].as_array().unwrap()[0].clone();
    assert_eq!(probe["formats"][0]["url"], server.url("/blob/s.mp4"), "the format's address is the stream");
    server.reset_stats();
    let items = core.confirm_video(decision(YT, choice)).unwrap();
    let item = wait_done(&core, &items[0].id).await;
    assert_eq!(item.status, Status::Completed, "{}", item.error.clone().unwrap_or_default());
    assert_eq!(server.stats().requests_to("/status/403"), 0, "the direct link is never asked");
    assert!(server.stats().requests_to("/blob/s.mp4") >= 1, "the stream is");
    assert_eq!(std::fs::read(item.path()).unwrap(), mp4_bytes(4096, 0xAB));
    assert_eq!(calls.load(Ordering::SeqCst), 1, "the download asked the resolver nothing more");
    assert_eq!(core.local_probe_count(), 0);
    assert!(!marker.exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_expired_stream_token_is_refreshed_once_and_the_download_goes_on() {
    // The stream token is refused (403). One fresh answer is asked for; its new token is used,
    // and the download finishes. Never a loop: the resolver is asked exactly twice.
    let server = rism_testserver::TestServer::start(Default::default()).await.unwrap();
    server.put_blob("s-new.mp4", mp4_bytes(4096, 0xCD), "video/mp4");
    let stale = whole_answer(&server.url("/status/403"), "https://rr1.googlevideo.com/x", 4096);
    let fresh = whole_answer(&server.url("/blob/s-new.mp4"), "https://rr1.googlevideo.com/x", 4096);
    let (_, calls, _, transport) = Scripted::new(vec![Step::Answer(stale), Step::Answer(fresh)]);
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("yt-expired");
    std::fs::create_dir_all(&dir).unwrap();
    let marker = dir.join("LOCAL-PROBE-RAN");
    let core = core_with(&dir, &marker).await;
    core.set_resolver_transport(transport);

    let items = core.confirm_video(decision(YT, muxed_choice())).unwrap();
    let item = wait_done(&core, &items[0].id).await;
    assert_eq!(item.status, Status::Completed, "{}", item.error.clone().unwrap_or_default());
    assert_eq!(std::fs::read(item.path()).unwrap(), mp4_bytes(4096, 0xCD), "the fresh token's bytes");
    assert!(server.stats().requests_to("/status/403") >= 1, "the stale token was tried");
    assert!(
        first_then_second(&server, "/status/403", "/blob/s-new.mp4"),
        "the stale token is never tried again once the fresh one is in use"
    );
    assert_eq!(calls.load(Ordering::SeqCst), 2, "asked twice in all: the page, then the fresh answer");
    assert_eq!(core.local_probe_count(), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_second_refusal_of_the_stream_is_the_end_not_another_refresh() {
    // The fresh answer's stream is refused too: the download fails, said as an expired token,
    // and no third request is made.
    let server = rism_testserver::TestServer::start(Default::default()).await.unwrap();
    let stale = whole_answer(&server.url("/status/403"), "https://rr1.googlevideo.com/x", 4096);
    let (_, calls, _, transport) = Scripted::new(vec![Step::Answer(stale.clone()), Step::Answer(stale)]);
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("yt-expired-2");
    std::fs::create_dir_all(&dir).unwrap();
    let marker = dir.join("LOCAL-PROBE-RAN");
    let core = core_with(&dir, &marker).await;
    core.set_resolver_transport(transport);

    let items = core.confirm_video(decision(YT, muxed_choice())).unwrap();
    let item = wait_done(&core, &items[0].id).await;
    assert_eq!(item.status, Status::Failed);
    let err = item.error.clone().unwrap_or_default();
    assert!(err.starts_with("stream:expired:"), "{err}");
    assert_eq!(calls.load(Ordering::SeqCst), 2, "exactly one refresh, never a loop");
    assert_eq!(core.local_probe_count(), 0);
    assert_no_file_delivered(&dir);
}

// ---- Instagram: the direct link first, the stream once as the fallback ----------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn instagram_downloads_from_its_direct_link_and_falls_back_to_the_stream_once() {
    // The site's link answers 403 (it expired): the server's stream is tried ONCE and the
    // download finishes. No going back and forth: one request to each.
    let server = rism_testserver::TestServer::start(Default::default()).await.unwrap();
    server.put_blob("s.mp4", mp4_bytes(4096, 0x5A), "video/mp4");
    let answer = instagram_answer(&server.url("/status/403"), &server.url("/blob/s.mp4"));
    let (_, calls, _, transport) = Scripted::new(vec![Step::Answer(answer)]);
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("ig-fallback");
    std::fs::create_dir_all(&dir).unwrap();
    let marker = dir.join("LOCAL-PROBE-RAN");
    let core = core_with(&dir, &marker).await;
    core.set_resolver_transport(transport);

    let items = core.confirm_video(decision(IG, muxed_choice())).unwrap();
    let item = wait_done(&core, &items[0].id).await;
    assert_eq!(item.status, Status::Completed, "{}", item.error.clone().unwrap_or_default());
    assert_eq!(std::fs::read(item.path()).unwrap(), mp4_bytes(4096, 0x5A), "the stream's bytes");
    assert!(server.stats().requests_to("/status/403") >= 1, "the direct link was tried");
    assert!(server.stats().requests_to("/blob/s.mp4") >= 1, "the stream behind it was tried");
    assert!(
        first_then_second(&server, "/status/403", "/blob/s.mp4"),
        "no going back and forth: the direct link is never tried again after the stream"
    );
    assert_eq!(calls.load(Ordering::SeqCst), 1, "the fallback needs nothing from the resolver");
    assert_eq!(core.local_probe_count(), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn instagram_when_the_direct_link_and_the_stream_both_fail_says_so() {
    // The direct link is refused, and the server's stream behind it is refused too: the
    // download fails, said as what it is, with no half file.
    let server = rism_testserver::TestServer::start(Default::default()).await.unwrap();
    let answer = instagram_answer(&server.url("/status/403"), &server.url("/status/404"));
    let (_, calls, _, transport) = Scripted::new(vec![Step::Answer(answer)]);
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("ig-both");
    std::fs::create_dir_all(&dir).unwrap();
    let marker = dir.join("LOCAL-PROBE-RAN");
    let core = core_with(&dir, &marker).await;
    core.set_resolver_transport(transport);

    let items = core.confirm_video(decision(IG, muxed_choice())).unwrap();
    let item = wait_done(&core, &items[0].id).await;
    assert_eq!(item.status, Status::Failed);
    let err = item.error.clone().unwrap_or_default();
    assert!(err.starts_with("instagram:both_failed:"), "{err}");
    assert!(server.stats().requests_to("/status/403") >= 1, "the direct link was tried");
    assert!(server.stats().requests_to("/status/404") >= 1, "the stream behind it was tried");
    assert!(
        first_then_second(&server, "/status/403", "/status/404"),
        "no going back and forth: the direct link is never tried again after the stream"
    );
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_eq!(core.local_probe_count(), 0);
    assert_no_file_delivered(&dir);
}

// ---- a track the server cut short ------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_track_the_server_cuts_short_is_never_delivered_as_a_tiny_file() {
    // The server says the track is 300 KB and can only ever send its first 26 KB — whatever
    // is asked of it, a range included (a broken CDN). The download fails, said as an
    // incomplete track, and no tiny "video" is delivered.
    let server = rism_testserver::TestServer::start(Default::default()).await.unwrap();
    let short = server.url("/file/v.mp4?size=300K&short=26K&type=video/mp4");
    let (_, _, _, transport) = Scripted::new(vec![Step::Answer(whole_answer(&short, "https://rr1.googlevideo.com/x", 300 * 1024))]);
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("short");
    std::fs::create_dir_all(&dir).unwrap();
    let marker = dir.join("LOCAL-PROBE-RAN");
    // One try per attempt, so the test ends quickly; the rule under test is the same.
    let core = core_with_retries(&dir, &marker, 1).await;
    core.set_resolver_transport(transport);

    let items = core.confirm_video(decision(YT, muxed_choice())).unwrap();
    let item = wait_done(&core, &items[0].id).await;
    assert_eq!(item.status, Status::Failed, "a cut-short track is not a success");
    let err = item.error.clone().unwrap_or_default();
    assert!(
        err.starts_with("video:track_incomplete:"),
        "said as an incomplete track: {err}"
    );
    assert_no_file_delivered(&dir);
    assert_eq!(core.local_probe_count(), 0);
}

// ---- the 0.5 regressions ----------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_fresh_instagram_link_takes_the_same_path_and_sound_only_lands_in_music() {
    let server = rism_testserver::TestServer::start(Default::default()).await.unwrap();
    server.put_blob("a.m4a", mp4_bytes(2048, 0x11), "audio/mp4");
    let answer: ResolveAnswer = serde_json::from_value(json!({
        "ok": true, "site": "instagram", "id": "fresh1", "title": "Reel", "duration": 9.0, "status": "ready", "formats": [
            {"id": "a", "label": "Audio", "ext": "m4a", "container": "m4a", "filesize_approx": 2048,
             "acodec": "mp4a.40.2", "has_video": false, "has_audio": true, "needs_merge": false,
             "direct_url": server.url("/blob/a.m4a"), "direct_usable": true,
             "download_url": server.url("/blob/a.m4a"), "download_via": "direct"}
        ]
    }))
    .unwrap();
    let (_, calls, seen, transport) = Scripted::new(vec![Step::Answer(answer)]);
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("ig");
    std::fs::create_dir_all(&dir).unwrap();
    let marker = dir.join("LOCAL-PROBE-RAN");
    let core = core_with(&dir, &marker).await;
    core.set_resolver_transport(transport);

    let probe = core.probe_video_for_window(IG).await.unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert!(
        matches!(seen.lock().unwrap()[0], ResolverRequest::Quick { ref url } if url == IG),
        "the page itself is sent to /quick"
    );
    // Sound only: the original AAC track (`.m4a`, no conversion) is what a sound-only download
    // saves by default — the sheet's own default picks the row that needs no conversion.
    let audio = probe["choices"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["kind"] == "audio" && c["needsEncode"] != true)
        .cloned()
        .expect("a sound-only choice in the track's own format");
    assert_eq!(audio["id"], "a-m4a", "the original format, not a conversion");
    assert_eq!(core.local_probe_count(), 0);
    assert!(!marker.exists());

    let items = core.confirm_video(decision(IG, audio)).unwrap();
    let item = wait_done(&core, &items[0].id).await;
    assert_eq!(item.status, Status::Completed, "{}", item.error.clone().unwrap_or_default());
    assert_eq!(item.category, "music", "sound only is filed in Music");
    assert!(
        item.file_name.ends_with(".m4a"),
        "named after what the file really is ({}): the AAC track stays an .m4a, it is never renamed .opus or .mp3",
        item.file_name
    );
    assert!(item.file_name.starts_with("Reel"), "{}", item.file_name);
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_eq!(core.local_probe_count(), 0);
    assert!(!marker.exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_resolver_failure_is_the_error_the_user_sees_and_a_retry_asks_the_resolver_again() {
    use rism_video::resolver::ResolveError;
    // 0.8 (bug 5): a TIMEOUT is not in this list — the read asks once more by itself
    // (`a_first_read_that_times_out_is_asked_once_more_by_itself`). Every other failure is
    // final for this read: the resolver really said no, and asking again says it again.
    for (code, error) in [
        ("resolver:unreachable", ResolveError::Unreachable),
        ("resolver:tls", ResolveError::Tls),
        ("resolver:server", ResolveError::Server(503)),
        ("resolver:refused", ResolveError::Refused),
        ("resolver:bad_answer", ResolveError::BadAnswer),
        ("resolver:busy", ResolveError::Busy),
    ] {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("err");
        std::fs::create_dir_all(&dir).unwrap();
        let marker = dir.join("LOCAL-PROBE-RAN");
        // Attempt 1 fails; the retry (attempt 2) is answered.
        let (_, calls, _, transport) = Scripted::new(vec![
            Step::Fail(error.clone()),
            Step::Answer(whole_answer("https://rism.test/stream/tok", "https://rr1.googlevideo.com/x", 4096)),
        ]);
        let core = core_with(&dir, &marker).await;
        core.set_resolver_transport(transport);

        let err = core
            .probe_video_for_window(YT)
            .await
            .expect_err("a resolver failure fails the read");
        assert_eq!(err.to_string(), code, "the error is the resolver's own, by code");
        assert_no_engine_text(&err.to_string());
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert_eq!(core.local_probe_count(), 0, "a failed resolver never starts the local probe");
        assert!(!marker.exists());

        // Retry: the SAME request to the resolver again — nothing else is tried.
        let probe = core.probe_video_for_window(YT).await.unwrap();
        assert_eq!(calls.load(Ordering::SeqCst), 2, "the retry asked the resolver once more");
        assert_eq!(core.local_probe_count(), 0, "and still never the local probe");
        assert!(!marker.exists());
        assert!(!probe["choices"].as_array().unwrap().is_empty());

        // A third read is served from the remembered whole answer: no request.
        let _ = core.probe_video_for_window(YT).await.unwrap();
        assert_eq!(calls.load(Ordering::SeqCst), 2, "a whole answer is not fetched twice for one link");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_first_read_that_times_out_is_asked_once_more_by_itself() {
    use rism_video::resolver::ResolveError;
    // 0.8 (bug 5, Rez's 0.7 test): the FIRST link sat ~12 s on "Reading the link…" and
    // failed with "the reader took too long"; Retry answered at once. The first /quick of a
    // page the server has not extracted yet starts that extraction, and the client gave up
    // at its own 12 s ceiling — one request, no second ask. Now a timeout is asked once more
    // by the read itself (the second ask finds the page ready); nothing else is retried.
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("slow");
    std::fs::create_dir_all(&dir).unwrap();
    let marker = dir.join("LOCAL-PROBE-RAN");
    let (_, calls, seen, transport) = Scripted::new(vec![
        Step::Fail(ResolveError::Timeout),
        Step::Answer(whole_answer("https://rism.test/stream/tok", "https://rr1.googlevideo.com/x", 4096)),
    ]);
    let core = core_with(&dir, &marker).await;
    core.set_resolver_transport(transport);

    let probe = core.probe_video_for_window(YT).await.expect("the second ask answers");
    assert_eq!(calls.load(Ordering::SeqCst), 2, "a timeout is asked exactly once more");
    let seen = seen.lock().unwrap();
    assert!(
        matches!(seen[0], ResolverRequest::Quick { .. }) && matches!(seen[1], ResolverRequest::Quick { .. }),
        "both asks are the resolver's /quick for the page: {:?}",
        *seen
    );
    drop(seen);
    assert!(!probe["choices"].as_array().unwrap().is_empty());
    assert_eq!(core.local_probe_count(), 0, "the device's own yt-dlp still never runs");
    assert!(!marker.exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_read_that_times_out_twice_is_still_the_readers_timeout() {
    use rism_video::resolver::ResolveError;
    // …and once more only: a resolver that never answers is said as what it is, after two
    // asks, never a loop.
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("dead");
    std::fs::create_dir_all(&dir).unwrap();
    let marker = dir.join("LOCAL-PROBE-RAN");
    let (_, calls, _, transport) = Scripted::new(vec![Step::Fail(ResolveError::Timeout)]);
    let core = core_with(&dir, &marker).await;
    core.set_resolver_transport(transport);
    let err = core.probe_video_for_window(YT).await.expect_err("still a failure");
    assert_eq!(err.to_string(), "resolver:timeout");
    assert_eq!(calls.load(Ordering::SeqCst), 2, "one more ask, then the truth");
    assert_eq!(core.local_probe_count(), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_download_job_reads_a_resolver_site_from_the_resolver_not_from_yt_dlp() {
    // No probe before it at all: the job itself, given a YouTube link and a choice, reads the
    // page through the resolver.
    let server = rism_testserver::TestServer::start(Default::default()).await.unwrap();
    server.put_blob("s.mp4", mp4_bytes(4096, 0xCD), "video/mp4");
    let (_, calls, seen, transport) = Scripted::new(vec![Step::Answer(whole_answer(
        &server.url("/blob/s.mp4"),
        "https://rr1.googlevideo.com/x",
        4096,
    ))]);
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("job");
    std::fs::create_dir_all(&dir).unwrap();
    let marker = dir.join("LOCAL-PROBE-RAN");
    let core = core_with(&dir, &marker).await;
    core.set_resolver_transport(transport);

    let items = core.confirm_video(decision(YT, muxed_choice())).unwrap();
    let item = wait_done(&core, &items[0].id).await;
    assert_eq!(item.status, Status::Completed, "{}", item.error.clone().unwrap_or_default());
    assert_eq!(item.category, "video");
    assert_eq!(std::fs::read(item.path()).unwrap(), mp4_bytes(4096, 0xCD));
    assert_eq!(calls.load(Ordering::SeqCst), 1, "the job asked the resolver once");
    assert_eq!(kinds(&seen), "Q", "through /quick, the whole answer when the server has it");
    assert_eq!(core.local_probe_count(), 0, "and never ran the local probe");
    assert!(!marker.exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn cancelling_the_read_ends_the_wait_and_leaves_nothing_behind() {
    let (_, calls, _, transport) = Scripted::new(vec![Step::Hang]);
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("cancel");
    std::fs::create_dir_all(&dir).unwrap();
    let marker = dir.join("LOCAL-PROBE-RAN");
    let core = core_with(&dir, &marker).await;
    core.set_resolver_transport(transport);

    let reader = {
        let core = core.clone();
        tokio::spawn(async move { core.probe_video_for_window(YT).await })
    };
    // The request is in flight (the stand-in never answers it).
    for _ in 0..200 {
        if calls.load(Ordering::SeqCst) == 1 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    core.cancel_page_read(YT);
    let outcome = tokio::time::timeout(std::time::Duration::from_secs(2), reader)
        .await
        .expect("the wait ended at the cancel, not at a timeout")
        .unwrap();
    assert_eq!(outcome.unwrap_err().to_string(), "cancelled");
    // Nothing was remembered for the page: the next read is a new REQUEST (the stand-in is
    // asked again), not a cached answer. It hangs like the first one, and is cancelled too.
    let reader = {
        let core = core.clone();
        tokio::spawn(async move { core.probe_video_for_window(YT).await })
    };
    for _ in 0..200 {
        if calls.load(Ordering::SeqCst) == 2 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert_eq!(calls.load(Ordering::SeqCst), 2, "a cancelled read is not remembered");
    core.cancel_page_read(YT);
    tokio::time::timeout(std::time::Duration::from_secs(2), reader)
        .await
        .expect("the second wait ended at its cancel too")
        .unwrap()
        .unwrap_err();
    assert_eq!(core.local_probe_count(), 0);
    assert!(!marker.exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_page_the_resolver_does_not_serve_is_never_sent_to_it() {
    let (_, calls, _, transport) = Scripted::new(vec![Step::Answer(whole_answer(
        "https://rism.test/stream/tok",
        "https://rr1.googlevideo.com/x",
        4096,
    ))]);
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("other");
    std::fs::create_dir_all(&dir).unwrap();
    let marker = dir.join("LOCAL-PROBE-RAN");
    let core = core_with(&dir, &marker).await;
    core.set_resolver_transport(transport);

    // Another site: the device's own reader (the stand-in), never the resolver. The embedded
    // runtime is process-wide, so under the default parallel test threads another test's
    // stand-in may be the one that runs — which local reader it was is not this test's
    // question. That the LOCAL path ran is: the core counts it.
    let _ = core.probe_video_for_window("https://example.test/watch/1").await;
    assert_eq!(calls.load(Ordering::SeqCst), 0, "nothing but the allowed sites is sent");
    assert!(
        core.local_probe_count() > 0,
        "other sites are still read locally, as before"
    );
}
