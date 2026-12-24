//! Sets up the bundled yt-dlp runtime on Android: finds `nativeLibraryDir` (where Android
//! extracts the APK's `jniLibs` — the only place Android 10+ lets an app exec() from),
//! unpacks the Python stdlib/support-lib archive into the app's files dir off the UI thread,
//! and hands the layout to `Core`'s `VideoService`.
//!
//! The runtime is permissive (CPython PSF-2.0, yt-dlp Unlicense, QuickJS-ng MIT); none of
//! youtubedl-android's GPL-3.0 code is used.

use rism_core::manager::Core;
use rism_video::{EmbeddedRuntime, embedded};
use tauri::{AppHandle, Manager};

/// The files `pack.sh` puts in `jniLibs/<abi>/`. AGP extracts them to `nativeLibraryDir`.
const PYTHON_LAUNCHER: &str = "librism_python.so";
const YTDLP_SCRIPT: &str = "librism_ytdlp.so";
const QJS_BINARY: &str = "librism_qjs.so";
const FFMPEG_BINARY: &str = "librism_ffmpeg.so";
const PYDATA_ARCHIVE: &str = "librism_pydata.zip.so";

/// Configures the bundled yt-dlp runtime for this process. Safe to call once at startup;
/// if the payload is absent (an APK built without it), it logs and leaves video tools unavailable
/// rather than crashing the app.
pub fn install(app: AppHandle, core: Core) {
    if !install_inner(&app, &core) {
        // No runtime to wait for: wake the jobs that may already be waiting for one.
        core.video().set_embedded_absent();
    }
}

/// Returns false when there is no bundled runtime (every path that gives up says why).
fn install_inner(app: &AppHandle, core: &Core) -> bool {
    let Some(native) = embedded::native_library_dir("librism_app.so") else {
        tracing::warn!("yt-dlp runtime: could not locate nativeLibraryDir; video downloads disabled");
        return false;
    };
    let runner = native.join(PYTHON_LAUNCHER);
    let ytdlp = native.join(YTDLP_SCRIPT);
    if !runner.is_file() || !ytdlp.is_file() {
        tracing::warn!(
            "yt-dlp runtime: payload missing from {} (runner={}, ytdlp={}); video downloads disabled",
            native.display(),
            runner.is_file(),
            ytdlp.is_file()
        );
        return false;
    }
    let archive = native.join(PYDATA_ARCHIVE);
    let data_dir = app
        .path()
        .app_data_dir()
        .unwrap_or_else(|_| std::env::temp_dir())
        .join("media-runtime");
    let tmp_dir = app
        .path()
        .app_cache_dir()
        .unwrap_or_else(|_| std::env::temp_dir())
        .join("yt-tmp");
    let _ = std::fs::create_dir_all(&tmp_dir);

    // Extract off the UI thread (startup must never wait on ~660 small files).
    let rt_runner = runner.clone();
    let rt_ytdlp = ytdlp.clone();
    let rt_qjs = native.join(QJS_BINARY);
    let core = core.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let fingerprint = std::fs::metadata(&archive).map(|m| m.len()).unwrap_or(0);
        if archive.is_file() && !embedded::is_extracted(&data_dir, fingerprint) {
            match embedded::extract_embedded_data(&archive, &data_dir, fingerprint) {
                Ok(()) => tracing::info!("yt-dlp runtime: extracted payload to {}", data_dir.display()),
                Err(e) => {
                    tracing::error!("yt-dlp runtime: extract failed: {e}");
                    core.video().set_embedded_absent();
                    return;
                }
            }
        }
        let js_runtime = rt_qjs
            .is_file()
            .then(|| ("quickjs".to_string(), rt_qjs.clone()));
        // The 0.7 audio converter: bundled but optional — an APK without it keeps every
        // other video feature, and Audio · Convert falls back to the honest refusal.
        let ffmpeg = native
            .join(FFMPEG_BINARY)
            .is_file()
            .then(|| native.join(FFMPEG_BINARY));
        let rt = EmbeddedRuntime {
            runner: rt_runner,
            ytdlp: rt_ytdlp,
            js_runtime,
            ffmpeg,
            python_home: data_dir.join("usr"),
            tmp_dir,
            // Where an update downloaded from inside the app WOULD be written; the app no
            // longer updates the engine from inside itself (0.4: updates ship with the app
            // and the server), so this stays None and the bundled copy is always the one.
            updated_ytdlp: None,
            // No user cookies: the resolver server carries the site's own cookies; the app
            // never asks for any and never stores any.
            cookies_file: None,
        };
        tracing::info!(
            "yt-dlp runtime ready: runner={} js_runtime={:?}",
            rt.runner.display(),
            rt.js_runtime
        );
        core.video().set_embedded_runtime(rt);
    });
    true
}
