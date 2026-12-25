//! `invoke` commands exposed to the mobile UI. Thin wrappers over `rism_core::manager::Core`,
//! mirroring `crate::desktop::commands` so the React UI can use the same `api` layer
//! unchanged; desktop-only commands keep the same names and answer with the same shapes
//! but report their feature as unavailable (desktop-only capability).

use crate::mobile::APP_RUN_ID;
use rism_core::events::{BatchInfo, CaptureInfo, VideoCapture};
use rism_core::grabber::GrabberConfig;
use rism_core::manager::{
    BatchDecision, Bootstrap, CaptureDecision, Core, ItemDetails, ItemPatch, NewItem, StartMode,
    VideoDecision,
};
use rism_core::model::{self, *};
use rism_core::settings::Settings;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use tauri::{AppHandle, Manager, State};
use tauri_plugin_opener::OpenerExt;

pub(crate) type CmdResult<T> = Result<T, String>;

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

// ----- startup -------------------------------------------------------------------------------

/// Fallback private files dir when Tauri's path resolver yields a non-absolute path.
pub(crate) fn android_files_dir() -> PathBuf {
    let fallback = rism_core::paths::default_download_dir();
    if fallback.is_absolute() {
        return fallback;
    }
    std::env::temp_dir().join("RismData")
}

/// Validates that `dir` is an absolute writable directory, returning a user-facing message on failure.
fn validate_writable_dir(dir: &std::path::Path) -> Result<PathBuf, String> {
    if dir.as_os_str().is_empty() || !dir.is_absolute() {
        return Err("Download folder must be an absolute path.".into());
    }
    if std::fs::create_dir_all(dir).is_ok() {
        return Ok(dir.to_path_buf());
    }
    // Android 11+ scoped storage: /storage/emulated/0/Download may not be mkdir-able directly until
    // All Files Access is granted; the engine then stages in app storage and publishes via MediaStore.
    #[cfg(target_os = "android")]
    {
        let norm = dir.to_string_lossy().trim_end_matches(['/', '\\']).to_string();
        if norm.ends_with("/Download/Rism") || norm.contains("/Download/Rism/") {
            return Ok(dir.to_path_buf());
        }
    }
    Err("Could not access this download folder. Allow storage access, or keep Download/Rism.".into())
}

/// Resolves a guaranteed-writable absolute default download directory on Android and creates it.
pub(crate) fn ensure_writable_download_dir(app: &AppHandle) -> PathBuf {
    #[cfg(target_os = "android")]
    {
        let _ = app;
        let resolved = android_jni::resolve_default_download_dir();
        let p = PathBuf::from(&resolved);
        if p.is_absolute() && p.to_string_lossy().contains("/Download/Rism") {
            let _ = std::fs::create_dir_all(&p);
            p
        } else {
            PathBuf::from("/storage/emulated/0/Download/Rism")
        }
    }
    #[cfg(not(target_os = "android"))]
    {
        let fallback = app
            .path()
            .download_dir()
            .ok()
            .filter(|p| p.is_absolute())
            .or_else(|| app.path().app_data_dir().ok().map(|d| d.join("Downloads")))
            .filter(|p| p.is_absolute())
            .unwrap_or_else(|| std::env::temp_dir().join("Rism"));
        let _ = std::fs::create_dir_all(&fallback);
        fallback
    }
}

/// `true` when `dir` is writable on disk right now (direct file access, not MediaStore-only).
pub(crate) fn is_download_dir_directly_writable(dir: &std::path::Path) -> bool {
    #[cfg(target_os = "android")]
    {
        if dir.as_os_str().is_empty() || !dir.is_absolute() {
            return false;
        }
        let norm = dir.to_string_lossy().trim_end_matches(['/', '\\']).to_string();
        if norm.ends_with("/Download/Rism") || norm.contains("/Download/Rism/") {
            return android_jni::is_direct_download_writable();
        }
    }
    std::fs::create_dir_all(dir).is_ok()
}

/// Kotlin `getFilesDir()` on Android (the crash log lives in its `logs/`); `None` elsewhere.
#[cfg(target_os = "android")]
pub(crate) fn android_files_dir_jni() -> Option<String> {
    android_jni::files_dir().filter(|s| !s.is_empty())
}

#[cfg(not(target_os = "android"))]
pub(crate) fn android_files_dir_jni() -> Option<String> {
    None
}

/// Single canonical download root: /storage/emulated/0/Download/Rism. Migrates older relative,
/// Documents/Rism, or split app-external paths, and pre-creates category subfolders when writable.
fn ensure_core_download_dir(core: &Core) {
    let current = core.settings().downloads.default_dir;
    let current_str = current.to_string_lossy();
    let norm = current_str.trim_end_matches(['/', '\\']);
    let stale = norm.ends_with("/Documents/Rism")
        || norm.ends_with("/Documents/Rism")
        || norm.ends_with("/Download/Rism")
        || norm.ends_with("/files/Download")
        || norm.ends_with("/files/Downloads")
        || norm.ends_with("/files/Rism");
    let needs_fix = !current.is_absolute() || stale;
    if needs_fix {
        let fallback = android_default_dir();
        if fallback.is_absolute() {
            let _ = std::fs::create_dir_all(&fallback);
            unsafe {
                std::env::set_var(
                    rism_core::paths::DOWNLOAD_DIR_ENV,
                    fallback.to_string_lossy().as_ref(),
                );
            }
            if fallback != current {
                let _ = core.update_settings(&serde_json::json!({
                    "downloads": { "defaultDir": fallback.to_string_lossy() }
                }));
            }
        }
    }
    let base = core.settings().downloads.default_dir;
    if is_download_dir_directly_writable(&base) {
        for cat in &core.bootstrap().categories {
            if cat.id != "other" {
                let _ = std::fs::create_dir_all(base.join(&cat.name));
            }
        }
    }
}

fn android_default_dir() -> PathBuf {
    #[cfg(target_os = "android")]
    {
        let p = PathBuf::from(android_jni::resolve_default_download_dir());
        if p.is_absolute() {
            return p;
        }
        return PathBuf::from("/storage/emulated/0/Download/Rism");
    }
    rism_core::paths::default_download_dir()
}

#[tauri::command]
pub async fn bootstrap(app: AppHandle, core: State<'_, Core>) -> CmdResult<Bootstrap> {
    ensure_core_download_dir(&core);
    let _ = &app;
    Ok(core.bootstrap())
}

#[tauri::command]
pub async fn update_settings(
    app: AppHandle,
    core: State<'_, Core>,
    patch: serde_json::Value,
) -> CmdResult<Settings> {
    if let Some(dir_str) = patch
        .get("downloads")
        .and_then(|d| d.get("defaultDir"))
        .and_then(|v| v.as_str())
    {
        let validated = validate_writable_dir(std::path::Path::new(dir_str))?;
        unsafe {
            std::env::set_var(
                rism_core::paths::DOWNLOAD_DIR_ENV,
                validated.to_string_lossy().as_ref(),
            );
        }
    }
    let settings = core.update_settings(&patch).map_err(err)?;
    apply_appearance(&app, &settings);
    Ok(settings)
}

#[tauri::command]
pub async fn toggle_speed_limiter(core: State<'_, Core>) -> CmdResult<bool> {
    core.toggle_speed_limiter().map_err(err)
}

/// The desktop shell answers with whether the OS draws a material behind the window; it
/// doesn't on Android, and the UI keeps its plain background.
#[tauri::command]
pub fn native_material() -> bool {
    false
}

// ----- adding downloads ----------------------------------------------------------------------

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddUrlArgs {
    url: String,
    referer: Option<String>,
    username: Option<String>,
    password: Option<String>,
    file_name: Option<String>,
}

#[tauri::command]
pub async fn add_url(core: State<'_, Core>, args: AddUrlArgs) -> CmdResult<CaptureInfo> {
    ensure_core_download_dir(&core);
    let url = args.url.trim().to_string();
    if url.is_empty() {
        return Err("Enter an address".into());
    }
    if !(url.contains("://") || url.starts_with("magnet:")) {
        return Err("The address must start with http://, https://, ftp:// or magnet:".into());
    }
    let n = NewItem {
        url,
        referer: args.referer,
        username: args.username.filter(|u| !u.is_empty()),
        password: args.password,
        file_name: args.file_name.filter(|f| !f.is_empty()),
        ..Default::default()
    };
    Ok(core.capture(n, rism_core::events::CaptureSource::Manual))
}

#[tauri::command]
pub async fn get_capture(core: State<'_, Core>, id: String) -> CmdResult<Option<CaptureInfo>> {
    Ok(core.pending_capture(&id))
}

#[tauri::command]
pub async fn confirm_capture(
    core: State<'_, Core>,
    decision: CaptureDecision,
) -> CmdResult<DownloadItem> {
    ensure_core_download_dir(&core);
    let mut decision = decision;
    if let Some(dir) = &decision.save_dir {
        let norm = dir.to_string_lossy().trim_end_matches(['/', '\\']).to_string();
        let stale_suffix = ["/Documents/Rism", "/Documents/Rism", "/Download/Rism", "/files/Rism", "/files/Download"]
            .into_iter()
            .find(|s| norm.ends_with(s));
        if let Some(suffix) = stale_suffix {
            if let Some(prefix) = norm.strip_suffix(suffix) {
                decision.save_dir = Some(PathBuf::from(format!("{prefix}/Download/Rism")));
            }
        } else if norm.contains("/Android/data/") {
            decision.save_dir = Some(PathBuf::from("/storage/emulated/0/Download/Rism"));
        }
    }
    core.confirm_capture(decision).map_err(err)
}

#[tauri::command]
pub async fn cancel_capture(core: State<'_, Core>, id: String) -> CmdResult<()> {
    core.cancel_capture(&id);
    Ok(())
}

