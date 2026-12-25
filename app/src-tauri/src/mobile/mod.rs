//! Mobile (Android) Tauri shell — the counterpart of the desktop shell in
//! `crate::desktop`, compiled exclusively on Android targets (the port's obstacle
//! map and step log live in the project's private development notebook).
//!
//! It starts `rism_core::manager::Core` in the app's private data dir, forwards core
//! events to the webview and registers the core commands the React UI invokes. Desktop
//! shell features (tray, secondary windows, extension integration, updater, clipboard,
//! torrent session) are deliberately absent here.

pub mod commands;
pub mod updater;
#[cfg(target_os = "android")]
mod ytdlp_runtime;

use rism_core::manager::{Core, CoreOptions};
use tauri::{Emitter, Manager};

/// Milliseconds-since-boot style run id the UI keeps across window recreations (the
/// desktop shell derives it from the clock in the `app_run_id` command).
pub(crate) static APP_RUN_ID: std::sync::OnceLock<u64> = std::sync::OnceLock::new();

/// Initialize the run id before the shell starts (called from the mobile entry point).
pub(crate) fn init_run_id() {
    let _ = APP_RUN_ID.set(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(1),
    );
}

/// The mobile entry point body: build the app, start the core, open the main window.
pub fn run_shell() {
    let app = match tauri::Builder::<tauri::Wry>::default()
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .invoke_handler(tauri::generate_handler![
            commands::bootstrap,
            commands::update_settings,
            commands::toggle_speed_limiter,
            commands::add_url,
            commands::get_capture,
            commands::confirm_capture,
            commands::cancel_capture,
            commands::reprobe_capture,
            commands::zip_contents,
            commands::extract_zip_file,
            commands::cancel_zip_file,
            commands::batch_from_pattern,
            commands::batch_from_text,
            commands::get_batch,
            commands::confirm_batch,
            commands::cancel_batch,
            commands::get_video,
            commands::open_video_url,
            commands::probe_video,
            commands::cancel_page_read,
            commands::confirm_video,
            commands::video_file_exists,
            commands::cancel_video,
            commands::add_stream,
            commands::list_stream_variants,
            commands::inspect_torrent,
            commands::torrent_files,
            commands::set_torrent_files,
            commands::add_torrent,
            commands::read_torrent_file,
            commands::set_pinned,
            commands::statistics,
            commands::clear_statistics,
            commands::missing_files,
            commands::remove_old_finished,
            commands::start_items,
            commands::pause_items,
            commands::pause_all,
            commands::resume_all,
            commands::delete_items,
            commands::restore_items,
            commands::empty_trash,
            commands::remove_completed,
            commands::redownload,
            commands::update_item,
            commands::item_details,
            commands::open_item,
            commands::reveal_item,
            commands::extract_item,
            commands::open_path,
            commands::assign_to_queue,
            commands::move_to_folder,
            commands::move_in_queue,
            commands::upsert_queue,
            commands::delete_queue,
            commands::start_queue,
            commands::stop_queue,
            commands::next_schedule_runs,
            commands::cancel_post_action,
            commands::upsert_category,
            commands::delete_category,
            commands::grabber_projects,
            commands::start_grabber,
            commands::stop_grabber,
            commands::delete_grabber_project,
            commands::download_grabbed,
            commands::export_list,
            commands::import_list,
            commands::export_settings,
            commands::import_settings,
            commands::export_diagnostics,
            commands::hf_context,
            commands::hf_repo,
            commands::hf_search,
            commands::hf_present,
            commands::hf_add,
            commands::media_inspect,
            commands::media_plan,
            commands::media_start,
            commands::media_cancel,
            commands::media_jobs,
            commands::media_clear,
            commands::tool_status,
            commands::ensure_tools,
            commands::integration_status,
            commands::repair_integration,
            commands::extension_dir,
            commands::extension_folder,
            commands::open_browser,
            commands::open_extension_store,
            commands::open_tools,
            commands::open_file,
            commands::reveal_path,
            commands::open_window,
            commands::open_details,
            commands::toggle_mini,
            commands::toggle_dropzone,
            commands::dispose_window,
            commands::show_main,
            commands::main_window_starts_visible,
            commands::app_run_id,
            commands::native_material,
            commands::set_ui_language,
            commands::remove_deleted_files,
            commands::check_update,
            commands::download_update,
            commands::pause_update,
            commands::update_state,
            commands::install_update,
            commands::install_update_status,
            commands::discard_update,
            commands::play_sound,
            commands::read_sound_file,
            commands::clipboard_read,
            commands::clipboard_write,
            commands::set_autostart,
            commands::quit_app,
            commands::free_space,
            commands::data_dir,
            commands::take_pending_share,
            commands::take_pending_torrent,
            commands::set_bars_theme,
            commands::mobile_read_crash_log,
            commands::mobile_share_crash_log,
            commands::mobile_publish_completed_file,
            commands::mobile_get_permission_states,
            commands::mobile_request_android_permission,
            commands::mobile_open_app_settings,
            commands::mobile_pick_download_folder,
            commands::mobile_vibrate_haptic,
            commands::mobile_sync_download_service,
        ])
        .build(tauri::generate_context!())
    {
        Ok(app) => app,
        Err(e) => {
            eprintln!("rism: failed to build the Tauri app: {e:?}");
            return;
        }
    };

    // Rism's per-user data lives in the app's private dir on Android; guarantee an absolute
    // path and configure the writable Android download directory before Core starts so
    // category subfolders (Programs, Video, …) are never created relative to '/'.
    let data_dir = app
        .path()
        .app_data_dir()
        .ok()
        .filter(|p| p.is_absolute())
        .unwrap_or_else(commands::android_files_dir);
    init_logging(&data_dir);
    // The Rust panic hook writes the same crash-log file as Kotlin: `<filesDir>/logs/`, which
    // is where the uncaught-exception handler and the previous-exit record write too. Resolved
    // once through the bridge; falls back to the Tauri data dir if Kotlin answers nothing.
    let crash_log_dir = commands::android_files_dir_jni()
        .map(|files| std::path::PathBuf::from(files).join("logs"))
        .unwrap_or_else(|| data_dir.join("logs"));
    install_crash_logger(crash_log_dir);

    let download_dir = commands::ensure_writable_download_dir(app.handle());
    // SAFETY: called once during single-threaded mobile shell startup before Core/spawn.
    unsafe {
        std::env::set_var(rism_core::paths::DOWNLOAD_DIR_ENV, &download_dir);
        std::env::set_var(
            rism_core::paths::STAGING_DIR_ENV,
            data_dir.join("staging"),
        );
        // Rust's `temp_dir()` is `/data/local/tmp` on Android, which an app cannot write to. A
        // `.torrent` fetched from an https link is saved there before it is opened; point the
        // temp dir at the app's own cache so that save succeeds.
        if let Ok(cache) = app.path().app_cache_dir() {
            let _ = std::fs::create_dir_all(&cache);
            std::env::set_var("TMPDIR", &cache);
        }
    }
    tracing::info!(
        "Rism {} starting (Android shell); default download dir = {}",
        rism_core::SEMVER,
        download_dir.display()
    );

    // The browser IPC server and the clipboard monitor are desktop features (A10, A5).
    let core = match tauri::async_runtime::block_on(Core::start(CoreOptions {
        data_dir: data_dir.clone(),
        ipc: false,
        clipboard: false,
    })) {
        Ok(core) => core,
        Err(e) => {
            tracing::error!("Rism failed to start: {e:#}");
            eprintln!("rism: core failed to start: {e:#}");
            return;
        }
    };
    app.manage(core.clone());
    app.manage(updater::UpdaterState::new());
    // 1.2: an update APK never outlives its install. The old process was replaced while the
    // installer ran, so its own cleanup could not be counted on; the first start of the new
    // version removes the finished APK it left. A `.part` is kept on purpose: it is a paused
    // download, found again by `update_state` and resumed. Only the updates folder is touched.
    {
        let swept = rism_core::updater::sweep_updates_dir(&updater::update_dir(app.handle()));
        if swept > 0 {
            tracing::info!("rism: removed {swept} update file(s) left from the last update");
        }
    }
    #[cfg(target_os = "android")]
    ytdlp_runtime::install(app.handle().clone(), core.clone());
    spawn_event_forwarder(app.handle().clone(), core);

    // Single fullscreen activity window; the UI renders after `bootstrap` answers.
    if let Err(e) = tauri::WebviewWindowBuilder::new(
        &app,
        "main",
        tauri::WebviewUrl::App("index.html".into()),
    )
    .title("Rism")
    .build()
    {
        tracing::error!("could not create the main window: {e}");
    }

    app.run(|_app_handle, _event| {});
}

