mod common;

use common::{fixture, video};
use rism_video::choices::{
    AudioCodec, VideoCodec, compute_choices, compute_choices_pairing as pairing, effective_choice,
    human_size, saves_as_is,
};
use rism_video::model::parse_probe_json;
use rism_video::{AudioFormat, ChoiceKind, Container, FormatKind, Probe, VideoInfo};

#[test]
fn parses_real_youtube_fixture() {
    let v = video("youtube_bbb.json");
    assert_eq!(v.id, "aqz-KE-bpKQ");
    assert!(v.title.starts_with("Big Buck Bunny"));
    assert_eq!(v.extractor, "youtube");
    assert_eq!(v.duration, Some(635.0));
    assert_eq!(v.upload_date.as_deref(), Some("20141110"));
    assert_eq!(
        v.thumbnail.as_deref(),
        Some("https://i.ytimg.com/vi_webp/aqz-KE-bpKQ/maxresdefault.webp")
    );
    assert!(!v.is_live);
    assert!(!v.has_drm);
    // Storyboard is classified as "other" and unusable.
    let sb = v.formats.iter().find(|f| f.format_id == "sb0").unwrap();
    assert_eq!(sb.kind, FormatKind::Other);
    assert!(!sb.usable);
    let f140 = v.formats.iter().find(|f| f.format_id == "140").unwrap();
    assert_eq!(f140.kind, FormatKind::Audio);
    assert_eq!(f140.http_chunk_size, Some(10_485_760));
    assert!(f140.is_progressive_http());
    let hls = v.formats.iter().find(|f| f.format_id == "230").unwrap();
    assert!(hls.fragmented);
    assert!(!hls.is_progressive_http());
    let f18 = v.formats.iter().find(|f| f.format_id == "18").unwrap();
    assert_eq!(f18.kind, FormatKind::Muxed);
    // 773 has null codecs but "audio only" resolution -> audio.
    let f773 = v.formats.iter().find(|f| f.format_id == "773").unwrap();
    assert_eq!(f773.kind, FormatKind::Audio);
}

#[test]
fn youtube_mp4_choices_prefer_h264_and_aac() {
    let v = video("youtube_bbb.json");
    let video: Vec<_> = v
        .choices
        .iter()
        .filter(|c| c.kind == ChoiceKind::Video)
        .collect();
    let labels: Vec<&str> = video.iter().map(|c| c.label.as_str()).collect();
    assert_eq!(
        labels,
        [
            "2160p60 · AV1",
            "1080p60 · H.264",
            "720p60 · H.264",
            "360p · H.264",
            "144p · H.264"
        ]
    );
    let c1080 = video.iter().find(|c| c.height == Some(1080)).unwrap();
    assert_eq!(c1080.video_format_id.as_deref(), Some("299"));
    // Best AAC: 258 (6ch 388 kbps), not DRC, not the unknown-codec 773.
    assert_eq!(c1080.audio_format_id.as_deref(), Some("258"));
    assert_eq!(c1080.container, Container::Mp4);
    assert!(c1080.accelerable);
    assert_eq!(c1080.est_size, Some(257_619_653 + 30_767_611));
    assert_eq!(c1080.sub_label, "MP4 · ~288 MB");
    // 360p: separate h264 video-only (134) beats the pre-muxed format 18.
    let c360 = video.iter().find(|c| c.height == Some(360)).unwrap();
    assert_eq!(c360.video_format_id.as_deref(), Some("134"));
    assert!(c360.format_id.is_none());
    // 720p: 60 fps (298) beats 30 fps (136).
    let c720 = video.iter().find(|c| c.height == Some(720)).unwrap();
    assert_eq!(c720.video_format_id.as_deref(), Some("298"));
    assert_eq!(c720.id, "v720p60");
}