#[tauri::command]
pub async fn reprobe_capture(
    core: State<'_, Core>,
    id: String,
    username: Option<String>,
    password: Option<String>,
) -> CmdResult<()> {
    core.reprobe_capture(&id, username, password);
    Ok(())
}

// ----- "What's inside" a ZIP in the Download File window -------------------------------------

#[tauri::command]
pub async fn zip_contents(
    core: State<'_, Core>,
    id: String,
) -> CmdResult<Vec<rism_core::manager::ZipFile>> {
    core.zip_contents(&id).await.map_err(err)
}

#[tauri::command]
pub async fn extract_zip_file(
    core: State<'_, Core>,
    id: String,
    index: u32,
    dir: PathBuf,
) -> CmdResult<PathBuf> {
    core.extract_zip_file(&id, index, &dir).await.map_err(err)
}

#[tauri::command]
pub async fn cancel_zip_file(core: State<'_, Core>, id: String, index: u32) -> CmdResult<()> {
    core.cancel_zip_file(&id, index);
    Ok(())
}

// ----- batch ---------------------------------------------------------------------------------

#[tauri::command]
pub async fn batch_from_pattern(core: State<'_, Core>, pattern: String) -> CmdResult<BatchInfo> {
    core.batch_from_pattern(&pattern).map_err(err)
}

#[tauri::command]
pub async fn batch_from_text(core: State<'_, Core>, text: String) -> CmdResult<BatchInfo> {
    let entries: Vec<rism_core::events::BatchEntry> = text
        .split_whitespace()
        .filter(|t| t.contains("://") || t.starts_with("magnet:"))
        .map(|u| rism_core::events::BatchEntry {
            url: u.to_string(),
            ..Default::default()
        })
        .collect();
    if entries.is_empty() {
        return Err("No addresses found".into());
    }
    Ok(core.open_batch("Links from text".into(), None, entries))
}

#[tauri::command]
pub async fn get_batch(core: State<'_, Core>, id: String) -> CmdResult<Option<BatchInfo>> {
    Ok(core.pending_batch(&id))
}

#[tauri::command]
pub async fn confirm_batch(core: State<'_, Core>, decision: BatchDecision) -> CmdResult<usize> {
    core.confirm_batch(decision).map(|v| v.len()).map_err(err)
}

#[tauri::command]
pub async fn cancel_batch(core: State<'_, Core>, id: String) -> CmdResult<()> {
    core.cancel_batch(&id);
    Ok(())
}

// ----- video (yt-dlp flows are desktop-only, A2; the shell keeps the API surface) -------------

#[tauri::command]
pub async fn get_video(core: State<'_, Core>, id: String) -> CmdResult<Option<VideoCapture>> {
    Ok(core.pending_video(&id))
}

#[tauri::command]
pub async fn open_video_url(core: State<'_, Core>, url: String) -> CmdResult<VideoCapture> {
    Ok(core.open_video(url, None, Vec::new(), None))
}

#[tauri::command]
pub async fn probe_video(core: State<'_, Core>, url: String) -> CmdResult<serde_json::Value> {
    core.probe_video_for_window(&url)
        .await
        .map_err(|e| format!("{e:#}"))
}

/// Stops reading a page the resolver is still reading (the user backed out of the sheet).
#[tauri::command]
pub async fn cancel_page_read(core: State<'_, Core>, url: String) -> CmdResult<()> {
    core.cancel_page_read(&url);
    Ok(())
}

#[tauri::command]
pub async fn confirm_video(
    core: State<'_, Core>,
    decision: VideoDecision,
) -> CmdResult<Vec<rism_core::model::DownloadItem>> {
    // 1.0: the items the core started, with their real ids. The sheet used to get a count
    // and guess which items were its own (the newest with the same page link) — with a
    // second download of the same link it followed the OLD one: a "Saved" sheet for the
    // previous file, or a sheet stuck at 0 %.
    core.confirm_video(decision).map_err(err)
}

#[tauri::command]
pub async fn video_file_exists(
    core: State<'_, Core>,
    save_dir: Option<PathBuf>,
    file_name: String,
    audio: bool,
) -> CmdResult<bool> {
    Ok(core.video_file_exists(save_dir, &file_name, audio))
}