/// Forward `rism-core` events to every window on the `core` channel (the desktop
/// shell's tray/notification side effects are desktop-only; B1/B5 add mobile ones).
fn spawn_event_forwarder(app: tauri::AppHandle, core: Core) {
    let mut rx = core.subscribe();
    tauri::async_runtime::spawn(async move {
        #[cfg(target_os = "android")]
        let fg_service_lock: std::sync::Arc<tokio::sync::Mutex<()>> =
            std::sync::Arc::new(tokio::sync::Mutex::new(()));
        #[cfg(target_os = "android")]
        let mut last_notif_update = std::time::Instant::now() - std::time::Duration::from_secs(5);
        #[cfg(target_os = "android")]
        let mut service_running = false;
        #[cfg(target_os = "android")]
        let mut active_count: usize = 0;
        #[cfg(target_os = "android")]
        let mut latest_progress: std::collections::HashMap<String, rism_core::model::Progress> =
            std::collections::HashMap::new();

        loop {
            match rx.recv().await {
                Ok(event) => {
                    #[cfg(target_os = "android")]
                    match &event {
                        rism_core::events::CoreEvent::Progress(list) => {
                            for p in list {
                                latest_progress.insert(p.id.clone(), p.clone());
                            }
                            active_count = latest_progress.len();
                            if active_count > 0
                                && last_notif_update.elapsed() >= std::time::Duration::from_millis(850)
                            {
                                last_notif_update = std::time::Instant::now();
                                if let Some(p) = latest_progress.values().next() {
                                    let item = core.item(&p.id);
                                    let file_name = item
                                        .as_ref()
                                        .map(|i| i.file_name.clone())
                                        .filter(|n| !n.is_empty())
                                        .unwrap_or_else(|| "Downloading…".into());
                                    let pct = item
                                        .as_ref()
                                        .and_then(|i| p.size.or(i.size).filter(|&t| t > 0).map(|t| ((p.downloaded.min(t) * 100) / t) as i32))
                                        .unwrap_or(-1);
                                    let force_start = !service_running;
                                    let _fg_guard = fg_service_lock.lock().await;
                                    let _ = commands::sync_download_service(
                                        commands::ServiceSyncArgs {
                                            active: true,
                                            item_id: Some(p.id.clone()),
                                            file_name: Some(file_name),
                                            percent: Some(pct),
                                            speed_bps: Some(p.speed),
                                            eta_secs: p.eta_secs,
                                            status: Some(format!("{:?}", p.status)),
                                            count: Some(active_count as u32),
                                        },
                                    )
                                    .await;
                                    let _ = force_start;
                                    service_running = true;
                                }
                            }
                        }
                        rism_core::events::CoreEvent::Completed(item) => {
                            latest_progress.remove(&item.id);
                            // A torrent still seeding keeps its files open in the session: moving
                            // them into MediaStore (a copy, then a delete of the original) would
                            // pull them out from under it. It is not published; it stays where the
                            // session wrote it (Download/Rism or the app's own dir).
                            let seeding = item.kind == rism_core::model::ItemKind::Torrent
                                && app.state::<Core>().settings().downloads.seed_after_complete;
                            let published = if seeding {
                                None
                            } else if let Some(filed) = commands::filed_files(&item) {
                                // A torrent that was filed: every file goes to its own
                                // category's folder. The item follows its main file.
                                let mut main = None;
                                let item_path = item.path();
                                for (category, path) in filed {
                                    let name = path
                                        .file_name()
                                        .map(|n| n.to_string_lossy().into_owned())
                                        .unwrap_or_default();
                                    let pub_path = commands::publish_completed_file(
                                        app.state::<Core>(),
                                        path.clone(),
                                        name,
                                        category,
                                    )
                                    .await
                                    .ok()
                                    .flatten();
                                    if path == item_path {
                                        main = pub_path.or(Some(path));
                                    }
                                }
                                main
                            } else {
                                commands::publish_completed_file(
                                    app.state::<Core>(),
                                    item.path(),
                                    item.file_name.clone(),
                                    item.category.clone(),
                                )
                                .await
                                .ok()
                                .flatten()
                            };
                            if let Some(pub_path) = published {
                                if let Some(dir) = pub_path.parent() {
                                    if let Ok(updated) = core.update_item(
                                        &item.id,
                                        rism_core::manager::ItemPatch {
                                            save_dir: Some(dir.to_path_buf()),
                                            ..Default::default()
                                        },
                                    ) {
                                        let _ = app.emit("core", &rism_core::events::CoreEvent::ItemUpdated(updated));
                                    }
                                }
                            }
                            let final_item = core.item(&item.id).unwrap_or_else(|| item.clone());
                            let folder = if final_item.category.is_empty() || final_item.category == "other" {
                                "Download/Rism".to_string()
                            } else {
                                format!("Download/Rism/{}", final_item.category)
                            };
                            commands::mobile_notify_download_finished(
                                &final_item.id,
                                &final_item.path(),
                                &final_item.file_name,
                                final_item.size.unwrap_or(final_item.downloaded),
                                &folder,
                                false,
                            );
                            active_count = latest_progress.len();
                            // Stop the service only when nothing is resumable either: a pause, or
                            // one job ending before the next starts, must not tear it down and
                            // re-arm it from the background (Android 12+ refuses that restart).
                            if active_count == 0 && service_running && !core.has_pending_work() {
                                service_running = false;
                                let _fg_guard = fg_service_lock.lock().await;
                                let _ = commands::sync_download_service(
                                    commands::ServiceSyncArgs {
                                        active: false,
                                        item_id: None,
                                        file_name: None,
                                        percent: None,
                                        speed_bps: None,
                                        eta_secs: None,
                                        status: None,
                                        count: None,
                                    },
                                )
                                .await;
                            }
                        }
                        rism_core::events::CoreEvent::Failed(item) => {
                            latest_progress.remove(&item.id);
                            commands::mobile_notify_download_finished(
                                &item.id,
                                &item.path(),
                                &item.file_name,
                                0,
                                "Download/Rism",
                                true,
                            );
                            active_count = latest_progress.len();
                            if active_count == 0 && service_running && !core.has_pending_work() {
                                service_running = false;
                                let _fg_guard = fg_service_lock.lock().await;
                                let _ = commands::sync_download_service(
                                    commands::ServiceSyncArgs {
                                        active: false,
                                        item_id: None,
                                        file_name: None,
                                        percent: None,
                                        speed_bps: None,
                                        eta_secs: None,
                                        status: None,
                                        count: None,
                                    },
                                )
                                .await;
                            }
                        }
                        rism_core::events::CoreEvent::ItemUpdated(item) => {
                            if !item.status.is_active() {
                                latest_progress.remove(&item.id);
                                active_count = latest_progress.len();
                                if active_count == 0 && service_running && !core.has_pending_work() {
                                    service_running = false;
                                    let _fg_guard = fg_service_lock.lock().await;
                                    let _ = commands::sync_download_service(
                                        commands::ServiceSyncArgs {
                                            active: false,
                                            item_id: None,
                                            file_name: None,
                                            percent: None,
                                            speed_bps: None,
                                            eta_secs: None,
                                            status: None,
                                            count: None,
                                        },
                                    )
                                    .await;
                                }
                            }
                        }
                        rism_core::events::CoreEvent::ItemsRemoved(ids) => {
                            for id in ids {
                                latest_progress.remove(id);
                            }
                            active_count = latest_progress.len();
                            if active_count == 0 && service_running && !core.has_pending_work() {
                                service_running = false;
                                let _fg_guard = fg_service_lock.lock().await;
                                let _ = commands::sync_download_service(
                                    commands::ServiceSyncArgs {
                                        active: false,
                                        item_id: None,
                                        file_name: None,
                                        percent: None,
                                        speed_bps: None,
                                        eta_secs: None,
                                        status: None,
                                        count: None,
                                    },
                                )
                                .await;
                            }
                        }
                        _ => {}
                    }
                    let _ = app.emit("core", &event);
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(n)) => {
                    // The webview missed events (a fast finish, most likely): it gets the
                    // whole list again instead of a hole in the stream.
                    tracing::warn!("the webview missed {n} events; sending the list again");
                    if let Some(state) = app.try_state::<Core>() {
                        let _ = app.emit(
                            "core",
                            &rism_core::events::CoreEvent::ItemsAdded(state.inner().bootstrap().items),
                        );
                    }
                    continue;
                }
                Err(_) => break,
            }
        }
    });
}

/// Log to `<data dir>/logs/rism-mobile.log` (logcat only shows stdout/stderr, which no
/// one reads in release); the file is what "Export diagnostics" will collect later.
fn init_logging(data_dir: &std::path::Path) {
    let file_writer = tracing_appender::rolling::daily(data_dir.join("logs"), "rism-mobile.log");
    let (writer, guard) = tracing_appender::non_blocking(file_writer);
    std::mem::forget(guard); // process-lifetime writer
    let _ = tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .with_writer(writer)
        .with_ansi(false)
        .try_init();
}

/// Logs any Rust panic to both logcat and the shared `logs/rism-crash.log` (Kotlin's files dir)
/// so field crashes always leave a stack trace instead of dying silently.
fn install_crash_logger(logs_dir: std::path::PathBuf) {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let bt = std::backtrace::Backtrace::force_capture();
        let msg = format!("RismCrash: RISM_PANIC: {info}\n{bt}");
        eprintln!("{msg}");
        let _ = std::fs::create_dir_all(&logs_dir);
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(logs_dir.join("rism-crash.log"))
        {
            use std::io::Write;
            let _ = writeln!(f, "{msg}\n");
        }
        default_hook(info);
    }));
}
