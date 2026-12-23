//! The resolver-only flow (0.5): YouTube and Instagram pages are read by the resolver and by
//! nothing else. Every test starts from a FRESH link — nothing is seeded into the probe cache —
//! and goes through the same functions the sheet calls: `probe_video_for_window` (what
//! `probe_video` runs), then `confirm_video` (what the Download button runs).
//!
//! The resolver's transport is replaced at the one place the HTTPS request is made
//! (`Core::set_resolver_transport`): the stand-in sees the page URL the real client would
//! have sent, answers it, and counts the requests. The wire format and the https-only client
//! are `rism-video`'s own tests; here what is proved is the state machine around them:
//!
//! * a fresh link goes to the resolver, the answer opens the quality list, and the device's
//!   own yt-dlp runs ZERO times — not first, not in parallel, not after a failure;
//! * a resolver failure is the error the user sees (by code, with no engine text in it), and
//!   a retry asks the resolver again — still zero local probes;
//! * the bytes then come straight from the answer's CDN link, and the download asks the
//!   resolver nothing more; the file lands in Video (or Music for sound only);
//! * cancelling the read ends the wait at once and leaves nothing behind;
//! * a page the resolver does not serve is never sent to it (and is still read locally).
//!
//! What proves "zero local probes" is the core's own per-Core counter (`local_probe_count`)
//! next to the resolver's request count. The local yt-dlp stand-in also leaves a marker file
//! when it runs; that marker is a second witness where it applies, but the embedded runtime
//! is process-wide, so under parallel test threads another test's stand-in may be the one
//! configured — the counter is the evidence, the marker a bonus.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use rism_core::manager::{Core, CoreOptions, ResolverTransport, VideoDecision};
use rism_core::model::Status;
use rism_video::resolver::{ResolveAnswer, ResolveError};
use serde_json::json;

const YT: &str = "https://www.youtube.com/watch?v=fresh1";
const IG: &str = "https://www.instagram.com/reel/fresh1/";
const CDN_BYTES: u8 = 0xAB;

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

/// The resolver's wire answer for a page: one muxed 360p whose bytes are the test server's.
fn answer_with_cdn(cdn_url: &str) -> ResolveAnswer {
    serde_json::from_value(json!({
        "ok": true, "site": "youtube", "title": "Via Resolver", "duration": 4.0,
        "thumbnail": "https://i.test/t.jpg",
        "formats": [{
            "id": "18", "label": "360p", "height": 360, "ext": "mp4",
            "filesize_approx": 4096, "has_video": true, "has_audio": true,
            "needs_merge": false, "direct_url": cdn_url,
        }],
    }))
    .unwrap()
}

enum Step {
    Answer(ResolveAnswer),
    Fail(ResolveError),
    /// Never answers: the caller must give up first.
    Hang,
}

/// A stand-in resolver: every request is recorded, and the n-th request is answered by the
/// n-th step of the script (a retry sees the next step; the last step repeats).
struct Scripted {
    requests: Arc<AtomicUsize>,
    seen: Arc<std::sync::Mutex<Vec<String>>>,
    steps: Vec<Step>,
}

