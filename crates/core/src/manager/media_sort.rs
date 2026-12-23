//! Where a media download goes, by what the file really is (Rez's rule for the yt-dlp phase):
//!
//! * a video (YouTube, Instagram, a reel, any other video) → **Video**;
//! * a song, or sound only (MP3 / M4A / any audio output) → **Music**;
//! * anything else the engine returns → the app's own category for that file type.
//!
//! The category follows the FINAL FILE's type, never the site's name and never a guess from
//! the address: the same YouTube link, asked for sound only, lands in Music; asked for video,
//! in Video. A playlist's items are each filed by their own type. Nothing is saved outside the
//! categories, and no folder is named after a site, after the engine or after a channel.
//! This is pure and tested; the job applies it once the choice is known.

use crate::categories;
use crate::model::Category;
use std::path::{Path, PathBuf};

/// The built-in category a video goes to.
pub const VIDEO: &str = "video";
/// The built-in category a song or a sound-only output goes to.
pub const MUSIC: &str = "music";

/// What was asked of the engine: a picture, or sound only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaKind {
    /// A video, with or without its own sound track.
    Video,
    /// Sound only: a song, a podcast, a converted audio file.
    Audio,
}

impl MediaKind {
    /// The kind of a quality choice, as the video model names it.
    pub fn of_choice(kind: rism_video::ChoiceKind) -> Self {
        match kind {
            rism_video::ChoiceKind::Video => MediaKind::Video,
            rism_video::ChoiceKind::Audio => MediaKind::Audio,
        }
    }
}

/// The category a media download belongs in.
///
/// * Sound only → **Music**, whatever the file is called or what site it came from.
/// * Video → **Video**, whatever its container.
/// * Anything else the engine returns → classified by its real extension through the app's own
///   [`categories::classify`] (so a custom user category still wins over the built-ins).
pub fn media_category(categories: &[Category], kind: MediaKind, file_name: &str) -> String {
    match kind {
        MediaKind::Audio => MUSIC.into(),
        // A video choice always lands in Video, even when the file name carries no extension.
        MediaKind::Video => {
            let by_ext = categories::classify(categories, file_name);
            if by_ext == VIDEO || categories::extension_of(file_name).is_none() {
                VIDEO.into()
            } else {
                by_ext
            }
        }
    }
}

/// The folder a media file is saved in, through the app's own rule (`categories::save_dir_for`):
/// `<base>/<Category>/`, or the base folder when the user turned category folders off.
pub fn media_save_dir(
    categories: &[Category],
    kind: MediaKind,
    file_name: &str,
    base: &Path,
    use_category_folders: bool,
) -> PathBuf {
    let id = media_category(categories, kind, file_name);
    let category = categories.iter().find(|c| c.id == id);
    categories::save_dir_for(category, base, use_category_folders)
}

/// The extension of the file a quality choice produces: the choice's container for a video;
/// for sound only, the file type the track really is when it is saved as it is (0.6: an `.m4a`
/// for AAC, a `.webm` for an Opus track), else the audio format it is converted to.
pub fn final_ext(choice: &rism_video::Choice) -> String {
    if choice.kind == rism_video::ChoiceKind::Audio && !choice.needs_encode
        && let Some(ext) = choice.source_ext.as_deref().filter(|e| !e.is_empty())
    {
        return ext.to_string();
    }
    choice
        .audio_format
        .map_or_else(|| choice.container.ext().to_string(), |f| f.ext().to_string())
}

