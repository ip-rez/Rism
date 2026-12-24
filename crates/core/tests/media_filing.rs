//! A media download lands in the category of the file it really is (Rez's rule for the
//! yt-dlp phase): a video → Video, sound only → Music, whatever the site and whatever the
//! address says. Each item of a playlist is filed by its own type, and the final file carries
//! the page's title with the real extension of the format that was downloaded.
//!
//! The engine is a stand-in yt-dlp (the page's JSON) and a local server (the bytes), so this
//! needs no network and no ffmpeg: every choice here is a single finished track.

use std::path::{Path, PathBuf};

use rism_core::manager::{Core, CoreOptions, VideoDecision};
use rism_core::model::{DownloadItem, Status};
use serde_json::json;

/// One page's answer, in yt-dlp's `-J` shape, whose media is served by `server`.
fn page(server: &rism_testserver::TestServer, title: &str, ext: &str, audio: bool) -> String {
    let url = server.url(&format!("/file/{title}.{ext}?size=64k&type=video/{ext}"));
    let mut format = json!({
        "format_id": ext, "ext": ext, "url": url, "protocol": "https",
        "http_headers": {"User-Agent": "Mozilla/5.0", "Referer": "https://example.test/"},
    });
    if audio {
        format["vcodec"] = json!("none");
        format["acodec"] = json!("mp4a.40.2");
    } else {
        format["vcodec"] = json!("avc1.64001f");
        format["acodec"] = json!("mp4a.40.2");
    }
    json!({
        "id": title, "title": title, "fulltitle": title, "extractor": "generic", "extractor_key": "Generic",
        "webpage_url": "https://example.test/watch/1", "original_url": "https://example.test/watch/1",
        "webpage_url_domain": "example.test", "display_id": title, "direct": true,
        "url": url, "ext": ext, "format_id": ext, "format": ext,
        "formats": [format], "subtitles": {}, "_type": "video",
    })
    .to_string()
}

/// A stand-in yt-dlp printing `probe` (after a moment) for anything but `--version`.
fn fake_ytdlp(dir: &Path, probe: &str) -> PathBuf {
    std::fs::write(dir.join("probe.json"), probe).unwrap();
    #[cfg(windows)]
    {
        let exe = dir.join("yt-dlp.cmd");
        std::fs::write(
            &exe,
            "@echo off\r\nif \"%1\"==\"--version\" (echo 2026.12.12& exit /b 0)\r\ntype \"%~dp0probe.json\"\r\n",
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
            "#!/bin/sh\n[ \"$1\" = --version ] && echo 2026.12.12 && exit 0\ncat \"$(dirname \"$0\")/probe.json\"\n",
        )
        .unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        exe
    }
}

async fn core_with(dir: &Path, probe: &str) -> Core {
    use rism_video::EmbeddedRuntime;
    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let ytdlp = fake_ytdlp(&bin, probe);
    let data = dir.join("data");
    // 1. Before Core::start: a managed deno, so the probe never tries to install tools (the
    //    probe path has no bundled-runtime guard of its own; the job path does).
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
    // 2. The bundled-runtime flag, as the Android shell sets it: the job skips tool
    //    installation and finishes without ffmpeg. Off Android the stand-in script is spawned
    //    directly, so the same code path is exercised on the host.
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
    // 3. Settings. A settings save re-applies the runtime's yt-dlp path, so order is free.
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
        // No title yet: the job names the item from its page once that is read.
        "pageUrl": page_url, "title": null,
        "choice": choice, "options": {},
        "entries": [], "mode": {"type": "now"},
    }))
    .unwrap()
}

/// A choice of the probe's answer by its kind and (for sound only) its id: the engine always
/// lists a-mp3 first, which needs an encoder; `a-m4a` of an AAC track is a plain rename.
async fn choice_of(core: &Core, page_url: &str, kind: &str, id: Option<&str>) -> serde_json::Value {
    let probe = core.probe_video_for_window(page_url).await.unwrap();
    probe["choices"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["kind"] == kind && id.is_none_or(|i| c["id"] == i))
        .cloned()
        .unwrap_or_else(|| panic!("no {kind} choice in {probe}"))
}

