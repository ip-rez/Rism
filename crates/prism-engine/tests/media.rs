//! HLS and DASH integration tests. Synthetic fixtures verify byte-exact output (no remux);
//! real streams generated with ffmpeg verify the remux path (skipped when ffmpeg is missing).

mod common;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use bytes::Bytes;
use common::*;
use prism_engine::{
    DownloadState, Engine, EngineConfig, EngineError, MediaKind, MediaRequest, ResumeKind,
    ResumeState, Url, VariantSelection,
};
use prism_testserver::{DashFixture, DashRepresentation, HlsFixture, HlsVariant, ServerConfig};

fn media_request(url: &str, dir: &Path, remux: bool) -> MediaRequest {
    let mut r = MediaRequest::new(Url::parse(url).unwrap(), dir);
    r.remux = remux;
    r.connections = 4;
    r
}

fn ffmpeg_available() -> bool {
    Command::new("ffmpeg")
        .arg("-version")
        .output()
        .is_ok_and(|o| o.status.success())
}

// ---- an fMP4 stream built here: init segment + fragments, real ISO-BMFF layout -----------

/// A box: `[size u32][type][payload]`.
fn bx(kind: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    let mut b = Vec::with_capacity(8 + payload.len());
    b.extend_from_slice(&((8 + payload.len()) as u32).to_be_bytes());
    b.extend_from_slice(kind);
    b.extend_from_slice(payload);
    b
}

fn full(version: u8, flags: u32) -> Vec<u8> {
    let mut v = vec![version];
    v.extend_from_slice(&flags.to_be_bytes()[1..]);
    v
}

/// The init segment (`ftyp` + `moov`) of a one-track fMP4 stream.
fn fmp4_init(track_id: u32, timescale: u32, handler: &[u8; 4], entry: &[u8], trex_size: u32) -> Vec<u8> {
    let mut out = bx(b"ftyp", &[b"isom"[..4].to_vec(), 0u32.to_be_bytes().to_vec(), b"isomiso2".to_vec()].concat());
    let mvhd = bx(b"mvhd", &[
        full(0, 0),
        [0u8; 8].to_vec(),
        1000u32.to_be_bytes().to_vec(),
        0u32.to_be_bytes().to_vec(),
        0x00010000u32.to_be_bytes().to_vec(),
        0x0100u16.to_be_bytes().to_vec(),
        [0u8; 10].to_vec(),
        [0u8; 36].to_vec(),
        [0u8; 24].to_vec(),
        0u32.to_be_bytes().to_vec(),
        2u32.to_be_bytes().to_vec(),
    ].concat());
    let tkhd = bx(b"tkhd", &[
        full(0, 7),
        [0u8; 8].to_vec(),
        track_id.to_be_bytes().to_vec(),
        [0u8; 8].to_vec(),
        [0u8; 8].to_vec(),
        [0u8; 8].to_vec(),
        [0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x40, 0, 0, 0].to_vec(),
        (320u32 << 16).to_be_bytes().to_vec(),
        (240u32 << 16).to_be_bytes().to_vec(),
    ].concat());
    let mdhd = bx(b"mdhd", &[
        full(0, 0),
        [0u8; 8].to_vec(),
        timescale.to_be_bytes().to_vec(),
        0u32.to_be_bytes().to_vec(),
        0u16.to_be_bytes().to_vec(),
        0u16.to_be_bytes().to_vec(),
    ].concat());
    let hdlr = bx(b"hdlr", &[full(0, 0), 0u32.to_be_bytes().to_vec(), handler.to_vec(), [0u8; 12].to_vec(), b"h\0".to_vec()].concat());
    let media_hdr = match handler {
        b"vide" => bx(b"vmhd", &[full(0, 1), [0u8; 8].to_vec()].concat()),
        _ => bx(b"smhd", &[full(0, 0), 0u32.to_be_bytes().to_vec()].concat()),
    };
    let stsd = bx(b"stsd", &[full(0, 0), 1u32.to_be_bytes().to_vec(), entry.to_vec()].concat());
    let empty_table = |kind: &[u8; 4]| bx(kind, &[full(0, 0), 0u32.to_be_bytes().to_vec()].concat());
    let stbl = bx(b"stbl", &[stsd, empty_table(b"stts"), empty_table(b"stsc"), empty_table(b"stsz"), empty_table(b"stco")].concat());
    let dref = bx(b"dref", &[full(0, 0), 1u32.to_be_bytes().to_vec(), bx(b"url ", &full(0, 1))].concat());
    let minf = bx(b"minf", &[media_hdr, bx(b"dinf", &dref), stbl].concat());
    let mdia = bx(b"mdia", &[mdhd, hdlr, minf].concat());
    let trak = bx(b"trak", &[tkhd, mdia].concat());
    let trex = bx(b"trex", &[
        full(0, 0),
        track_id.to_be_bytes().to_vec(),
        1u32.to_be_bytes().to_vec(),
        1024u32.to_be_bytes().to_vec(),
        trex_size.to_be_bytes().to_vec(),
        0u32.to_be_bytes().to_vec(),
    ].concat());
    out.extend_from_slice(&bx(b"moov", &[mvhd, trak, bx(b"mvex", &trex)].concat()));
    out
}

