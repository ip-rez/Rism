//! The resolver path (0.4): a page the device cannot read itself goes to the resolver
//! server (only YouTube/Instagram are ever sent), the answer becomes the page's formats,
//! and the download proceeds exactly as a locally-probed one would — direct CDN bytes when
//! the server got a link, the server's Range-capable stream when it did not. The resolver's
//! errors never mask the device's own: a refused resolve keeps the original message.
//!
//! Transport note: the local stand-in server speaks plain http (no TLS), and the client
//! refuses a non-https resolver base BY DESIGN. So the fetch itself is unit-tested in
//! `rism-video` (env override validated https), and here the answer flows through the same
//! parsing (`answer_to_video_info`) into a REAL download from its direct_url — proving
//! answer → formats → plan → download → categorize end to end. The fail-closed behavior
//! (a non-https or refused resolver never turns into a download) is test 2.

use std::path::{Path, PathBuf};

use rism_core::manager::{Core, CoreOptions, VideoDecision};
use rism_core::model::Status;
use serde_json::json;

/// The resolver's wire answer, as its bytes: the shape `POST /resolve` returns. Test 1
/// parses these bytes through the same `answer_to_video_info` the real client feeds.
fn resolver_answer(formats: serde_json::Value) -> Vec<u8> {
    json!({
        "ok": true, "site": "youtube", "title": "Via Resolver", "duration": 4.0,
        "thumbnail": "https://i.test/t.jpg", "formats": formats,
    })
    .to_string()
    .into_bytes()
}

/// A stand-in yt-dlp that FAILS for the page (the device cannot read it) and answers
/// `--version` normally — the shape YouTube answers on a datacenter-like IP.
fn failing_ytdlp(dir: &Path, probe: &str) -> PathBuf {
    std::fs::write(dir.join("probe.json"), probe).unwrap();
    #[cfg(windows)]
    {
        let exe = dir.join("yt-dlp.cmd");
        std::fs::write(
            &exe,
            "@echo off\r\nif \"%1\"==\"--version\" (echo 2026.12.12& exit /b 0)\r\necho ERROR: [youtube] merge1: Sign in to confirm you're not a bot.& exit /b 1\r\n",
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
            "#!/bin/sh\n[ \"$1\" = --version ] && echo 2026.12.12 && exit 0\necho 'ERROR: Sign in to confirm you are not a bot' >&2\nexit 1\n",
        )
        .unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        exe
    }
}