#[tauri::command]
pub async fn cancel_video(core: State<'_, Core>, id: String) -> CmdResult<()> {
    core.cancel_video(&id);
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamArgs {
    stream: rism_core::events::SniffedStream,
    page_url: Option<String>,
    title: Option<String>,
}

#[tauri::command]
pub async fn add_stream(core: State<'_, Core>, args: StreamArgs) -> CmdResult<DownloadItem> {
    core.add_stream(args.stream, args.page_url, args.title, StartMode::Now)
        .map_err(err)
}

/// The qualities an HLS/DASH manifest declares, for the Add sheet's picker. One small text
/// fetch through the engine's own manifest probe; nothing is downloaded.
#[tauri::command]
pub async fn list_stream_variants(
    core: State<'_, Core>,
    url: String,
    kind: Option<String>,
) -> CmdResult<Vec<rism_engine::VariantInfo>> {
    let kind = match kind.as_deref() {
        Some("hls") => rism_engine::MediaKind::Hls,
        Some("dash") => rism_engine::MediaKind::Dash,
        _ => rism_engine::MediaKind::Auto,
    };
    core.stream_variants(&url, kind)
        .await
        .map_err(|e| format!("{e:#}"))
}

// ----- torrents (roadmap 3/3; same shapes as the desktop shell so the shared api layer is reused) --

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TorrentFiles {
    meta: rism_torrent::TorrentMeta,
    selected: Vec<usize>,
}

#[tauri::command]
pub async fn inspect_torrent(
    core: State<'_, Core>,
    source: rism_torrent::TorrentSource,
) -> CmdResult<rism_torrent::TorrentMeta> {
    core.inspect_torrent(source)
        .await
        .map_err(|e| format!("{e:#}"))
}

#[tauri::command]
pub async fn torrent_files(core: State<'_, Core>, id: String) -> CmdResult<TorrentFiles> {
    let (meta, selected) = core
        .torrent_files(&id)
        .await
        .map_err(|e| format!("{e:#}"))?;
    Ok(TorrentFiles { meta, selected })
}

#[tauri::command]
pub async fn set_torrent_files(
    core: State<'_, Core>,
    id: String,
    files: Vec<usize>,
) -> CmdResult<()> {
    core.set_torrent_files(&id, files)
        .await
        .map_err(|e| format!("{e:#}"))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddTorrentArgs {
    source: rism_torrent::TorrentSource,
    name: String,
    size: Option<u64>,
    only_files: Option<Vec<usize>>,
    save_dir: Option<PathBuf>,
    category: Option<String>,
    mode: Option<StartMode>,
}

#[tauri::command]
pub async fn add_torrent(core: State<'_, Core>, args: AddTorrentArgs) -> CmdResult<DownloadItem> {
    core.add_torrent(
        args.source,
        args.name,
        args.size,
        args.only_files,
        args.save_dir,
        args.category,
        args.mode.unwrap_or_default(),
    )
    .map_err(err)
}

/// A `.torrent` handed to Rism by another app arrives as a `content://` URI (never a readable
/// path under scoped storage), so Kotlin reads the bytes and hands them over base64-encoded.
/// A plain path that does exist is read directly.
#[tauri::command]
pub async fn read_torrent_file(path: String) -> CmdResult<rism_torrent::TorrentSource> {
    let bytes = match path.as_str() {
        p if p.starts_with("content://") => {
            #[cfg(target_os = "android")]
            {
                tauri::async_runtime::spawn_blocking(move || {
                    android_jni::read_torrent_bytes(&path)
                })
                .await
                .map_err(|e| e.to_string())?
                .ok_or_else(|| "Could not read the torrent file".to_string())?
            }
            #[cfg(not(target_os = "android"))]
            {
                let _ = p;
                return Err("content:// URIs are only readable on Android".into());
            }
        }
        p => tokio::fs::read(p).await.map_err(err)?,
    };
    Ok(rism_torrent::TorrentSource::File(bytes))
}

// ----- list & items --------------------------------------------------------------------------

#[tauri::command]
pub async fn set_pinned(core: State<'_, Core>, ids: Vec<String>, pinned: bool) -> CmdResult<()> {
    core.set_pinned(&ids, pinned);
    Ok(())
}

#[tauri::command]
pub async fn statistics(core: State<'_, Core>) -> CmdResult<rism_core::stats::Statistics> {
    core.statistics().map_err(err)
}

#[tauri::command]
pub async fn clear_statistics(core: State<'_, Core>) -> CmdResult<()> {
    core.clear_statistics().map_err(err)
}

#[tauri::command]
pub async fn missing_files(core: State<'_, Core>) -> CmdResult<Vec<String>> {
    let core = core.inner().clone();
    tauri::async_runtime::spawn_blocking(move || core.missing_files())
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn remove_old_finished(core: State<'_, Core>) -> CmdResult<usize> {
    Ok(core.remove_old_finished().await)
}

#[tauri::command]
pub async fn remove_deleted_files(core: State<'_, Core>) -> CmdResult<usize> {
    Ok(core.remove_deleted_files().await)
}

#[tauri::command]
pub async fn start_items(core: State<'_, Core>, ids: Vec<String>) -> CmdResult<()> {
    core.start_items(&ids);
    Ok(())
}

#[tauri::command]
pub async fn pause_items(core: State<'_, Core>, ids: Vec<String>) -> CmdResult<()> {
    core.pause_items(&ids);
    Ok(())
}

#[tauri::command]
pub async fn pause_all(core: State<'_, Core>) -> CmdResult<()> {
    core.pause_all();
    Ok(())
}

#[tauri::command]
pub async fn resume_all(core: State<'_, Core>) -> CmdResult<()> {
    core.resume_all();
    Ok(())
}

#[tauri::command]
pub async fn delete_items(
    core: State<'_, Core>,
    ids: Vec<String>,
    delete_files: bool,
    permanent: bool,
) -> CmdResult<()> {
    core.delete_items(&ids, delete_files, permanent)
        .await
        .map_err(err)
}

#[tauri::command]
pub async fn restore_items(core: State<'_, Core>, ids: Vec<String>) -> CmdResult<()> {
    core.restore_items(&ids);
    Ok(())
}

#[tauri::command]
pub async fn empty_trash(core: State<'_, Core>) -> CmdResult<()> {
    core.empty_trash().await.map_err(err)
}

#[tauri::command]
pub async fn remove_completed(core: State<'_, Core>) -> CmdResult<()> {
    core.remove_completed().await.map_err(err)
}

#[tauri::command]
pub async fn redownload(core: State<'_, Core>, id: String) -> CmdResult<()> {
    core.redownload(&id).map_err(err)
}

#[tauri::command]
pub async fn update_item(
    core: State<'_, Core>,
    id: String,
    patch: ItemPatch,
) -> CmdResult<DownloadItem> {
    core.update_item(&id, patch).map_err(err)
}

#[tauri::command]
pub async fn item_details(core: State<'_, Core>, id: String) -> CmdResult<Option<ItemDetails>> {
    Ok(core.item_details(&id))
}

/// Opens a completed file with a FileProvider `content://` URI and the right MIME type through
/// the app's own JNI bridge (tauri-plugin-opener cannot deserialize a string on Android).
#[tauri::command]
pub async fn open_item(core: State<'_, Core>, id: String) -> CmdResult<()> {
    let item = core.item(&id).ok_or("unknown item")?;
    open_path_native(&item.path()).await
}

#[tauri::command]
pub async fn reveal_item(core: State<'_, Core>, id: String) -> CmdResult<()> {
    let item = core.item(&id).ok_or("unknown item")?;
    std::fs::create_dir_all(&item.save_dir).ok();
    open_folder_native(&item.save_dir).await
}

#[tauri::command]
pub async fn extract_item(core: State<'_, Core>, id: String) -> CmdResult<()> {
    let item = core.item(&id).ok_or("unknown item")?;
    if item.status != Status::Completed
        || !item
            .path()
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("zip"))
    {
        return Err("not a finished ZIP".into());
    }
    let path = item.path();
    let dir = tokio::task::spawn_blocking(move || rism_core::unzip::extract_zip(&path))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| format!("{e:#}"))?;
    open_folder_native(&dir).await
}

#[tauri::command]
pub async fn open_path(path: PathBuf) -> CmdResult<()> {
    if !path.exists() {
        std::fs::create_dir_all(&path).map_err(err)?;
    }
    if path.is_dir() {
        open_folder_native(&path).await
    } else {
        open_path_native(&path).await
    }
}

// ----- queues & categories -------------------------------------------------------------------

#[tauri::command]
pub async fn assign_to_queue(
    core: State<'_, Core>,
    ids: Vec<String>,
    queue_id: Option<String>,
) -> CmdResult<()> {
    core.assign_to_queue(&ids, queue_id);
    Ok(())
}

#[tauri::command]
pub async fn move_to_folder(
    core: State<'_, Core>,
    ids: Vec<String>,
    dir: String,
) -> CmdResult<(usize, usize)> {
    let core = core.inner().clone();
    tokio::task::spawn_blocking(move || core.move_to_folder(&ids, std::path::Path::new(&dir)))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn move_in_queue(core: State<'_, Core>, ids: Vec<String>, delta: i64) -> CmdResult<()> {
    core.move_in_queue(&ids, delta);
    Ok(())
}

#[tauri::command]
pub async fn upsert_queue(core: State<'_, Core>, queue: Queue) -> CmdResult<Vec<Queue>> {
    let r = core.upsert_queue(queue).map_err(err);
    core.arm_wake_timers();
    r
}

#[tauri::command]
pub async fn delete_queue(core: State<'_, Core>, id: String) -> CmdResult<Vec<Queue>> {
    core.delete_queue(&id).map_err(err)
}

#[tauri::command]
pub async fn start_queue(core: State<'_, Core>, id: String) -> CmdResult<()> {
    core.start_queue(&id);
    Ok(())
}

#[tauri::command]
pub async fn stop_queue(core: State<'_, Core>, id: String) -> CmdResult<()> {
    core.stop_queue(&id);
    Ok(())
}

#[tauri::command]
pub async fn next_schedule_runs(
    core: State<'_, Core>,
) -> CmdResult<Vec<(String, Option<String>)>> {
    Ok(core.next_schedule_runs())
}

#[tauri::command]
pub async fn cancel_post_action(core: State<'_, Core>) -> CmdResult<()> {
    core.cancel_post_action();
    Ok(())
}

#[tauri::command]
pub async fn upsert_category(
    core: State<'_, Core>,
    category: Category,
) -> CmdResult<Vec<Category>> {
    core.upsert_category(category).map_err(err)
}

#[tauri::command]
pub async fn delete_category(core: State<'_, Core>, id: String) -> CmdResult<Vec<Category>> {
    core.delete_category(&id).map_err(err)
}

// ----- grabber -------------------------------------------------------------------------------

#[tauri::command]
pub async fn grabber_projects(
    core: State<'_, Core>,
) -> CmdResult<Vec<rism_core::model::GrabberProject>> {
    Ok(core.grabber_projects())
}

#[tauri::command]
pub async fn start_grabber(
    core: State<'_, Core>,
    project_id: Option<String>,
    name: String,
    config: GrabberConfig,
) -> CmdResult<rism_core::model::GrabberProject> {
    core.start_grabber(project_id, name, config).map_err(err)
}

#[tauri::command]
pub async fn stop_grabber(core: State<'_, Core>, project_id: String) -> CmdResult<()> {
    core.stop_grabber(&project_id);
    Ok(())
}

#[tauri::command]
pub async fn delete_grabber_project(core: State<'_, Core>, project_id: String) -> CmdResult<()> {
    core.delete_grabber_project(&project_id).map_err(err)
}

#[tauri::command]
pub async fn download_grabbed(
    core: State<'_, Core>,
    project_id: String,
    urls: Vec<String>,
    save_dir: Option<PathBuf>,
    keep_structure: bool,
    mode: Option<StartMode>,
) -> CmdResult<usize> {
    core.download_grabbed(
        &project_id,
        &urls,
        save_dir,
        keep_structure,
        mode.unwrap_or(StartMode::Now),
    )
    .map(|v| v.len())
    .map_err(err)
}

// ----- import / export -----------------------------------------------------------------------

#[tauri::command]
pub async fn export_list(core: State<'_, Core>, path: PathBuf) -> CmdResult<()> {
    std::fs::write(path, core.export_list().map_err(err)?).map_err(err)
}

#[tauri::command]
pub async fn import_list(core: State<'_, Core>, path: PathBuf) -> CmdResult<usize> {
    let text = std::fs::read_to_string(path).map_err(err)?;
    core.import_list(&text).map_err(err)
}

#[tauri::command]
pub async fn export_settings(core: State<'_, Core>, path: PathBuf) -> CmdResult<()> {
    std::fs::write(path, core.export_settings().map_err(err)?).map_err(err)
}

#[tauri::command]
pub async fn import_settings(
    app: AppHandle,
    core: State<'_, Core>,
    path: PathBuf,
) -> CmdResult<Settings> {
    let text = std::fs::read_to_string(path).map_err(err)?;
    let s = core.import_settings(&text).map_err(err)?;
    apply_appearance(&app, &s);
    Ok(s)
}

#[tauri::command]
pub async fn export_diagnostics(core: State<'_, Core>, path: PathBuf) -> CmdResult<()> {
    core.export_diagnostics(&path).map_err(err)
}

// ----- Hugging Face models (#29) -------------------------------------------------------------

#[tauri::command]
pub async fn hf_context(core: State<'_, Core>) -> CmdResult<rism_core::huggingface::Context> {
    Ok(core.hf_context())
}

#[tauri::command]
pub async fn hf_repo(
    core: State<'_, Core>,
    input: String,
) -> CmdResult<rism_core::huggingface::Repo> {
    core.hf_repo(&input).await.map_err(err)
}

#[tauri::command]
pub async fn hf_search(
    core: State<'_, Core>,
    query: String,
) -> CmdResult<Vec<rism_core::huggingface::Hit>> {
    core.hf_search(&query).await.map_err(err)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HfPresentArgs {
    kind: rism_core::huggingface::RepoKind,
    id: String,
    sha: String,
    folder: PathBuf,
    files: Vec<rism_core::huggingface::RepoFile>,
}

#[tauri::command]
pub async fn hf_present(
    core: State<'_, Core>,
    args: HfPresentArgs,
) -> CmdResult<rism_core::huggingface::Present> {
    let core = core.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        core.hf_present(args.kind, &args.id, &args.sha, &args.folder, &args.files)
    })
    .await
    .map_err(err)
}

#[tauri::command]
pub async fn hf_add(
    core: State<'_, Core>,
    args: rism_core::huggingface::AddModel,
) -> CmdResult<usize> {
    core.hf_add(args).map_err(err)
}

// ----- tools (media jobs drive ffmpeg only; they start but report the missing tool) ----------

#[tauri::command]
pub async fn media_inspect(
    core: State<'_, Core>,
    paths: Vec<PathBuf>,
) -> CmdResult<Vec<rism_core::media::MediaInfo>> {
    Ok(core.media_inspect(paths).await)
}

#[tauri::command]
pub fn media_plan(
    core: State<'_, Core>,
    files: Vec<rism_core::media::MediaInfo>,
    target_bytes: u64,
) -> Vec<rism_core::media::ShrinkPlan> {
    core.media_plan(&files, target_bytes)
}

#[tauri::command]
pub async fn media_start(
    core: State<'_, Core>,
    request: rism_core::media::MediaRequest,
) -> CmdResult<Vec<rism_core::media::MediaJob>> {
    core.media_start(request).map_err(err)
}

#[tauri::command]
pub fn media_cancel(core: State<'_, Core>, id: String) {
    core.media_cancel(&id);
}

#[tauri::command]
pub fn media_jobs(core: State<'_, Core>) -> Vec<rism_core::media::MediaJob> {
    core.media_jobs()
}

#[tauri::command]
pub fn media_clear(core: State<'_, Core>) -> Vec<rism_core::media::MediaJob> {
    core.media_clear()
}

#[tauri::command]
pub async fn tool_status(core: State<'_, Core>) -> CmdResult<serde_json::Value> {
    Ok(core.tool_status().await)
}

#[tauri::command]
pub async fn ensure_tools(core: State<'_, Core>) -> CmdResult<serde_json::Value> {
    core.ensure_tools().await.map_err(|e| format!("{e:#}"))
}

// ----- desktop-integration surfaces the settings UI reads ------------------------------------

/// The desktop shell reports the native-messaging registration; Android has no browser
/// integration (A1), so every browser shows as unsupported.
#[tauri::command]
pub async fn integration_status(core: State<'_, Core>) -> CmdResult<serde_json::Value> {
    Ok(with_extension_state(desktop_stub_status(), &core))
}

#[tauri::command]
pub async fn repair_integration(core: State<'_, Core>) -> CmdResult<serde_json::Value> {
    Ok(with_extension_state(desktop_stub_status(), &core))
}

fn desktop_stub_status() -> serde_json::Value {
    serde_json::json!({ "browsers": [], "hostExists": false, "hostPath": null })
}

fn with_extension_state(mut status: serde_json::Value, core: &Core) -> serde_json::Value {
    let seen = core.extension_last_seen();
    status["lastSeen"] = serde_json::json!(seen);
    status["extensionConnected"] =
        serde_json::json!(seen.is_some_and(|t| now_ms() - t < 10 * 60 * 1000));
    status["extensionVersion"] = serde_json::json!(core.extension_version());
    status["extensionInstallType"] = serde_json::json!(core.extension_install_type());
    status["extensionOutdated"] = serde_json::json!(core.extension_outdated());
    status["appVersion"] = serde_json::json!(rism_core::app_version());
    status
}

#[tauri::command]
pub async fn extension_dir() -> CmdResult<Option<PathBuf>> {
    Ok(None)
}

#[tauri::command]
pub async fn extension_folder(firefox: bool) -> CmdResult<Option<PathBuf>> {
    let _ = firefox;
    Ok(None)
}

#[tauri::command]
pub async fn open_browser(browser: String) -> CmdResult<()> {
    Err(format!("browser integration is not available on Android ({browser})"))
}

#[tauri::command]
pub async fn open_extension_store(app: AppHandle, browser: String) -> CmdResult<()> {
    // Same store URL the desktop shell opens; useful for reporting issues from the device.
    app.opener()
        .open_url(store_url(&browser), None::<&str>)
        .map_err(err)
}

fn store_url(browser: &str) -> String {
    match browser {
        "firefox" => "https://addons.mozilla.org/firefox/addon/rism-download-manager/".into(),
        _ => "https://chromewebstore.google.com/detail/rism-download-manager/".into(),
    }
}

// ----- shell / windows -----------------------------------------------------------------------

/// The desktop shell opens secondary windows (dialogs, tools, capture...); on Android the
/// single activity shows everything, so this is a no-op that reports success.
#[tauri::command]
pub async fn open_window(_kind: String, _id: Option<String>) -> CmdResult<()> {
    Ok(())
}

#[tauri::command]
pub async fn open_details(_id: String) -> CmdResult<()> {
    Ok(())
}

/// The desktop shell opens the Tools window with paths picked in a dialog; Android's
/// single activity has no window to open (the UI's Tools tab lives inside the main view).
#[tauri::command]
pub async fn open_tools(_request: serde_json::Value) -> CmdResult<()> {
    Ok(())
}

#[tauri::command]
pub async fn open_file(path: PathBuf) -> CmdResult<()> {
    if !path.is_file() {
        return Err("not_found".into());
    }
    open_path_native(&path).await
}

/// Show a file in its folder; Android has no file manager reveal, so open the parent.
#[tauri::command]
pub async fn reveal_path(path: PathBuf) -> CmdResult<()> {
    let dir = if path.is_dir() {
        path
    } else {
        path.parent()
            .filter(|d| d.is_dir())
            .ok_or("not_found")?
            .to_path_buf()
    };
    open_folder_native(&dir).await
}

#[tauri::command]
pub async fn toggle_mini() -> CmdResult<bool> {
    Ok(false)
}

#[tauri::command]
pub async fn toggle_dropzone() -> CmdResult<bool> {
    Ok(false)
}

#[tauri::command]
pub async fn dispose_window() -> CmdResult<()> {
    Ok(())
}

#[tauri::command]
pub async fn show_main() -> CmdResult<()> {
    Ok(())
}

#[tauri::command]
pub async fn main_window_starts_visible() -> CmdResult<bool> {
    Ok(true)
}

/// Identifies this run of Rism, so the UI can keep choices that last until Rism quits.
#[tauri::command]
pub fn app_run_id() -> u64 {
    APP_RUN_ID.get().copied().unwrap_or(1)
}

#[tauri::command]
pub async fn set_ui_language(_language: String) -> CmdResult<()> {
    Ok(())
}

// ----- updates (signed desktop updater is desktop-only, A6) ----------------------------------

#[tauri::command]
pub async fn check_update(app: AppHandle) -> CmdResult<Option<serde_json::Value>> {
    let info = super::updater::check(app).await?;
    Ok(info.map(serde_json::to_value).transpose().map_err(|e| e.to_string())?)
}

/// Downloads the update the last check found (progress on `update-progress`), and verifies
/// that the APK is this app, signed alike. Returns its path once it is ready to install.
#[tauri::command]
pub async fn download_update(app: AppHandle) -> CmdResult<String> {
    super::updater::download(app).await
}

#[tauri::command]
pub async fn install_update(app: AppHandle) -> CmdResult<()> {
    super::updater::install(app).await
}

/// What became of the launched install, read when the app returns to the foreground.
#[tauri::command]
pub async fn install_update_status(app: AppHandle) -> CmdResult<String> {
    Ok(super::updater::install_status(app).await?.to_string())
}

/// Pauses the update download in flight; what arrived is kept for the resume.
#[tauri::command]
pub async fn pause_update(app: AppHandle) -> CmdResult<()> {
    super::updater::pause(&app);
    Ok(())
}

/// A download this process paused, still on disk (1.2): `{version, received, total}`, or
/// `null`. Asked by Settings before a check, so a page whose memory was rebuilt finds the
/// paused update and shows Resume instead of checking.
#[tauri::command]
pub async fn update_state(app: AppHandle) -> CmdResult<Option<rism_core::updater::PausedOnDisk>> {
    Ok(super::updater::state(&app))
}

/// Forgets the downloaded update and deletes its file.
#[tauri::command]
pub async fn discard_update(app: AppHandle) -> CmdResult<()> {
    super::updater::discard(&app);
    Ok(())
}

// ----- misc ----------------------------------------------------------------------------------

/// Linux-only desktop sound playback; elsewhere the webview plays the sound itself.
#[tauri::command]
pub async fn play_sound(_kind: String, _complete_sound: Option<String>) -> CmdResult<()> {
    Ok(())
}

/// A sound file of the user's own, for the window to play (#67). Only the files chosen in
/// Settings › Sounds are read, and only audio files of a sound's size.
#[tauri::command]
pub async fn read_sound_file(
    core: State<'_, Core>,
    path: String,
) -> CmdResult<tauri::ipc::Response> {
    const MAX: u64 = 8 * 1024 * 1024;
    if !core.settings().sounds.is_custom_file(&path) {
        return Err("not a chosen sound file".into());
    }
    let p = std::path::PathBuf::from(&path);
    let ext = p
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if !rism_core::settings::SOUND_FILE_EXTENSIONS.contains(&ext.as_str()) {
        return Err("not an audio file".into());
    }
    let len = std::fs::metadata(&p).map_err(|e| e.to_string())?.len();
    if len > MAX {
        return Err("the sound file is too large".into());
    }
    let bytes = std::fs::read(&p).map_err(|e| e.to_string())?;
    Ok(tauri::ipc::Response::new(bytes))
}

/// Reads text from Android's native ClipboardManager via JNI (with WebView fallback).
#[tauri::command]
pub async fn clipboard_read() -> CmdResult<String> {
    #[cfg(target_os = "android")]
    {
        let text = tauri::async_runtime::spawn_blocking(|| {
            android_jni::read_clipboard_text().unwrap_or_default()
        })
        .await
        .unwrap_or_default();
        Ok(text)
    }
    #[cfg(not(target_os = "android"))]
    {
        Ok(String::new())
    }
}

#[tauri::command]
pub async fn clipboard_write(text: String) -> CmdResult<()> {
    #[cfg(target_os = "android")]
    {
        let ok = tauri::async_runtime::spawn_blocking(move || {
            android_jni::write_clipboard_text(&text)
        })
        .await
        .unwrap_or(false);
        if ok {
            Ok(())
        } else {
            Err("Could not access Android clipboard".into())
        }
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = text;
        Err("use the webview's own copy button on Android".into())
    }
}

/// Desktop autostart; Android has no login autostart (the foreground service, B1, will
/// handle "resume queue after reboot" later via RECEIVE_BOOT_COMPLETED).
#[tauri::command]
pub async fn set_autostart(enabled: bool) -> CmdResult<bool> {
    let _ = enabled;
    Ok(false)
}

#[tauri::command]
pub async fn quit_app(app: AppHandle) {
    use tauri::Manager;
    app.exit(0);
}

#[tauri::command]
pub async fn free_space(path: PathBuf) -> CmdResult<Option<u64>> {
    let direct = rism_core::platform::available_space(&path);
    if direct.is_some() {
        return Ok(direct);
    }
    #[cfg(target_os = "android")]
    {
        Ok(android_jni::available_space_android(&path))
    }
    #[cfg(not(target_os = "android"))]
    {
        Ok(None)
    }
}

/// The diagnostics dialog shows the data dir; the desktop version hides it for MSIX (packaged.rs).
#[tauri::command]
pub async fn data_dir(core: State<'_, Core>) -> CmdResult<PathBuf> {
    Ok(core.data_dir().to_path_buf())
}

// ----- Android native file open, MediaStore publish, permissions, haptics & foreground service --

fn mime_for_path(path: &std::path::Path) -> &'static str {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "apk" => "application/vnd.android.package-archive",
        "pdf" => "application/pdf",
        "mp4" | "m4v" => "video/mp4",
        "mkv" => "video/x-matroska",
        "webm" => "video/webm",
        "mov" => "video/quicktime",
        "avi" => "video/x-msvideo",
        "mp3" => "audio/mpeg",
        "m4a" => "audio/mp4",
        "flac" => "audio/flac",
        "wav" => "audio/wav",
        "ogg" | "opus" => "audio/ogg",
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "txt" | "md" | "log" => "text/plain",
        "json" => "application/json",
        "html" | "htm" => "text/html",
        "zip" => "application/zip",
        "rar" => "application/vnd.rar",
        "7z" => "application/x-7z-compressed",
        "tar" => "application/x-tar",
        "gz" => "application/gzip",
        "epub" => "application/epub+zip",
        _ => "*/*",
    }
}

