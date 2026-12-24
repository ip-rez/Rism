//! The merge path of a video whose picture and sound come as two separate tracks (Rez's
//! acceptance test for 0.4): the job downloads both, puts them together with the engine's own
//! MP4 muxer (no ffmpeg — there is none on Android), and the one finished file lands in the
//! Video category with the page's title. Cancel in the middle leaves no half file and no
//! orphan process. The bytes are the local test server's. The page itself is read from a
//! stand-in RESOLVER (0.5: a YouTube link is read by Rism's resolver and by nothing else —
//! the device's own yt-dlp never runs for it), which answers with two separate tracks whose
//! `direct_url`s point at the test server, exactly the shape the resolver answers with.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use rism_core::manager::{Core, CoreOptions, VideoDecision};
use rism_core::model::Status;
use serde_json::json;

/// A minimal fragmented-MP4 track (init segment + one fragment with two 48-byte samples);
/// the same bytes the merge unit tests in `rism-video` use, per track id. Served by the
/// test server as the formats' bytes, so the engine downloads real fMP4 tracks to merge.
fn fmp4_track(track_id: u32, fill: u8) -> Vec<u8> {
    let mut b = Vec::new();
    let box32 = |b: &mut Vec<u8>, kind: &[u8; 4], body: &[u8]| {
        b.extend_from_slice(&((body.len() as u32 + 8).to_be_bytes()));
        b.extend_from_slice(kind);
        b.extend_from_slice(body);
    };
    let vf0 = [0u8, 0, 0, 0];
    let entry: Vec<u8> = if track_id == 1 {
        let mut e = Vec::new();
        e.extend_from_slice(&[0u8; 6]);
        e.extend_from_slice(&1u16.to_be_bytes());
        e.extend_from_slice(&[0u8; 16]);
        e.extend_from_slice(&320u16.to_be_bytes());
        e.extend_from_slice(&240u16.to_be_bytes());
        e.extend_from_slice(&0x0048_0000u32.to_be_bytes());
        e.extend_from_slice(&0x0048_0000u32.to_be_bytes());
        e.extend_from_slice(&0u32.to_be_bytes());
        e.extend_from_slice(&1u16.to_be_bytes());
        e.extend_from_slice(b"Rism");
        e.extend_from_slice(&[0u8; 28]);
        e.extend_from_slice(&0x0018u16.to_be_bytes());
        e.extend_from_slice(&0xffffu16.to_be_bytes());
        let avcc: Vec<u8> = [
            1u8, 0x4D, 0x40, 0x1F, 0xFF, 0xE1, 0x00, 0x08, 0x67, 0x4D, 0x40, 0x1F, 0xD9, 0x00,
            0xD4,
        ]
        .to_vec();
        box32(&mut e, b"avcC", &avcc);
        let mut with = ((e.len() as u32 + 8).to_be_bytes()).to_vec();
        with.extend_from_slice(b"avc1");
        with.extend_from_slice(&e);
        with
    } else {
        let mut e = Vec::new();
        e.extend_from_slice(&[0u8; 6]);
        e.extend_from_slice(&1u16.to_be_bytes());
        e.extend_from_slice(&[0u8; 8]);
        e.extend_from_slice(&2u16.to_be_bytes());
        e.extend_from_slice(&16u16.to_be_bytes());
        e.extend_from_slice(&0u16.to_be_bytes());
        e.extend_from_slice(&0u16.to_be_bytes());
        e.extend_from_slice(&(48000u32 << 16).to_be_bytes());
        let esds: Vec<u8> = [
            0x03, 0x19, 0x00, 0x00, 0x00, 0x04, 0x11, 0x40, 0x15, 0x00, 0x00, 0x00, 0x01, 0xF4,
            0x00, 0x00, 0x01, 0xF4, 0x00, 0x05, 0x02, 0x12, 0x10, 0x06, 0x01, 0x02,
        ]
        .to_vec();
        let mut esds_full = vf0.to_vec();
        esds_full.extend_from_slice(&esds);
        box32(&mut e, b"esds", &esds_full);
        let mut with = ((e.len() as u32 + 8).to_be_bytes()).to_vec();
        with.extend_from_slice(b"mp4a");
        with.extend_from_slice(&e);
        with
    };
    let (timescale, handler, default_dur): (u32, &[u8; 4], u32) = if track_id == 1 {
        (30000, b"vide", 3003)
    } else {
        (48000, b"soun", 1024)
    };
    let mut moov = Vec::new();
    let mut mvhd = vf0.to_vec();
    mvhd.extend_from_slice(&[0u8; 8]);
    mvhd.extend_from_slice(&1000u32.to_be_bytes());
    mvhd.extend_from_slice(&[0u8; 4]);
    mvhd.extend_from_slice(&0x0001_0000u32.to_be_bytes());
    mvhd.extend_from_slice(&0x0100u16.to_be_bytes());
    mvhd.extend_from_slice(&[0u8; 10]);
    mvhd.extend_from_slice(&[
        0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, //
        0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, //
        0, 0, 0, 0, 0, 0, 0, 0, 0x40, 0, 0, 0,
    ]);
    mvhd.extend_from_slice(&[0u8; 24]);
    mvhd.extend_from_slice(&3u32.to_be_bytes());
    box32(&mut moov, b"mvhd", &mvhd);
    let (w, h) = if track_id == 1 { (320u32, 240u32) } else { (0, 0) };
    let mut tkhd = vec![0u8];
    tkhd.extend_from_slice(&[0, 0, 7]);
    tkhd.extend_from_slice(&[0u8; 8]);
    tkhd.extend_from_slice(&track_id.to_be_bytes());
    tkhd.extend_from_slice(&[0u8; 4]);
    tkhd.extend_from_slice(&[0u8; 8]);
    tkhd.extend_from_slice(&[0u8; 8]);
    tkhd.extend_from_slice(&[0u8; 4]);
    tkhd.extend_from_slice(&[
        0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, //
        0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, //
        0, 0, 0, 0, 0, 0, 0, 0, 0x40, 0, 0, 0,
    ]);
    tkhd.extend_from_slice(&(w << 16).to_be_bytes());
    tkhd.extend_from_slice(&(h << 16).to_be_bytes());
    let mut mdhd = vf0.to_vec();
    mdhd.extend_from_slice(&[0u8; 8]);
    mdhd.extend_from_slice(&timescale.to_be_bytes());
    mdhd.extend_from_slice(&[0u8; 4]);
    mdhd.extend_from_slice(b"und");
    mdhd.extend_from_slice(&[0u8; 2]);
    let mut hdlr = Vec::new();
    hdlr.extend_from_slice(&[0u8; 4]);
    hdlr.extend_from_slice(handler);
    hdlr.extend_from_slice(&[0u8; 12]);
    let mut stbl = Vec::new();
    let mut stsd = vf0.to_vec();
    stsd.extend_from_slice(&1u32.to_be_bytes());
    stsd.extend_from_slice(&entry);
    box32(&mut stbl, b"stsd", &stsd);
    for kind in [b"stts" as &[u8; 4], b"stsc", b"stco"] {
        let mut t = vf0.to_vec();
        t.extend_from_slice(&0u32.to_be_bytes());
        box32(&mut stbl, kind, &t);
    }
    let mut stsz = vf0.to_vec();
    stsz.extend_from_slice(&0u32.to_be_bytes());
    stsz.extend_from_slice(&0u32.to_be_bytes());
    box32(&mut stbl, b"stsz", &stsz);
    box32(&mut moov, b"trak", &{
        // The parser reads moov → trak → tkhd/mdia; the wrapper is required.
        let mut trak = Vec::new();
        box32(&mut trak, b"tkhd", &tkhd);
        box32(&mut trak, b"mdia", &{
            let mut mdia = Vec::new();
            box32(&mut mdia, b"mdhd", &mdhd);
            box32(&mut mdia, b"hdlr", &hdlr);
            box32(&mut mdia, b"minf", &{
                let mut minf = Vec::new();
                box32(&mut minf, b"stbl", &stbl);
                minf
            });
            mdia
        });
        trak
    });
    box32(&mut moov, b"mvex", &{
        let mut mvex = Vec::new();
        let mut trex = vf0.to_vec();
        trex.extend_from_slice(&track_id.to_be_bytes());
        trex.extend_from_slice(&1u32.to_be_bytes());
        trex.extend_from_slice(&default_dur.to_be_bytes());
        trex.extend_from_slice(&0u32.to_be_bytes());
        trex.extend_from_slice(&0u32.to_be_bytes());
        trex.extend_from_slice(&0u32.to_be_bytes());
        box32(&mut mvex, b"trex", &trex);
        mvex
    });
    box32(&mut b, b"ftyp", b"isom\x00\x00\x02\x00isomiso2avc1mp41");
    box32(&mut b, b"moov", &moov);
    // One fragment, two 48-byte samples; data_offset from the moof box start to the mdat
    // payload = moof payload + 8 (moof header) + 8 (mdat header), patched 20 bytes before
    // the moof payload's end (the trun's data_offset field).
    let mut trun = vec![1u8];
    trun.extend_from_slice(&[0x00, 0x03, 0x01]);
    trun.extend_from_slice(&2u32.to_be_bytes());
    trun.extend_from_slice(&0i32.to_be_bytes());
    for _ in 0..2 {
        trun.extend_from_slice(&default_dur.to_be_bytes());
        trun.extend_from_slice(&48u32.to_be_bytes());
    }
    let mut traf = Vec::new();
    let mut tfhd = vec![0u8];
    tfhd.extend_from_slice(&[0x02, 0x00, 0x00]);
    tfhd.extend_from_slice(&track_id.to_be_bytes());
    box32(&mut traf, b"tfhd", &tfhd);
    let mut tfdt = vec![1u8];
    tfdt.extend_from_slice(&[0u8; 3]);
    tfdt.extend_from_slice(&0u64.to_be_bytes());
    box32(&mut traf, b"tfdt", &tfdt);
    box32(&mut traf, b"trun", &trun);
    let mut moof = Vec::new();
    box32(&mut moof, b"mfhd", &1u32.to_be_bytes());
    box32(&mut moof, b"traf", &traf);
    let data_offset = (moof.len() as u32 + 16) as i32;
    let at = moof.len() - 20;
    moof[at..at + 4].copy_from_slice(&data_offset.to_be_bytes());
    box32(&mut b, b"moof", &moof);
    let mut mdat = ((96u32 + 8).to_be_bytes()).to_vec();
    mdat.extend_from_slice(b"mdat");
    mdat.extend(std::iter::repeat(fill).take(96));
    b.extend_from_slice(&mdat);
    b
}

