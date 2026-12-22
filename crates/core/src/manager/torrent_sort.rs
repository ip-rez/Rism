//! What becomes of a finished torrent's files: each one goes to its category's folder, and
//! the subtitles of a video go into the video. A torrent's own folder (`Sintel/`) does not
//! survive: a download manager files films under Video and songs under Music, whatever the
//! torrent was called.

use std::path::{Path, PathBuf};

use crate::categories;
use crate::model::Category;

/// What becomes of a finished torrent's files.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Plan {
    /// Every file that stays a file: its category, where it is, and where it goes.
    pub moves: Vec<(String, PathBuf, PathBuf)>,
    /// Subtitle files to embed into a video (`(video, subtitles, languages)`), before it moves.
    pub embeds: Vec<(PathBuf, Vec<PathBuf>, Vec<String>)>,
    /// What could not be done as asked, in plain words (shown with the completed download).
    pub notes: Vec<String>,
}

impl Plan {
    /// The item's path: its video, if it has one; else its first file.
    pub fn main(&self) -> Option<PathBuf> {
        self.moves
            .iter()
            .find(|(c, _, _)| c == "video")
            .or_else(|| self.moves.first())
            .map(|(_, _, target)| target.clone())
    }
}

/// The file extensions that are subtitles.
pub const SUBTITLE_EXTENSIONS: &[&str] = &["srt", "vtt", "ass", "ssa", "sub", "idx", "smi", "rt", "ttml"];

/// The extensions of videos this build can write subtitles into (MP4 boxes, see the
/// engine's `mp4mux`). Other containers keep their subtitle files beside them.
pub const EMBEDDABLE_VIDEO_EXTENSIONS: &[&str] = &["mp4", "m4v", "mov"];

fn ext(path: &Path) -> String {
    categories::extension_of(&path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())
        .unwrap_or_default()
}

fn is_subtitle(path: &Path) -> bool {
    SUBTITLE_EXTENSIONS.contains(&ext(path).as_str())
}

/// The subtitle files that belong to `video`: beside it, named after it (`Sintel.srt`,
/// `Sintel.en.srt`, `Sintel.fa.vtt`), or in a `Subs`/`Subtitles` folder next to it.
pub fn subtitles_of(video: &Path, files: &[PathBuf]) -> Vec<PathBuf> {
    let dir = video.parent().unwrap_or(Path::new(""));
    let stem = video
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
        .to_lowercase();
    files
        .iter()
        .filter(|f| is_subtitle(f))
        .filter(|f| {
            let same_folder = f.parent() == Some(dir);
            let in_subs_folder = f
                .parent()
                .and_then(|p| p.parent())
                .is_some_and(|grand| grand == dir)
                && f.parent()
                    .and_then(|p| p.file_name())
                    .is_some_and(|n| n.to_string_lossy().to_lowercase().starts_with("sub"));
            if !same_folder && !in_subs_folder {
                return false;
            }
            // A subtitle shared by the whole torrent (`subs/English.srt`) goes with every
            // video; one named for a file goes with that file only.
            let name = f.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default().to_lowercase();
            let named_for_other = files.iter().any(|other| {
                other != video
                    && other != *f
                    && !is_subtitle(other)
                    && name.starts_with(&other.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default().to_lowercase())
            });
            name.starts_with(&stem) || !named_for_other
        })
        .cloned()
        .collect()
}

/// The language a subtitle file names (`Sintel.fa.srt` → `fa`; none → `und`).
pub fn subtitle_language(file: &Path) -> String {
    let stem = file.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    // `Sintel.fa.srt` → the stem is `Sintel.fa`: the last part is the language.
    let tag = stem.rsplit('.').next().unwrap_or("").to_lowercase();
    let is_code = (tag.len() == 2 || tag.len() == 3)
        && tag.chars().all(|c| c.is_ascii_alphabetic() || c == '-');
    if is_code && !SUBTITLE_EXTENSIONS.contains(&tag.as_str()) {
        tag
    } else {
        "und".into()
    }
}