#[test]
fn a_preferred_codec_wins_at_the_same_quality() {
    use rism_video::choices::compute_choices_preferring;
    let v = video("youtube_bbb.json");
    let at = |container, prefer, height| {
        compute_choices_preferring(&v, container, prefer)
            .into_iter()
            .find(|c| c.kind == ChoiceKind::Video && c.height == Some(height))
            .unwrap()
    };
    // #152: 1080p60 comes as H.264 (299), VP9 (303) and AV1 (399).
    assert_eq!(at(Container::Mp4, None, 1080).label, "1080p60 · H.264");
    let av1 = at(Container::Mp4, Some(VideoCodec::Av1), 1080);
    assert_eq!(av1.video_format_id.as_deref(), Some("399"));
    assert_eq!(av1.label, "1080p60 · AV1");
    assert_eq!(
        at(Container::Mp4, Some(VideoCodec::Vp9), 720).label,
        "720p60 · VP9"
    );
    // The quality stays: 2160p has no H.264, so it keeps its usual codec.
    assert_eq!(
        at(Container::Mp4, Some(VideoCodec::H264), 2160).label,
        "2160p60 · AV1"
    );
    // A codec the container can't hold is no preference: WebM has no H.264.
    assert_eq!(
        at(Container::Webm, Some(VideoCodec::H264), 1080).label,
        "1080p60 · VP9"
    );
    // The setting's names, and anything else meaning no preference.
    assert_eq!(VideoCodec::preferred(Some("AV1")), Some(VideoCodec::Av1));
    assert_eq!(VideoCodec::preferred(Some("h264")), Some(VideoCodec::H264));
    assert_eq!(VideoCodec::preferred(Some("vp9")), Some(VideoCodec::Vp9));
    assert_eq!(VideoCodec::preferred(Some("")), None);
    assert_eq!(VideoCodec::preferred(None), None);
}

#[test]
fn youtube_mkv_and_webm_prefer_vp9_and_opus() {
    let v = video("youtube_bbb.json");
    for container in [Container::Mkv, Container::Webm] {
        let ch = compute_choices(&v, container);
        let c1080 = ch.iter().find(|c| c.height == Some(1080)).unwrap();
        assert_eq!(
            c1080.video_format_id.as_deref(),
            Some("303"),
            "{container:?}"
        );
        assert_eq!(
            c1080.audio_format_id.as_deref(),
            Some("251"),
            "{container:?}"
        );
        assert_eq!(c1080.container, container);
        assert_eq!(c1080.label, "1080p60 · VP9");
    }
}

#[test]
fn audio_only_choices() {
    let v = video("youtube_bbb.json");
    let audio: Vec<_> = v
        .choices
        .iter()
        .filter(|c| c.kind == ChoiceKind::Audio)
        .collect();
    let labels: Vec<&str> = audio.iter().map(|c| c.label.as_str()).collect();
    assert_eq!(
        labels,
        [
            "Audio · MP3 320 kbps",
            "Audio · M4A (original AAC)",
            "Audio · Opus (original)",
            "Audio · FLAC (lossless container)"
        ]
    );
    let mp3 = &audio[0];
    assert_eq!(mp3.audio_format, Some(AudioFormat::Mp3));
    assert_eq!(mp3.audio_bitrate_kbps, Some(320));
    assert_eq!(mp3.est_size, Some((320_000.0 / 8.0 * 635.0) as u64));
    let m4a = &audio[1];
    assert_eq!(m4a.audio_format_id.as_deref(), Some("258"));
    let opus = &audio[2];
    assert_eq!(opus.audio_format_id.as_deref(), Some("251"));
    assert!(audio.iter().all(|c| c.accelerable));
}

