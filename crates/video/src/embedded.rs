//! The yt-dlp runtime an Android build ships inside its APK: a Python launcher, the yt-dlp
//! zipimport script and QuickJS as plain files in `nativeLibraryDir` (the only place Android
//! 10+ allows an app to exec() from), and one archive of everything Python reads at run time
//! (the stdlib, the extension modules, the support libraries, the CA bundle).
//!
//! Android's `ZipEntry` carries no file-type attributes, so a symlink cannot be recognised
//! inside an archive on that platform: every symlink is written into `usr/.rism-links.txt`
//! as `name<TAB>target` and left out of the archive; [`extract_embedded_data`] recreates the
//! links from that list (a copy of the target where the file system refuses a link).
//!
//! Everything here is pure file work; the shell calls it once at start-up.

use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
#[cfg(test)]
use std::io::Write;

use crate::error::{Result, VideoError};

/// The file inside the data archive that names its symlinks (`name<TAB>target` per line).
pub const LINKS_MANIFEST: &str = "usr/.rism-links.txt";
/// The file whose presence means "this archive was extracted here, completely".
pub const EXTRACTED_MARKER: &str = ".rism-extracted";

/// Whether `dir` already holds a complete extraction of the archive named by `fingerprint`
/// (the archive's byte length: it changes with every build that changes the payload).
pub fn is_extracted(dir: &Path, fingerprint: u64) -> bool {
    fs::read_to_string(dir.join(EXTRACTED_MARKER))
        .map(|s| s.trim() == fingerprint.to_string())
        .unwrap_or(false)
}

/// Unpacks the embedded data archive into `dir`, then writes the marker. Symlinks named in
/// the manifest are recreated relative to their own folder. A failed extraction leaves no
/// marker, so the next start extracts again; files are overwritten in place.
pub fn extract_embedded_data(archive: &Path, dir: &Path, fingerprint: u64) -> Result<()> {
    let file = File::open(archive)?;
    let mut zip = zip::ZipArchive::new(std::io::BufReader::new(file))
        .map_err(|e| VideoError::Archive(e.to_string()))?;
    fs::create_dir_all(dir)?;
    let mut links: Vec<(String, String)> = Vec::new();
    for i in 0..zip.len() {
        let mut entry = zip
            .by_index(i)
            .map_err(|e| VideoError::Archive(e.to_string()))?;
        let name = entry
            .name()
            .map_err(|e| VideoError::Archive(e.to_string()))?
            .into_owned();
        if entry.is_dir() {
            continue;
        }
        if name == LINKS_MANIFEST {
            let mut text = String::new();
            entry.read_to_string(&mut text)?;
            links = text
                .lines()
                .filter_map(|l| l.split_once('\t').map(|(a, b)| (a.to_string(), b.to_string())))
                .collect();
            continue;
        }
        // `enclosed_name` is None for a path that would climb out of `dir`.
        let Some(rel) = entry.enclosed_name() else {
            continue;
        };
        let out = dir.join(rel);
        if let Some(parent) = out.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut buf = Vec::with_capacity(entry.size() as usize);
        entry.read_to_end(&mut buf)?;
        fs::write(&out, &buf)?;
        // Everything under bin/ and lib/ is executable for owner and group (the Termux layout).
        if name.starts_with("usr/bin/") || name.ends_with(".so") {
            let mut perms = fs::metadata(&out)?.permissions();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                perms.set_mode(perms.mode() | 0o110);
            }
            #[cfg(not(unix))]
            {
                let _ = &mut perms;
            }
            fs::set_permissions(&out, perms)?;
        }
    }
    for (name, target) in &links {
        let link = dir.join(name);
        let _ = fs::remove_file(&link);
        #[cfg(unix)]
        let made = std::os::unix::fs::symlink(target, &link).is_ok();
        #[cfg(not(unix))]
        let made = false;
        if !made {
            // No symlinks on this file system: the link becomes a real copy of its target.
            if let Some(t) = link.parent().map(|p| p.join(target))
                && t.is_file()
            {
                fs::copy(t, &link)?;
            }
        }
    }
    fs::write(dir.join(EXTRACTED_MARKER), fingerprint.to_string())?;
    Ok(())
}

/// The directory Android extracted this app's native libraries to (`nativeLibraryDir`), read
/// from `/proc/self/maps` without JNI: the path of the app's own library, `lib<name>.so`.
/// `None` when it cannot be read (not Android, or the library is not mapped yet).
pub fn native_library_dir(own_library: &str) -> Option<PathBuf> {
    let maps = fs::read_to_string("/proc/self/maps").ok()?;
    maps.lines()
        .filter_map(|l| l.split_whitespace().last())
        .find(|p| Path::new(p).file_name().is_some_and(|n| n == own_library))
        .and_then(|p| Path::new(&p).parent().map(Path::to_path_buf))
}