/// The clean final file name for one media item: its title (sanitized with the same table
/// yt-dlp's `--windows-filenames` uses, [`rism_video::template::sanitize_component`]), its
/// playlist number when part of one, and the real extension of the final file.
pub fn final_file_name(title: &str, playlist_index: Option<u32>, ext: &str) -> String {
    let clean_ext = ext.trim().trim_start_matches('.');
    let ext = if clean_ext.is_empty() { "mp4" } else { clean_ext };
    let clean = rism_video::template::sanitize_component(title);
    // The sanitizer's fallback for an empty name is `_`; a person sees "Video" instead.
    let clean = if clean.is_empty() || clean == "_" { "Video" } else { clean.as_str() };
    match playlist_index {
        Some(i) => format!("{i:02} - {clean}.{ext}"),
        None => format!("{clean}.{ext}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: &str = "/storage/emulated/0/Download/Rism";

    #[test]
    fn a_video_is_video_whatever_the_site_or_the_container() {
        let c = categories::builtin_categories();
        for name in ["Cat video.mp4", "Reel.webm", "Big Buck Bunny.mkv", "clip.mov", "a.3gp"] {
            assert_eq!(media_category(&c, MediaKind::Video, name), "video", "{name}");
        }
    }

    #[test]
    fn sound_only_is_music_whatever_the_site_or_the_file_name() {
        let c = categories::builtin_categories();
        for name in ["Song.mp3", "Lecture.m4a", "Podcast.opus", "track.flac", "x.webm"] {
            assert_eq!(media_category(&c, MediaKind::Audio, name), "music", "{name}");
        }
    }

    #[test]
    fn the_same_youtube_link_goes_to_two_categories_by_what_was_asked() {
        // Rez's rule: the category follows the final file's type, not the address.
        let c = categories::builtin_categories();
        let video = MediaKind::of_choice(rism_video::ChoiceKind::Video);
        let audio = MediaKind::of_choice(rism_video::ChoiceKind::Audio);
        assert_eq!(media_category(&c, video, "Big Buck Bunny.webm"), "video");
        assert_eq!(media_category(&c, audio, "Big Buck Bunny.m4a"), "music");
    }

    #[test]
    fn a_mixed_playlist_files_each_item_by_its_own_type() {
        let c = categories::builtin_categories();
        let items = [
            ("1", MediaKind::Video, "clip.mp4"),
            ("2", MediaKind::Audio, "song.m4a"),
            ("3", MediaKind::Video, "reel.mp4"),
        ];
        let got: Vec<String> = items.iter().map(|(_, k, f)| media_category(&c, *k, f)).collect();
        assert_eq!(got, ["video", "music", "video"]);
    }

    #[test]
    fn the_save_dir_is_the_category_folder_under_the_base() {
        let c = categories::builtin_categories();
        let base = Path::new(BASE);
        assert_eq!(media_save_dir(&c, MediaKind::Video, "x.mp4", base, true), base.join("Video"));
        assert_eq!(media_save_dir(&c, MediaKind::Audio, "x.mp3", base, true), base.join("Music"));
        // Category folders off: the base folder itself, like every other download.
        assert_eq!(media_save_dir(&c, MediaKind::Video, "x.mp4", base, false), base.to_path_buf());
    }

    #[test]
    fn no_folder_is_named_after_a_site_the_engine_or_a_channel() {
        let c = categories::builtin_categories();
        for (k, f) in [(MediaKind::Video, "a.mp4"), (MediaKind::Audio, "a.mp3")] {
            let name = media_save_dir(&c, k, f, Path::new(BASE), true)
                .file_name()
                .unwrap()
                .to_string_lossy()
                .to_ascii_lowercase();
            for banned in ["youtube", "yt-dlp", "ytdlp", "instagram"] {
                assert!(!name.contains(banned), "{name} contains {banned}");
            }
        }
    }

    #[test]
    fn the_final_extension_is_the_formats_own_not_the_sites() {
        let base = rism_video::Choice {
            id: "x".into(),
            kind: rism_video::ChoiceKind::Audio,
            container: rism_video::Container::Mp4,
            audio_format: Some(rism_video::AudioFormat::M4a),
            ..Default::default()
        };
        assert_eq!(final_ext(&base), "m4a", "an audio choice carries its audio format");
        let video = rism_video::Choice { kind: rism_video::ChoiceKind::Video, audio_format: None, container: rism_video::Container::Webm, ..base.clone() };
        assert_eq!(final_ext(&video), "webm", "a video choice carries its container");
    }

    #[test]
    fn sound_only_saved_as_it_is_is_named_after_the_track_s_real_file_type() {
        // 0.6: an Opus track comes as a WebM file; saved without a conversion it stays a `.webm`
        // (what players open), not the `.opus` the target format's name suggests. A conversion
        // still names its target.
        let opus = rism_video::Choice {
            kind: rism_video::ChoiceKind::Audio,
            container: rism_video::Container::Mp4,
            audio_format: Some(rism_video::AudioFormat::Opus),
            needs_encode: false,
            source_ext: Some("webm".into()),
            ..Default::default()
        };
        assert_eq!(final_ext(&opus), "webm");
        let converted = rism_video::Choice { needs_encode: true, audio_bitrate_kbps: Some(160), ..opus.clone() };
        assert_eq!(final_ext(&converted), "opus", "a conversion is named after its target");
        let aac = rism_video::Choice {
            audio_format: Some(rism_video::AudioFormat::M4a),
            source_ext: Some("m4a".into()),
            ..opus
        };
        assert_eq!(final_ext(&aac), "m4a");
        // An older stored choice without the field: the target's name, as before.
        let old = rism_video::Choice { source_ext: None, ..aac };
        assert_eq!(final_ext(&old), "m4a");
    }

    #[test]
    fn the_final_file_name_is_the_title_with_its_real_extension_and_the_playlist_index() {
        assert_eq!(final_file_name("Big Buck Bunny", Some(2), "mp4"), "02 - Big Buck Bunny.mp4");
        assert_eq!(final_file_name("Song", None, "m4a"), "Song.m4a");
        assert_eq!(final_file_name("", None, "mp4"), "Video.mp4");
        assert_eq!(final_file_name("Why? Because: math", None, "mp4"), "Why？ Because： math.mp4");
        assert_eq!(final_file_name("AC/DC - Live", None, "mp3"), "AC⧸DC - Live.mp3");
    }

    #[test]
    fn a_non_media_output_falls_back_to_the_apps_real_extension() {
        // What the engine returns if it ever hands back an image/archive: the app's own rule.
        let c = categories::builtin_categories();
        assert_eq!(categories::classify(&c, "thumbnail.jpg"), "images");
        assert_eq!(categories::classify(&c, "subtitles.srt"), "other");
    }
}