#[test]
fn hdr_8k_drm_and_container_fallback() {
    let v = video("synthetic_hdr.json");
    let labels: Vec<&str> = v
        .choices
        .iter()
        .filter(|c| c.kind == ChoiceKind::Video)
        .map(|c| c.label.as_str())
        .collect();
    assert_eq!(
        labels,
        [
            "4320p60 · AV1",
            "2160p60 · HDR · AV1",
            "2160p60 · AV1",
            "1440p · H.264",
            "1080p · H.264",
            "720p · H.264",
            "360p · H.264"
        ]
    );
    let hdr = v.choices.iter().find(|c| c.hdr).unwrap();
    assert_eq!(hdr.video_format_id.as_deref(), Some("701"));
    assert_eq!(hdr.dynamic_range.as_deref(), Some("HDR10"));
    assert_eq!(hdr.id, "v2160p60-hdr");
    // 1080p: the DRM 60fps format is excluded, h264 137 wins in mp4.
    let c1080 = v.choices.iter().find(|c| c.height == Some(1080)).unwrap();
    assert_eq!(c1080.video_format_id.as_deref(), Some("137"));
    // Non-DRC AAC preferred.
    assert_eq!(c1080.audio_format_id.as_deref(), Some("140"));
    // 720p only exists as HLS: muxed, not accelerable.
    let c720 = v.choices.iter().find(|c| c.height == Some(720)).unwrap();
    assert_eq!(c720.format_id.as_deref(), Some("hls-720"));
    assert!(!c720.accelerable);
    // "maybe" DRM is not treated as DRM.
    assert!(
        v.formats
            .iter()
            .find(|f| f.format_id == "maybe-drm")
            .unwrap()
            .usable
    );
    assert!(
        !v.formats
            .iter()
            .find(|f| f.format_id == "drm-1080")
            .unwrap()
            .usable
    );

    // MKV prefers VP9 for HDR.
    let mkv = compute_choices(&v, Container::Mkv);
    let hdr_mkv = mkv.iter().find(|c| c.hdr).unwrap();
    assert_eq!(hdr_mkv.video_format_id.as_deref(), Some("337"));
    assert_eq!(hdr_mkv.label, "2160p60 · HDR · VP9");
    assert_eq!(hdr_mkv.audio_format_id.as_deref(), Some("251"));

    // WebM cannot hold H.264: those entries fall back to MKV.
    let webm = compute_choices(&v, Container::Webm);
    let c360 = webm.iter().find(|c| c.height == Some(360)).unwrap();
    assert_eq!(c360.container, Container::Mkv);
    let c1080w = webm.iter().find(|c| c.height == Some(1080)).unwrap();
    assert_eq!(c1080w.video_format_id.as_deref(), Some("248"));
    assert_eq!(c1080w.container, Container::Webm);
}

#[test]
fn all_drm_yields_no_choices() {
    let mut json: serde_json::Value = serde_json::from_str(&fixture("synthetic_hdr.json")).unwrap();
    for f in json["formats"].as_array_mut().unwrap() {
        f["has_drm"] = serde_json::Value::Bool(true);
    }
    let Probe::Video(v) = parse_probe_json(&json.to_string()).unwrap() else {
        panic!()
    };
    assert!(v.has_drm);
    assert!(v.choices.is_empty());
}

#[test]
fn subtitles_and_chapters_parsed() {
    let v = video("synthetic_hdr.json");
    let manual: Vec<_> = v
        .subtitles
        .iter()
        .filter(|s| !s.auto)
        .map(|s| s.lang.as_str())
        .collect();
    assert_eq!(manual, ["cs", "en"]); // live_chat dropped
    let auto: Vec<_> = v
        .subtitles
        .iter()
        .filter(|s| s.auto)
        .map(|s| s.lang.as_str())
        .collect();
    assert_eq!(auto, ["de", "de-orig", "en"]);
    assert_eq!(v.chapters.len(), 3);
    assert_eq!(v.chapters[1].title, "Main = part");
    // `thumbnail` absent -> highest preference thumbnail.
    assert_eq!(
        v.thumbnail.as_deref(),
        Some("https://i.ytimg.com/vi_webp/HDRtest0001/maxresdefault.webp")
    );
}

#[test]
fn generic_direct_file() {
    let v = video("generic_direct.json");
    assert_eq!(v.formats.len(), 1);
    assert_eq!(v.formats[0].kind, FormatKind::Muxed);
    let video: Vec<_> = v
        .choices
        .iter()
        .filter(|c| c.kind == ChoiceKind::Video)
        .collect();
    assert_eq!(video.len(), 1);
    assert_eq!(video[0].label, "Original quality");
    assert_eq!(video[0].format_id.as_deref(), Some("mp4"));
    assert_eq!(video[0].container, Container::Mp4);
    assert!(video[0].accelerable);
    // Audio choices extract from the muxed file.
    let mp3 = v.choices.iter().find(|c| c.id == "a-mp3").unwrap();
    assert_eq!(mp3.format_id.as_deref(), Some("mp4"));
}

#[test]
fn flat_playlist_fixture() {
    let Probe::Playlist(p) = parse_probe_json(&fixture("youtube_flat_playlist.json")).unwrap()
    else {
        panic!("expected playlist")
    };
    assert_eq!(p.title.as_deref(), Some("Blender - Videos"));
    assert_eq!(p.entries.len(), 3);
    assert_eq!(p.entries[0].id.as_deref(), Some("sO_lhW8av3U"));
    assert_eq!(
        p.entries[0].url,
        "https://www.youtube.com/watch?v=sO_lhW8av3U"
    );
    assert_eq!(p.entries[0].duration, Some(149.0));
    assert!(p.entries[0].thumbnail.as_deref().unwrap().contains("hq720"));
}