async fn open_path_native(path: &std::path::Path) -> CmdResult<()> {
    #[cfg(target_os = "android")]
    {
        let path_str = path.to_string_lossy().to_string();
        let mime = mime_for_path(path).to_string();
        let status = tauri::async_runtime::spawn_blocking(move || {
            android_jni::open_file(&path_str, &mime)
        })
        .await
        .unwrap_or_else(|_| "error".to_string());
        match status.as_str() {
            "ok" => Ok(()),
            "needs_install_permission" => Err("needs_install_permission".into()),
            "not_found" => Err("not_found".into()),
            "no_app" => Err("no_app".into()),
            _ => Err("open_failed".into()),
        }
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = path;
        Err("open_failed".into())
    }
}

async fn open_folder_native(dir: &std::path::Path) -> CmdResult<()> {
    #[cfg(target_os = "android")]
    {
        let dir_str = dir.to_string_lossy().to_string();
        let status = tauri::async_runtime::spawn_blocking(move || {
            android_jni::open_folder(&dir_str)
        })
        .await
        .unwrap_or_else(|_| "error".to_string());
        match status.as_str() {
            "ok" => Ok(()),
            "no_app" => Err("no_app".into()),
            _ => Err("open_failed".into()),
        }
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = dir;
        Err("open_failed".into())
    }
}