/// One `moof` + `mdat` pair with `default-base-is-moof` and every per-sample field present.
fn fmp4_fragment(track_id: u32, sizes: &[u32], durations: &[u32], cts: &[i32], sync: &[bool], fill: u8) -> Vec<u8> {
    let n = sizes.len();
    let mut trun_body = vec![1u8, 0x00, 0x0f, 0x01];
    trun_body.extend_from_slice(&(n as u32).to_be_bytes());
    // data_offset is filled in once the moof size is known.
    trun_body.extend_from_slice(&0i32.to_be_bytes());
    for i in 0..n {
        trun_body.extend_from_slice(&durations[i].to_be_bytes());
        trun_body.extend_from_slice(&sizes[i].to_be_bytes());
        trun_body.extend_from_slice(&(if sync[i] { 0x0200_0000u32 } else { 0x0001_0000u32 }).to_be_bytes());
        trun_body.extend_from_slice(&cts[i].to_be_bytes());
    }
    let tfhd = bx(b"tfhd", &[full(0, 0x020_000), track_id.to_be_bytes().to_vec()].concat());
    let tfdt = bx(b"tfdt", &[full(1, 0), 0u64.to_be_bytes().to_vec()].concat());
    let probe = bx(b"moof", &[bx(b"mfhd", &[full(0, 0), 1u32.to_be_bytes().to_vec()].concat()), bx(b"traf", &[tfhd.clone(), tfdt.clone(), bx(b"trun", &trun_body)].concat())].concat());
    let data_offset = probe.len() as i32 + 8;
    // version+flags (4), sample_count (4), then data_offset.
    trun_body[8..12].copy_from_slice(&data_offset.to_be_bytes());
    let moof = bx(b"moof", &[bx(b"mfhd", &[full(0, 0), 1u32.to_be_bytes().to_vec()].concat()), bx(b"traf", &[tfhd, tfdt, bx(b"trun", &trun_body)].concat())].concat());
    let mut mdat: Vec<u8> = Vec::new();
    for &s in sizes {
        mdat.extend(std::iter::repeat_n(fill, s as usize));
    }
    let mut out = moof;
    out.extend_from_slice(&bx(b"mdat", &mdat));
    out
}