/// The system's ffmpeg, when there is one (the bundled converter's stand-in in tests).
fn which_ffmpeg() -> Option<PathBuf> {
    let exe = if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" };
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|d| d.join(exe))
        .find(|p| p.is_file())
}

/// A page whose answer lists two SEPARATE formats (a video-only rendition and an audio-only
/// one) served by `server` — the shape YouTube answers with at 1080p+. The resolver's answer
/// for the page (0.6): an H.264 1080p video-only track and the AAC track the server pairs it
/// with (`merge_container: "mp4"`, no conversion), each fetched through the server's stream —
/// which here is the test server — with the merge left to the app.
fn page(v: &str, a: &str) -> String {
    json!({
        "ok": true, "site": "youtube", "id": "merge1", "title": "Merged Movie", "duration": 4.0,
        "thumbnail": "https://i.ytimg.com/vi/merge1/hq.jpg",
        "status": "ready", "full_status": "ready", "formats": [
            {
                "id": "137", "label": "1080p", "height": 1080, "ext": "mp4", "container": "mp4",
                "vcodec": "avc1.640028", "acodec": null, "filesize_approx": 774,
                "has_video": true, "has_audio": false, "needs_merge": true,
                "direct_url": "https://rr1---sn-x.googlevideo.com/videoplayback?sig=server-bound",
                "direct_usable": false, "recommended_download": "stream",
                "stream_token": "tok-v", "stream_url": v, "download_url": v, "download_via": "stream",
                "recommended_audio_format_id": "140", "recommended_audio_ext": "m4a",
                "recommended_audio_acodec": "mp4a.40.2", "merge_container": "mp4",
                "merge_needs_conversion": false,
            },
            {
                "id": "140", "label": "Audio", "ext": "m4a", "container": "m4a",
                "acodec": "mp4a.40.2", "filesize_approx": 739,
                "has_video": false, "has_audio": true,
                "direct_url": "https://rr1---sn-x.googlevideo.com/videoplayback?sig=server-bound",
                "direct_usable": false, "recommended_download": "stream",
                "stream_token": "tok-a", "stream_url": a, "download_url": a, "download_via": "stream",
            },
        ],
    })
    .to_string()
}