fn category_folder_name(core: &Core, category_id: &str) -> String {
    if category_id.is_empty() || category_id == "other" {
        return String::new();
    }
    core.bootstrap()
        .categories
        .into_iter()
        .find(|c| c.id == category_id)
        .map(|c| c.name)
        .unwrap_or_else(|| category_id.to_string())
}

fn format_speed_compact(bps: u64) -> String {
    if bps == 0 {
        return String::new();
    }
    const UNITS: [&str; 5] = ["B/s", "KB/s", "MB/s", "GB/s", "TB/s"];
    let mut v = bps as f64;
    let mut idx = 0usize;
    while v >= 1024.0 && idx + 1 < UNITS.len() {
        v /= 1024.0;
        idx += 1;
    }
    if idx == 0 {
        format!("{} {}", v.round() as u64, UNITS[0])
    } else if v >= 100.0 {
        format!("{:.0} {}", v, UNITS[idx])
    } else {
        format!("{:.1} {}", v, UNITS[idx])
    }
}

fn format_eta_compact(secs: u64) -> String {
    if secs == 0 {
        return String::new();
    }
    if secs < 60 {
        format!("{secs}s")
    } else if secs < 3600 {
        format!("{}m {:02}s", secs / 60, secs % 60)
    } else {
        format!("{}h {:02}m", secs / 3600, (secs % 3600) / 60)
    }
}

/// The device's ABI and version (Android only; `None` elsewhere).
///
/// A direct call, like the other quick bridges (`read_clipboard_text`, `take_pending_share`):
/// the JNI side is one static lookup, and `with_env` keeps its references local to its frame.
pub(crate) fn android_updater_info() -> Option<AndroidUpdaterInfo> {
    #[cfg(target_os = "android")]
    {
        android_jni::updater_info().and_then(|raw| serde_json::from_str(&raw).ok())
    }
    #[cfg(not(target_os = "android"))]
    {
        None
    }
}

/// `rism_engine`'s Android updater info as the bridge reports it.
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AndroidUpdaterInfo {
    pub abi: String,
    #[serde(default)]
    pub package_name: String,
    pub version_name: String,
    pub version_code: u64,
}

/// Whether the APK at `path` is this app, signed alike (`Ok("ok")`), or why not. A direct
/// call: the archive parse reads the APK's directory, not its bytes, and is bounded.
pub(crate) fn android_verify_apk(path: &str) -> Result<String, String> {
    #[cfg(target_os = "android")]
    {
        Ok(android_jni::verify_apk(path))
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = path;
        Err("not_android".into())
    }
}

/// Launches the system installer for the verified update APK (the updater only). The JNI
/// call runs on a blocking worker and is awaited, like every other bridge call here.
pub(crate) async fn android_install_apk(path: &std::path::Path) -> String {
    #[cfg(target_os = "android")]
    {
        let path = path.to_string_lossy().into_owned();
        tauri::async_runtime::spawn_blocking(move || android_jni::install_apk(&path))
            .await
            .unwrap_or_else(|_| "error".to_string())
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = path;
        "error".to_string()
    }
}

/// What became of the last launched install, as the device sees it now.
pub(crate) async fn android_install_outcome() -> String {
    #[cfg(target_os = "android")]
    {
        tauri::async_runtime::spawn_blocking(|| android_jni::install_outcome())
            .await
            .unwrap_or_else(|_| "not_installed".to_string())
    }
    #[cfg(not(target_os = "android"))]
    {
        "not_installed".to_string()
    }
}

/// The files a filed torrent left, each with its category (`item.request["filed"]`), when the
/// core filed one: see `rism_core::manager::torrent_sort`.
pub fn filed_files(item: &rism_core::model::DownloadItem) -> Option<Vec<(String, PathBuf)>> {
    let list = item.request.as_ref()?.get("filed")?.as_array()?;
    let files: Vec<(String, PathBuf)> = list
        .iter()
        .filter_map(|f| {
            let category = f.get("category")?.as_str()?.to_string();
            let path = PathBuf::from(f.get("path")?.as_str()?);
            Some((category, path))
        })
        .collect();
    (!files.is_empty()).then_some(files)
}

/// Publishes a staged completed file into public /storage/emulated/0/Download/Rism/<Category>/
/// (direct or MediaStore Downloads) when scoped storage prevented writing there directly.
#[tauri::command]
pub async fn publish_completed_file(
    core: State<'_, Core>,
    path: PathBuf,
    file_name: String,
    category: String,
) -> CmdResult<Option<PathBuf>> {
    #[cfg(target_os = "android")]
    {
        if path.is_file() {
            if is_download_dir_directly_writable(&path) {
                return Ok(None);
            }
        }
        let cat_dir = category_folder_name(&core, &category);
        let src = path.to_string_lossy().to_string();
        let mime = mime_for_path(&path).to_string();
        let published = tauri::async_runtime::spawn_blocking(move || {
            android_jni::publish_to_downloads(&src, &file_name, &cat_dir, &mime)
        })
        .await
        .ok()
        .filter(|p| !p.is_empty() && PathBuf::from(p) != path)
        .map(PathBuf::from);
        Ok(published)
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (core, path, file_name, category);
        Ok(None)
    }
}

#[tauri::command]
pub async fn get_permission_states() -> CmdResult<serde_json::Value> {
    #[cfg(target_os = "android")]
    {
        let raw = tauri::async_runtime::spawn_blocking(android_jni::get_permission_states)
            .await
            .unwrap_or_else(|_| "{}".to_string());
        Ok(serde_json::from_str(&raw).unwrap_or_else(|_| serde_json::json!({})))
    }
    #[cfg(not(target_os = "android"))]
    {
        Ok(serde_json::json!({
            "sdkInt": 35,
            "notifications": true,
            "storage": true,
            "installPackages": true,
            "storageMode": "saf",
            "downloadDir": "/storage/emulated/0/Download/Rism"
        }))
    }
}

#[tauri::command]
pub async fn request_android_permission(permission: String) -> CmdResult<bool> {
    #[cfg(target_os = "android")]
    {
        let granted = tauri::async_runtime::spawn_blocking(move || {
            android_jni::request_permission(&permission)
        })
        .await
        .unwrap_or(false);
        Ok(granted)
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = permission;
        Ok(true)
    }
}

#[tauri::command]
pub async fn open_app_settings() -> CmdResult<()> {
    #[cfg(target_os = "android")]
    {
        let _ = tauri::async_runtime::spawn_blocking(android_jni::open_app_settings).await;
    }
    Ok(())
}

/// Opens Android's Storage Access Framework folder picker (OpenDocumentTree) so the user can
/// choose a download folder without ever triggering an APK-installer chooser.
#[tauri::command]
pub async fn pick_download_folder() -> CmdResult<Option<String>> {
    #[cfg(target_os = "android")]
    {
        let picked = tauri::async_runtime::spawn_blocking(android_jni::pick_download_folder)
            .await
            .ok()
            .flatten();
        Ok(picked)
    }
    #[cfg(not(target_os = "android"))]
    {
        Ok(None)
    }
}

