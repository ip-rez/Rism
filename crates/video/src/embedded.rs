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
    // track already IS the target format (an AAC track asked for as M4A), finishing is a
    // rename; any other conversion (MP3, Opus, FLAC, WAV from another codec) needs an encoder.
    if let Some(conv) = &job.audio_conversion {
        let same = media
            .iter()
            .any(|i| i.ext.trim_start_matches('.').eq_ignore_ascii_case(conv.format.ext()));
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
        return Err(VideoError::Other(
            "This quality has separate video and audio tracks. Pick a combined quality or Audio only."
                .into(),
        ));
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
    fn on_other_systems_the_maps_file_may_not_name_the_library() {
        if cfg!(target_os = "android") {
            return;
        }
        // Not a claim about every host: only that an unknown name yields None, never a panic.
        assert!(native_library_dir("libdefinitely-not-mapped.so").is_none());
    }
}