/// Plans where every file of a finished torrent goes. `files` are the ones it downloaded,
/// where the torrent engine wrote them (the torrent's folder, or its one file). The plan is
/// pure: [`apply`] moves the files and embeds the subtitles.
pub fn plan(
    files: &[PathBuf],
    categories: &[Category],
    default_dir: &Path,
    use_category_folders: bool,
) -> Plan {
    let name_of = |p: &Path| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let folder_of = |file: &Path| -> PathBuf {
        let category = categories::classify(categories, &name_of(file));
        categories::save_dir_for(
            categories.iter().find(|c| c.id == category),
            default_dir,
            use_category_folders,
        )
    };
    let videos: Vec<PathBuf> = files
        .iter()
        .filter(|f| !is_subtitle(f) && categories::classify(categories, &name_of(f)) == "video")
        .cloned()
        .collect();
    let mut out = Plan::default();
    // Each video's subtitles: into an MP4, or beside any other container.
    for video in &videos {
        let subs = subtitles_of(video, files);
        if subs.is_empty() {
            continue;
        }
        if EMBEDDABLE_VIDEO_EXTENSIONS.contains(&ext(video).as_str()) {
            let langs = subs.iter().map(|s| subtitle_language(s)).collect();
            out.embeds.push((video.clone(), subs, langs));
        } else {
            out.notes.push(format!(
                "{}: its subtitles stay beside it as files ({} videos can't take them in on this device)",
                name_of(video),
                ext(video)
            ));
        }
    }
    for file in files {
        // A subtitle that goes into a video is no file of its own afterwards.
        if out.embeds.iter().any(|(_, subs, _)| subs.contains(file)) {
            continue;
        }
        let is_sub = is_subtitle(file);
        let category = if is_sub {
            // Beside its video (same folder), else with the other files.
            videos
                .iter()
                .find(|v| subtitles_of(v, files).contains(file))
                .map(|_| "video".to_string())
                .unwrap_or_else(|| "other".into())
        } else {
            categories::classify(categories, &name_of(file))
        };
        let dir = if is_sub && category == "video" {
            videos
                .iter()
                .find(|v| subtitles_of(v, files).contains(file))
                .map(|v| folder_of(v))
                .unwrap_or_else(|| folder_of(file))
        } else {
            folder_of(file)
        };
        let target = dir.join(file.file_name().unwrap_or_default());
        out.moves.push((category, file.clone(), if target.exists() { unique_path(&target) } else { target }));
    }
    out
}

/// `path`, numbered when it exists (`Sintel.mp4` → `Sintel (1).mp4`).
fn unique_path(path: &Path) -> PathBuf {
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let ext = path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    let dir = path.parent().unwrap_or(Path::new(""));
    (1..10_000)
        .map(|n| dir.join(format!("{stem} ({n}){ext}")))
        .find(|p| !p.exists())
        .unwrap_or_else(|| path.to_path_buf())
}

/// Where a finished torrent's files ended up.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    /// The item's path: its video, if it has one; else its first file.
    pub path: Option<PathBuf>,
    /// Every file that is still a file: its category, and where it is now.
    pub files: Vec<(String, PathBuf)>,
    /// What could not be done as asked, in plain words (shown with the completed download).
    pub notes: Vec<String>,
}

/// Moves a file: a rename when it can be one (same disk), else a copy and a delete.
fn move_file(from: &Path, to: &Path) -> std::io::Result<()> {
    if let Some(dir) = to.parent() {
        std::fs::create_dir_all(dir)?;
    }
    match std::fs::rename(from, to) {
        Ok(()) => Ok(()),
        Err(_) => {
            std::fs::copy(from, to)?;
            std::fs::remove_file(from)
        }
    }
}

/// Carries out a [`plan`]: embeds the subtitles (through `embed`, which rewrites the video
/// in place), moves every file to its place, and removes the torrent's now-empty folders.
/// A file that cannot move stays where it is and is reported: nothing of a finished
/// download is ever lost.
pub fn apply(plan: &Plan, embed: &dyn Fn(&Path, &[PathBuf]) -> Result<(), String>) -> Outcome {
    let mut outcome = Outcome::default();
    let mut still_files: Vec<PathBuf> = Vec::new();
    // 1. Subtitles into their videos; ones that fail stay files, beside their video.
    for (video, subs, _) in &plan.embeds {
        match embed(video, subs) {
            // Inside the video now: the files have nothing left to say.
            Ok(()) => {
                for sub in subs {
                    let _ = std::fs::remove_file(sub);
                }
            }
            Err(e) => {
                outcome.notes.push(format!(
                    "{}: its subtitles could not be embedded ({e}) and stay beside it as files",
                    name_of(video)
                ));
                still_files.extend(subs.iter().cloned());
            }
        }
    }
    // 2. Every file to its place.
    for (category, from, to) in &plan.moves {
        match move_file(from, to) {
            Ok(()) => outcome.files.push((category.clone(), to.clone())),
            Err(e) => {
                outcome.notes.push(format!(
                    "{}: could not be moved to {} ({e}); it stays where it was",
                    name_of(from),
                    to.display()
                ));
                outcome.files.push((category.clone(), from.clone()));
            }
        }
    }
    // 3. Subtitles that stayed files: beside their video, which has moved by now.
    for (video, _, _) in &plan.embeds {
        let subs: Vec<PathBuf> = still_files.iter().filter(|s| plan.embeds.iter().any(|(v, ss, _)| v == video && ss.contains(s))).cloned().collect();
        if subs.is_empty() {
            continue;
        }
        let dir = outcome
            .files
            .iter()
            .find(|(_, p)| p.file_name() == video.file_name())
            .and_then(|(_, p)| p.parent().map(Path::to_path_buf))
            .or_else(|| video.parent().map(Path::to_path_buf))
            .unwrap_or_default();
        for sub in subs {
            let mut to = dir.join(sub.file_name().unwrap_or_default());
            if to.exists() {
                to = unique_path(&to);
            }
            match move_file(&sub, &to) {
                Ok(()) => outcome.files.push(("video".into(), to)),
                Err(_) => outcome.files.push(("video".into(), sub)),
            }
        }
    }
    // 4. The torrent's folders, once empty (never a folder with something left in it).
    let roots: Vec<PathBuf> = plan
        .moves
        .iter()
        .map(|(_, from, _)| from.parent().map(Path::to_path_buf).unwrap_or_default())
        .chain(plan.embeds.iter().map(|(v, _, _)| v.parent().map(Path::to_path_buf).unwrap_or_default()))
        .collect();
    for root in roots {
        let _ = std::fs::remove_dir(&root);
    }
    outcome.path = outcome
        .files
        .iter()
        .find(|(c, _)| c == "video")
        .or_else(|| outcome.files.first())
        .map(|(_, p)| p.clone());
    outcome
}