#[tauri::command]
pub async fn vibrate_haptic(style: String) -> CmdResult<()> {
    #[cfg(target_os = "android")]
    {
        let _ = tauri::async_runtime::spawn_blocking(move || android_jni::vibrate_haptic(&style)).await;
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = style;
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceSyncArgs {
    pub active: bool,
    pub item_id: Option<String>,
    pub file_name: Option<String>,
    pub percent: Option<i32>,
    pub speed_bps: Option<u64>,
    pub eta_secs: Option<u64>,
    pub status: Option<String>,
    pub count: Option<u32>,
}

#[tauri::command]
pub async fn sync_download_service(args: ServiceSyncArgs) -> CmdResult<()> {
    #[cfg(target_os = "android")]
    {
        if args.active {
            let payload = serde_json::json!({
                "id": args.item_id.unwrap_or_default(),
                "fileName": args.file_name.unwrap_or_else(|| "Downloading…".into()),
                "percent": args.percent.unwrap_or(-1),
                "speed": args.speed_bps.map(format_speed_compact).unwrap_or_default(),
                "eta": args.eta_secs.map(format_eta_compact).unwrap_or_default(),
                "status": args.status.unwrap_or_else(|| "Downloading".into()),
                "count": args.count.unwrap_or(1),
            })
            .to_string();
            let _ = tauri::async_runtime::spawn_blocking(move || {
                android_jni::sync_download_service(true, &payload, false)
            })
            .await;
        } else {
            let _ = tauri::async_runtime::spawn_blocking(|| {
                android_jni::sync_download_service(false, "", false)
            })
            .await;
        }
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = args;
    }
    Ok(())
}

/// Posts a high-priority completion/failure notification that opens the downloaded file on tap.
pub(crate) fn notify_download_finished(
    id: &str,
    path: &std::path::Path,
    file_name: &str,
    size_bytes: u64,
    folder_label: &str,
    failed: bool,
) {
    #[cfg(target_os = "android")]
    {
        let payload = serde_json::json!({
            "id": id,
            "path": path.to_string_lossy(),
            "fileName": file_name,
            "size": if size_bytes > 0 { format_speed_compact(size_bytes).replace("/s", "") } else { String::new() },
            "folder": folder_label,
            "failed": failed,
        })
        .to_string();
        tauri::async_runtime::spawn_blocking(move || {
            android_jni::notify_download_complete(&payload);
        });
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (id, path, file_name, size_bytes, folder_label, failed);
    }
}

// ----- helpers -------------------------------------------------------------------------------

/// Standard base64 (with `+` and `/`, padded or not). Used for the `.torrent` bytes Kotlin
/// hands over; malformed input yields `None` rather than garbage bytes.
fn decode_base64(s: &str) -> Option<Vec<u8>> {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = Vec::with_capacity(s.len() / 4 * 3);
    let mut buf = 0u32;
    let mut bits = 0u32;
    for c in s.bytes().filter(|c| *c != b'=' && !c.is_ascii_whitespace()) {
        let v = ALPHABET.iter().position(|a| *a == c)? as u32;
        buf = buf << 6 | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
            buf &= (1 << bits) - 1;
        }
    }
    Some(out)
}

#[cfg(test)]
mod base64_tests {
    use super::decode_base64;

    #[test]
    fn decodes_padded_unpadded_and_whitespace_input() {
        // RFC 4648 test vectors.
        assert_eq!(decode_base64("").unwrap(), b"");
        assert_eq!(decode_base64("Zg==").unwrap(), b"f");
        assert_eq!(decode_base64("Zm8=").unwrap(), b"fo");
        assert_eq!(decode_base64("Zm9v").unwrap(), b"foo");
        assert_eq!(decode_base64("Zm9vYmE=").unwrap(), b"fooba");
        assert_eq!(decode_base64("Zm9vYmFy").unwrap(), b"foobar");
        // Kotlin's Base64.NO_WRAP may still be wrapped by nothing; tolerate newlines anyway.
        assert_eq!(decode_base64("Zm9v\nYmFy").unwrap(), b"foobar");
    }

    #[test]
    fn rejects_malformed_input_instead_of_yielding_garbage() {
        assert!(decode_base64("Zm9v!").is_none());
        assert!(decode_base64("~~~~").is_none());
        // A bencoded torrent starts with "d4:info" -> "ZDRpbmZv" must round-trip exactly.
        assert_eq!(decode_base64("ZDRpbmZv").unwrap(), b"d4info");
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// The desktop shell applies window material/zoom on settings changes; Android only needs
/// the core events to flow (the UI reads the new settings from `settingsChanged`).
fn apply_appearance(app: &AppHandle, settings: &Settings) {
    use tauri::Emitter;
    let _ = app.emit(
        "core",
        &rism_core::events::CoreEvent::SettingsChanged(Box::new(settings.clone())),
    );
}


// ----- Android Share Intent & Clipboard (JNI bridge to MainActivity) --------------------------

/// Pops the next URL queued by Android's `ACTION_SEND` share intent in `MainActivity`.
/// Returns `None` when the app was launched normally or the queue is empty.
#[tauri::command]
pub async fn take_pending_share() -> CmdResult<Option<String>> {
    #[cfg(target_os = "android")]
    {
        Ok(android_jni::take_pending_share())
    }
    #[cfg(not(target_os = "android"))]
    {
        Ok(None)
    }
}

/// Tells Android whether Rism's rendered theme is dark, so the status and navigation bars'
/// icon colour matches the page (light icons on a dark page, dark icons on a light one).
#[tauri::command]
pub async fn set_bars_theme(dark: bool) -> CmdResult<()> {
    #[cfg(target_os = "android")]
    {
        let _ = tauri::async_runtime::spawn_blocking(move || android_jni::set_bars_theme(dark)).await;
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = dark;
    }
    Ok(())
}

/// Pops the next `.torrent` file (a `content://` URI) another app handed to Rism in
/// `MainActivity`; `None` when the queue is empty. The UI reads it with `read_torrent_file`.
#[tauri::command]
pub async fn take_pending_torrent() -> CmdResult<Option<String>> {
    #[cfg(target_os = "android")]
    {
        // A JNI call attaches the thread and may block briefly: off the async executor.
        Ok(tauri::async_runtime::spawn_blocking(android_jni::take_pending_torrent)
            .await
            .unwrap_or(None))
    }
    #[cfg(not(target_os = "android"))]
    {
        Ok(None)
    }
}

/// The newest part of the app's crash log (Kotlin exceptions, Rust panics, and why the previous
/// process died); "" when nothing was recorded.
#[tauri::command]
pub async fn mobile_read_crash_log() -> CmdResult<String> {
    #[cfg(target_os = "android")]
    {
        Ok(tauri::async_runtime::spawn_blocking(android_jni::read_crash_log)
            .await
            .unwrap_or_default())
    }
    #[cfg(not(target_os = "android"))]
    {
        Ok(String::new())
    }
}

/// Opens the system share sheet with the crash log attached.
#[tauri::command]
pub async fn mobile_share_crash_log() -> CmdResult<bool> {
    #[cfg(target_os = "android")]
    {
        Ok(tauri::async_runtime::spawn_blocking(android_jni::share_crash_log)
            .await
            .unwrap_or(false))
    }
    #[cfg(not(target_os = "android"))]
    {
        Ok(false)
    }
}

/// Re-exported command entrypoints with #[tauri::command] directly on them for generate_handler!.
#[tauri::command]
pub async fn mobile_publish_completed_file(
    core: State<'_, Core>,
    path: PathBuf,
    file_name: String,
    category: String,
) -> CmdResult<Option<PathBuf>> {
    publish_completed_file(core, path, file_name, category).await
}

#[tauri::command]
pub async fn mobile_get_permission_states() -> CmdResult<serde_json::Value> {
    get_permission_states().await
}

#[tauri::command]
pub async fn mobile_request_android_permission(permission: String) -> CmdResult<bool> {
    request_android_permission(permission).await
}

#[tauri::command]
pub async fn mobile_open_app_settings() -> CmdResult<()> {
    open_app_settings().await
}

#[tauri::command]
pub async fn mobile_pick_download_folder() -> CmdResult<Option<String>> {
    pick_download_folder().await
}

#[tauri::command]
pub async fn mobile_vibrate_haptic(style: String) -> CmdResult<()> {
    vibrate_haptic(style).await
}

#[tauri::command]
pub async fn mobile_sync_download_service(args: ServiceSyncArgs) -> CmdResult<()> {
    sync_download_service(args).await
}

pub(crate) fn mobile_notify_download_finished(
    id: &str,
    path: &std::path::Path,
    file_name: &str,
    size_bytes: u64,
    folder_label: &str,
    failed: bool,
) {
    notify_download_finished(id, path, file_name, size_bytes, folder_label, failed);
}

#[cfg(target_os = "android")]
mod android_jni {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::OnceLock;

    static FG_SERVICE_ACTIVE: AtomicBool = AtomicBool::new(false);
    /// `app.rism.manager.MainActivity`, resolved once per process. A global ref is not tied to a
    /// thread's local frame, so every bridge call can hand out a local view of it (bugfix7).
    static MAIN_ACTIVITY_CLASS: OnceLock<jni::objects::GlobalRef> = OnceLock::new();
    use jni::objects::{JObject, JString, JValue};

    /// Runs `f` with a `JNIEnv` and the app `Context` inside a **local reference frame**.
    ///
    /// The thread stays attached for its life, so without the frame every local made here (the
    /// context, class, strings, boxed results) would be pinned until the thread died. A bridge
    /// call runs several times a second for minutes, which pinned the whole Java heap and killed
    /// the VM (bugfix7 root cause; reproduced on a host JVM: +413 MB in 2 s without the frame).
    fn with_env<T>(f: impl FnOnce(&mut jni::JNIEnv<'_>, &JObject<'_>) -> Option<T>) -> Option<T> {
        let ctx = std::panic::catch_unwind(ndk_context::android_context).ok()?;
        let vm = unsafe { jni::JavaVM::from_raw(ctx.vm().cast()) }.ok()?;
        let mut env = vm.attach_current_thread_permanently().ok()?;
        env.with_local_frame(16, |env| {
            // SAFETY: `ctx.context()` is a global ref that ndk-context keeps for the process
            // lifetime; the local view of it dies with this frame.
            let ctx_obj = unsafe { JObject::from_raw(ctx.context().cast()) };
            Ok::<_, jni::errors::Error>(f(env, &ctx_obj))
        })
        .ok()
        .flatten()
    }

    /// Takes a pending Java exception, records it, and clears it. Nothing a bridge call
    /// raised is ever dropped silently again: on Reza's phone (0.3, 2026-12-23 19:30) the
    /// installer's `NoSuchMethodError` was swallowed here, the bridge answered `"error"`, the
    /// sheet showed a bare "error" chip and no installer opened — and the reason was only in
    /// the uncaught-exception line of the crash log because it happened to surface there.
    /// Returns what the exception said, for the caller to answer with.
    fn clear_exc(env: &mut jni::JNIEnv<'_>) -> Option<String> {
        if !env.exception_check().unwrap_or(false) {
            return None;
        }
        // Clear FIRST: with an exception pending, no other JNI call is allowed.
        let thrown = env.exception_occurred().ok();
        let _ = env.exception_clear();
        let text = thrown.and_then(|t| {
            // The text is copied out here: a JavaStr borrows the local it was read from, and
            // that local dies with this frame.
            env.call_method(&t, "toString", "()Ljava/lang/String;", &[])
                .ok()
                .and_then(|v| v.l().ok())
                .and_then(|o| env.get_string(&JString::from(o)).ok().map(|s| s.to_string_lossy().to_string()))
        });
        let text = text.unwrap_or_else(|| "a Java exception (message unavailable)".to_string());
        // The same file the panic hook writes (`logs/rism-crash.log`): one place to look.
        tracing::error!("RismCrash: JNI bridge: {text}");
        Some(text)
    }

    /// A bridge call's answer when Java threw: a stable code (`jni:<Exception class>`), never
    /// the bare "error" the UI can do nothing with. The exception's own text is in the log.
    fn jni_failure(thrown: &Option<String>) -> String {
        let class = thrown
            .as_deref()
            .and_then(|t| t.split(':').next())
            .map(|c| c.trim())
            .filter(|c| !c.is_empty())
            .unwrap_or("Exception");
        format!("jni:{class}")
    }

    fn load_app_class<'local>(
        env: &mut jni::JNIEnv<'local>,
        ctx: &JObject<'_>,
        dot_name: &str,
    ) -> Option<jni::objects::JClass<'local>> {
        let loader = match env.call_method(ctx, "getClassLoader", "()Ljava/lang/ClassLoader;", &[]) {
            Ok(v) => match v.l() {
                Ok(o) if !o.is_null() => o,
                _ => {
                    let _ = clear_exc(env);
                    return None;
                }
            },
            Err(_) => {
                let _ = clear_exc(env);
                return None;
            }
        };
        let jname = match env.new_string(dot_name) {
            Ok(s) => s,
            Err(_) => {
                let _ = clear_exc(env);
                return None;
            }
        };
        let cls_obj = match env.call_method(
            &loader,
            "loadClass",
            "(Ljava/lang/String;)Ljava/lang/Class;",
            &[JValue::Object(&jname)],
        ) {
            Ok(v) => match v.l() {
                Ok(o) if !o.is_null() => o,
                _ => {
                    let _ = clear_exc(env);
                    return None;
                }
            },
            Err(_) => {
                let _ = clear_exc(env);
                return None;
            }
        };
        Some(jni::objects::JClass::from(cls_obj))
    }

    /// The cached `MainActivity` class as a local of the caller's frame, loading it on first use.
    fn main_activity_class<'local>(
        env: &mut jni::JNIEnv<'local>,
        ctx: &JObject<'_>,
    ) -> Option<jni::objects::JClass<'local>> {
        if let Some(global) = MAIN_ACTIVITY_CLASS.get() {
            // SAFETY: the global ref holds a `jclass`; the local alias lives only in this frame.
            return Some(unsafe { jni::objects::JClass::from_raw(global.as_obj().as_raw().cast()) });
        }
        let cls = load_app_class(env, ctx, "app.rism.manager.MainActivity")?;
        if let Ok(global) = env.new_global_ref(&cls) {
            let _ = MAIN_ACTIVITY_CLASS.set(global);
        }
        Some(cls)
    }

    fn call_static_string(
        env: &mut jni::JNIEnv<'_>,
        ctx: &JObject<'_>,
        method: &str,
    ) -> Option<String> {
        let cls = main_activity_class(env, ctx).or_else(|| {
            let _ = clear_exc(env);
            None
        })?;
        let val = match env.call_static_method(cls, method, "()Ljava/lang/String;", &[]) {
            Ok(v) => v,
            Err(_) => {
                let _ = clear_exc(env);
                return None;
            }
        };
        let obj = match val.l() {
            Ok(o) if !o.is_null() => o,
            _ => {
                let _ = clear_exc(env);
                return None;
            }
        };
        let jstr = JString::from(obj);
        match env.get_string(&jstr) {
            Ok(v) => Some(v.to_string_lossy().to_string()),
            Err(_) => {
                let _ = clear_exc(env);
                None
            }
        }
    }

    pub fn resolve_default_download_dir() -> String {
        with_env(|env, ctx| call_static_string(env, ctx, "resolveDefaultDownloadDir"))
            .unwrap_or_else(|| {
                rism_core::paths::default_download_dir()
                    .to_string_lossy()
                    .to_string()
            })
    }

    pub fn available_space_android(path: &std::path::Path) -> Option<u64> {
        let path_str = path.to_string_lossy().to_string();
        with_env(|env, _ctx| {
            let cls = match env.find_class("android/os/StatFs") {
                Ok(c) => c,
                Err(_) => {
                    let _ = clear_exc(env);
                    return None;
                }
            };
            let jpath = match env.new_string(path_str.as_str()) {
                Ok(s) => s,
                Err(_) => {
                    let _ = clear_exc(env);
                    return None;
                }
            };
            let stat = match env.new_object(cls, "(Ljava/lang/String;)V", &[JValue::Object(&jpath)]) {
                Ok(o) => o,
                Err(_) => {
                    let _ = clear_exc(env);
                    return None;
                }
            };
            let avail = match env.call_method(&stat, "getAvailableBytes", "()J", &[]) {
                Ok(v) => match v.j() {
                    Ok(n) => n,
                    Err(_) => {
                        let _ = clear_exc(env);
                        return None;
                    }
                },
                Err(_) => {
                    let _ = clear_exc(env);
                    return None;
                }
            };
            u64::try_from(avail).ok()
        })
    }

    pub fn take_pending_share() -> Option<String> {
        with_env(|env, ctx| call_static_string(env, ctx, "takePendingShare"))
    }

    /// The next `.torrent` handed over by another app, as a `content://` URI.
    pub fn take_pending_torrent() -> Option<String> {
        with_env(|env, ctx| call_static_string(env, ctx, "takePendingTorrent"))
    }

    /// Bars icon colour for the rendered theme (`dark`: light icons on a dark page).
    pub fn set_bars_theme(dark: bool) -> bool {
        with_env(|env, ctx| {
            let cls = main_activity_class(env, ctx)?;
            env.call_static_method(cls, "setBarsTheme", "(Z)Z", &[JValue::Bool(dark.into())])
                .ok()?
                .z()
                .ok()
        })
        .unwrap_or(false)
    }

    /// Absolute path of the app's private files dir (Kotlin `getFilesDir()`), for the one
    /// crash-log file every writer shares.
    pub fn files_dir() -> Option<String> {
        with_env(|env, ctx| call_static_string(env, ctx, "filesDir"))
    }

    pub fn read_crash_log() -> String {
        with_env(|env, ctx| call_static_string(env, ctx, "readCrashLog")).unwrap_or_default()
    }

    pub fn share_crash_log() -> bool {
        with_env(|env, ctx| {
            let cls = main_activity_class(env, ctx)?;
            env.call_static_method(cls, "shareCrashLog", "()Z", &[]).ok()?.z().ok()
        })
        .unwrap_or(false)
    }

    pub fn read_clipboard_text() -> Option<String> {
        with_env(|env, ctx| call_static_string(env, ctx, "readClipboardText"))
    }

    pub fn write_clipboard_text(text: &str) -> bool {
        with_env(|env, ctx| {
            let cls = main_activity_class(env, ctx)?;
            let jtext = env.new_string(text).ok()?;
            let val = env
                .call_static_method(
                    cls,
                    "writeClipboardText",
                    "(Ljava/lang/String;)Z",
                    &[JValue::Object(&jtext)],
                )
                .ok()?
                .z()
                .ok()?;
            Some(val)
        })
        .unwrap_or(false)
    }

    fn call_static_string_with_str(
        env: &mut jni::JNIEnv<'_>,
        ctx: &JObject<'_>,
        method: &str,
        sig: &str,
        arg: &str,
    ) -> Option<String> {
        let cls = main_activity_class(env, ctx)?;
        let jarg = env.new_string(arg).ok()?;
        let val = env
            .call_static_method(cls, method, sig, &[JValue::Object(&jarg)])
            .inspect_err(|_| {
                let _ = clear_exc(env);
            })
            .ok()?;
        let obj = val.l().ok()?;
        if obj.is_null() {
            return None;
        }
        let jstr = JString::from(obj);
        // The JavaStr borrows `jstr`, a local of this frame: the text is copied out of it
        // before anything else touches `env`.
        let text = env.get_string(&jstr);
        if text.is_err() {
            let _ = clear_exc(env);
        }
        text.ok().map(|s| s.to_string_lossy().to_string())
    }

    /// A static `String` bridge call that reports WHY it failed: `Ok(None)` when Java
    /// answered `null`, `Err(code)` when the class, the method or the call itself threw
    /// (`jni:NoSuchMethodError`, …). The exception's text goes to the crash log by
    /// [`clear_exc`]; the caller gets a code it can show a sentence for.
    fn call_static_string_reported(
        env: &mut jni::JNIEnv<'_>,
        ctx: &JObject<'_>,
        method: &str,
        sig: &str,
        arg: &str,
    ) -> Result<Option<String>, String> {
        let cls = match main_activity_class(env, ctx) {
            Some(c) => c,
            None => return Err(jni_failure(&clear_exc(env))),
        };
        let jarg = match env.new_string(arg) {
            Ok(a) => a,
            Err(_) => return Err(jni_failure(&clear_exc(env))),
        };
        let val = match env.call_static_method(cls, method, sig, &[JValue::Object(&jarg)]) {
            Ok(v) => v,
            Err(_) => return Err(jni_failure(&clear_exc(env))),
        };
        let obj = match val.l() {
            Ok(o) if !o.is_null() => o,
            Ok(_) => return Ok(None),
            Err(_) => return Err(jni_failure(&clear_exc(env))),
        };
        match env.get_string(&JString::from(obj)) {
            Ok(s) => Ok(Some(s.to_string_lossy().to_string())),
            Err(_) => Err(jni_failure(&clear_exc(env))),
        }
    }

    fn call_static_string_with_strings(
        env: &mut jni::JNIEnv<'_>,
        ctx: &JObject<'_>,
        method: &str,
        args: &[&str],
    ) -> Option<String> {
        let cls = main_activity_class(env, ctx)?;
        let mut jstrings = Vec::with_capacity(args.len());
        for a in args {
            jstrings.push(env.new_string(*a).ok()?);
        }
        let vals: Vec<JValue<'_, '_>> = jstrings.iter().map(|s| JValue::Object(s)).collect();
        let val = env.call_static_method(cls, method, "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;", &vals).ok()?;
        let obj = val.l().ok()?;
        if obj.is_null() {
            return None;
        }
        let jstr = JString::from(obj);
        env.get_string(&jstr).ok().map(|s| s.to_string_lossy().to_string())
    }

    /// The device's ABI and this install's package and version, as JSON (see `updaterInfo`).
    pub fn updater_info() -> Option<String> {
        with_env(|env, ctx| call_static_string(env, ctx, "updaterInfo"))
    }

    /// `"ok"` when the APK at `path` is this app signed with this app's key, else the reason.
    pub fn verify_apk(path: &str) -> String {
        // Java's own answer, or a code saying the bridge itself failed (never a bare word).
        bridge_status("verifyApk", "(Ljava/lang/String;)Ljava/lang/String;", path, "no_bridge")
    }

    pub fn is_direct_download_writable() -> bool {
        with_env(|env, ctx| {
            let cls = main_activity_class(env, ctx)?;
            env.call_static_method(cls, "isDirectDownloadWritable", "()Z", &[]).ok()?.z().ok()
        })
        .unwrap_or(false)
    }

    pub fn publish_to_downloads(staging_path: &str, file_name: &str, category: &str, mime: &str) -> String {
        with_env(|env, ctx| {
            call_static_string_with_strings(env, ctx, "publishToDownloads", &[staging_path, file_name, category, mime])
        })
        .unwrap_or_else(|| staging_path.to_string())
    }

    /// Launches the system installer for `path` and returns what `MainActivity.installApk`
    /// said: "ok", "needs_install_permission", "no_app", "not_found", "permission_denied",
    /// "no_activity" or "install_failed" (the Kotlin's). When Java itself threw — the class
    /// or the method missing, the call failing — the answer is `jni:<Exception>`, and the
    /// exception's text is in the crash log (`clear_exc`): never a bare "error" again.
    pub fn install_apk(path: &str) -> String {
        bridge_status("installApk", "(Ljava/lang/String;)Ljava/lang/String;", path, "no_bridge")
    }

    /// Runs one static `String` bridge call and always answers a string the UI can name:
    /// Java's own answer; `Err` when Java threw, as `jni:<Exception>`; `fallback` when there
    /// was no bridge at all (no VM, no context) or Java answered `null`.
    fn bridge_status(method: &str, sig: &str, arg: &str, fallback: &str) -> String {
        // Java's answer, or the code of what it threw; `fallback` only when Java answered null
        // or there was no bridge at all.
        with_env(|env, ctx| Some(call_static_string_reported(env, ctx, method, sig, arg)))
            .unwrap_or(Err("jni:no_vm".to_string()))
            // Either side becomes the answer, so a failure wins over "Java answered null".
            .map_or_else(|code| Some(code), |answer| answer)
            .unwrap_or_else(|| fallback.to_string())
    }

    /// "installed", "needs_permission" or "not_installed", as `MainActivity.installOutcome` sees it.
    pub fn install_outcome() -> String {
        bridge_status("installOutcome", "()Ljava/lang/String;", "", "not_installed")
    }

    pub fn open_file(path: &str, mime: &str) -> String {
        with_env(|env, ctx| {
            let cls = main_activity_class(env, ctx)?;
            let jpath = env.new_string(path).ok()?;
            let jmime = env.new_string(mime).ok()?;
            let val = env
                .call_static_method(
                    cls,
                    "openFile",
                    "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;",
                    &[JValue::Object(&jpath), JValue::Object(&jmime)],
                )
                .ok()?;
            let obj = val.l().ok()?;
            if obj.is_null() {
                return None;
            }
            let jstr = JString::from(obj);
            env.get_string(&jstr).ok().map(|s| s.to_string_lossy().to_string())
        })
        .unwrap_or_else(|| "error".to_string())
    }

    pub fn open_folder(path: &str) -> String {
        with_env(|env, ctx| call_static_string_with_str(env, ctx, "openFolder", "(Ljava/lang/String;)Ljava/lang/String;", path))
            .unwrap_or_else(|| "error".to_string())
    }

    pub fn get_permission_states() -> String {
        with_env(|env, ctx| call_static_string(env, ctx, "getPermissionStates"))
            .unwrap_or_else(|| "{}".to_string())
    }

    pub fn request_permission(perm: &str) -> bool {
        with_env(|env, ctx| {
            let cls = main_activity_class(env, ctx)?;
            let jperm = env.new_string(perm).ok()?;
            env.call_static_method(cls, "requestPermission", "(Ljava/lang/String;)Z", &[JValue::Object(&jperm)])
                .ok()?
                .z()
                .ok()
        })
        .unwrap_or(false)
    }

    pub fn open_app_settings() -> bool {
        with_env(|env, ctx| {
            let cls = main_activity_class(env, ctx)?;
            env.call_static_method(cls, "openAppSettings", "()Z", &[]).ok()?.z().ok()
        })
        .unwrap_or(false)
    }

    pub fn pick_download_folder() -> Option<String> {
        with_env(|env, ctx| {
            call_static_string_with_str(
                env,
                ctx,
                "pickDownloadFolder",
                "(Ljava/lang/String;)Ljava/lang/String;",
                "",
            )
        })
        .filter(|s| !s.is_empty())
    }

    pub fn vibrate_haptic(style: &str) -> bool {
        with_env(|env, ctx| {
            let cls = main_activity_class(env, ctx)?;
            let jstyle = env.new_string(style).ok()?;
            env.call_static_method(cls, "vibrateHaptic", "(Ljava/lang/String;)Z", &[JValue::Object(&jstyle)])
                .ok()?
                .z()
                .ok()
        })
        .unwrap_or(false)
    }

    pub fn sync_download_service(active: bool, payload_json: &str, force_start: bool) -> bool {
        with_env(|env, ctx| {
            let cls = main_activity_class(env, ctx)?;
            if !active {
                FG_SERVICE_ACTIVE.store(false, Ordering::Release);
                return env.call_static_method(cls, "stopDownloadService", "()Z", &[]).ok()?.z().ok();
            }
            let jpayload = env.new_string(payload_json).ok()?;
            let method = if force_start || !FG_SERVICE_ACTIVE.swap(true, Ordering::AcqRel) {
                "startDownloadService"
            } else {
                "updateDownloadService"
            };
            let ok = env
                .call_static_method(cls, method, "(Ljava/lang/String;)Z", &[JValue::Object(&jpayload)])
                .ok()?
                .z()
                .ok()?;
            if !ok {
                FG_SERVICE_ACTIVE.store(false, Ordering::Release);
            }
            Some(ok)
        })
        .unwrap_or(false)
    }

    pub fn notify_download_complete(payload_json: &str) -> bool {
        with_env(|env, ctx| {
            let cls = main_activity_class(env, ctx)?;
            let jpayload = env.new_string(payload_json).ok()?;
            env.call_static_method(cls, "notifyDownloadComplete", "(Ljava/lang/String;)Z", &[JValue::Object(&jpayload)])
                .ok()?
                .z()
                .ok()
        })
        .unwrap_or(false)
    }

    /// The bytes of a `.torrent` another app handed over, as a `content://` URI: Kotlin opens
    /// the stream and returns them base64-encoded ("" on failure). A torrent file is a few KB to
    /// a few hundred KB; Kotlin refuses anything larger than 2 MiB. The string is copied out,
    /// so no JNI reference leaves the frame `with_env` opens.
    pub fn read_torrent_bytes(uri: &str) -> Option<Vec<u8>> {
        with_env(|env, ctx| {
            call_static_string_with_str(
                env,
                ctx,
                "readTorrentBytes",
                "(Ljava/lang/String;)Ljava/lang/String;",
                uri,
            )
        })
        .filter(|b64| !b64.is_empty())
        .and_then(|b64| super::decode_base64(&b64))
    }
}