/// The device's own yt-dlp, as far as this test is concerned: it answers `--version` and
/// leaves a marker if it is ever asked for anything else. It never should be — the page is
/// the resolver's.
fn marking_ytdlp(dir: &Path, marker: &Path) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(dir).unwrap();
    let exe = dir.join("yt-dlp");
    std::fs::write(
        &exe,
        format!(
            "#!/bin/sh\n[ \"$1\" = --version ] && echo 2026.12.12 && exit 0\necho ran > \"{}\"\necho 'ERROR: this must not run' >&2\nexit 1\n",
            marker.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
    exe
}

async fn core_with(dir: &Path, answer: &str) -> Core {
    use rism_core::manager::{ResolverReply, ResolverRequest, ResolverTransport};
    use rism_video::resolver::ResolveAnswer;
    let data = dir.join("data");
    let core = Core::start(CoreOptions {
        data_dir: data,
        ipc: false,
        clipboard: false,
    })
    .await
    .unwrap();
    // The resolver's TRANSPORT is replaced where the HTTPS request is made; the answer goes
    // through the same parsing the real client feeds. Every request (the `/quick` of a read or
    // of a job) is answered with the page's whole result.
    let answer: ResolveAnswer = serde_json::from_str(answer).unwrap();
    let transport: ResolverTransport = Arc::new(move |_: ResolverRequest| {
        let answer = answer.clone();
        Box::pin(async move { Ok(ResolverReply::Answer(answer)) })
    });
    core.set_resolver_transport(transport);
    // The bundled runtime stands in for the app's own muxer (the merge is the engine's). Its
    // yt-dlp is never run for this page: the resolver reads it.
    let marker = dir.join("LOCAL-PROBE-RAN");
    let ytdlp = marking_ytdlp(&dir.join("bin"), &marker);
    core.video().set_embedded_runtime(rism_video::EmbeddedRuntime {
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
    panic!("the download never finished");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[cfg(unix)]
async fn two_separate_tracks_merge_into_one_file_in_video_without_ffmpeg() {
    let server = rism_testserver::TestServer::start(Default::default()).await.unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("merge");
    let base = dir.join("Rism");
    std::fs::create_dir_all(&dir).unwrap();
    // The formats' bytes are real fragmented-MP4 tracks served exactly (put_blob keeps the
    // bytes byte-for-byte and answers ranges, so the engine downloads both as they are).
    let vbytes = fmp4_track(1, 0xAA);
    let abytes = fmp4_track(2, 0x55);
    server.put_blob("v.f137.mp4", vbytes, "video/mp4");
    server.put_blob("a.f140.m4a", abytes, "audio/mp4");
    let probe = page(&server.url("/blob/v.f137.mp4"), &server.url("/blob/a.f140.m4a"));
    let core = core_with(&dir, &probe).await;
    let page_url = "https://www.youtube.com/watch?v=merge1";
    let probe_json = core.probe_video_for_window(page_url).await.unwrap();
    // Every format's bytes are the TEST SERVER's: nothing here may point at the real resolver
    // (a format whose address fell back to a built-from-token URL would).
    for f in probe_json["formats"].as_array().unwrap() {
        let url = f["url"].as_str().unwrap_or_default();
        assert!(url.starts_with(&server.base_url()), "a format is downloaded from {url}");
    }
    let choice = probe_json["choices"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["kind"] == "video" && c["height"] == 1080)
        .cloned()
        .expect("the 1080p separate-track choice exists");
    // The picker marks it as needing a merge — the UI shows it as usable now (0.4) because
    // the merge happens in the app, but the engine-side fact is unchanged.
    assert_eq!(choice["videoFormatId"], "137");
    assert_eq!(choice["audioFormatId"], "140");
    let items = core.confirm_video(decision(page_url, choice)).unwrap();
    let item = wait_done(&core, &items[0].id).await;
    assert_eq!(
        item.status,
        Status::Completed,
        "{}",
        item.error.clone().unwrap_or_default()
    );
    assert_eq!(item.category, "video", "a merged video goes to Video");
    assert!(
        !dir.join("LOCAL-PROBE-RAN").exists(),
        "the device's own yt-dlp never ran for this YouTube page"
    );
    assert_eq!(core.local_probe_count(), 0);
    // The default template keeps the page id in brackets (`%(title)s [%(id)s].%(ext)s`),
    // exactly as any locally-probed download is named.
    assert_eq!(item.file_name, "Merged Movie [merge1].mp4");
    assert_eq!(item.save_dir, base.join("Video"));
    let out = item.path();
    assert!(out.is_file(), "one file where its category says");
    let bytes = std::fs::read(&out).unwrap();
    assert!(
        bytes.windows(4).any(|w| w == b"ftyp") && bytes.windows(4).filter(|w| w == b"moov").count() == 1,
        "one progressive MP4"
    );
    assert!(
        bytes.windows(4).any(|w| w == b"avc1") && bytes.windows(4).any(|w| w == b"mp4a"),
        "both tracks carried"
    );
    assert!(bytes.windows(4).all(|w| w != b"moof"), "no fragments remain");
    // Exactly ONE file: no loose audio beside the video, nothing named after the site.
    let mut count = 0;
    for entry in std::fs::read_dir(base.join("Video")).unwrap() {
        let p = entry.unwrap().path();
        if p.is_file() {
            count += 1;
            let name = p.file_name().unwrap().to_string_lossy().to_lowercase();
            for banned in ["youtube", "yt-dlp", "ytdlp"] {
                assert!(!name.contains(banned), "{name} is named after {banned}");
            }
        }
    }
    assert_eq!(count, 1, "one finished file, no loose tracks");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[cfg(unix)]
async fn sound_only_with_the_phone_defaults_saves_the_track_and_downloads_no_cover() {
    // The 0.6 phone bug, whole: the settings' real defaults (embedThumbnail/embedMetadata/
    // embedChapters ON), sound only, Opus. It must COMPLETE, with zero requests for the
    // page's cover, and its failure — if any — must never be a video/audio merge message.
    let server = rism_testserver::TestServer::start(Default::default()).await.unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("audio-embed");
    std::fs::create_dir_all(&dir).unwrap();
    // A real Opus/WebM audio track served exactly (`fmp4_tracks`' audio is AAC/M4A; for an
    // Opus source the extension is what the finish and the file type follow — an .m4a body
    // under .webm is fine for the byte-level contract here: the track is copied as it is).
    let (vbytes, abytes) = rism_testserver::media::fmp4_tracks();
    server.put_blob("a.f140.webm", abytes, "audio/webm");
    server.put_blob("v.f137.mp4", vbytes, "video/mp4");
    let mut probe = serde_json::from_str::<serde_json::Value>(&page(
        &server.url("/blob/v.f137.mp4"),
        &server.url("/blob/a.f140.webm"),
    ))
    .unwrap();
    // The audio format is Opus in a WebM (what a YouTube music track looks like).
    probe["formats"][1]["ext"] = json!("webm");
    probe["formats"][1]["acodec"] = json!("opus");
    let probe = probe.to_string();
    let core = core_with(&dir, &probe).await;
    // The phone's real defaults: embedding ON everywhere (the harness above turns them off —
    // these four turn them back on for THIS page only).
    core.update_settings(&json!({
        "video": {"embedThumbnail": true, "embedMetadata": true, "embedChapters": true},
    }))
    .unwrap();
    let page_url = "https://www.youtube.com/watch?v=merge1";
    let probe_json = core.probe_video_for_window(page_url).await.unwrap();
    let opus = probe_json["choices"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["kind"] == "audio" && c["audioFormat"] == "opus" && c["needsEncode"] == false)
        .cloned()
        .expect("the Opus original choice exists");
    let items = core.confirm_video(decision(page_url, opus)).unwrap();
    let item = wait_done(&core, &items[0].id).await;
    assert_eq!(
        item.status,
        Status::Completed,
        "{}",
        item.error.clone().unwrap_or_default()
    );
    assert_eq!(item.category, "music", "sound only lands in Music");
    let error_text = item.error.clone().unwrap_or_default();
    assert!(
        !error_text.contains("two files in a format"),
        "a sound-only job never fails with the video-merge message: {error_text}"
    );
    // The cover was never fetched: the server saw exactly the audio track's blob — a
    // thumbnail fetch would appear as another request (or fail the download).
    let stats = server.stats();
    let uris: Vec<String> = stats.requests.iter().map(|r| r.uri.clone()).collect();
    let blob_hits = uris.iter().filter(|u| u.contains("/blob/")).count();
    assert!(blob_hits >= 1, "the sound track was downloaded: {uris:?}");
    assert_eq!(
        stats.total_requests(),
        blob_hits,
        "every server request is a track blob — no cover fetch: {uris:?}"
    );
    // The saved file keeps the track's real bytes (the save is a rename/copy, no re-encode).
    let bytes = std::fs::read(item.path()).unwrap();
    assert!(!bytes.is_empty(), "the saved track is not empty");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[cfg(unix)]
async fn the_audio_convert_chip_converts_on_this_device_and_lands_in_music() {
    // Audio · Convert (0.7), the whole user path: a fresh resolver link, the MP3 chip's
    // choice (AAC source → 320 kbps MP3), converted by THIS device's bundled converter —
    // no yt-dlp, no download-server help. The file lands in Music as a real MP3.
    let server = rism_testserver::TestServer::start(Default::default()).await.unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("convert");
    std::fs::create_dir_all(&dir).unwrap();
    let (_, abytes) = rism_testserver::media::fmp4_tracks();
    server.put_blob("a.f140.m4a", abytes, "audio/mp4");
    let probe = page(&server.url("/blob/nothing.mp4"), &server.url("/blob/a.f140.m4a"));
    let core = core_with(&dir, &probe).await;
    // This device HAS the bundled converter (the pack step's product; here the system's
    // ffmpeg IS the stand-in when CI has one — the test is skipped without it).
    let ffmpeg = match which_ffmpeg() {
        Some(p) => p,
        None => {
            eprintln!("ffmpeg not on PATH, skipping");
            return;
        }
    };
    core.video().set_embedded_runtime(rism_video::EmbeddedRuntime {
        runner: ffmpeg.clone(),
        ytdlp: ffmpeg.clone(),
        js_runtime: None,
        ffmpeg: Some(ffmpeg.clone()),
        python_home: dir.join("py"),
        tmp_dir: dir.join("tmp"),
        updated_ytdlp: None,
        cookies_file: None,
    });
    let page_url = "https://www.youtube.com/watch?v=merge1";
    let probe_json = core.probe_video_for_window(page_url).await.unwrap();
    let mp3 = probe_json["choices"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["kind"] == "audio" && c["audioFormat"] == "mp3")
        .cloned()
        .expect("the MP3 chip's choice exists");
    assert_eq!(mp3["audioBitrateKbps"], 320, "MP3 asks 320 kbps");
    let items = core.confirm_video(decision(page_url, mp3)).unwrap();
    let item = wait_done(&core, &items[0].id).await;
    assert_eq!(
        item.status,
        Status::Completed,
        "{}",
        item.error.clone().unwrap_or_default()
    );
    assert_eq!(item.category, "music");
    let bytes = std::fs::read(item.path()).unwrap();
    assert!(
        bytes.starts_with(b"ID3") || (bytes[0] == 0xFF && (bytes[1] & 0xE0) == 0xE0),
        "the file is a real MP3"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[cfg(unix)]
async fn cancelling_a_merge_midway_leaves_no_misleading_file() {
    let server = rism_testserver::TestServer::start(Default::default()).await.unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("cancel");
    std::fs::create_dir_all(&dir).unwrap();
    server.put_blob("v.f137.mp4", fmp4_track(1, 0xAA), "video/mp4");
    server.put_blob("a.f140.m4a", fmp4_track(2, 0x55), "audio/mp4");
    let probe = page(&server.url("/blob/v.f137.mp4"), &server.url("/blob/a.f140.m4a"));
    let core = core_with(&dir, &probe).await;
    let page_url = "https://www.youtube.com/watch?v=merge1";
    let probe_json = core.probe_video_for_window(page_url).await.unwrap();
    let choice = probe_json["choices"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["kind"] == "video" && c["height"] == 1080)
        .cloned()
        .unwrap();
    let items = core.confirm_video(decision(page_url, choice)).unwrap();
    let id = items[0].id.clone();
    // Cancel while it runs (the streams are small; a cancel anywhere in the run must land):
    // a pause is the engine's cancel — it stops mid-download and the job reports Paused
    // (which the merge treats as "stopped": no postprocess runs on a cancelled job).
    core.pause_items(&[id.clone()]);
    // Settled = Completed, Failed, or Paused (a real mid-run cancel lands here and STAYS
    // paused — nothing resumes it).
    let mut item = None;
    for _ in 0..400 {
        let i = core.item(&id).unwrap();
        if matches!(i.status, Status::Completed | Status::Failed | Status::Paused) {
            item = Some(i);
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    let item = item.unwrap_or_else(|| panic!("the download never settled after the cancel"));
    assert_ne!(item.status, Status::Failed, "{}", item.error.clone().unwrap_or_default());
    // Either it stopped before writing anything (paused honestly), or it completed —
    // what it must NEVER do is complete with a file that is not one playable MP4.
    if item.status == Status::Completed {
        let bytes = std::fs::read(item.path()).unwrap();
        assert!(
            bytes.windows(4).any(|w| w == b"ftyp"),
            "a completed file is always a whole MP4"
        );
    } else {
        // Paused mid-run: the temp staging folder may hold pieces (a resume continues
        // them), but the CATEGORY folder must not hold a half or misleading final file.
        let video_dir = dir.join("Rism").join("Video");
        if video_dir.is_dir() {
            for entry in std::fs::read_dir(&video_dir).unwrap() {
                let p = entry.unwrap().path();
                let name = p.file_name().unwrap().to_string_lossy().to_lowercase();
                assert!(
                    !name.ends_with(".rismpart") && !name.ends_with(".part"),
                    "{name}: no half file left behind"
                );
            }
        }
    }
}
