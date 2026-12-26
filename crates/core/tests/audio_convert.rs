//! 1.0: Audio · Convert REALLY converts — the main bug of the 0.9 phone test.
//!
//! Reza tapped the FLAC chip, the button said "Download FLAC", and the file came out as the
//! same 37.8 MB `.m4a`; the MP3 chip did the same. The picker sends the ORIGINAL row's choice
//! with the chip as the download's own override (`options.audioFormat`), and the job read the
//! row's own format — a rename. The test that already existed (`video_merge.rs`) sent the
//! engine's ready-made MP3 row instead, which is not what the picker sends, so it was green
//! while the phone was broken.
//!
//! Here the whole user path runs: the resolver's answer, the ORIGINAL row's choice, the chip
//! as the override, the job's plan, the bundled converter (`bundled_convert`, the same code
//! the phone runs; the host ffmpeg stands in for the APK's binary), and the finished FILE:
//! its extension, its size in the expected band, and that `ffprobe` can read it. Plus: a
//! cancel leaves nothing, and the source's own format is a rename with no encoder run.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use rism_core::manager::{Core, CoreOptions, ResolverReply, ResolverRequest, ResolverTransport, VideoDecision};
use rism_core::model::Status;
use rism_video::resolver::ResolveAnswer;
use serde_json::json;

/// Seconds of the test track. Long enough that a real encode takes a measurable time and the
/// sizes land in honest bands, short enough that four conversions stay quick.
const SECS: u32 = 20;

fn which(exe: &str) -> Option<PathBuf> {
    let name = if cfg!(windows) { format!("{exe}.exe") } else { exe.to_string() };
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|d| d.join(&name))
        .find(|p| p.is_file())
}

/// A REAL AAC track in an `.m4a` shell — the file the phone actually downloaded — made by the
/// host ffmpeg: a 440 Hz tone, mono, 44.1 kHz, 128 kbps, with a little silence at the end so
/// the length is exact.
/// The ffmpeg that MAKES the tests' inputs. 1.2: when CI re-runs the conversion tests
/// against the minimal build the APK ships (it is put first on PATH), that build has no
/// `lavfi`/`sine` and cannot make the source — so CI names the host ffmpeg here.
fn fixture_ffmpeg(default: &Path) -> PathBuf {
    std::env::var_os("RISM_FIXTURE_FFMPEG").map(PathBuf::from).unwrap_or_else(|| default.to_path_buf())
}

fn make_m4a(ffmpeg: &Path, dir: &Path) -> Vec<u8> {
    let host = fixture_ffmpeg(ffmpeg);
    let ffmpeg = &host;
    let out = dir.join("source.m4a");
    let st = std::process::Command::new(ffmpeg)
        .args([
            "-hide_banner", "-nostdin", "-y", "-loglevel", "error",
            "-f", "lavfi", "-i", &format!("sine=frequency=440:sample_rate=44100:duration={SECS}"),
            "-ac", "1", "-c:a", "aac", "-b:a", "128k", "-movflags", "+faststart", "-f", "ipod",
        ])
        .arg(&out)
        .status()
        .expect("ffmpeg runs");
    assert!(st.success(), "the host ffmpeg makes the AAC source");
    std::fs::read(&out).unwrap()
}

/// What `ffprobe` says the file is: the container's name and its duration in seconds.
fn ffprobe_info(ffprobe: &Path, file: &Path) -> (String, f64) {
    let out = std::process::Command::new(ffprobe)
        .args([
            "-v", "error",
            "-show_entries", "format=format_name:format=duration",
            "-of", "default=noprint_wrappers=1:nokey=1",
        ])
        .arg(file)
        .output()
        .expect("ffprobe runs");
    assert!(out.status.success(), "ffprobe reads {}: {}", file.display(), String::from_utf8_lossy(&out.stderr));
    let text = String::from_utf8_lossy(&out.stdout);
    let mut lines = text.lines().map(str::trim);
    let name = lines.next().unwrap_or_default().to_string();
    let duration = lines.next().and_then(|d| d.parse::<f64>().ok()).unwrap_or(0.0);
    (name, duration)
}