/// A tiny `avc1`/`mp4a` sample entry (the muxer copies it verbatim; players never decode here).
fn sample_entry(kind: &[u8; 4]) -> Vec<u8> {
    let mut body = vec![0u8; 6];
    body.extend_from_slice(&1u16.to_be_bytes());
    if kind == b"avc1" {
        body.extend_from_slice(&[0u8; 16]);
        body.extend_from_slice(&320u16.to_be_bytes());
        body.extend_from_slice(&240u16.to_be_bytes());
        body.extend_from_slice(&[0u8; 14]);
        body.extend_from_slice(&bx(b"avcC", &[1u8, 0x4D, 0x40, 0x1F, 0xFF, 0xE1, 0x00, 0x08, 0x67, 0x4D, 0x40, 0x1F]));
    } else {
        body.extend_from_slice(&[0u8; 8]);
        body.extend_from_slice(&2u16.to_be_bytes());
        body.extend_from_slice(&16u16.to_be_bytes());
        body.extend_from_slice(&[0u8; 4]);
        body.extend_from_slice(&(48000u32 << 16).to_be_bytes());
        let mut esds = full(0, 0);
        esds.extend_from_slice(&[0x03, 0x19, 0x00, 0x00, 0x00, 0x04, 0x11, 0x40, 0x15, 0x00, 0x00, 0x00, 0x01, 0xF4, 0x00, 0x00, 0x01, 0xF4, 0x00, 0x05, 0x02, 0x12, 0x10, 0x06, 0x01, 0x02]);
        body.extend_from_slice(&bx(b"esds", &esds));
    }
    bx(kind, &body)
}