#[test]
fn tolerant_parsing() {
    let json = r#"{"id": 123, "title": null, "duration": "12.5", "formats": [
        {"format_id": "a", "url": "https://x/a.mp4", "height": "720", "fps": null, "filesize": 1.5e6, "has_drm": "maybe"},
        null, 5, {"weird": true}
    ], "entries": null, "chapters": "nope", "subtitles": []}"#;
    let Probe::Video(v) = parse_probe_json(json).unwrap() else {
        panic!()
    };
    assert_eq!(v.id, "123");
    assert_eq!(v.title, "123");
    assert_eq!(v.duration, Some(12.5));
    assert_eq!(v.formats[0].height, Some(720));
    assert_eq!(v.formats[0].filesize, Some(1_500_000));
    assert!(v.chapters.is_empty());
}

#[test]
fn codec_families_and_sizes() {
    assert_eq!(
        VideoCodec::from_codec(Some("avc1.64002A")),
        VideoCodec::H264
    );
    assert_eq!(
        VideoCodec::from_codec(Some("vp09.02.51.10")),
        VideoCodec::Vp9
    );
    assert_eq!(
        VideoCodec::from_codec(Some("av01.0.13M.10")),
        VideoCodec::Av1
    );
    assert_eq!(
        VideoCodec::from_codec(Some("hvc1.2.4.L153")),
        VideoCodec::Hevc
    );
    assert_eq!(AudioCodec::from_codec(Some("mp4a.40.5")), AudioCodec::Aac);
    assert_eq!(AudioCodec::from_codec(Some("ec-3")), AudioCodec::Eac3);
    assert_eq!(AudioCodec::from_codec(None), AudioCodec::Unknown);
    assert_eq!(human_size(999), "999 B");
    assert_eq!(human_size(1_500_000), "1.5 MB");
    assert_eq!(human_size(712_445_280), "712 MB");
}