fn name_of(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cats() -> Vec<Category> {
        categories::builtin_categories()
    }

    fn touch(dir: &Path, rel: &str, bytes: &[u8]) -> PathBuf {
        let p = dir.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, bytes).unwrap();
        p
    }

    /// Rez's Sintel: a folder named after the torrent with the film, its audio, posters and
    /// loose `.srt` files. Every file goes to its category; the subtitles into the film.
    #[test]
    fn a_films_files_are_filed_and_its_subtitles_go_into_the_film() {
        let root = tempfile::tempdir().unwrap();
        let dl = root.path().join("Download/Rism");
        let content = dl.join("Other/Sintel");
        let files = vec![
            touch(&content, "Sintel.mp4", b"film"),
            touch(&content, "Sintel.en.srt", b"1"),
            touch(&content, "Sintel.fa.srt", b"2"),
            touch(&content, "poster.jpg", b"img"),
            touch(&content, "README.txt", b"r"),
        ];
        let sorted = plan(&files, &cats(), &dl, true);
        let target = |name: &str| sorted.moves.iter().find(|(_, _, p)| p.file_name().is_some_and(|n| n == name)).map(|(_, _, p)| p.clone());
        assert_eq!(target("Sintel.mp4"), Some(dl.join("Video/Sintel.mp4")), "the film is a Video, not in a Sintel folder");
        assert_eq!(target("poster.jpg"), Some(dl.join("Images/poster.jpg")));
        assert_eq!(target("README.txt"), Some(dl.join("Documents/README.txt")));
        assert_eq!(sorted.main(), Some(dl.join("Video/Sintel.mp4")));
        // The subtitles are not files of their own any more: they go into the film.
        assert!(target("Sintel.en.srt").is_none(), "{:?}", sorted.moves);
        assert!(target("Sintel.fa.srt").is_none());
        assert_eq!(sorted.embeds.len(), 1, "both subtitles go into the film");
        assert_eq!(sorted.embeds[0].1.len(), 2);
        assert_eq!(sorted.embeds[0].2, vec!["en".to_string(), "fa".to_string()], "languages read from the names");
        assert!(sorted.notes.is_empty(), "{:?}", sorted.notes);
    }

    /// A torrent of songs is Music, an album's cover an Image, and no folder survives.
    #[test]
    fn a_music_torrent_goes_to_music() {
        let root = tempfile::tempdir().unwrap();
        let dl = root.path().join("Download/Rism");
        let content = dl.join("Other/Some Album");
        let files = vec![
            touch(&content, "01 - Track One.mp3", b"a"),
            touch(&content, "02 - Track Two.flac", b"b"),
            touch(&content, "cover.jpg", b"c"),
        ];
        let sorted = plan(&files, &cats(), &dl, true);
        let dirs = sorted.moves.iter().map(|(_, _, p)| p.parent().unwrap().to_path_buf()).collect::<Vec<_>>();
        assert!(dirs.iter().filter(|d| d.ends_with("Music")).count() == 2, "{:?}", sorted.moves);
        assert!(dirs.contains(&dl.join("Images")));
        assert!(!dirs.iter().any(|d| d.ends_with("Some Album")));
        assert_eq!(sorted.main(), Some(dl.join("Music/01 - Track One.mp3")));
    }

    /// A single-file torrent (one song) is filed too: no "Other", no torrent folder.
    #[test]
    fn a_single_song_is_music() {
        let root = tempfile::tempdir().unwrap();
        let dl = root.path().join("Download/Rism");
        let f = touch(&dl, "Other/Song.mp3", b"a");
        let sorted = plan(&[f.clone()], &cats(), &dl, true);
        assert_eq!(sorted.main(), Some(dl.join("Music/Song.mp3")));
    }

    /// An MKV cannot take new tracks from this build: its subtitles stay beside it, in Video,
    /// and the download says so.
    #[test]
    fn an_mkv_keeps_its_subtitles_beside_it_and_says_so() {
        let root = tempfile::tempdir().unwrap();
        let dl = root.path().join("Download/Rism");
        let content = dl.join("Other/Big Buck Bunny");
        let files = vec![
            touch(&content, "bbb.mkv", b"v"),
            touch(&content, "Subs/bbb.en.srt", b"s"),
        ];
        let sorted = plan(&files, &cats(), &dl, true);
        assert!(sorted.moves.iter().any(|(_, _, p)| p == &dl.join("Video/bbb.mkv")));
        assert!(sorted.moves.iter().any(|(_, _, p)| p == &dl.join("Video/bbb.en.srt")), "{:?}", sorted.moves);
        assert_eq!(sorted.notes.len(), 1);
        assert!(sorted.notes[0].contains("stay beside it as files"), "{}", sorted.notes[0]);
    }

    #[test]
    fn subtitle_languages_and_pairing() {
        assert_eq!(subtitle_language(Path::new("/x/Sintel.fa.srt")), "fa");
        assert_eq!(subtitle_language(Path::new("/x/Sintel.en.srt")), "en");
        assert_eq!(subtitle_language(Path::new("/x/Sintel.srt")), "und");
        assert_eq!(subtitle_language(Path::new("/x/Subs/English.srt")), "und");
        let files = vec![
            PathBuf::from("/t/A.mp4"),
            PathBuf::from("/t/B.mp4"),
            PathBuf::from("/t/A.en.srt"),
            PathBuf::from("/t/B.de.srt"),
        ];
        assert_eq!(subtitles_of(Path::new("/t/A.mp4"), &files), vec![PathBuf::from("/t/A.en.srt")]);
        assert_eq!(subtitles_of(Path::new("/t/B.mp4"), &files), vec![PathBuf::from("/t/B.de.srt")]);
    }

    /// Carrying out the plan: the files really move, the film's subtitles are handed to
    /// `embed`, the Sintel folder is gone, and nothing is left behind.
    #[test]
    fn apply_moves_every_file_and_removes_the_empty_torrent_folder() {
        let root = tempfile::tempdir().unwrap();
        let dl = root.path().join("Download/Rism");
        let content = dl.join("Other/Sintel");
        let files = vec![
            touch(&content, "Sintel.mp4", b"film"),
            touch(&content, "Sintel.en.srt", b"1"),
            touch(&content, "poster.jpg", b"img"),
        ];
        let plan = plan(&files, &cats(), &dl, true);
        let embedded = std::cell::RefCell::new(Vec::new());
        let outcome = apply(&plan, &|video, subs| {
            embedded.borrow_mut().push((video.to_path_buf(), subs.to_vec()));
            Ok(())
        });
        assert_eq!(embedded.borrow().len(), 1);
        assert_eq!(embedded.borrow()[0].1, vec![content.join("Sintel.en.srt")]);
        assert!(dl.join("Video/Sintel.mp4").is_file());
        assert!(dl.join("Images/poster.jpg").is_file());
        assert!(!content.join("Sintel.mp4").exists(), "moved, not copied");
        assert!(!content.exists(), "the Sintel folder is gone: {}", content.display());
        assert_eq!(outcome.path, Some(dl.join("Video/Sintel.mp4")));
        assert_eq!(outcome.files.len(), 2, "the subtitle is inside the film now");
        assert!(outcome.notes.is_empty(), "{:?}", outcome.notes);
    }

    /// When embedding fails, the subtitles are still files, beside their video, and the
    /// download says so.
    #[test]
    fn a_failed_embedding_keeps_the_subtitles_beside_the_video() {
        let root = tempfile::tempdir().unwrap();
        let dl = root.path().join("Download/Rism");
        let content = dl.join("Other/Sintel");
        let files = vec![
            touch(&content, "Sintel.mp4", b"film"),
            touch(&content, "Sintel.en.srt", b"1"),
        ];
        let plan = plan(&files, &cats(), &dl, true);
        let outcome = apply(&plan, &|_, _| Err("malformed video".into()));
        assert!(dl.join("Video/Sintel.mp4").is_file());
        assert!(dl.join("Video/Sintel.en.srt").is_file(), "{:?}", outcome.files);
        assert_eq!(outcome.notes.len(), 1);
        assert!(outcome.notes[0].contains("malformed video"));
    }
}