async fn wait_done(core: &Core, id: &str) -> DownloadItem {
    // Only a terminal status counts: an item observed before it was started (Idle/Queued)
    // must not be mistaken for a finished download.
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
async fn a_video_lands_in_video_and_sound_only_lands_in_music_whatever_the_address() {
    let server = rism_testserver::TestServer::start(Default::default()).await.unwrap();
    let tmp = tempfile::tempdir().unwrap();

    // The same page, asked for a video. The case's own folder is the download base
    // (core_with sets defaultDir = dir.join("Rism")).
    let dir = tmp.path().join("video");
    let base = dir.join("Rism");
    std::fs::create_dir_all(&dir).unwrap();
    let probe = page(&server, "Big Buck Bunny", "mp4", false);
    let core = core_with(&dir, &probe).await;
    let page_url = "https://example.test/watch/1";
    let items = core.confirm_video(decision(page_url, choice_of(&core, page_url, "video", None).await)).unwrap();
    let item = wait_done(&core, &items[0].id).await;
    assert_eq!(item.status, Status::Completed, "{}", item.error.clone().unwrap_or_default());
    assert_eq!(item.category, "video", "a video is a Video, whatever the site");
    assert_eq!(item.file_name, "Big Buck Bunny.mp4", "the page's title with the format's real extension");
    assert_eq!(item.save_dir, base.join("Video"));
    assert!(item.path().is_file(), "the file is where its category says");

    // The same address, asked for sound only.
    let dir = tmp.path().join("audio");
    let base = dir.join("Rism");
    std::fs::create_dir_all(&dir).unwrap();
    let probe = page(&server, "Big Buck Bunny", "m4a", true);
    let core = core_with(&dir, &probe).await;
    let items = core.confirm_video(decision(page_url, choice_of(&core, page_url, "audio", Some("a-m4a")).await)).unwrap();
    let item = wait_done(&core, &items[0].id).await;
    assert_eq!(item.status, Status::Completed, "{}", item.error.clone().unwrap_or_default());
    assert_eq!(item.category, "music", "sound only is Music, whatever the address");
    assert_eq!(item.file_name, "Big Buck Bunny.m4a");
    assert_eq!(item.save_dir, base.join("Music"));
    assert!(item.path().is_file());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_mixed_playlist_files_each_item_by_its_own_type() {
    let server = rism_testserver::TestServer::start(Default::default()).await.unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("mix");
    let base = dir.join("Rism");
    std::fs::create_dir_all(&dir).unwrap();
    let clip = page(&server, "Clip", "mp4", false);
    let song = page(&server, "Song", "m4a", true);
    let core = core_with(&dir, &clip).await;
    let video_url = "https://example.test/watch/1";
    let audio_url = "https://example.test/watch/2";

    // Two single downloads in turn: the stand-in answers with the page it was given, so the
    // engine's answer is swapped between them.
    let v = core.confirm_video(decision(video_url, choice_of(&core, video_url, "video", None).await)).unwrap();
    let v = wait_done(&core, &v[0].id).await;
    assert_eq!(v.category, "video");
    assert_eq!(v.file_name, "Clip.mp4");

    let dir2 = tmp.path().join("mix2");
    let base2 = dir2.join("Rism");
    std::fs::create_dir_all(&dir2).unwrap();
    let core = core_with(&dir2, &song).await;
    let a = core.confirm_video(decision(audio_url, choice_of(&core, audio_url, "audio", Some("a-m4a")).await)).unwrap();
    let a = wait_done(&core, &a[0].id).await;
    assert_eq!(a.category, "music");
    assert_eq!(a.file_name, "Song.m4a");

    // Where they went: two categories, no folder named after a site, the engine or a channel.
    assert_eq!(v.save_dir, base.join("Video"), "the video's folder");
    assert_eq!(a.save_dir, base2.join("Music"), "the song's folder");
    for d in [&v.save_dir, &a.save_dir] {
        let name = d.file_name().unwrap().to_string_lossy().to_ascii_lowercase();
        for banned in ["youtube", "yt-dlp", "ytdlp", "instagram", "example"] {
            assert!(!name.contains(banned), "{name} is named after {banned}");
        }
    }
}