use crate::ffmpeg::PostProcess;
use crate::model::Container;
use crate::plan::StreamRole as PlanStreamRole;

/// Whether a post-process job can finish without ffmpeg on Android: one media track (a
/// muxed video or an unconverted audio track), with no separate video+audio tracks to merge,
/// no audio re-encode and no subtitle/thumbnail embedding.
pub fn can_finish_without_ffmpeg(job: &PostProcess) -> bool {
    let media: Vec<_> = job
        .inputs
        .iter()
        .filter(|i| matches!(i.role, PlanStreamRole::Video | PlanStreamRole::Audio | PlanStreamRole::Muxed))
        .collect();
    if media.len() != 1 {
        return false;
    }
    // Sound only: the plan asks for a conversion for every audio choice. When the downloaded
    // track already IS stored in the target's file type (an AAC track asked for as M4A, an
    // Opus `.webm` asked for as Opus), finishing is a rename; any other conversion (MP3, a
    // bitrate change, FLAC, WAV from another codec) needs an encoder.
    if let Some(conv) = &job.audio_conversion {
        let same = media.iter().any(|i| {
            crate::choices::saves_as_is(conv.format, &i.ext, conv.bitrate_kbps)
        });
        if !same {
            return false;
        }
    }
    if job.embed_subtitles || job.embed_thumbnail || job.embed_chapters || job.cut.is_some() {
        return false;
    }
    true
}

/// The extension the final file will carry when [`can_finish_without_ffmpeg`] holds.
pub fn final_ext_without_ffmpeg(job: &PostProcess) -> String {
    let role = if job.is_audio_only() {
        PlanStreamRole::Audio
    } else {
        PlanStreamRole::Muxed
    };
    job.input(role)
        .or_else(|| job.input(PlanStreamRole::Video))
        .map(|i| i.ext.trim().trim_start_matches('.').to_ascii_lowercase())
        .filter(|e| !e.is_empty())
        .unwrap_or_else(|| match job.container {
            Container::Mp4 => "mp4".into(),
            Container::Mkv => "mkv".into(),
            Container::Webm => "webm".into(),
        })
}

/// Moves the one finished media file to its final name. No ffmpeg, no re-encode, no copy of
/// bytes when rename works.
pub fn finish_without_ffmpeg(job: &PostProcess) -> Result<PathBuf> {
    let media: Vec<_> = job
        .inputs
        .iter()
        .filter(|i| matches!(i.role, PlanStreamRole::Video | PlanStreamRole::Audio | PlanStreamRole::Muxed))
        .filter_map(|i| i.path.as_ref())
        .collect();
    let [only] = media.as_slice() else {
        return Err(unfinishable_error(job));
    };
    let ext = only
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_else(|| final_ext_without_ffmpeg(job));
    let dest = job.output_path.with_extension(&ext);
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)?;
    }
    let _ = fs::remove_file(&dest);
    // Rename when on the same volume; copy+delete across volumes (staging → public).
    if fs::rename(only, &dest).is_err() {
        fs::copy(only, &dest)?;
        let _ = fs::remove_file(only);
    }
    Ok(dest)
}

/// Puts a separate video and its audio together with the engine's own MP4 muxer — the same
/// one the HLS path uses on Android (no ffmpeg): fragmented-MP4 tracks in, one progressive
/// MP4 out, media bytes copied as they are. `Some(path)` when it did the merge; `None` when
/// the inputs are not fragmented MP4 (the muxer's only input shape), so the caller answers
/// with [`unfinishable_error`].
///
/// The video track is the first Video-role input, the audio the first Audio-role one;
/// subtitle/thumbnail inputs are ignored here (the muxer embeds subtitles it is given, but
/// the plan's subtitle files sit beside the streams only when the picker let them through,
/// and a merge is worth finishing even without them).
pub fn merge_with_engine_muxer(job: &PostProcess) -> Result<Option<PathBuf>> {
    let video = job.inputs.iter().find(|i| {
        i.role == PlanStreamRole::Video && i.path.as_ref().is_some_and(|p| p.is_file())
    });
    let audio = job.inputs.iter().find(|i| {
        i.role == PlanStreamRole::Audio && i.path.as_ref().is_some_and(|p| p.is_file())
    });
    let (Some(video), Some(audio)) = (video, audio) else {
        return Ok(None);
    };
    let (video, audio) = (video.path.clone().unwrap(), audio.path.clone().unwrap());
    let dest = job.output_path.with_extension("mp4");
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)?;
    }
    // The muxer writes `<out>.part` and renames it into place; a failure leaves no output.
    let tracks = [video, audio];
    let muxed = rism_engine::mp4mux::mux(&tracks, &[], &dest);
    match muxed {
        Ok(()) => Ok(Some(dest)),
        // Not fragmented MP4 (a WebM pair, a progressive container): the honest error says
        // why and what to pick instead.
        Err(rism_engine::mp4mux::MuxError::Malformed) => Ok(None),
        Err(e) => Err(VideoError::Other(e.to_string())),
    }
}