/// Same as `media_filing.rs`'s harness, with the failing yt-dlp and the resolver's address
/// pointed at the local stand-in (`RISM_RESOLVER_URL`).
async fn core_with(dir: &Path, probe: &str, resolver_base: &str) -> Core {
    use rism_video::EmbeddedRuntime;
    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let ytdlp = failing_ytdlp(&bin, probe);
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
    // SAFETY: each test in this file sets the resolver base before any resolve runs.
    unsafe { std::env::set_var("RISM_RESOLVER_URL", resolver_base) };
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
    panic!("the download never finished");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[cfg(unix)]
async fn a_resolved_answer_downloads_straight_from_its_cdn_bytes_into_video() {
    let server = rism_testserver::TestServer::start(Default::default()).await.unwrap();
    // The "CDN" the answer points at: exact bytes served by the test server.
    server.put_blob("cdn.mp4", vec![0xABu8; 4096], "video/mp4");
    // One muxed direct-URL format: one finished file, no merge needed.
    let formats = json!([{
        "id": "18", "label": "360p", "height": 360, "ext": "mp4",
        "filesize_approx": 4096, "has_video": true, "has_audio": true,
        "needs_merge": false, "direct_url": server.url("/blob/cdn.mp4"),
    }]);
    let answer: rism_video::resolver::ResolveAnswer =
        serde_json::from_slice(&resolver_answer(formats)).unwrap();

    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("resolved");
    std::fs::create_dir_all(&dir).unwrap();
    // The device's own probe is the failing stand-in (the bot check); the resolver's
    // answer is injected through the SAME parsing the real client feeds (`answer_to_video_info`),
    // via the probe cache `resolve_via_server` reads — the transport itself is proven in
    // `rism-video`'s unit tests.
    let core = core_with(&dir, "{}", &server.base_url()).await;
    let page_url = "https://www.youtube.com/watch?v=merge1";
    let info = rism_video::resolver::answer_to_video_info(&answer, page_url, "https://resolver.test");
    let probe = serde_json::to_value(rism_video::Probe::Video(Box::new(info))).unwrap();
    core.seed_video_probe(page_url, probe);

    let choice = {
        let probe_json = core.probe_video_for_window(page_url).await.unwrap();
        probe_json["choices"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["kind"] == "video" && c["height"] == 360)
            .cloned()
            .expect("the resolved answer's 360p choice")
    };
    // The cached (resolved) formats carry the direct_url: the download goes straight to
    // the CDN bytes, and the file lands in Video.
    let items = core.confirm_video(decision(page_url, choice)).unwrap();
    let item = wait_done(&core, &items[0].id).await;
    assert_eq!(
        item.status,
        Status::Completed,
        "{}",
        item.error.clone().unwrap_or_default()
    );
    assert_eq!(item.category, "video");
    // The name comes from the template over the page's fields: "Via Resolver" + the id the
    // URL carries (merge1) — the same naming any locally-probed download gets.
    assert!(
        item.file_name.starts_with("Via Resolver") && item.file_name.ends_with(".mp4"),
        "{}",
        item.file_name
    );
    assert_eq!(item.save_dir, dir.join("Rism").join("Video"));
    let bytes = std::fs::read(item.path()).unwrap();
    assert_eq!(bytes, vec![0xABu8; 4096], "the CDN's bytes, untouched");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[cfg(unix)]
async fn a_non_https_or_refused_resolver_fails_closed_and_a_disallowed_site_is_never_sent() {
    let server = rism_testserver::TestServer::start(Default::default()).await.unwrap();

    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("refused");
    std::fs::create_dir_all(&dir).unwrap();
    // The base URL the test hands in is plain http: the client refuses it BEFORE any
    // request (resolver_base demands https), so resolve_via_server answers None and the
    // DEVICE's own error stands — fail-closed, never a half-resolved download.
    let core = core_with(&dir, "{}", &server.base_url()).await;

    // 1. An allowed site with an unusable resolver (non-https base here; a refused
    //    ok:false answer behaves the same through resolve()'s error → None): the DEVICE's
    //    error stands (the bot-check words the UI translates), never a resolver error.
    let page_url = "https://www.youtube.com/watch?v=merge1";
    let items = core
        .confirm_video(decision(page_url, json!({"id": "v360", "kind": "video", "height": 360})))
        .unwrap();
    let item = wait_done(&core, &items[0].id).await;
    assert_eq!(item.status, Status::Failed);
    let err = item.error.unwrap_or_default();
    assert!(
        err.to_lowercase().contains("bot") || err.to_lowercase().contains("sign in"),
        "the device's own error is kept: {err}"
    );

    // 2. A disallowed site: nothing is sent (the resolver never logged a request), and the
    //    device's error stands.
    let items = core
        .confirm_video(decision(
            "https://example.test/watch/1",
            json!({"id": "v360", "kind": "video", "height": 360}),
        ))
        .unwrap();
    let item = wait_done(&core, &items[0].id).await;
    assert_eq!(item.status, Status::Failed);
    // No request this server ever received carried the disallowed URL (nothing to send:
    // the allowlist refuses before the client is even built).
    let sent = server.stats().requests.iter().any(|r| {
        r.uri.contains("example.test") || r.uri.contains("%3A%2F%2Fexample")
    });
    assert!(!sent, "a disallowed site is never sent to the resolver");
}