/// Rez's case (Angel One): an fMP4 master with a separate fMP4 audio rendition, downloaded
/// with no ffmpeg on the device. One playable MP4, never a silent video and a loose audio file.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn fmp4_with_separate_audio_is_one_file_without_ffmpeg() {
    let mut fixture = HlsFixture::synthetic(1, 2, 300, 7);
    fixture.variants[0].init = Some(Bytes::from(fmp4_init(1, 30000, b"vide", &sample_entry(b"avc1"), 0)));
    fixture.variants[0].segments = vec![
        Bytes::from(fmp4_fragment(1, &[100, 40], &[3003, 3003], &[3003, 6006], &[true, false], 0xAA)),
        Bytes::from(fmp4_fragment(1, &[90, 30], &[3004, 3003], &[0, 3003], &[true, false], 0xAB)),
    ];
    fixture.audio = Some(vec![
        Bytes::from(fmp4_fragment(2, &[8, 8, 8, 8], &[1024; 4], &[0; 4], &[true; 4], 0x55)),
        Bytes::from(fmp4_fragment(2, &[8, 8, 8, 8], &[1024; 4], &[0; 4], &[true; 4], 0x56)),
    ]);
    fixture.audio_init = Some(Bytes::from(fmp4_init(2, 48000, b"soun", &sample_entry(b"mp4a"), 8)));
    let srv = server(ServerConfig {
        hls: Some(fixture.clone()),
        ..Default::default()
    })
    .await;
    let dir = tempfile::tempdir().unwrap();
    // As on the phone: remuxing is on, but there is no ffmpeg to do it.
    let mut cfg = EngineConfig {
        connect_timeout: Duration::from_secs(5),
        read_timeout: Duration::from_secs(10),
        ..EngineConfig::default()
    };
    cfg.ffmpeg_path = Some(dir.path().join("no-such-ffmpeg"));
    let h = Engine::new(cfg).start_media(
        media_request(&srv.url("/hls/master.m3u8"), dir.path(), true),
        None,
        vec![],
    );
    let done = wait(&h, 60).await.unwrap();

    // ONE file, an MP4, nothing loose beside it.
    assert_eq!(done.path, dir.path().join("master.mp4"), "{}", done.path.display());
    assert!(done.extra_files.is_empty(), "no loose audio: {:?}", done.extra_files);
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1, "no leftovers");
    assert!(
        !done.warning.as_deref().is_some_and(|w| w.contains("without remuxing")),
        "muxed in-engine, not saved as downloaded: {:?}",
        done.warning
    );
    let file = std::fs::read(&done.path).unwrap();
    // A progressive MP4: ftyp, mdat and moov at the top level (no fragments as boxes),
    // both sample entries, and the audio's bytes.
    assert_eq!(&file[4..8], b"ftyp");
    let mut top = Vec::new();
    let mut at = 0usize;
    while at + 8 <= file.len() {
        let size = u32::from_be_bytes(file[at..at + 4].try_into().unwrap()) as usize;
        assert!(size >= 8 && at + size <= file.len(), "bad box {} at {at} (size {size})", String::from_utf8_lossy(&file[at + 4..at + 8]));
        top.push(file[at + 4..at + 8].to_vec());
        at += size;
    }
    assert_eq!(at, file.len(), "every top-level box is whole");
    assert_eq!(top, vec![b"ftyp".to_vec(), b"mdat".to_vec(), b"moov".to_vec()]);
    assert!(file.windows(4).any(|w| w == b"avc1"));
    assert!(file.windows(4).any(|w| w == b"mp4a"));
    assert!(file.windows(32).any(|w| w.iter().all(|&b| b == 0x55)), "the audio rendition's bytes are in the file");
    assert_eq!(done.size, file.len() as u64);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn hls_plain_variant_selection() {
    let fixture = HlsFixture::synthetic(3, 12, 64 * 1024 + 17, 1);
    let srv = server(ServerConfig {
        hls: Some(fixture.clone()),
        ..Default::default()
    })
    .await;
    for (sel, expected_variant) in [
        (VariantSelection::Best, 2),
        (VariantSelection::MaxHeight(400), 0),
        (VariantSelection::Index(1), 1),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let mut req = media_request(&srv.url("/hls/master.m3u8"), dir.path(), false);
        req.variant = sel;
        let h = engine().start_media(req, None, vec![]);
        let done = wait(&h, 60).await.unwrap();
        assert_eq!(done.path, dir.path().join("master.ts"));
        assert!(done.warning.is_some());
        assert_eq!(
            sha256_file(&done.path),
            sha256(&fixture.expected_variant_bytes(expected_variant)),
            "{sel:?}"
        );
        // The work directory is cleaned up.
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn hls_aes128_byte_ranges_and_audio_rendition() {
    for (explicit_iv, byte_ranges) in [(None, false), (Some([9u8; 16]), true)] {
        let mut fixture = HlsFixture::synthetic(2, 10, 50_000, 2);
        fixture.key = Some(*b"0123456789abcdef");
        fixture.explicit_iv = explicit_iv;
        fixture.byte_ranges = byte_ranges;
        fixture.media_sequence = 5;
        fixture.audio = Some(
            (0..10)
                .map(|i| Bytes::from(vec![i as u8; 3000 + i]))
                .collect(),
        );
        let srv = server(ServerConfig {
            hls: Some(fixture.clone()),
            ..Default::default()
        })
        .await;
        let dir = tempfile::tempdir().unwrap();
        let h = engine().start_media(
            media_request(&srv.url("/hls/master.m3u8"), dir.path(), false),
            None,
            vec![],
        );
        let done = wait(&h, 60).await.unwrap();
        assert_eq!(
            sha256_file(&done.path),
            sha256(&fixture.expected_variant_bytes(1)),
            "iv {explicit_iv:?}"
        );
        assert_eq!(done.extra_files.len(), 1);
        assert_eq!(done.extra_files[0], dir.path().join("master.audio.aac"));
        assert_eq!(
            std::fs::read(&done.extra_files[0]).unwrap(),
            fixture.expected_audio_bytes()
        );
        // The key is fetched once, not per segment.
        assert_eq!(srv.stats().requests_to("/hls/key.bin"), 1);
    }
}

/// GHSA-p4jr-mgjh-7vfr: the stream's cookies and `Authorization` header go to every playlist,
/// key and segment on the stream's own server, and to none on a server its manifest points to.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn hls_credentials_stay_with_the_streams_site() {
    let mut fixture = HlsFixture::synthetic(2, 6, 20_000, 3);
    fixture.key = Some(*b"0123456789abcdef");
    fixture.audio = Some((0..6).map(|i| Bytes::from(vec![i as u8; 2000])).collect());
    let with_credentials = |url: &str, dir: &Path| {
        let mut req = media_request(url, dir, false);
        req.cookies = Some("sid=secret".into());
        req.headers = vec![("Authorization".into(), "Bearer tok".into())];
        req
    };

    // Everything on the stream's own server: all of it carries both, as before.
    let own = server(ServerConfig {
        hls: Some(fixture.clone()),
        ..Default::default()
    })
    .await;
    let dir = tempfile::tempdir().unwrap();
    let h = engine().start_media(
        with_credentials(&own.url("/hls/master.m3u8"), dir.path()),
        None,
        vec![],
    );
    let done = wait(&h, 60).await.unwrap();
    assert_eq!(
        sha256_file(&done.path),
        sha256(&fixture.expected_variant_bytes(1))
    );
    let requests = own.stats().requests;
    assert!(requests.iter().any(|r| r.uri == "/hls/key.bin"));
    for r in &requests {
        assert_eq!(r.cookie.as_deref(), Some("sid=secret"), "{}", r.uri);
        assert!(r.authorization, "{}", r.uri);
    }

    // The master playlist on one server sends the player to another (`localhost` is not
    // `127.0.0.1`): the stream still downloads, without the first server's credentials there.
    let other = server(ServerConfig {
        hls: Some(fixture.clone()),
        ..Default::default()
    })
    .await;
    let site = server(ServerConfig::default()).await;
    let master = format!(
        "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1000\nhttp://localhost:{}/hls/v0/media.m3u8\n",
        other.addr().port()
    );
    site.put_blob("master.m3u8", master, "application/vnd.apple.mpegurl");
    let dir = tempfile::tempdir().unwrap();
    let h = engine().start_media(
        with_credentials(&site.url("/blob/master.m3u8"), dir.path()),
        None,
        vec![],
    );
    let done = wait(&h, 60).await.unwrap();
    assert_eq!(
        sha256_file(&done.path),
        sha256(&fixture.expected_variant_bytes(0))
    );
    let first = site.stats().requests;
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].cookie.as_deref(), Some("sid=secret"));
    assert!(first[0].authorization);
    let elsewhere = other.stats().requests;
    assert!(elsewhere.iter().any(|r| r.uri == "/hls/key.bin"));
    for r in &elsewhere {
        assert_eq!(r.cookie, None, "{}", r.uri);
        assert!(!r.authorization, "{}", r.uri);
    }
}