/// Why a quality cannot be finished on this build, in the picker's own words — with the
/// alternatives that DO work, so it is never a dead end.
pub fn unfinishable_error(job: &PostProcess) -> VideoError {
    // Sound only with a real conversion (MP3/Opus/FLAC from another codec) is the one case
    // the engine muxer cannot do: it copies media bytes, it does not encode.
    let conversion = job
        .audio_conversion
        .as_ref()
        .map(|c| c.format.ext())
        .unwrap_or_default();
    if !conversion.is_empty() {
        let media = job.inputs.iter().find(|i| {
            matches!(i.role, PlanStreamRole::Audio | PlanStreamRole::Muxed)
        });
        let have = media
            .map(|i| i.ext.trim_start_matches('.').to_ascii_lowercase())
            .unwrap_or_default();
        if !have.eq_ignore_ascii_case(conversion) {
            return VideoError::Other(format!(
                "This quality plays as .{have}; saving it as .{conversion} needs an audio \
                 conversion this build cannot do. Pick the original .{have} quality instead \
                 (it is the same sound, no re-encoding), or a video quality."
            ));
        }
    }
    VideoError::Other(
        "This quality's picture and sound come as two files in a format this build cannot \
         put together. Pick a quality marked as one finished file (360p and lower usually \
         are), or pick Audio only."
            .into(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn archive_with(links: &str, entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut buf = std::io::Cursor::new(Vec::new());
        {
            let mut z = zip::ZipWriter::new(&mut buf);
            let opts = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated);
            for (name, body) in entries {
                z.start_file(*name, opts).unwrap();
                z.write_all(body).unwrap();
            }
            if !links.is_empty() {
                z.start_file(LINKS_MANIFEST, opts).unwrap();
                z.write_all(links.as_bytes()).unwrap();
            }
        }
        buf.into_inner()
    }

    #[test]
    fn the_data_is_extracted_and_marked_with_the_archive_fingerprint() {
        let tmp = tempfile::tempdir().unwrap();
        let arc = tmp.path().join("librism_pydata.zip.so");
        fs::write(&arc, archive_with("", &[("usr/lib/python3.14/os.py", b"# os\n"), ("usr/etc/tls/cert.pem", b"PEM")])).unwrap();
        assert!(!is_extracted(tmp.path(), 7));
        extract_embedded_data(&arc, tmp.path(), 7).unwrap();
        assert!(is_extracted(tmp.path(), 7), "the marker carries the fingerprint");
        assert!(!is_extracted(tmp.path(), 8), "another build's archive extracts again");
        assert_eq!(fs::read_to_string(tmp.path().join("usr/lib/python3.14/os.py")).unwrap(), "# os\n");
        assert_eq!(fs::read_to_string(tmp.path().join("usr/etc/tls/cert.pem")).unwrap(), "PEM");
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_from_the_manifest_are_recreated_and_executables_keep_their_bit() {
        let tmp = tempfile::tempdir().unwrap();
        let arc = tmp.path().join("a.zip");
        fs::write(&arc, archive_with(
            "usr/lib/libcrypto.so\tlibcrypto.so.4\n",
            &[("usr/lib/libcrypto.so.4", b"REAL"), ("usr/bin/tool", b"#!/x\n")],
        ))
        .unwrap();
        extract_embedded_data(&arc, tmp.path(), 1).unwrap();
        let link = tmp.path().join("usr/lib/libcrypto.so");
        assert!(fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
        assert_eq!(fs::read_to_string(&link).unwrap(), "REAL", "the link resolves to its target");
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(tmp.path().join("usr/bin/tool")).unwrap().permissions().mode();
        assert_ne!(mode & 0o110, 0, "bin/ files are executable");
        // The manifest itself is not written into the tree.
        assert!(!tmp.path().join(LINKS_MANIFEST).exists());
    }

    #[test]
    fn an_entry_cannot_escape_the_directory() {
        let tmp = tempfile::tempdir().unwrap();
        let arc = tmp.path().join("a.zip");
        fs::write(&arc, archive_with("", &[("../evil.txt", b"x"), ("/abs.txt", b"y"), ("ok.txt", b"z")])).unwrap();
        let dest = tmp.path().join("dest");
        extract_embedded_data(&arc, &dest, 1).unwrap();
        assert!(dest.join("ok.txt").is_file());
        // `../` is dropped outright; an absolute path is made relative to `dest` (zip 9's
        // `enclosed_name` strips the leading slash) — either way nothing lands outside `dest`.
        assert!(!tmp.path().join("evil.txt").exists());
        // Whatever zip 9 does with a leading slash (keeps it as a name or drops it), it stays
        // inside `dest`: it must never land beside it.
        assert!(!tmp.path().join("abs.txt").exists());
    }

    #[cfg(target_os = "android")]
    #[test]
    fn the_native_library_dir_is_the_folder_of_the_app_library() {
        // On the device the app's own library is mapped; this test runs on Android only.
        assert!(native_library_dir("librism_app.so").is_some());
    }

    #[test]
    fn a_single_muxed_or_audio_track_finishes_without_ffmpeg_and_separate_tracks_do_not() {
        let one = |role: PlanStreamRole, ext: &str| PostProcess {
            inputs: vec![crate::ffmpeg::PostInput {
                role,
                file_name: format!("in.{ext}"),
                path: None,
                language: None,
                name: None,
                codec: None,
                ext: ext.into(),
            }],
            output_path: PathBuf::from("/out/final.mp4"),
            container: Container::Mp4,
            audio_conversion: None,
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
        assert!(can_finish_without_ffmpeg(&one(PlanStreamRole::Muxed, "mp4")));
        assert!(can_finish_without_ffmpeg(&one(PlanStreamRole::Audio, "m4a")));
        let mut separate = one(PlanStreamRole::Video, "mp4");
        separate.inputs.push(crate::ffmpeg::PostInput {
            role: PlanStreamRole::Audio,
            file_name: "a.m4a".into(),
            path: None,
            language: None,
            name: None,
            codec: None,
            ext: "m4a".into(),
        });
        assert!(!can_finish_without_ffmpeg(&separate), "two tracks need a muxer");
    }

    #[test]
    fn sound_only_is_a_rename_when_the_track_is_already_in_the_target_format_and_an_encode_otherwise() {
        use crate::ffmpeg::AudioConversion;
        use crate::model::AudioFormat;
        let mut job = PostProcess {
            inputs: vec![crate::ffmpeg::PostInput {
                role: PlanStreamRole::Audio,
                file_name: "a.m4a".into(),
                path: Some(PathBuf::from("/tmp/a.m4a")),
                language: None,
                name: None,
                codec: Some("mp4a.40.2".into()),
                ext: "m4a".into(),
            }],
            output_path: PathBuf::from("/out/final.m4a"),
            container: Container::Mp4,
            audio_conversion: Some(AudioConversion { format: AudioFormat::M4a, bitrate_kbps: None, source_codec: Some("mp4a.40.2".into()) }),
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
        assert!(can_finish_without_ffmpeg(&job), "M4A asked from an AAC track: a rename");
        job.audio_conversion = Some(AudioConversion { format: AudioFormat::Mp3, bitrate_kbps: Some(320), source_codec: Some("mp4a.40.2".into()) });
        assert!(!can_finish_without_ffmpeg(&job), "MP3 from an AAC track needs an encoder");
        job.audio_conversion = Some(AudioConversion { format: AudioFormat::Opus, bitrate_kbps: None, source_codec: Some("opus".into()) });
        assert!(!can_finish_without_ffmpeg(&job), "the file is an .m4a whatever its codec says");
    }

    #[test]
    fn an_opus_webm_track_is_saved_as_it_is_under_its_own_file_type() {
        use crate::ffmpeg::AudioConversion;
        use crate::model::AudioFormat;
        // 0.6: a page with only an Opus/WebM track. Asked for Opus (the original), the file is
        // renamed as it is — under `.webm`, what it really is — and no encoder is needed.
        let tmp = tempfile::tempdir().unwrap();
        let a = tmp.path().join("a.webm");
        std::fs::write(&a, b"webm-opus-bytes").unwrap();
        let job = PostProcess {
            inputs: vec![crate::ffmpeg::PostInput {
                role: PlanStreamRole::Audio,
                file_name: "a.webm".into(),
                path: Some(a),
                language: None,
                name: None,
                codec: Some("opus".into()),
                ext: "webm".into(),
            }],
            output_path: tmp.path().join("song.opus"),
            container: Container::Mp4,
            audio_conversion: Some(AudioConversion { format: AudioFormat::Opus, bitrate_kbps: None, source_codec: Some("opus".into()) }),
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
        assert!(can_finish_without_ffmpeg(&job), "an Opus WebM track asked for as Opus: a rename");
        assert_eq!(final_ext_without_ffmpeg(&job), "webm", "named after its real file type");
        let out = finish_without_ffmpeg(&job).unwrap();
        assert_eq!(out.extension().unwrap(), "webm");
        assert_eq!(std::fs::read(&out).unwrap(), b"webm-opus-bytes", "the bytes, untouched");
    }

    #[test]
    fn on_other_systems_the_maps_file_may_not_name_the_library() {
        if cfg!(target_os = "android") {
            return;
        }
        // Not a claim about every host: only that an unknown name yields None, never a panic.
        assert!(native_library_dir("libdefinitely-not-mapped.so").is_none());
    }

    // ---- merge: separate video + audio tracks through the engine's own muxer -------------

    /// A minimal fragmented-MP4 track (one init segment + one `moof`/`mdat` pair with two
    /// samples), the input shape the engine muxer reads. Byte layout follows the fixture
    /// writer in `crates/engine/tests/mp4mux.rs`.
    #[cfg(unix)]
    fn fmp4_track(path: &Path, track_id: u32, fill: u8) -> std::io::Result<()> {
        use std::io::Write as _;
        let mut b = Vec::new();
        let box32 = |b: &mut Vec<u8>, kind: &[u8; 4], body: &[u8]| {
            b.extend_from_slice(&((body.len() as u32 + 8).to_be_bytes()));
            b.extend_from_slice(kind);
            b.extend_from_slice(body);
        };
        // A full box: version 0, flags 0.
        let vf0 = [0u8, 0, 0, 0];

        // The `stsd` sample entry, WITH its own 4-byte size prefix (the parser reads the
        // entry type at stsd payload 12..16, i.e. the prefix's second half — the engine's
        // own fixture writer builds entries the same way).
        let avc1_body: Vec<u8> = {
            let mut e = Vec::new();
            e.extend_from_slice(&[0; 6]);
            e.extend_from_slice(&1u16.to_be_bytes()); // data_reference_index
            e.extend_from_slice(&[0; 16]); // reserved
            e.extend_from_slice(&320u16.to_be_bytes());
            e.extend_from_slice(&240u16.to_be_bytes());
            e.extend_from_slice(&0x0048_0000u32.to_be_bytes());
            e.extend_from_slice(&0x0048_0000u32.to_be_bytes());
            e.extend_from_slice(&0u32.to_be_bytes());
            e.extend_from_slice(&1u16.to_be_bytes()); // frame_count
            e.extend_from_slice(b"Rism");
            e.extend_from_slice(&[0; 28]); // compressor name
            e.extend_from_slice(&0x0018u16.to_be_bytes());
            e.extend_from_slice(&0xffffu16.to_be_bytes()); // depth, -1
            let avcc: Vec<u8> = [
                1u8, 0x4D, 0x40, 0x1F, 0xFF, 0xE1, 0x00, 0x08, 0x67, 0x4D, 0x40, 0x1F, 0xD9,
                0x00, 0xD4,
            ]
            .to_vec();
            let mut avcc_box = (avcc.len() as u32 + 8).to_be_bytes().to_vec();
            avcc_box.extend_from_slice(b"avcC");
            avcc_box.extend_from_slice(&avcc);
            e.extend_from_slice(&avcc_box);
            let mut with_size = ((e.len() as u32 + 8).to_be_bytes()).to_vec();
            with_size.extend_from_slice(b"avc1");
            with_size.extend_from_slice(&e);
            with_size
        };
        let mp4a_body: Vec<u8> = {
            let mut e = Vec::new();
            e.extend_from_slice(&[0; 6]);
            e.extend_from_slice(&1u16.to_be_bytes()); // data_reference_index
            e.extend_from_slice(&[0; 8]); // reserved
            e.extend_from_slice(&2u16.to_be_bytes()); // channels
            e.extend_from_slice(&16u16.to_be_bytes()); // sample size
            e.extend_from_slice(&0u16.to_be_bytes()); // pre_defined
            e.extend_from_slice(&0u16.to_be_bytes()); // reserved
            e.extend_from_slice(&(48000u32 << 16).to_be_bytes()); // sample rate 16.16
            let esds: Vec<u8> = [
                0x03, 0x19, 0x00, 0x00, 0x00, 0x04, 0x11, 0x40, 0x15, 0x00, 0x00, 0x00, 0x01,
                0xF4, 0x00, 0x00, 0x01, 0xF4, 0x00, 0x05, 0x02, 0x12, 0x10, 0x06, 0x01, 0x02,
            ]
            .to_vec();
            let mut esds_box = (esds.len() as u32 + 8).to_be_bytes().to_vec();
            esds_box.extend_from_slice(b"esds");
            esds_box.extend_from_slice(&vf0);
            esds_box.extend_from_slice(&esds);
            e.extend_from_slice(&esds_box);
            let mut with_size = ((e.len() as u32 + 8).to_be_bytes()).to_vec();
            with_size.extend_from_slice(b"mp4a");
            with_size.extend_from_slice(&e);
            with_size
        };
        let entry: &[u8] = if track_id == 1 { &avc1_body } else { &mp4a_body };

        // ftyp
        box32(&mut b, b"ftyp", b"isom\x00\x00\x02\x00isomiso2avc1mp41");
        // moov: mvhd(minimal) + trak(tkhd+mdia(mdhd+hdlr+minf(stsd,stbl)))
        let entry: &[u8] = if track_id == 1 {
            // avcC-carrying avc1 (320x240); the muxer copies the entry as it is.
            b"avc1\x00\x00\x00\x00\x00\x00\x00\x01\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x01\x40\x01\x50\x00\x00\x00\x48\x00\x00\x00\x48\x00\x00\x00\x00\x00\x00\x00\x01avcC\x00\x00\x00\x0b\x01\x4d\x40\x1f"
        } else {
            b"mp4a\x00\x00\x00\x00\x00\x00\x00\x01\x00\x00\x00\x00\x00\x00\x00\x02\x00\x10\x00\x00\x00\x00\x48\x00\x00\x00\x00\x00\x00esds\x00\x00\x00\x0c\x03\x0a\x00\x00\x00\x05\x02\x12\x10"
        };
        let (timescale, handler): (u32, &[u8; 4]) = if track_id == 1 {
            (30000, b"vide")
        } else {
            (48000, b"soun")
        };
        let mut moov = Vec::new();
        // mvhd: version/flags, ctime, mtime, timescale(1000), duration, rate, vol, reserved,
        // matrix, predefined, next_track_id — sized so `mvhd` parses but the muxer reads
        // `trak`s for its tracks.
        let mut mvhd = Vec::new();
        mvhd.push(0); mvhd.extend_from_slice(&[0; 3]);
        mvhd.extend_from_slice(&[0; 8]); // ctime+mtime
        mvhd.extend_from_slice(&1000u32.to_be_bytes());
        mvhd.extend_from_slice(&[0; 4]); // duration
        mvhd.extend_from_slice(&0x0001_0000u32.to_be_bytes());
        mvhd.extend_from_slice(&0x0100u16.to_be_bytes());
        mvhd.extend_from_slice(&[0; 10]);
        mvhd.extend_from_slice(&[
            0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, //
            0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, //
            0, 0, 0, 0, 0, 0, 0, 0, 0x40, 0, 0, 0,
        ]);
        mvhd.extend_from_slice(&[0; 24]);
        mvhd.extend_from_slice(&2u32.to_be_bytes());
        box32(&mut moov, b"mvhd", &mvhd);

        let mut tkhd = Vec::new();
        tkhd.push(0); tkhd.extend_from_slice(&[0, 0, 7]); // flags: enabled|in_movie|in_preview
        tkhd.extend_from_slice(&[0; 8]);
        tkhd.extend_from_slice(&track_id.to_be_bytes());
        tkhd.extend_from_slice(&[0; 4]); // reserved
        tkhd.extend_from_slice(&[0; 8]); // ctime+mtime
        tkhd.extend_from_slice(&[0; 8]); // layer+alt group
        tkhd.extend_from_slice(&[0; 2]); // volume
        tkhd.extend_from_slice(&[0; 2]); // reserved
        tkhd.extend_from_slice(&[
            0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, //
            0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, //
            0, 0, 0, 0, 0, 0, 0, 0, 0x40, 0, 0, 0,
        ]);
        let (w, h) = if track_id == 1 { (320u32, 240u32) } else { (0, 0) };
        tkhd.extend_from_slice(&(w << 16).to_be_bytes());
        tkhd.extend_from_slice(&(h << 16).to_be_bytes());

        let mut mdia = Vec::new();
        let mut mdhd = Vec::new();
        mdhd.push(0); mdhd.extend_from_slice(&[0; 3]);
        mdhd.extend_from_slice(&[0; 8]);
        mdhd.extend_from_slice(&timescale.to_be_bytes());
        mdhd.extend_from_slice(&[0; 4]); // duration
        mdhd.extend_from_slice(b"und");
        mdhd.extend_from_slice(&[0; 2]);
        box32(&mut mdia, b"mdhd", &mdhd);
        let mut hdlr = Vec::new();
        hdlr.extend_from_slice(&[0; 4]);
        hdlr.extend_from_slice(handler);
        hdlr.extend_from_slice(&[0; 12]);
        box32(&mut mdia, b"hdlr", &hdlr);
        let mut minf = Vec::new();
        let mut stbl = Vec::new();
        let mut stsd = Vec::new();
        stsd.push(0); stsd.extend_from_slice(&[0; 3]);
        stsd.extend_from_slice(&1u32.to_be_bytes());
        stsd.extend_from_slice(entry);
        box32(&mut stbl, b"stsd", &stsd);
        // Empty sample tables (fMP4): the samples come from the fragments.
        for kind in [b"stts" as &[u8; 4], b"stsc", b"stco"] {
            let mut t = Vec::new();
            t.push(0); t.extend_from_slice(&[0; 3]);
            t.extend_from_slice(&0u32.to_be_bytes());
            box32(&mut stbl, kind, &t);
        }
        let mut stsz = Vec::new();
        stsz.push(0); stsz.extend_from_slice(&[0; 3]);
        stsz.extend_from_slice(&0u32.to_be_bytes());
        stsz.extend_from_slice(&0u32.to_be_bytes());
        box32(&mut stbl, b"stsz", &stsz);
        box32(&mut minf, b"stbl", &stbl);
        box32(&mut mdia, b"minf", &minf);
        box32(&mut moov, b"trak", &{
            // The parser reads moov → trak → tkhd/mdia; the trak wrapper is required.
            let mut trak = Vec::new();
            box32(&mut trak, b"tkhd", &tkhd);
            box32(&mut trak, b"mdia", &mdia);
            trak
        });
        // mvex/trex: the defaults the fragments may omit (audio omits durations). The
        // payload after the box header is version/flags, track_id, index, duration, size,
        // flags — the parser reads track_id at 4..8, so the version/flags word comes first.
        let mut trex = Vec::new();
        trex.extend_from_slice(&vf0);
        trex.extend_from_slice(&track_id.to_be_bytes());
        trex.extend_from_slice(&1u32.to_be_bytes()); // sample_description_index
        let default_dur: u32 = if track_id == 1 { 3003 } else { 1024 };
        trex.extend_from_slice(&default_dur.to_be_bytes());
        trex.extend_from_slice(&0u32.to_be_bytes());
        trex.extend_from_slice(&0u32.to_be_bytes());
        trex.extend_from_slice(&0u32.to_be_bytes());
        let mut mvex = Vec::new();
        box32(&mut mvex, b"trex", &trex);
        box32(&mut moov, b"mvex", &mvex);
        box32(&mut b, b"moov", &moov);

        // moof/mfad: one fragment with two samples, base-is-moof (what HLS packagers write).
        let (s1, s2) = (48u32, 48u32);
        let mut trun = Vec::new();
        trun.push(1); // version 1
        trun.extend_from_slice(&[0x00, 0x03, 0x01]); // duration+size+data_offset present
        trun.extend_from_slice(&2u32.to_be_bytes());
        trun.extend_from_slice(&0i32.to_be_bytes()); // data_offset placeholder patched below
        for (size, dur) in [(s1, default_dur), (s2, default_dur)] {
            trun.extend_from_slice(&dur.to_be_bytes());
            trun.extend_from_slice(&size.to_be_bytes());
        }
        let mut traf = Vec::new();
        let mut tfhd = Vec::new();
        tfhd.push(0); tfhd.extend_from_slice(&[0x02, 0x00, 0x00]); // default-base-is-moof
        tfhd.extend_from_slice(&track_id.to_be_bytes());
        box32(&mut traf, b"tfhd", &tfhd);
        let mut tfdt = Vec::new();
        tfdt.push(1); tfdt.extend_from_slice(&[0; 3]);
        tfdt.extend_from_slice(&0u64.to_be_bytes());
        box32(&mut traf, b"tfdt", &tfdt);
        box32(&mut traf, b"trun", &trun);
        let mut moof = Vec::new();
        let mut mfhd = Vec::new();
        mfhd.extend_from_slice(&1u32.to_be_bytes());
        box32(&mut moof, b"mfhd", &mfhd);
        box32(&mut moof, b"traf", &traf);
        // moof is written as a top-level box, then mdat: the trun's data_offset points from
        // the moof box start to the mdat payload — the moof payload here, plus the moof box
        // header (8) and the mdat box header (8). The field sits 20 bytes before the moof
        // payload's end: version/flags (4) + count (4) + the field itself (4), then the two
        // per-sample records (4+4 each).
        let data_offset = (moof.len() as u32 + 16) as i32;
        let at = moof.len() - 20;
        moof[at..at + 4].copy_from_slice(&data_offset.to_be_bytes());
        box32(&mut b, b"moof", &moof);
        let mut mdat = Vec::new();
        let body_len = (s1 + s2) as usize;
        mdat.extend_from_slice(&((body_len as u32 + 8).to_be_bytes()));
        mdat.extend_from_slice(b"mdat");
        mdat.extend(std::iter::repeat(fill).take(body_len));
        b.extend_from_slice(&mdat);

        let mut f = std::fs::File::create(path)?;
        f.write_all(&b)?;
        f.flush()
    }

    #[cfg(unix)]
    fn merge_job(dir: &Path, video_ext: &str, audio_ext: &str) -> PostProcess {
        let v = dir.join(format!("v.f137.{video_ext}"));
        let a = dir.join(format!("a.f140.{audio_ext}"));
        fmp4_track(&v, 1, 0xAA).unwrap();
        fmp4_track(&a, 2, 0x55).unwrap();
        PostProcess {
            inputs: vec![
                crate::ffmpeg::PostInput {
                    role: PlanStreamRole::Video,
                    file_name: v.file_name().unwrap().to_string_lossy().into_owned(),
                    path: Some(v),
                    language: None,
                    name: None,
                    codec: None,
                    ext: video_ext.into(),
                },
                crate::ffmpeg::PostInput {
                    role: PlanStreamRole::Audio,
                    file_name: a.file_name().unwrap().to_string_lossy().into_owned(),
                    path: Some(a),
                    language: None,
                    name: None,
                    codec: None,
                    ext: audio_ext.into(),
                },
            ],
            output_path: dir.join("final.mp4"),
            container: Container::Mp4,
            audio_conversion: None,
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
        }
    }

    #[cfg(unix)]
    #[test]
    fn separate_video_and_audio_tracks_merge_into_one_playable_mp4_without_ffmpeg() {
        let tmp = tempfile::tempdir().unwrap();
        let job = merge_job(tmp.path(), "mp4", "m4a");
        assert!(!can_finish_without_ffmpeg(&job), "two tracks need the muxer");
        let out = merge_with_engine_muxer(&job)
            .expect("the merge itself must not error")
            .expect("fMP4 tracks are the muxer's input shape");
        assert_eq!(out, tmp.path().join("final.mp4"));
        let file = std::fs::read(&out).unwrap();
        // One progressive MP4 with both tracks: ftyp+moov at the ends, no fragments left.
        assert!(file.len() > 100);
        assert!(file.windows(4).any(|w| w == b"ftyp"));
        assert!(file.windows(4).filter(|w| w == b"moov").count() >= 1);
        assert!(file.windows(4).filter(|w| w == b"moof").count() == 0, "no fragment remains");
        assert!(file.windows(4).any(|w| w == b"avc1"), "the video entry is carried");
        assert!(file.windows(4).any(|w| w == b"mp4a"), "the audio entry is carried");
        // The inputs are consumed by the merge's caller (delete_inputs), not by the muxer:
        // they exist until the job deletes them, so a retry is possible.
        assert!(tmp.path().join("v.f137.mp4").is_file());
        assert!(tmp.path().join("a.f140.m4a").is_file());
    }

    #[cfg(unix)]
    #[test]
    fn a_merge_output_uses_the_container_and_leaves_no_part_file() {
        let tmp = tempfile::tempdir().unwrap();
        let mut job = merge_job(tmp.path(), "mp4", "m4a");
        job.output_path = tmp.path().join("Movie.mp4");
        let out = merge_with_engine_muxer(&job).unwrap().unwrap();
        assert!(out.is_file());
        assert!(!tmp.path().join("Movie.mp4.part").exists(), "no half file");
        assert_eq!(
            std::fs::metadata(&out).unwrap().len(),
            std::fs::metadata(tmp.path().join("Movie.mp4")).unwrap().len()
        );
    }

    #[test]
    fn non_fmp4_pairs_are_not_merged_and_get_the_human_alternatives() {
        let tmp = tempfile::tempdir().unwrap();
        // Video and audio files exist but are NOT fragmented MP4: the muxer declines (None),
        // and the error names the working qualities instead of a dead end.
        let v = tmp.path().join("v.webm");
        let a = tmp.path().join("a.webm");
        std::fs::write(&v, b"not-an-iso-bmff-file-at-all").unwrap();
        std::fs::write(&a, b"nor-is-this").unwrap();
        let job = PostProcess {
            inputs: vec![
                crate::ffmpeg::PostInput {
                    role: PlanStreamRole::Video,
                    file_name: "v.webm".into(),
                    path: Some(v),
                    language: None,
                    name: None,
                    codec: None,
                    ext: "webm".into(),
                },
                crate::ffmpeg::PostInput {
                    role: PlanStreamRole::Audio,
                    file_name: "a.webm".into(),
                    path: Some(a),
                    language: None,
                    name: None,
                    codec: None,
                    ext: "webm".into(),
                },
            ],
            output_path: tmp.path().join("final.mp4"),
            container: Container::Mp4,
            audio_conversion: None,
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
        assert_eq!(merge_with_engine_muxer(&job).unwrap(), None);
        let msg = unfinishable_error(&job).to_string();
        assert!(msg.contains("one finished file"), "{msg}");
        assert!(msg.contains("Audio only"), "{msg}");
        assert!(!tmp.path().join("final.mp4").exists());
    }

    #[test]
    fn an_unconvertible_audio_ask_names_the_real_alternative() {
        use crate::ffmpeg::AudioConversion;
        use crate::model::AudioFormat;
        let tmp = tempfile::tempdir().unwrap();
        let a = tmp.path().join("a.m4a");
        std::fs::write(&a, b"m4a-bytes").unwrap();
        let job = PostProcess {
            inputs: vec![crate::ffmpeg::PostInput {
                role: PlanStreamRole::Audio,
                file_name: "a.m4a".into(),
                path: Some(a),
                language: None,
                name: None,
                codec: Some("mp4a.40.2".into()),
                ext: "m4a".into(),
            }],
            output_path: tmp.path().join("song.mp3"),
            container: Container::Mp4,
            audio_conversion: Some(AudioConversion {
                format: AudioFormat::Mp3,
                bitrate_kbps: Some(320),
                source_codec: Some("mp4a.40.2".into()),
            }),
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
        assert!(!can_finish_without_ffmpeg(&job));
        let msg = unfinishable_error(&job).to_string();
        assert!(msg.contains(".m4a") && msg.contains(".mp3"), "{msg}");
        assert!(msg.contains("Pick the original"), "{msg}");
    }
}
