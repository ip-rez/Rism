//! Built-in categories and file-type classification.

use crate::model::Category;
use std::path::{Path, PathBuf};

pub const OTHER: &str = "other";

/// `(id, display name, icon, extensions)` of the built-in categories, in UI order.
const BUILTIN: &[(&str, &str, &str, &[&str])] = &[
    ("apk", "APK", "cat-apk", &["apk", "xapk", "apks"]),
    (
        "video",
        "Video",
        "cat-video",
        &[
            "3gp", "asf", "avi", "flv", "m2ts", "m4v", "mkv", "mov", "mp4", "mpe", "mpeg", "mpg",
            "ogv", "qt", "rm", "rmvb", "ts", "vob", "webm", "wmv",
        ],
    ),
    (
        "music",
        "Music",
        "cat-music",
        &[
            "aac", "aif", "aiff", "alac", "ape", "flac", "m4a", "mid", "mp3", "mpa", "oga", "ogg",
            "opus", "ra", "wav", "wma",
        ],
    ),
    (
        "images",
        "Images",
        "cat-images",
        &[
            "avif", "bmp", "gif", "heic", "ico", "jpeg", "jpg", "png", "psd", "raw", "svg", "tif",
            "tiff", "webp",
        ],
    ),
    (
        "compressed",
        "Compressed",
        "cat-compressed",
        &[
            "7z", "ace", "arj", "bz2", "cab", "gz", "gzip", "img", "iso", "lz", "lzh", "lzma",
            "r00", "r01", "rar", "sit", "sitx", "tar", "tbz", "tgz", "txz", "xz", "z", "zip",
            "zst",
        ],
    ),
    (
        "documents",
        "Documents",
        "cat-documents",
        &[
            "csv", "doc", "docx", "epub", "md", "odp", "ods", "odt", "pdf", "pps", "ppt", "pptx",
            "rtf", "txt", "xls", "xlsx", "xps",
        ],
    ),
    (
        "programs",
        "Programs",
        "cat-programs",
        &[
            "appimage", "bin", "deb", "dmg", "exe", "flatpak", "jar", "msi", "msix", "msu",
            "pkg", "rpm", "run", "snap",
        ],
    ),
    ("other", "Other", "cat-other", &[]),
];

/// A file name whose content is never a web page: programs, archives and disk images, media and
/// binary documents. A small HTML answer for one is an error or check page, not the file.
pub fn is_binary_file_name(name: &str) -> bool {
    const TEXT: &[&str] = &["csv", "md", "rtf", "svg", "txt"];
    let Some(ext) = Path::new(name).extension().and_then(|e| e.to_str()) else {
        return false;
    };
    let ext = ext.to_ascii_lowercase();
    !TEXT.contains(&ext.as_str())
        && BUILTIN
            .iter()
            .any(|(id, _, _, exts)| *id != OTHER && exts.contains(&ext.as_str()))
}

pub fn builtin_categories() -> Vec<Category> {
    BUILTIN
        .iter()
        .enumerate()
        .map(|(i, (id, name, icon, exts))| Category {
            id: (*id).into(),
            name: (*name).into(),
            icon: (*icon).into(),
            extensions: exts.iter().map(|e| e.to_string()).collect(),
            save_dir: None,
            builtin: true,
            position: i as i64,
        })
        .collect()
}

/// Lower-case extension of a file name without the dot (`"Movie.MKV"` → `"mkv"`).
pub fn extension_of(file_name: &str) -> Option<String> {
    Path::new(file_name)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .filter(|e| !e.is_empty())
}

/// Pick the category for a file. Custom categories win over built-ins so users can
/// override (e.g. a "Linux ISOs" category claiming `iso`).
pub fn classify(categories: &[Category], file_name: &str) -> String {
    let Some(ext) = extension_of(file_name) else {
        return OTHER.into();
    };
    let matches = |c: &&Category| c.extensions.iter().any(|e| e.eq_ignore_ascii_case(&ext));
    categories
        .iter()
        .filter(|c| !c.builtin)
        .find(matches)
        .or_else(|| categories.iter().filter(|c| c.builtin).find(matches))
        .map(|c| c.id.clone())
        .unwrap_or_else(|| OTHER.into())
}

/// The category of a download by what it is. A stream (HLS, DASH) is a video whatever its
/// manifest is called: `hls.m3u8` names a playlist, not what the download becomes.
pub fn classify_item(categories: &[Category], kind: &str, file_name: &str) -> String {
    if kind == "hls" || kind == "dash" {
        return "video".into();
    }
    classify(categories, file_name)
}