#[test]
fn serde_is_camel_case() {
    let v = video("synthetic_hdr.json");
    let s = serde_json::to_string(&Probe::Video(Box::new(v))).unwrap();
    assert!(s.contains(r#""kind":"video""#));
    assert!(s.contains(r#""webpageUrl""#));
    assert!(s.contains(r#""videoFormatId""#));
    assert!(s.contains(r#""estSize""#));
    assert!(s.contains(r#""httpChunkSize""#));
    let back: Probe = serde_json::from_str(&s).unwrap();
    assert!(matches!(back, Probe::Video(_)));
}
// ---- 0.6: pairs of the same family, never a forced MKV --------------------------------------
//
// A resolver answer names the codecs, and its curated formats are one video per height. The
// picture and its sound must come from one family (H.264 with AAC, VP9 with Opus) so the merge
// is a copy into an MP4 or a WebM — never MKV, and never a pair the app's muxer cannot join.

/// A format as the resolver sends it: an id, the codecs, the file type, and what it carries.
fn rf(
    id: &str,
    vcodec: Option<&str>,
    acodec: Option<&str>,
    ext: &str,
    height: Option<u32>,
) -> rism_video::Format {
    rism_video::Format {
        format_id: id.into(),
        ext: ext.into(),
        kind: match (vcodec, acodec) {
            (Some(_), None) => FormatKind::Video,
            (None, Some(_)) => FormatKind::Audio,
            _ => FormatKind::Muxed,
        },
        vcodec: vcodec.map(str::to_string),
        acodec: acodec.map(str::to_string),
        height,
        fps: Some(30.0),
        filesize_approx: Some(1_000_000),
        protocol: "https".into(),
        url: Some(format!("https://r.test/stream/{id}")),
        usable: true,
        ..Default::default()
    }
}


fn info_of(formats: Vec<rism_video::Format>) -> VideoInfo {
    VideoInfo {
        id: "x".into(),
        title: "T".into(),
        duration: Some(600.0),
        webpage_url: "https://www.youtube.com/watch?v=x".into(),
        formats,
        ..Default::default()
    }
}

fn at(choices: &[rism_video::Choice], height: u32) -> &rism_video::Choice {
    choices
        .iter()
        .find(|c| c.kind == ChoiceKind::Video && c.height == Some(height))
        .unwrap_or_else(|| panic!("no {height}p choice"))
}

const H264: Option<&str> = Some("avc1.640028");
const VP9: Option<&str> = Some("vp9");
const AAC: Option<&str> = Some("mp4a.40.2");
const OPUS: Option<&str> = Some("opus");

#[test]
fn h264_with_aac_and_vp9_with_opus_pair_up_and_never_fall_back_to_mkv() {
    // Both families are on offer at 1080p (as YouTube has them): H.264 with the AAC track
    // into an MP4; VP9 with the Opus track into a WebM.
    let info = info_of(vec![
        rf("137", H264, None, "mp4", Some(1080)),
        rf("248", VP9, None, "webm", Some(1080)),
        rf("140", None, AAC, "m4a", None),
        rf("251", None, OPUS, "webm", None),
    ]);
    let choices = pairing(&info, Container::Mp4);
    let c = at(&choices, 1080);
    assert_eq!(c.video_format_id.as_deref(), Some("137"), "MP4 asks for the H.264 picture");
    assert_eq!(c.audio_format_id.as_deref(), Some("140"), "…with the AAC sound: one family");
    assert_eq!(c.container, Container::Mp4, "so the merge is a copy into an MP4");
    for container in [Container::Webm, Container::Mkv] {
        let choices = pairing(&info, container);
        let c = at(&choices, 1080);
        assert_eq!(c.video_format_id.as_deref(), Some("248"), "{container:?}");
        assert_eq!(c.audio_format_id.as_deref(), Some("251"), "{container:?}");
        assert_eq!(c.container, if container == Container::Mkv { Container::Mkv } else { Container::Webm });
    }
}

#[test]
fn a_picture_whose_family_the_container_cannot_hold_takes_its_own_family_s_container_not_mkv() {
    // Only VP9 exists at this height. The default container is MP4, which cannot hold VP9:
    // the pair becomes VP9 + Opus in a WebM (one family, a plain copy) — never VP9 + AAC or
    // Opus pushed into an "MP4", and never an MKV.
    let only_vp9 = |audios: Vec<rism_video::Format>| {
        let mut f = vec![rf("248", VP9, None, "webm", Some(1080))];
        f.extend(audios);
        let choices = pairing(&info_of(f), Container::Mp4);
        at(&choices, 1080).clone()
    };
    let c = only_vp9(vec![rf("251", None, OPUS, "webm", None), rf("140", None, AAC, "m4a", None)]);
    assert_eq!(c.audio_format_id.as_deref(), Some("251"), "VP9 goes with Opus, whatever the list order");
    assert_eq!(c.container, Container::Webm, "one family in its own container");
    // With the AAC listed first, the same.
    let c = only_vp9(vec![rf("140", None, AAC, "m4a", None), rf("251", None, OPUS, "webm", None)]);
    assert_eq!(c.audio_format_id.as_deref(), Some("251"));
    assert_eq!(c.container, Container::Webm);
    // Only H.264, asked for a WebM (which cannot hold it): H.264 + AAC into an MP4.
    let choices = pairing(
        &info_of(vec![
            rf("137", H264, None, "mp4", Some(1080)),
            rf("140", None, AAC, "m4a", None),
            rf("251", None, OPUS, "webm", None),
        ]),
        Container::Webm,
    );
    let c = at(&choices, 1080).clone();
    assert_eq!(c.video_format_id.as_deref(), Some("137"));
    assert_eq!(c.audio_format_id.as_deref(), Some("140"));
    assert_eq!(c.container, Container::Mp4, "the H.264 pair keeps its own container");
}

#[test]
fn when_the_requested_family_has_no_sound_the_other_whole_pair_wins_over_mkv() {
    // H.264 at 1080p but no AAC anywhere; VP9 at 1080p with Opus: the MP4 (the requested
    // container) would need H.264 + Opus, which is an MKV. The whole same-family pair is
    // taken instead: VP9 + Opus in a WebM.
    let choices = pairing(
        &info_of(vec![
            rf("137", H264, None, "mp4", Some(1080)),
            rf("248", VP9, None, "webm", Some(1080)),
            rf("251", None, OPUS, "webm", None),
        ]),
        Container::Mp4,
    );
    let c = at(&choices, 1080).clone();
    assert_eq!(c.video_format_id.as_deref(), Some("248"), "the picture whose sound exists");
    assert_eq!(c.audio_format_id.as_deref(), Some("251"));
    assert_eq!(c.container, Container::Webm);
}

#[test]
fn with_no_same_family_pair_anywhere_the_pair_is_still_mkv_and_said_to_be() {
    // H.264 alone with only Opus as sound: no container of ours holds that pair. It is still
    // offered (a desktop ffmpeg merges it), as the MKV it is — never labelled an MP4.
    let choices = pairing(
        &info_of(vec![
            rf("137", H264, None, "mp4", Some(1080)),
            rf("251", None, OPUS, "webm", None),
        ]),
        Container::Mp4,
    );
    let c = at(&choices, 1080).clone();
    assert_eq!(c.audio_format_id.as_deref(), Some("251"));
    assert_eq!(c.container, Container::Mkv, "an honest MKV, not a broken MP4");
}

#[test]
fn sound_only_offers_the_original_track_first_with_no_conversion() {
    // An AAC (.m4a) track: the original is the first sound-only row and needs no conversion.
    // MP3 (a real conversion) is still there for whoever asks for it.
    let choices = pairing(
        &info_of(vec![
            rf("137", H264, None, "mp4", Some(1080)),
            rf("140", None, AAC, "m4a", None),
        ]),
        Container::Mp4,
    );
    let audio: Vec<_> = choices.iter().filter(|c| c.kind == ChoiceKind::Audio).collect();
    // What the sheet picks when nothing is chosen: the first row that needs no conversion.
    let default = rism_video::choices::default_audio(&choices).expect("a sound-only choice");
    assert_eq!(default.id, "a-m4a", "the original AAC is what a sound-only download saves");
    assert_eq!(default.audio_format_id.as_deref(), Some("140"));
    assert!(!default.needs_encode, "the file is saved as it is: no conversion");
    assert_eq!(default.source_ext.as_deref(), Some("m4a"), "under its real file type");
    // The conversion rows stay for whoever asks for them, each marked as one.
    assert!(audio.iter().any(|c| c.audio_format == Some(AudioFormat::Mp3) && c.needs_encode));
}

#[test]
fn an_opus_track_is_saved_as_its_own_webm_file_with_no_conversion() {
    // Only an Opus/WebM track: the original (.webm) is the first sound-only choice, no
    // conversion, under the file's real type.
    let choices = pairing(
        &info_of(vec![
            rf("248", VP9, None, "webm", Some(1080)),
            rf("251", None, OPUS, "webm", None),
        ]),
        Container::Mp4,
    );
    let default = rism_video::choices::default_audio(&choices).expect("a sound-only choice");
    assert_eq!(default.id, "a-opus", "an Opus page saves its own track");
    assert_eq!(default.audio_format_id.as_deref(), Some("251"));
    assert!(!default.needs_encode, "a WebM/Opus track is saved as it is");
    assert_eq!(default.source_ext.as_deref(), Some("webm"), "under its real file type");
}

// ---- 0.6: a real answer of the deployed resolver (0.2.0), as the server sent it ---------------
//
// `tests/fixtures/resolver_quick_0_2.json` is a real `/quick` answer for a cold-cache YouTube
// page, with every token and signed link blanked: what is left is the contract's own shape.

fn real_answer() -> rism_video::resolver::ResolveAnswer {
    serde_json::from_str(&fixture("resolver_quick_0_2.json")).expect("the real answer parses")
}

#[test]
fn a_real_answer_of_the_deployed_resolver_parses_and_pairs_up() {
    let a = real_answer();
    assert_eq!(a.site, "youtube");
    assert_eq!(a.id, "9bZkp7q19f0");
    assert_eq!(a.duration, Some(252.0));
    assert!(matches!(a.status(), rism_video::resolver::AnswerStatus::Ready));
    assert!(!a.is_menu());
    // The curated list: one H.264 video per height, the AAC track, the Opus track; each video
    // names the audio the server pairs it with and the container, with no conversion.
    let f137 = a.formats.iter().find(|f| f.id == "137").expect("the 1080p track");
    assert_eq!(f137.vcodec.as_deref(), Some("avc1.640028"));
    assert_eq!(f137.merge_container.as_deref(), Some("mp4"));
    assert_eq!(f137.merge_needs_conversion, Some(false));
    assert_eq!(f137.recommended_audio_format_id.as_deref(), Some("140"));
    assert_eq!(f137.combined_size_approx, Some(111_834_093));
    assert_eq!(a.recommended_audio.as_ref().map(|r| r.id.as_str()), Some("140"));
    // The answer as the sheet reads it. (Every token and link is blanked in the fixture, so a
    // download would wait for a whole answer; the pairing and the sound rows are what is read
    // here, and they do not depend on the addresses.)
    let info = rism_video::resolver::answer_to_menu(&a, "https://www.youtube.com/watch?v=9bZkp7q19f0", "https://rism.52hrez.kdns.fr");
    assert_eq!(info.id, "9bZkp7q19f0");
    assert_eq!(info.uploader.as_deref(), Some("officialpsy"));
    assert_eq!(info.formats.iter().filter(|f| f.has_video()).count(), 1, "the fixture keeps one picture (1080p)");
    let c1080 = info
        .choices
        .iter()
        .find(|c| c.kind == ChoiceKind::Video && c.height == Some(1080))
        .expect("the 1080p choice");
    assert_eq!(c1080.video_format_id.as_deref(), Some("137"));
    assert_eq!(c1080.audio_format_id.as_deref(), Some("140"), "H.264 goes with the AAC track");
    assert_eq!(c1080.container, Container::Mp4, "one family, into an MP4: never MKV");
    assert_eq!(c1080.est_size, Some(107_750_453 + 4_083_640), "the pair's size is what the menu shows");
    // Sound only: the page's AAC track is the default, saved as it is.
    let sound = rism_video::choices::default_audio(&info.choices).expect("a sound-only choice");
    assert_eq!(sound.id, "a-m4a");
    assert!(!sound.needs_encode);
    assert_eq!(sound.source_ext.as_deref(), Some("m4a"));
    // And its Opus track is offered as it is too.
    let opus = info.choices.iter().find(|c| c.id == "a-opus").expect("the Opus choice");
    assert!(!opus.needs_encode, "an Opus WebM track is saved as it is");
    assert_eq!(opus.source_ext.as_deref(), Some("webm"));
}

#[test]
fn the_same_real_answer_as_a_quick_menu_lists_its_qualities_with_no_address() {
    use rism_video::resolver::{AnswerStatus, answer_to_menu, answer_to_video_info};
    let mut a = real_answer();
    a.status = Some("quick".into());
    a.job_url = Some("/job/QQUVPVs3h8j5As0a".into());
    assert_eq!(a.status(), AnswerStatus::Quick);
    assert_eq!(a.job_path(), Some("/job/QQUVPVs3h8j5As0a"));
    let page = "https://www.youtube.com/watch?v=9bZkp7q19f0";
    let menu = answer_to_menu(&a, page, "https://rism.52hrez.kdns.fr");
    assert!(!menu.choices.is_empty(), "the menu has its qualities the moment the quick answer lands");
    assert!(menu.formats.iter().all(|f| f.url.is_none()), "…and no address to download from yet");
    assert!(menu.choices.iter().any(|c| c.kind == ChoiceKind::Video && c.height == Some(1080)));
    // The same page for a download, until the whole answer lands: nothing to download.
    assert!(answer_to_video_info(&a, page, "https://rism.52hrez.kdns.fr").formats.is_empty());
}

// ----- 1.0: what a sound-only download really saves -----------------------------------------
//
// The 0.9 phone test: the FLAC chip on an M4A track, the button said "Download FLAC", and the
// file came out as the same 37.8 MB .m4a. Every engine sound row carries its own
// `audio_format` — the Original row's says only what file type the track IS — so the plan read
// M4A and finished with a rename. One rule decides it now.

fn original_m4a() -> rism_video::Choice {
    rism_video::Choice {
        id: "a-m4a".into(),
        kind: ChoiceKind::Audio,
        audio_format: Some(AudioFormat::M4a),
        source_ext: Some("m4a".into()),
        needs_encode: false,
        ..Default::default()
    }
}

#[test]
fn the_original_row_converts_to_the_explicitly_requested_format() {
    let flac = effective_choice(&original_m4a(), Some(AudioFormat::Flac));
    assert_eq!(flac.audio_format, Some(AudioFormat::Flac));
    assert!(flac.needs_encode, "a real conversion, so nothing finishes it with a rename");
    // The track that is downloaded is still the M4A one: the format id is what is fetched.
    assert_eq!(flac.source_ext.as_deref(), Some("m4a"));
    let mp3 = effective_choice(&original_m4a(), Some(AudioFormat::Mp3));
    assert_eq!(mp3.audio_format, Some(AudioFormat::Mp3));
    assert!(mp3.needs_encode);
}

#[test]
fn the_same_format_as_the_source_is_a_rename_not_a_conversion() {
    let same = effective_choice(&original_m4a(), Some(AudioFormat::M4a));
    assert!(!same.needs_encode);
    assert_eq!(same, original_m4a(), "the same choice, byte for byte");
    // An Opus track in a .webm asked for as Opus: also the same file.
    let opus = rism_video::Choice {
        id: "a-opus".into(),
        kind: ChoiceKind::Audio,
        audio_format: Some(AudioFormat::Opus),
        source_ext: Some("webm".into()),
        needs_encode: false,
        ..Default::default()
    };
    assert_eq!(effective_choice(&opus, Some(AudioFormat::Opus)), opus);
    assert!(saves_as_is(AudioFormat::Opus, "webm", None));
}

#[test]
fn the_original_row_is_never_converted_by_a_setting() {
    // No explicit request: the row is saved as it is, whatever Settings › Audio format says.
    let kept = effective_choice(&original_m4a(), None);
    assert!(!kept.needs_encode);
    assert_eq!(kept, original_m4a());
}

#[test]
fn the_engines_own_conversion_rows_keep_their_format() {
    // Desktop: the row the user picked IS the format (a-mp3 → MP3 320); another override
    // never re-labels it.
    let mp3 = rism_video::Choice {
        id: "a-mp3".into(),
        kind: ChoiceKind::Audio,
        audio_format: Some(AudioFormat::Mp3),
        audio_bitrate_kbps: Some(320),
        source_ext: Some("m4a".into()),
        needs_encode: true,
        ..Default::default()
    };
    let kept = effective_choice(&mp3, Some(AudioFormat::Flac));
    assert_eq!(kept.audio_format, Some(AudioFormat::Mp3));
    assert_eq!(kept.audio_bitrate_kbps, Some(320));
}

#[test]
fn a_video_quality_is_untouched() {
    let v = rism_video::Choice {
        id: "v1080".into(),
        kind: ChoiceKind::Video,
        container: Container::Mp4,
        ..Default::default()
    };
    assert_eq!(effective_choice(&v, Some(AudioFormat::Flac)), v);
}

#[test]
fn a_requested_conversion_drops_the_rows_bitrate_so_the_plan_uses_its_own() {
    // The plan gives MP3 its own bitrate (`mp3_bitrate_kbps`) and asks `saves_as_is` for the
    // choice's: a bitrate carried over would make a same-format finish look like an encode.
    let flac = effective_choice(&original_m4a(), Some(AudioFormat::Flac));
    assert_eq!(flac.audio_bitrate_kbps, None);
}

#[test]
fn the_real_engine_rows_convert_from_the_original_track() {
    // The whole chain on the engine's own rows for a real YouTube answer: the Original row
    // (the no-encode one) asked for MP3/FLAC/Opus is a conversion from the AAC track; the
    // engine's own rows are untouched.
    let Probe::Video(info) = parse_probe_json(&fixture("youtube_bbb.json")).unwrap() else {
        panic!("a video")
    };
    let choices = compute_choices(&info, Container::Mp4);
    let original = choices.iter().find(|c| c.kind == ChoiceKind::Audio && !c.needs_encode).expect("an original sound row");
    assert_eq!(original.source_ext.as_deref(), Some("m4a"));
    for fmt in [AudioFormat::Mp3, AudioFormat::Flac, AudioFormat::Opus] {
        let asked = effective_choice(original, Some(fmt));
        assert_eq!(asked.audio_format, Some(fmt), "{fmt:?}");
        assert!(asked.needs_encode, "{fmt:?} is a real conversion from the AAC track");
        assert_eq!(asked.audio_format_id, original.audio_format_id, "{fmt:?}: the same track is fetched");
    }
    assert_eq!(effective_choice(original, Some(AudioFormat::M4a)), *original);
}