impl Scripted {
    fn new(steps: Vec<Step>) -> (Arc<Scripted>, Arc<AtomicUsize>, Arc<std::sync::Mutex<Vec<String>>>, ResolverTransport) {
        let requests = Arc::new(AtomicUsize::new(0));
        let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
        let scripted = Arc::new(Scripted {
            requests: requests.clone(),
            seen: seen.clone(),
            steps,
        });
        let transport: ResolverTransport = {
            let scripted = scripted.clone();
            Arc::new(move |url: String| {
                let scripted = scripted.clone();
                Box::pin(async move {
                    let n = scripted.requests.fetch_add(1, Ordering::SeqCst);
                    scripted.seen.lock().unwrap().push(url);
                    // The script is read and dropped before anything is awaited, so the
                    // stand-in stays `Send` (it runs inside the probe's own task).
                    let step = match scripted.steps.get(n).unwrap_or(scripted.steps.last().unwrap()) {
                        Step::Answer(a) => Step::Answer(a.clone()),
                        Step::Fail(e) => Step::Fail(e.clone()),
                        Step::Hang => Step::Hang,
                    };
                    match step {
                        Step::Answer(a) => Ok(a),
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
        python_home: dir.join("py"),
        tmp_dir: dir.join("tmp"),
        updated_ytdlp: None,
        cookies_file: None,
    });
    core.update_settings(&json!({
        "downloads": {"defaultDir": dir.join("Rism"), "useCategoryFolders": true, "autoStart": true},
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

async fn wait_done(core: &Core, id: &str) -> rism_core::model::DownloadItem {
    for _ in 0..400 {
        let item = core.item(id).unwrap();
        match item.status {
            Status::Completed | Status::Failed => return item,
            _ => {}
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    panic!("the download never finished")
}

/// Nothing about a resolver error may carry the engine's or the site's own words.
fn assert_no_engine_text(err: &str) {
    let e = err.to_lowercase();
    for raw in ["sign in", "not a bot", "cookie", "yt-dlp", "settings"] {
        assert!(!e.contains(raw), "the error carries engine text ({raw:?}): {err}");
    }
    assert!(err.starts_with("resolver:"), "the error is a resolver code: {err}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_fresh_youtube_link_is_read_by_the_resolver_only_and_opens_the_quality_list() {
    let server = rism_testserver::TestServer::start(Default::default()).await.unwrap();
    server.put_blob("cdn.mp4", vec![CDN_BYTES; 4096], "video/mp4");
    let (_, calls, seen, transport) =
        Scripted::new(vec![Step::Answer(answer_with_cdn(&server.url("/blob/cdn.mp4")))]);
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("yt");
    std::fs::create_dir_all(&dir).unwrap();
    let marker = dir.join("LOCAL-PROBE-RAN");
    let core = core_with(&dir, &marker).await;
    core.set_resolver_transport(transport);

    // Nothing is seeded: the very first thing that happens to a fresh YouTube link is a
    // request to the resolver.
    let probe = core.probe_video_for_window(YT).await.unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 1, "exactly one request for one attempt");
    assert_eq!(seen.lock().unwrap().as_slice(), [YT], "the page itself is sent");
    let title = probe["title"].as_str().unwrap_or("");
    assert!(title.contains("Via Resolver"), "the sheet's data is the resolver's: {probe}");
    let choice = probe["choices"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["kind"] == "video" && c["height"] == 360)
        .cloned()
        .expect("the resolved answer's 360p choice");
    assert_eq!(core.local_probe_count(), 0, "the device's own yt-dlp never ran");
    assert!(!marker.exists(), "and the stand-in was never executed");

    // Download: straight from the answer's CDN bytes, and the resolver is not asked again.
    let items = core.confirm_video(decision(YT, choice)).unwrap();
    let item = wait_done(&core, &items[0].id).await;
    assert_eq!(
        item.status,
        Status::Completed,
        "{}",
        item.error.clone().unwrap_or_default()
    );
    assert_eq!(item.category, "video");
    assert!(
        item.file_name.starts_with("Via Resolver") && item.file_name.ends_with(".mp4"),
        "{}",
        item.file_name
    );
    assert_eq!(item.save_dir, dir.join("Rism").join("Video"));
    assert_eq!(
        std::fs::read(item.path()).unwrap(),
        vec![CDN_BYTES; 4096],
        "the CDN's bytes, untouched"
    );
    assert_eq!(calls.load(Ordering::SeqCst), 1, "the download asked the resolver nothing more");
    assert_eq!(core.local_probe_count(), 0);
    assert!(!marker.exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_fresh_instagram_link_takes_the_same_path_and_sound_only_lands_in_music() {
    let server = rism_testserver::TestServer::start(Default::default()).await.unwrap();
    server.put_blob("a.m4a", vec![0x11u8; 2048], "audio/mp4");
    let answer: ResolveAnswer = serde_json::from_value(json!({
        "ok": true, "site": "instagram", "title": "Reel", "duration": 9.0, "formats": [
            {"id": "a", "label": "Audio", "ext": "m4a", "filesize_approx": 2048,
             "has_video": false, "has_audio": true, "direct_url": server.url("/blob/a.m4a")}
        ],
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
    assert_eq!(seen.lock().unwrap().as_slice(), [IG]);
    // The picker's first sound-only row is the re-encoded target (MP3 from an AAC track),
    // which this build cannot do; the original format's row is a plain rename and is the one
    // the sheet's default picks (`ANDROID_LIMITS.usable`). Choose that one, as the user would.
    let audio = probe["choices"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["kind"] == "audio" && c["needsEncode"] != true)
        .cloned()
        .expect("a sound-only choice in the track's own format");
    assert_eq!(core.local_probe_count(), 0);
    assert!(!marker.exists());

    let items = core.confirm_video(decision(IG, audio)).unwrap();
    let item = wait_done(&core, &items[0].id).await;
    assert_eq!(
        item.status,
        Status::Completed,
        "{}",
        item.error.clone().unwrap_or_default()
    );
    assert_eq!(item.category, "music", "sound only is filed in Music");
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_eq!(core.local_probe_count(), 0);
    assert!(!marker.exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_resolver_failure_is_the_error_the_user_sees_and_a_retry_asks_the_resolver_again() {
    for (code, error) in [
        ("resolver:timeout", ResolveError::Timeout),
        ("resolver:unreachable", ResolveError::Unreachable),
        ("resolver:tls", ResolveError::Tls),
        ("resolver:server", ResolveError::Server(503)),
        ("resolver:refused", ResolveError::Refused),
        ("resolver:bad_answer", ResolveError::BadAnswer),
    ] {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("err");
        std::fs::create_dir_all(&dir).unwrap();
        let marker = dir.join("LOCAL-PROBE-RAN");
        // Attempt 1 fails; the retry (attempt 2) is answered.
        let (_, calls, _, transport) = Scripted::new(vec![
            Step::Fail(error.clone()),
            Step::Answer(answer_with_cdn("https://cdn.invalid/v.mp4")),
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

        // A third read within the TTL is served from the remembered answer: no request.
        let _ = core.probe_video_for_window(YT).await.unwrap();
        assert_eq!(calls.load(Ordering::SeqCst), 2, "a fresh answer is not fetched twice for one link");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_download_job_reads_a_resolver_site_from_the_resolver_not_from_yt_dlp() {
    // No probe before it at all: the job itself, given a YouTube link and a choice, reads
    // the page through the resolver. (0.4 ran the local probe first and fell back.)
    let server = rism_testserver::TestServer::start(Default::default()).await.unwrap();
    server.put_blob("cdn.mp4", vec![0xCDu8; 4096], "video/mp4");
    let (_, calls, _, transport) =
        Scripted::new(vec![Step::Answer(answer_with_cdn(&server.url("/blob/cdn.mp4")))]);
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("job");
    std::fs::create_dir_all(&dir).unwrap();
    let marker = dir.join("LOCAL-PROBE-RAN");
    let core = core_with(&dir, &marker).await;
    core.set_resolver_transport(transport);

    let items = core
        .confirm_video(decision(YT, json!({"id": "18", "kind": "video", "height": 360})))
        .unwrap();
    let item = wait_done(&core, &items[0].id).await;
    assert_eq!(
        item.status,
        Status::Completed,
        "{}",
        item.error.clone().unwrap_or_default()
    );
    assert_eq!(item.category, "video");
    assert_eq!(std::fs::read(item.path()).unwrap(), vec![0xCDu8; 4096]);
    assert_eq!(calls.load(Ordering::SeqCst), 1, "the job asked the resolver once");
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
    let (_, calls, _, transport) =
        Scripted::new(vec![Step::Answer(answer_with_cdn("https://cdn.invalid/v.mp4"))]);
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