/// Issue #80: with `EXT-X-KEY` before `EXT-X-MAP` the fMP4 init section is encrypted too.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn hls_aes128_encrypted_init_section() {
    for (explicit_iv, byte_ranges, encrypt_init) in [
        (None, false, true),
        (Some([9u8; 16]), false, true),
        (None, true, true),
        // MAP before KEY: the init section is served plain and must be left alone.
        (None, false, false),
    ] {
        let mut fixture = HlsFixture::synthetic(1, 8, 20_000, 80);
        // Starts like a real init section; 733 bytes is not a multiple of the block size.
        let mut init = b"\0\0\0\x1cftypiso5\0\0\x02\0iso5iso6mp41".to_vec();
        init.resize(733, 0x5a);
        fixture.variants[0].init = Some(Bytes::from(init));
        fixture.key = Some(*b"fedcba9876543210");
        fixture.explicit_iv = explicit_iv;
        fixture.byte_ranges = byte_ranges;
        fixture.media_sequence = 3;
        fixture.encrypt_init = encrypt_init;
        let srv = server(ServerConfig {
            hls: Some(fixture.clone()),
            ..Default::default()
        })
        .await;
        let dir = tempfile::tempdir().unwrap();
        let h = engine().start_media(
            media_request(&srv.url("/hls/master.m3u8"), dir.path(), false),
            None,
            vec![],
        );
        let done = wait(&h, 60).await.unwrap();
        let case = format!("iv {explicit_iv:?} ranges {byte_ranges} encrypted {encrypt_init}");
        let got = std::fs::read(&done.path).unwrap();
        assert!(got.starts_with(b"\0\0\0\x1cftyp"), "{case}");
        assert!(got == fixture.expected_variant_bytes(0), "{case}");
        // The init section reuses the cached key.
        assert_eq!(srv.stats().requests_to("/hls/key.bin"), 1, "{case}");
        assert_eq!(srv.stats().requests_to("/hls/v0/init.mp4"), 1, "{case}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn hls_pause_and_resume_skips_completed_segments() {
    let fixture = HlsFixture::synthetic(1, 30, 64 * 1024, 3);
    let srv = server(ServerConfig {
        hls: Some(fixture.clone()),
        ..Default::default()
    })
    .await;
    let dir = tempfile::tempdir().unwrap();
    let mut req = media_request(&srv.url("/hls/master.m3u8"), dir.path(), false);
    req.speed_limit = 512 * 1024;
    let h = engine().start_media(req.clone(), None, vec![]);
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let state = h.pause().await.expect("state");
    assert_eq!(h.state(), DownloadState::Paused);
    assert_eq!(state.kind, ResumeKind::Media);
    let media = state.media.clone().unwrap();
    assert!(
        !media.completed.is_empty() && media.completed.len() < 30,
        "{} completed",
        media.completed.len()
    );
    let state = ResumeState::from_json(&state.to_json()).unwrap();
    srv.reset_stats();
    req.speed_limit = 0;
    let done = wait(&engine().start_media(req, Some(state.clone()), vec![]), 60)
        .await
        .unwrap();
    assert_eq!(
        sha256_file(&done.path),
        sha256(&fixture.expected_variant_bytes(0))
    );
    let refetched = srv
        .stats()
        .requests
        .iter()
        .filter(|r| r.uri.contains("/seg"))
        .count();
    assert_eq!(
        refetched,
        30 - media.completed.len(),
        "completed segments must not be downloaded again"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn dash_synthetic_template_and_timeline() {
    for timeline in [false, true] {
        let mut fixture = DashFixture::synthetic(2, 8, 40_000, 4);
        fixture.timeline = timeline;
        let srv = server(ServerConfig {
            dash: Some(fixture.clone()),
            ..Default::default()
        })
        .await;
        let dir = tempfile::tempdir().unwrap();
        let mut req = media_request(&srv.url("/dash/manifest.mpd"), dir.path(), false);
        req.kind = MediaKind::Auto;
        let done = wait(&engine().start_media(req, None, vec![]), 60)
            .await
            .unwrap();
        assert_eq!(done.path, dir.path().join("manifest.mp4"));
        assert_eq!(
            sha256_file(&done.path),
            sha256(&DashFixture::expected_bytes(&fixture.video[1])),
            "timeline {timeline}"
        );
        assert_eq!(done.extra_files.len(), 1);
        assert_eq!(
            std::fs::read(&done.extra_files[0]).unwrap(),
            DashFixture::expected_bytes(&fixture.audio[0])
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn unsupported_streams_and_cancel() {
    let srv = default_server().await;
    let dir = tempfile::tempdir().unwrap();
    let h = engine().start_media(
        media_request(&srv.url("/file/x.bin?size=100"), dir.path(), false),
        None,
        vec![],
    );
    assert!(matches!(
        wait(&h, 30).await.unwrap_err(),
        EngineError::Unsupported { .. }
    ));
    let h = engine().start_media(
        media_request(&srv.url("/status/404"), dir.path(), false),
        None,
        vec![],
    );
    assert_eq!(
        wait(&h, 30).await.unwrap_err(),
        EngineError::Http { status: 404 }
    );

    let fixture = HlsFixture::synthetic(1, 20, 64 * 1024, 5);
    let srv = server(ServerConfig {
        hls: Some(fixture),
        ..Default::default()
    })
    .await;
    let mut req = media_request(&srv.url("/hls/master.m3u8"), dir.path(), false);
    req.speed_limit = 256 * 1024;
    let h = engine().start_media(req, None, vec![]);
    tokio::time::sleep(Duration::from_millis(600)).await;
    let work = h.snapshot().path.unwrap().with_extension("ts.prismpart.d");
    assert!(work.is_dir(), "{}", work.display());
    h.cancel(true);
    assert_eq!(wait(&h, 10).await.unwrap_err(), EngineError::Cancelled);
    assert!(!work.exists());
}

/// Runs ffmpeg with the given arguments in `dir`.
fn ffmpeg(dir: &Path, args: &[&str]) {
    let out = Command::new("ffmpeg")
        .current_dir(dir)
        .args(["-hide_banner", "-loglevel", "error", "-y"])
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "ffmpeg failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn ffprobe_streams(path: &Path) -> Vec<String> {
    let out = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "stream=codec_type",
            "-of",
            "csv=p=0",
        ])
        .arg(path)
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(|l| l.split(',').next().unwrap_or("").trim().to_string())
        .filter(|l| !l.is_empty())
        .collect()
}

fn sorted_files(dir: &Path, prefix: &str) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.file_name().unwrap().to_string_lossy().starts_with(prefix))
        .collect();
    v.sort_by_key(|p| {
        let n: String = p
            .file_stem()
            .unwrap()
            .to_string_lossy()
            .chars()
            .filter(|c| c.is_ascii_digit())
            .collect();
        n.parse::<u64>().unwrap_or(0)
    });
    v
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn hls_real_stream_encrypted_remux_with_ffmpeg() {
    if !ffmpeg_available() {
        eprintln!("SKIPPED: ffmpeg not found");
        return;
    }
    let src = tempfile::tempdir().unwrap();
    ffmpeg(
        src.path(),
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc=duration=6:size=320x240:rate=25",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=6",
            // mpeg2video is built into every ffmpeg (mpeg4 part 2 in TS lacks in-band dimensions).
            "-c:v",
            "mpeg2video",
            "-c:a",
            "aac",
            "-f",
            "hls",
            "-hls_time",
            "2",
            "-hls_list_size",
            "0",
            "-hls_segment_filename",
            "seg%d.ts",
            "index.m3u8",
        ],
    );
    let segments: Vec<Bytes> = sorted_files(src.path(), "seg")
        .iter()
        .map(|p| Bytes::from(std::fs::read(p).unwrap()))
        .collect();
    assert!(segments.len() >= 3);
    let fixture = HlsFixture {
        variants: vec![HlsVariant {
            bandwidth: 500_000,
            resolution: Some((320, 240)),
            segments,
            init: None,
        }],
        audio: None,
        audio_init: None,
        subtitles: Vec::new(),
        segment_duration: 2.0,
        media_sequence: 0,
        key: Some([42u8; 16]),
        explicit_iv: None,
        byte_ranges: false,
        encrypt_init: false,
    };
    let srv = server(ServerConfig {
        hls: Some(fixture),
        ..Default::default()
    })
    .await;
    let dir = tempfile::tempdir().unwrap();
    let h = engine().start_media(
        media_request(&srv.url("/hls/master.m3u8"), dir.path(), true),
        None,
        vec![],
    );
    let done = wait(&h, 120).await.unwrap();
    assert_eq!(done.path, dir.path().join("master.mp4"));
    assert!(done.warning.is_none());
    let streams = ffprobe_streams(&done.path);
    assert!(
        streams.contains(&"video".to_string()) && streams.contains(&"audio".to_string()),
        "{streams:?}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn dash_real_stream_mux_with_ffmpeg() {
    if !ffmpeg_available() {
        eprintln!("SKIPPED: ffmpeg not found");
        return;
    }
    let src = tempfile::tempdir().unwrap();
    ffmpeg(
        src.path(),
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc=duration=6:size=320x240:rate=25",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=6",
            "-map",
            "0:v",
            "-map",
            "1:a",
            "-c:v",
            "mpeg4",
            "-c:a",
            "aac",
            "-f",
            "dash",
            "-seg_duration",
            "2",
            "-use_template",
            "1",
            "-use_timeline",
            "0",
            "-init_seg_name",
            "init-$RepresentationID$.m4s",
            "-media_seg_name",
            "chunk-$RepresentationID$-$Number%05d$.m4s",
            "out.mpd",
        ],
    );
    let rep = |id: &str, bandwidth: u64, height: Option<u32>| DashRepresentation {
        id: if id == "0" { "v0".into() } else { "a0".into() },
        bandwidth,
        width: height.map(|h| h * 4 / 3),
        height,
        init: Bytes::from(std::fs::read(src.path().join(format!("init-{id}.m4s"))).unwrap()),
        segments: sorted_files(src.path(), &format!("chunk-{id}-"))
            .iter()
            .map(|p| Bytes::from(std::fs::read(p).unwrap()))
            .collect(),
    };
    let video = rep("0", 500_000, Some(240));
    let audio = rep("1", 128_000, None);
    // Both representations must have the same number of segments for the fixture's manifest.
    let n = video.segments.len().min(audio.segments.len());
    let trim = |mut r: DashRepresentation| {
        r.segments.truncate(n);
        r
    };
    let fixture = DashFixture {
        video: vec![trim(video)],
        audio: vec![trim(audio)],
        segment_duration: 2,
        timeline: false,
    };
    let srv = server(ServerConfig {
        dash: Some(fixture),
        ..Default::default()
    })
    .await;
    let dir = tempfile::tempdir().unwrap();
    let done = wait(
        &engine().start_media(
            media_request(&srv.url("/dash/manifest.mpd"), dir.path(), true),
            None,
            vec![],
        ),
        120,
    )
    .await
    .unwrap();
    assert!(done.warning.is_none());
    let streams = ffprobe_streams(&done.path);
    assert!(
        streams.contains(&"video".to_string()) && streams.contains(&"audio".to_string()),
        "{streams:?}"
    );
}

/// An fMP4 stream with a `SUBTITLES` group (as Shaka's Angel One demo has): the WebVTT
/// renditions are downloaded with the stream and embedded in the one MP4, with their language
/// tags. No loose `.vtt` beside the video.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn hls_subtitles_are_embedded_in_the_one_mp4() {
    let mut fixture = HlsFixture::synthetic(1, 1, 300, 7);
    fixture.variants[0].init = Some(Bytes::from(fmp4_init(1, 30000, b"vide", &sample_entry(b"avc1"), 0)));
    fixture.variants[0].segments = vec![Bytes::from(fmp4_fragment(
        1,
        &[100, 40, 40],
        &[2000, 2000, 2000],
        &[0, 0, 0],
        &[true, false, false],
        0xAA,
    ))];
    let vtt = |lines: &[(&str, &str)]| {
        let mut s = String::from("WEBVTT\n\n");
        for (t, text) in lines {
            s.push_str(&format!("{t} --> 00:00:02.000\n{text}\n\n"));
        }
        Bytes::from(s)
    };
    fixture.subtitles = vec![
        ("en".into(), vec![vtt(&[("00:00:00.000", "Hello there")])]),
        ("fa".into(), vec![vtt(&[("00:00:00.000", "سلام")])]),
    ];
    let srv = server(ServerConfig {
        hls: Some(fixture.clone()),
        ..Default::default()
    })
    .await;
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = EngineConfig {
        connect_timeout: Duration::from_secs(5),
        read_timeout: Duration::from_secs(10),
        ..EngineConfig::default()
    };
    cfg.ffmpeg_path = Some(dir.path().join("no-such-ffmpeg"));
    let h = Engine::new(cfg).start_media(
        media_request(&srv.url("/hls/master.m3u8"), dir.path(), true),
        None,
        vec![],
    );
    let done = wait(&h, 60).await.unwrap();

    assert_eq!(done.path, dir.path().join("master.mp4"));
    assert!(done.extra_files.is_empty(), "{:?}", done.extra_files);
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1, "no loose .vtt");
    let file = std::fs::read(&done.path).unwrap();
    // Two `stpp` tracks: English and Persian, each with its cue.
    assert_eq!(file.windows(4).filter(|w| *w == b"stpp").count(), 2, "two subtitle tracks");
    assert!(file.windows("Hello there".len()).any(|w| w == b"Hello there"));
    assert!(file.windows("سلام".len()).any(|w| w == "سلام".as_bytes()));
    // Language tags: `eng` and `fas`, packed into mdhd.
    assert!(file.windows(2).any(|w| w == pack_lang_bytes("eng")), "eng tagged");
    assert!(file.windows(2).any(|w| w == pack_lang_bytes("fas")), "fas tagged");
}

/// `mdhd`'s packed language: three 5-bit letters after a zero bit.
fn pack_lang_bytes(code: &str) -> [u8; 2] {
    let b = code.as_bytes();
    let v: u16 = (((b[0] - 0x60) as u16) << 10) | (((b[1] - 0x60) as u16) << 5) | ((b[2] - 0x60) as u16);
    v.to_be_bytes()
}