/// Folder where a category's files are saved. Always resolves against an absolute base
/// directory so subfolders are never created relative to the process working directory.
pub fn save_dir_for(
    category: Option<&Category>,
    default_dir: &Path,
    use_category_folders: bool,
) -> PathBuf {
    let absolute_base = |dir: &Path| -> PathBuf {
        if dir.is_absolute() {
            dir.to_path_buf()
        } else {
            let root = crate::paths::default_download_dir();
            let trimmed = dir
                .components()
                .filter(|c| !matches!(c, std::path::Component::CurDir))
                .collect::<PathBuf>();
            if trimmed.as_os_str().is_empty() {
                root
            } else {
                root.join(trimmed)
            }
        }
    };
    match category {
        Some(c) => match &c.save_dir {
            Some(dir) => absolute_base(dir),
            None if use_category_folders && c.id != OTHER => {
                absolute_base(default_dir).join(&c.name)
            }
            None => absolute_base(default_dir),
        },
        None => absolute_base(default_dir),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classification() {
        let mut cats = builtin_categories();
        assert_eq!(classify(&cats, "app.apk"), "apk");
        assert_eq!(classify(&cats, "bundle.XAPK"), "apk");
        assert_eq!(classify(&cats, "split.apks"), "apk");
        assert_eq!(classify(&cats, "movie.MKV"), "video");
        assert_eq!(classify(&cats, "clip.mp4"), "video");
        assert_eq!(classify(&cats, "clip.webm"), "video");
        assert_eq!(classify(&cats, "clip.mov"), "video");
        assert_eq!(classify(&cats, "track.mp3"), "music");
        assert_eq!(classify(&cats, "lossless.flac"), "music");
        assert_eq!(classify(&cats, "photo.jpg"), "images");
        assert_eq!(classify(&cats, "anim.webp"), "images");
        assert_eq!(classify(&cats, "pic.avif"), "images");
        assert_eq!(classify(&cats, "archive.zip"), "compressed");
        assert_eq!(classify(&cats, "archive.tar.gz"), "compressed");
        assert_eq!(classify(&cats, "setup.exe"), "programs");
        assert_eq!(classify(&cats, "paper.pdf"), "documents");
        assert_eq!(classify(&cats, "book.epub"), "documents");
        assert_eq!(classify(&cats, "README"), "other");
        assert_eq!(classify(&cats, "weird.xyz"), "other");
        cats.push(Category {
            id: "isos".into(),
            name: "ISOs".into(),
            extensions: vec!["iso".into()],
            ..Default::default()
        });
        assert_eq!(classify(&cats, "ubuntu.iso"), "isos");
    }

    #[test]
    fn save_dirs() {
        let cats = builtin_categories();
        let root = Path::new("/dl/Rism");
        assert_eq!(save_dir_for(Some(&cats[0]), root, true), Path::new("/dl/Rism/APK"));
        assert_eq!(save_dir_for(Some(&cats[1]), root, true), Path::new("/dl/Rism/Video"));
        assert_eq!(save_dir_for(cats.last(), root, true), Path::new("/dl/Rism"));
        assert_eq!(save_dir_for(Some(&cats[1]), root, false), Path::new("/dl/Rism"));
    }

    #[test]
    fn relative_default_dir_resolves_to_absolute_base() {
        let cats = builtin_categories();
        let programs = cats.iter().find(|c| c.id == "programs").unwrap();
        let resolved = save_dir_for(Some(programs), Path::new("."), true);
        assert!(resolved.is_absolute(), "expected absolute path, got {}", resolved.display());
        assert_eq!(resolved.file_name().and_then(|n| n.to_str()), Some("Programs"));
    }

    #[test]
    fn a_stream_is_a_video_whatever_its_manifest_is_called() {
        let cats = builtin_categories();
        // Rez's download: `hls.m3u8` was filed under Other.
        assert_eq!(classify_item(&cats, "hls", "hls.m3u8"), "video");
        assert_eq!(classify_item(&cats, "dash", "manifest.mpd"), "video");
        // Anything else is classified by its name, as before.
        assert_eq!(classify_item(&cats, "http", "song.mp3"), "music");
        assert_eq!(classify_item(&cats, "http", "hls.m3u8"), "other");
    }
}