/// The audio stream's bitrate as ffprobe reads it (bits a second).
fn ffprobe_bitrate(ffprobe: &Path, file: &Path) -> i64 {
    let out = std::process::Command::new(ffprobe)
        .args(["-v", "error", "-select_streams", "a:0", "-show_entries", "stream=bit_rate", "-of", "default=noprint_wrappers=1:nokey=1"])
        .arg(file)
        .output()
        .expect("ffprobe runs");
    assert!(out.status.success(), "ffprobe reads {}: {}", file.display(), String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().parse::<i64>().unwrap_or(0)
}

/// A page whose answer is ONE sound track (the AAC one YouTube serves), fetched through the
/// resolver's stream — the shape the sheet's Audio rows are built from.
fn page(track: &str) -> String {
    json!({
        "ok": true, "site": "youtube", "id": "conv1", "title": "Convert Me", "duration": SECS,
        "thumbnail": "https://i.ytimg.com/vi/conv1/hq.jpg",
        "status": "ready", "full_status": "ready", "formats": [
            {
                "id": "140", "label": "Audio", "ext": "m4a", "container": "m4a",
                "acodec": "mp4a.40.2", "filesize_approx": 1, "has_video": false, "has_audio": true,
                "direct_url": "https://rr1---sn-x.googlevideo.com/videoplayback?sig=server-bound",
                "direct_usable": false, "recommended_download": "stream",
                "stream_token": "tok-a", "stream_url": track, "download_url": track, "download_via": "stream",
            },
        ],
    })
    .to_string()
}

async fn core_with(dir: &Path, answer: &str, ffmpeg: Option<PathBuf>) -> Core {
    let data = dir.join("data");
    let core = Core::start(CoreOptions {
        data_dir: data,
        ipc: false,
        clipboard: false,
    })
    .await
    .unwrap();
    let answer: ResolveAnswer = serde_json::from_str(answer).unwrap();
    let transport: ResolverTransport = Arc::new(move |_: ResolverRequest| {
        let answer = answer.clone();
        Box::pin(async move { Ok(ResolverReply::Answer(answer)) })
    });
    core.set_resolver_transport(transport);
    // The device's own yt-dlp is never run for this page (the resolver reads it); a marker
    // says if it ever is.
    use std::os::unix::fs::PermissionsExt;
    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let ytdlp = bin.join("yt-dlp");
    let marker = dir.join("LOCAL-PROBE-RAN");
    std::fs::write(
        &ytdlp,
        format!(
            "#!/bin/sh\n[ \"$1\" = --version ] && echo 2026.12.12 && exit 0\necho ran > \"{}\"\nexit 1\n",
            marker.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&ytdlp, std::fs::Permissions::from_mode(0o755)).unwrap();
    core.video().set_embedded_runtime(rism_video::EmbeddedRuntime {
        runner: ytdlp.clone(),
        ytdlp,
        js_runtime: None,
        ffmpeg,
        python_home: dir.join("py"),
        tmp_dir: dir.join("tmp"),
        updated_ytdlp: None,
        cookies_file: None,
    });
    core.update_settings(&json!({
        "downloads": {"defaultDir": dir.join("Rism"), "useCategoryFolders": true, "autoStart": true},
        "general": {"showCaptureDialog": false},
        "antivirus": {"enabled": false},
        "video": {"autoUpdate": false, "accelerate": true, "embedSubtitles": false, "embedThumbnail": false,
                  "embedMetadata": false, "embedChapters": false, "writeSubtitles": false}
    }))
    .unwrap();
    core
}

/// The decision the SHEET sends: the Original row's choice, the chip as the override.
fn sheet_decision(page_url: &str, choice: serde_json::Value, chip: &str) -> VideoDecision {
    serde_json::from_value(json!({
        "pageUrl": page_url, "title": null,
        "choice": choice, "options": {"audioFormat": chip},
        "entries": [], "mode": {"type": "now"},
    }))
    .unwrap()
}

async fn wait_done(core: &Core, id: &str) -> rism_core::model::DownloadItem {
    for _ in 0..1_200 {
        let item = core.item(id).unwrap();
        match item.status {
            Status::Completed | Status::Failed | Status::Paused => return item,
            _ => {}
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
    panic!("the download never finished");
}

/// The Original row's choice as the picker sends it (the no-encode sound row) for a page
/// whose track is stored as `ext` (`m4a` for AAC, `webm` for Opus).
async fn original_choice(core: &Core, page_url: &str, ext: &str) -> serde_json::Value {
    let probe_json = core.probe_video_for_window(page_url).await.unwrap();
    let original = probe_json["choices"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["kind"] == "audio" && c["needsEncode"] == false)
        .cloned()
        .expect("the Original sound row exists");
    assert_eq!(original["sourceExt"], ext, "the track is the {ext} one");
    original
}

/// Runs the whole path for one chip and returns the finished file's facts.
///
/// The temp dir is RETURNED and the caller keeps it: it is the download folder, and a helper
/// that dropped it deleted the finished file before the caller could read it (the 51753738606
/// run: `fs::read → NotFound` on the first chip, with no proof line printed).
async fn convert_with_chip(
    chip: &'static str,
    source: &[u8],
    source_name: &str,
) -> (tempfile::TempDir, rism_core::model::DownloadItem, std::path::PathBuf, u64, String, f64) {
    let server = rism_testserver::TestServer::start(Default::default()).await.unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("convert");
    std::fs::create_dir_all(&dir).unwrap();
    let (ffmpeg, ffprobe) = match (which("ffmpeg"), which("ffprobe")) {
        (Some(f), Some(p)) => (f, p),
        _ => {
            eprintln!("ffmpeg/ffprobe not on PATH, skipping {chip}");
            return (tmp, rism_core::model::DownloadItem::default(), PathBuf::new(), 0, String::new(), 0.0);
        }
    };
    let blob = format!("a.f140.{source_name}");
    server.put_blob(&blob, source.to_vec(), "audio/mp4");
    let probe = page(&server.url(&format!("/blob/{blob}")));
    let core = core_with(&dir, &probe, Some(ffmpeg.clone())).await;
    let page_url = "https://www.youtube.com/watch?v=conv1";
    let original = original_choice(&core, page_url, "m4a").await;
    let items = core
        .confirm_video(sheet_decision(page_url, original, chip))
        .unwrap();
    assert_eq!(items.len(), 1);
    // The name the list shows from the first moment already says what the file will be.
    assert_eq!(
        items[0].file_name.rsplit('.').next(),
        Some(chip),
        "the item is named after the chip from the start"
    );
    // 1.1: the card's quality label is the FINAL format, from the start — never the source
    // row's "M4A (original AAC)" — EXCEPT the m4a chip on an m4a source: that chip IS the
    // original track (the same bytes are saved, no encoder runs), so the richer original
    // label is the truth here (the rename test owns that case too).
    assert_eq!(
        items[0].media.as_ref().and_then(|m| m.quality.as_deref()),
        Some(match chip {
            "mp3" => "MP3",
            "flac" => "FLAC",
            "opus" => "OPUS",
            _ => "M4A (original AAC)",
        }),
        "the chip {chip} labels the item after the chip"
    );
    let item = wait_done(&core, &items[0].id).await;
    let path = item.path();
    let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    // 1.4 (the FLAC phone bug): the converted file is moved into place AS IT WAS WRITTEN. The
    // tools' move makes its file executable (0755) — right for yt-dlp, refused with EPERM on
    // the phone's shared storage, where the whole FLAC then showed "Failed". A sound file must
    // never carry an execute bit: this is what turns red if the converter's last step is ever
    // pointed at the tools' `atomic_replace` again (on this host that chmod succeeds, so only
    // the mode can tell).
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&path).map(|m| m.permissions().mode()).unwrap_or(0);
        assert_eq!(mode & 0o111, 0, "{chip}: the file arrives as it was written, never executable (mode {mode:o})");
    }
    let (fmt, duration) = if path.is_file() { ffprobe_info(&ffprobe, &path) } else { (String::new(), 0.0) };
    (tmp, item, path, size, fmt, duration)
}

/// The honest band for one chip, FROM THE PRODUCT'S OWN RULES, not from this fixture's
/// audio content: MP3 and Opus are encoded at the converter's fixed rates (320/160 kbps —
/// run 51759600446 measured MP3 at 803,668 B for 20 s, inside its band), and FLAC is
/// LOSSLESS of the decoded source, so it must be bigger than the lossy source's bytes
/// (measured 1,048,261 B ≈ 419 kbps for a 20 s mono tone — a fixed 1.2 MB floor that
/// guessed the tone's compressibility was WRONG and failed that run). `source_len` is the
/// AAC source's size.
fn band(chip: &str, source_len: u64) -> (u64, u64) {
    match chip {
        // 320 kbps → 800 KB; a real MP3 of 20 s is 780–830 KB.
        "mp3" => (760_000, 860_000),
        // Lossless of the decoded source: bigger than the lossy file itself (an AAC source
        // decoded and re-flac'd cannot get smaller than it), and a sanity ceiling of 8×
        // (a truncated file is smaller; a wrongly-encoded one would blow past).
        "flac" => (source_len + 1, source_len.saturating_mul(8).max(1)),
        // Opus is asked at 160 kbps but libopus encodes VBR: a plain tone lands well under
        // the nominal rate. The band is the nominal rate's 40–160 % for the length.
        "opus" => {
            let nominal = 160_000 / 8 * SECS as u64; // 400 KB for 20 s
            (nominal * 4 / 10, nominal * 16 / 10)
        }
        // The source's own file type is NOT a conversion: the same AAC bytes, a rename. The
        // four-chip test checks that by byte equality, not by this band.
        "m4a" => (0, u64::MAX),
        _ => panic!("unknown chip {chip}"),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[cfg(unix)]
async fn the_four_chips_produce_four_real_files_from_the_m4a_the_phone_downloaded() {
    let (ffmpeg, _ffprobe) = match (which("ffmpeg"), which("ffprobe")) {
        (Some(f), Some(p)) => (f, p),
        _ => {
            eprintln!("ffmpeg/ffprobe not on PATH, skipping");
            return;
        }
    };
    let tmp = tempfile::tempdir().unwrap();
    let m4a = make_m4a(&ffmpeg, tmp.path());
    assert!(m4a.len() > 250_000, "a real 20 s AAC track, {} bytes", m4a.len());
    for (chip, container) in [
        ("mp3", "mp3"),
        ("flac", "flac"),
        ("opus", "ogg"),
        ("m4a", "mov,mp4,m4a,3gp,3g2,mj2"),
    ] {
        // The dir is kept alive for the whole iteration: it IS the download folder.
        let (_dir, item, path, size, fmt, duration) = convert_with_chip(chip, &m4a, "m4a").await;
        assert_eq!(
            item.status,
            Status::Completed,
            "{chip}: {}",
            item.error.clone().unwrap_or_default()
        );
        assert_eq!(item.category, "music", "{chip}: sound only lands in Music");
        assert_eq!(item.file_name, format!("Convert Me [conv1].{chip}"), "{chip}: named after the chip");
        if chip == "m4a" {
            // Not a conversion: the SAME bytes as the source. The three others are encodes.
            assert_eq!(std::fs::read(&path).unwrap(), m4a, "m4a on an m4a source is the same file, never re-encoded");
        } else {
            assert_ne!(std::fs::read(&path).unwrap(), m4a, "{chip}: a real encode, not the source renamed");
        }
        assert!(
            path.is_file(),
            "{chip}: the finished file is where the list says: {}",
            path.display()
        );
        assert!(
            fmt.contains(container),
            "{chip}: ffprobe says the file is `{fmt}`, not `{container}`"
        );
        let (lo, hi) = band(chip, m4a.len() as u64);
        assert!(
            (lo..=hi).contains(&size),
            "{chip}: {size} bytes is outside the honest band {lo}–{hi}"
        );
        assert!(
            (duration - SECS as f64).abs() < 0.6,
            "{chip}: ffprobe reads {duration} s, the track is {SECS} s"
        );
        eprintln!("1.0 convert {chip}: {size} bytes, ffprobe `{fmt}`, {duration} s");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[cfg(unix)]
async fn the_same_format_as_the_source_is_a_rename_and_no_encoder_runs() {
    let (ffmpeg, _ffprobe) = match (which("ffmpeg"), which("ffprobe")) {
        (Some(f), Some(p)) => (f, p),
        _ => {
            eprintln!("ffmpeg/ffprobe not on PATH, skipping");
            return;
        }
    };
    let tmp = tempfile::tempdir().unwrap();
    let m4a = make_m4a(&ffmpeg, tmp.path());
    // The converter is a stand-in that records it ran: it must never be asked to.
    use std::os::unix::fs::PermissionsExt;
    let trap_dir = tmp.path().join("trap");
    std::fs::create_dir_all(&trap_dir).unwrap();
    let ran = trap_dir.join("RAN");
    let trap = trap_dir.join("librism_ffmpeg.so");
    std::fs::write(
        &trap,
        format!("#!/bin/sh\necho ran > \"{}\"\nexit 1\n", ran.display()),
    )
    .unwrap();
    std::fs::set_permissions(&trap, std::fs::Permissions::from_mode(0o755)).unwrap();

    let server = rism_testserver::TestServer::start(Default::default()).await.unwrap();
    let dir = tmp.path().join("same");
    std::fs::create_dir_all(&dir).unwrap();
    server.put_blob("a.f140.m4a", m4a.clone(), "audio/mp4");
    let probe = page(&server.url("/blob/a.f140.m4a"));
    let core = core_with(&dir, &probe, Some(trap.clone())).await;
    let page_url = "https://www.youtube.com/watch?v=conv1";
    let original = original_choice(&core, page_url, "m4a").await;
    // The M4A chip on an M4A source: the sheet sends the row's own file type.
    let items = core
        .confirm_video(sheet_decision(page_url, original, "m4a"))
        .unwrap();
    // 1.1: the same-file rename keeps the ORIGINAL's richer label — nothing converted.
    assert_eq!(
        items[0].media.as_ref().and_then(|m| m.quality.as_deref()),
        Some("M4A (original AAC)"),
        "the unconverted original keeps its original AAC label"
    );
    let item = wait_done(&core, &items[0].id).await;
    assert_eq!(
        item.status,
        Status::Completed,
        "{}",
        item.error.clone().unwrap_or_default()
    );
    assert_eq!(item.file_name, "Convert Me [conv1].m4a");
    assert!(!ran.exists(), "the encoder never ran: the same file is a rename");
    assert_eq!(std::fs::read(item.path()).unwrap(), m4a, "the saved file IS the source, byte for byte");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[cfg(unix)]
async fn the_original_row_is_saved_as_it_is_whatever_the_audio_setting_says() {
    let (ffmpeg, ffprobe) = match (which("ffmpeg"), which("ffprobe")) {
        (Some(f), Some(p)) => (f, p),
        _ => {
            eprintln!("ffmpeg/ffprobe not on PATH, skipping");
            return;
        }
    };
    let tmp = tempfile::tempdir().unwrap();
    let m4a = make_m4a(&ffmpeg, tmp.path());
    let server = rism_testserver::TestServer::start(Default::default()).await.unwrap();
    let dir = tmp.path().join("setting");
    std::fs::create_dir_all(&dir).unwrap();
    server.put_blob("a.f140.m4a", m4a.clone(), "audio/mp4");
    let probe = page(&server.url("/blob/a.f140.m4a"));
    let core = core_with(&dir, &probe, Some(ffmpeg.clone())).await;
    // Settings › Audio format = MP3 (a person who likes MP3): tapping Audio · Original must
    // still save the track as the site has it.
    core.update_settings(&json!({"video": {"audioFormat": "mp3"}})).unwrap();
    let page_url = "https://www.youtube.com/watch?v=conv1";
    let original = original_choice(&core, page_url, "m4a").await;
    let items = core
        .confirm_video(serde_json::from_value(json!({
            "pageUrl": page_url, "title": null, "choice": original, "options": {},
            "entries": [], "mode": {"type": "now"},
        }))
        .unwrap())
        .unwrap();
    let item = wait_done(&core, &items[0].id).await;
    assert_eq!(
        item.status,
        Status::Completed,
        "{}",
        item.error.clone().unwrap_or_default()
    );
    assert_eq!(item.file_name, "Convert Me [conv1].m4a", "Original is never converted by a setting");
    // 1.1: with no chip the track is the original — the label says so, whatever the setting.
    assert_eq!(
        items[0].media.as_ref().and_then(|m| m.quality.as_deref()),
        Some("M4A (original AAC)"),
        "the Original row labels the item original AAC even with an mp3 setting"
    );
    let (fmt, _) = ffprobe_info(&ffprobe, &item.path());
    assert!(fmt.contains("mp4"), "still the AAC track: `{fmt}`");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[cfg(unix)]
async fn a_cancelled_conversion_leaves_no_half_file() {
    let ffmpeg = match which("ffmpeg") {
        Some(f) => f,
        _ => {
            eprintln!("ffmpeg not on PATH, skipping");
            return;
        }
    };
    let tmp = tempfile::tempdir().unwrap();
    // A LONG track (an hour): the encoder is still writing when the cancel lands, even on a
    // slow runner (a 20 s tone encodes to FLAC in well under a second).
    let long = tmp.path().join("long.m4a");
    let st = std::process::Command::new(fixture_ffmpeg(&ffmpeg))
        .args([
            "-hide_banner", "-nostdin", "-y", "-loglevel", "error",
            "-f", "lavfi", "-i", "sine=frequency=440:sample_rate=44100:duration=3600",
            "-ac", "1", "-c:a", "aac", "-b:a", "128k", "-movflags", "+faststart", "-f", "ipod",
        ])
        .arg(&long)
        .status()
        .unwrap();
    assert!(st.success());
    let bytes = std::fs::read(&long).unwrap();
    let server = rism_testserver::TestServer::start(Default::default()).await.unwrap();
    let dir = tmp.path().join("cancel");
    std::fs::create_dir_all(&dir).unwrap();
    server.put_blob("a.f140.m4a", bytes, "audio/mp4");
    let probe = page(&server.url("/blob/a.f140.m4a"));
    let core = core_with(&dir, &probe, Some(ffmpeg.clone())).await;
    let page_url = "https://www.youtube.com/watch?v=conv1";
    let original = original_choice(&core, page_url, "m4a").await;
    let items = core
        .confirm_video(sheet_decision(page_url, original, "flac"))
        .unwrap();
    let id = items[0].id.clone();
    // Wait for the download itself to be over (the file is whole) and the encoder to be
    // writing, then cancel.
    let mut converting = false;
    for _ in 0..2_000 {
        let i = core.item(&id).unwrap();
        if let Some(d) = i.error.as_ref() {
            panic!("it failed before the cancel: {d}");
        }
        if matches!(i.status, Status::Processing) {
            converting = true;
            break;
        }
        if i.status == Status::Completed {
            panic!("it finished before the cancel could land");
        }
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    assert!(converting, "the job reached its conversion");
    core.pause_items(&[id.clone()]);
    let item = wait_done(&core, &id).await;
    assert_ne!(item.status, Status::Failed, "{}", item.error.clone().unwrap_or_default());
    // Nothing half-written anywhere under the download folder: no finished-looking file, no
    // `.rismtmp` the encoder was writing, no `.rismmeta`. The whole tree is walked. (A pause
    // keeps the job's `.rism-<id>` work folder on purpose — a resume continues from it, as
    // the merge test documents — so a folder alone is not a leftover; a half file inside it is.)
    let root = dir.join("Rism");
    let mut leftovers = Vec::new();
    walk(&root, &mut leftovers);
    let files: Vec<&PathBuf> = leftovers.iter().filter(|p| p.is_file()).collect();
    assert!(!leftovers.is_empty(), "the walk reached the download folder: {}", root.display());
    for p in &files {
        let n = p.file_name().unwrap().to_string_lossy().to_lowercase();
        assert!(
            !n.ends_with(".flac") && !n.contains("rismtmp") && !n.contains(".rismmeta"),
            "a cancel leaves no half file: {}",
            p.display()
        );
    }
    // …and the list never calls it a finished download.
    assert_ne!(item.status, Status::Completed, "a cancelled conversion is not a success");
}

/// Every file and directory under `dir` (the empty list when it does not exist).
fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        out.push(p.clone());
        if p.is_dir() {
            walk(&p, out);
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[cfg(unix)]
async fn opus_source_converts_to_flac_and_refuses_m4a_before_downloading() {
    // Review Focus #2: an Opus-only `.webm` track asked for as FLAC is a real conversion
    // to `.flac`; asked for as M4A (an Opus stream inside an MP4 shell) is refused cleanly.
    let (ffmpeg, ffprobe) = match (which("ffmpeg"), which("ffprobe")) {
        (Some(f), Some(p)) => (f, p),
        _ => {
            eprintln!("ffmpeg/ffprobe not on PATH, skipping");
            return;
        }
    };
    let tmp = tempfile::tempdir().unwrap();
    let webm_out = tmp.path().join("source.webm");
    let st = std::process::Command::new(&ffmpeg)
        .args([
            "-hide_banner", "-nostdin", "-y", "-loglevel", "error",
            "-f", "lavfi", "-i", &format!("sine=frequency=440:sample_rate=48000:duration={SECS}"),
            "-ac", "1", "-c:a", "libopus", "-b:a", "96k", "-f", "webm",
        ])
        .arg(&webm_out)
        .status()
        .unwrap();
    assert!(st.success());
    let webm = std::fs::read(&webm_out).unwrap();
    let server = rism_testserver::TestServer::start(Default::default()).await.unwrap();
    let dir = tmp.path().join("opus-src");
    std::fs::create_dir_all(&dir).unwrap();
    server.put_blob("a.f251.webm", webm, "audio/webm");
    let probe = json!({
        "ok": true, "site": "youtube", "id": "opus1", "title": "Opus Only", "duration": SECS,
        "status": "ready", "full_status": "ready", "formats": [
            {
                "id": "251", "label": "Audio", "ext": "webm", "container": "webm",
                "acodec": "opus", "filesize_approx": 1, "has_video": false, "has_audio": true,
                "direct_url": "https://rr1---sn-x.googlevideo.com/videoplayback?sig=server-bound",
                "direct_usable": false, "recommended_download": "stream",
                "stream_token": "tok-o", "stream_url": server.url("/blob/a.f251.webm"),
                "download_url": server.url("/blob/a.f251.webm"), "download_via": "stream",
            },
        ],
    })
    .to_string();
    let core = core_with(&dir, &probe, Some(ffmpeg)).await;
    let page_url = "https://www.youtube.com/watch?v=opus1";
    let original = original_choice(&core, page_url, "webm").await;
    // FLAC works from Opus: real .flac file, readable by ffprobe.
    let items = core.confirm_video(sheet_decision(page_url, original.clone(), "flac")).unwrap();
    let item = wait_done(&core, &items[0].id).await;
    assert_eq!(item.status, Status::Completed, "{}", item.error.clone().unwrap_or_default());
    assert!(item.file_name.ends_with(".flac"), "got {}", item.file_name);
    let (fmt, dur) = ffprobe_info(&ffprobe, &item.path());
    assert!(fmt.contains("flac"), "ffprobe says `{fmt}`");
    assert!((dur - SECS as f64).abs() < 0.6, "duration {dur}");
    // M4A from Opus is refused (cannot put Opus in an M4A shell): fails cleanly, writes no file.
    let bad = core.confirm_video(sheet_decision(page_url, original, "m4a")).unwrap();
    let bad_item = wait_done(&core, &bad[0].id).await;
    assert_eq!(bad_item.status, Status::Failed, "Opus -> M4A must be refused");
    assert!(!bad_item.path().is_file(), "no file left for a refused conversion");
}

/// 1.2: how long each chip's encode takes with the APP'S OWN ARGV (never a hand-written
/// command), on the same 20 s source — the number Rez asked for ("FLAC is much faster than
/// MP3; I want both fast"). LAME's compression level was tried for a faster
/// MP3 and measured here on CI against the minimal build (116 ms at level 1 vs 115 ms at
/// the default — no effect), so the app does not pass it. Run by CI
/// twice: with the host ffmpeg, and again with the minimal build the APK ships (the proof
/// build with the identical enable set) — the second one is the phone's converter. Prints
/// `1.2 timing <chip> [<variant>]: <ms>`; CI requires a line per chip. The numbers are
/// RELATIVE (a runner is not a phone — said in the report), not a latency promise.
#[test]
fn the_four_chips_conversion_timing_with_the_apps_own_argv() {
    let ffmpeg = match which("ffmpeg") {
        Some(f) => f,
        None => {
            eprintln!("ffmpeg not on PATH, skipping");
            return;
        }
    };
    let tmp = tempfile::tempdir().unwrap();
    let m4a = make_m4a(&ffmpeg, tmp.path());
    let src = tmp.path().join("src.m4a");
    std::fs::write(&src, &m4a).unwrap();
    let args_for = |out: &Path, fmt: rism_video::AudioFormat, kbps: Option<u32>| -> Vec<String> {
        let job = rism_video::PostProcess {
            inputs: vec![],
            output_path: out.to_path_buf(),
            container: rism_video::Container::Mp4,
            audio_conversion: Some(rism_video::AudioConversion { format: fmt, bitrate_kbps: kbps, source_codec: None }),
            metadata: None,
            chapters: vec![],
            embed_subtitles: false,
            embed_thumbnail: false,
            embed_chapters: false,
            write_subtitles: false,
            subtitle_format: rism_video::SubtitleFiles::Original,
            write_thumbnail: false,
            sponsorblock: None,
            duration: Some(SECS as f64),
            delete_inputs: false,
            cut: None,
        };
        rism_video::ffmpeg::build_ffmpeg_args(
            &job,
            &rism_video::FfmpegInputs { main: src.clone(), ..Default::default() },
            out,
        )
    };
    let time_it = |label: &str, mut args: Vec<String>| {
        // Warm the file cache once so the first chip does not pay for reading the source.
        let _ = std::fs::read(&src).unwrap();
        // Three runs, the best one: a shared runner's noise is on the slow side, never the fast.
        let mut best = u128::MAX;
        let mut ok = false;
        for _ in 0..3 {
            let t = std::time::Instant::now();
            let st = std::process::Command::new(&ffmpeg).args(&args).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status().unwrap();
            best = best.min(t.elapsed().as_millis());
            ok = st.success();
        }
        assert!(ok, "{label}: the app's own argv failed: {args:?}");
        let out = args.pop().unwrap();
        assert!(Path::new(&out).is_file() && std::fs::metadata(&out).unwrap().len() > 1000, "{label}: a real file");
        eprintln!("1.2 timing {label}: {best} ms");
    };
    time_it("mp3", args_for(&tmp.path().join("t.mp3"), rism_video::AudioFormat::Mp3, Some(320)));
    time_it("flac", args_for(&tmp.path().join("t.flac"), rism_video::AudioFormat::Flac, None));
    time_it("opus", args_for(&tmp.path().join("t.opus"), rism_video::AudioFormat::Opus, Some(160)));
    time_it("m4a", args_for(&tmp.path().join("t.m4a"), rism_video::AudioFormat::M4a, None));
    // The output is what it says: the MP3 is 320 kbps (±2 %).
    let ffprobe = which("ffprobe").expect("ffprobe is on PATH in CI");
    let kbps = ffprobe_bitrate(&ffprobe, &tmp.path().join("t.mp3")) / 1000;
    assert!((314..=326).contains(&kbps), "the MP3 is 320 kbps, ffprobe says {kbps} kb/s");
    eprintln!("1.2 timing mp3 bitrate: {kbps} kb/s (ffprobe)");
}

/// 1.3: the conversion timed end to end, on a source like a real one. The 1.2 timing test uses
/// a 20 s MONO tone — its whole encode takes ~115 ms, which says nothing about the 41-minute
/// stereo track of the phone ("MP3 is slower than FLAC"). This one is 3 minutes of STEREO (a
/// different tone per ear, so both channels carry work) and times the WHOLE command the phone
/// runs per chip (the app's own argv: `-progress pipe:1`, the demuxer, the decoder, the
/// encoder, the muxer) — exactly what a person waits for.
///
/// (A separate decode-only run would have split the encoder's share out, but the minimal build
/// has no `null` muxer (`--disable-everything` + five muxers, build-ffmpeg.sh:91) and adding one
/// to the shipped binary for a measurement is not worth it. The whole command is the honest
/// number; `-O2` on the codec libraries shows in it.)
///
/// Prints `1.3 profile <chip>: whole <ms> size <bytes>`; CI requires a line per chip, for the
/// `-Os` build (the 1.2 converter) and the `-O2` one, in the same run on the same runner and
/// file. The numbers are RELATIVE (a runner is not a phone).
#[test]
fn the_conversion_path_profiled_on_a_stereo_source() {
    let ffmpeg = match which("ffmpeg") {
        Some(f) => f,
        None => {
            eprintln!("ffmpeg not on PATH, skipping");
            return;
        }
    };
    let ffprobe = match which("ffprobe") {
        Some(f) => f,
        None => {
            eprintln!("ffprobe not on PATH, skipping");
            return;
        }
    };
    let tmp = tempfile::tempdir().unwrap();
    const PROFILE_SECS: u32 = 180;
    let host = fixture_ffmpeg(&ffmpeg);
    let src = tmp.path().join("stereo.m4a");
    // Two tones, L ≠ R, 44.1 kHz, AAC 192 kbps — the shape of a music track YouTube serves.
    let st = std::process::Command::new(&host)
        .args([
            "-hide_banner", "-nostdin", "-y", "-loglevel", "error",
            "-f", "lavfi", "-i", &format!("sine=frequency=440:sample_rate=44100:duration={PROFILE_SECS}"),
            "-f", "lavfi", "-i", &format!("sine=frequency=1320:sample_rate=44100:duration={PROFILE_SECS}"),
            "-filter_complex", "[0:a][1:a]join=inputs=2:channel_layout=stereo[a]",
            "-map", "[a]", "-c:a", "aac", "-b:a", "192k", "-movflags", "+faststart", "-f", "ipod",
        ])
        .arg(&src)
        .status()
        .expect("the host ffmpeg makes the stereo source");
    assert!(st.success(), "the host ffmpeg makes the stereo AAC source");
    let src_bytes = std::fs::read(&src).unwrap();
    assert!(src_bytes.len() > 400_000, "a real 3-minute stereo source ({} bytes)", src_bytes.len());

    let args_for = |out: &Path, fmt: rism_video::AudioFormat, kbps: Option<u32>| -> Vec<String> {
        let job = rism_video::PostProcess {
            inputs: vec![],
            output_path: out.to_path_buf(),
            container: rism_video::Container::Mp4,
            audio_conversion: Some(rism_video::AudioConversion { format: fmt, bitrate_kbps: kbps, source_codec: None }),
            metadata: None,
            chapters: vec![],
            embed_subtitles: false,
            embed_thumbnail: false,
            embed_chapters: false,
            write_subtitles: false,
            subtitle_format: rism_video::SubtitleFiles::Original,
            write_thumbnail: false,
            sponsorblock: None,
            duration: Some(PROFILE_SECS as f64),
            delete_inputs: false,
            cut: None,
        };
        rism_video::ffmpeg::build_ffmpeg_args(
            &job,
            &rism_video::FfmpegInputs { main: src.clone(), ..Default::default() },
            out,
        )
    };

    /// Best of 3 runs of a command, in ms (a shared runner's noise is on the slow side).
    fn best_ms(cmd: &Path, args: &[String]) -> u128 {
        let mut best = u128::MAX;
        let mut ok = false;
        let mut stderr = String::new();
        for _ in 0..3 {
            let t = std::time::Instant::now();
            // stderr is captured, not dropped: a failed command then says why (run 51897787413
            // printed only the argv of a decode run the minimal build cannot do).
            let out = std::process::Command::new(cmd)
                .args(args)
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::piped())
                .output()
                .unwrap();
            best = best.min(t.elapsed().as_millis());
            ok = out.status.success();
            stderr = String::from_utf8_lossy(&out.stderr).into_owned();
        }
        assert!(ok, "the command failed: {args:?}\n{}", stderr.lines().rev().take(4).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join("\n"));
        best
    }

    // (chip, the format, its bitrate, what ffprobe calls the OUTPUT container)
    for (chip, fmt, kbps, container) in [
        ("mp3", rism_video::AudioFormat::Mp3, Some(320), "mp3"),
        ("flac", rism_video::AudioFormat::Flac, None, "flac"),
        ("opus", rism_video::AudioFormat::Opus, Some(160), "ogg"),
        ("m4a", rism_video::AudioFormat::M4a, Some(256), "mp4"),
    ] {
        let out = tmp.path().join(format!("profile.{chip}"));
        let args = args_for(&out, fmt, kbps);
        let whole_ms = best_ms(&ffmpeg, &args);
        assert!(out.is_file() && std::fs::metadata(&out).unwrap().len() > 10_000, "{chip}: a real file");
        let size = std::fs::metadata(&out).unwrap().len();
        eprintln!("1.3 profile {chip}: whole {whole_ms} size {size}");
        // The output is what it says it is: ffprobe names its container and its whole duration.
        let (fmt_name, dur) = ffprobe_info(&ffprobe, &out);
        assert!(fmt_name.contains(container), "{chip}: ffprobe says `{fmt_name}`");
        assert!((dur - PROFILE_SECS as f64).abs() < 1.0, "{chip}: duration {dur}");
    }
    eprintln!("1.3 profile source: {PROFILE_SECS} s stereo, {} bytes", src_bytes.len());
}
