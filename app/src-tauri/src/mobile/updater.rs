//! The in-app updater on Android: check GitHub's latest release, download the APK for this
//! device, verify it, and hand it to the installer. Which version, which APK, which address
//! and the download's verification are `rism_core::updater`; this is the glue to the device:
//! its ABI and version, the events the UI shows, the cache between checks, and the installer.

use std::path::PathBuf;
use std::sync::Mutex;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

use rism_core::updater::{self, Abi, Cache, Check, PauseSwitch, Update};
use rism_core::manager::Core;

use crate::mobile::commands::CmdResult;

/// What the UI shows for the latest check: the shape the desktop updater's `UpdateInfo` has,
/// plus what Android shows before downloading.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    pub version: String,
    pub current: String,
    pub notes: Option<String>,
    pub size: u64,
    pub published_at: Option<String>,
    /// Android always installs through the system installer.
    pub can_install: bool,
}

/// Milliseconds since the epoch, for the progress gate's clock.
fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub struct UpdaterState {
    /// The update the last check found, waiting to be downloaded.
    pending: Mutex<Option<Update>>,
    /// The APK that was downloaded and verified, waiting to be installed.
    ready: Mutex<Option<PathBuf>>,
    /// Bumped by every cancel/discard: a download started before it is not "ready" after.
    generation: Mutex<u64>,
    /// The update the last check found, kept for a paused download's resume (the pending one
    /// is taken by `download`, and a resume needs it again).
    paused_update: Mutex<Option<Update>>,
    /// Set by `pause` and cleared when a download starts: while it is set, the download in
    /// flight ends at once and its part stays on disk for the resume. (A watch, not a notify:
    /// a pause pressed with nothing in flight must not pause the NEXT download.) 1.0.0: the
    /// clear used to be `Sender::send`, which writes nothing with no receiver left — so a
    /// pause stayed set for good and every Resume came back "paused" (`PauseSwitch`).
    paused: PauseSwitch,
}

impl UpdaterState {
    /// The state with its pause channel open (nothing is paused).
    pub fn new() -> Self {
        Self {
            pending: Mutex::new(None),
            ready: Mutex::new(None),
            generation: Mutex::new(0),
            paused: PauseSwitch::new(),
            paused_update: Mutex::new(None),
        }
    }

    fn state<'a>(app: &'a AppHandle) -> &'a UpdaterState {
        app.try_state::<UpdaterState>()
            .map(|s| s.inner())
            .expect("UpdaterState is managed at startup")
    }
}

/// The device's ABI and this install's version, as the Kotlin side reports them.
fn device(app: &AppHandle) -> Option<(Abi, String)> {
    let info = crate::mobile::commands::android_updater_info()?;
    let abi = Abi::from_android(info.abi.as_str())?;
    // The version name as the build carries it (`0.3-beta`, or a legacy `1.3.4-android.87`
    // on an install that has not yet moved to the beta line). It is passed through
    // unchanged: the beta line's build number lives in `versionCode` (a separate monotonic
    // counter), not in the name, and the version comparison understands both shapes.
    Some((abi, info.version_name))
}

/// Where the last check's answer is kept, so a day's automatic checks cost one API request.
fn cache_path(app: &AppHandle) -> PathBuf {
    app.path()
        .app_data_dir()
        .unwrap_or_else(|_| std::env::temp_dir())
        .join("update-check.json")
}

fn load_cache(app: &AppHandle) -> Cache {
    std::fs::read_to_string(cache_path(app))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_cache(app: &AppHandle, cache: &Cache) {
    let path = cache_path(app);
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(json) = serde_json::to_string(&cache) {
        let _ = std::fs::write(path, json);
    }
}

/// Asks GitHub for the latest release: the device's ABI against the release's assets, with
/// the ETag of the last check so an unchanged release costs no API request.
pub async fn check(app: AppHandle) -> CmdResult<Option<UpdateInfo>> {
    let Some((abi, current)) = device(&app) else {
        return Err("unknown_device".into());
    };
    let Ok(client) = rism_engine::app_http_client() else {
        return Err("check_failed:no client".into());
    };
    let cache = load_cache(&app);
    let (found, fresh) = updater::check(&client, &cache, &current, abi).await;
    if fresh != cache {
        save_cache(&app, &fresh);
    }
    match found {
        Check::UpToDate => Ok(None),
        // Offline, filtered or rate-limited: said as what it is, so an automatic check can
        // stay quiet and a manual one can say why.
        Check::Unavailable(reason) => Err(format!("check_failed:{reason}")),
        Check::Update(u) => {
            let info = UpdateInfo {
                version: u.version.clone(),
                current,
                notes: Some(u.notes.clone()),
                size: u.asset.size,
                published_at: u.published_at.clone(),
                can_install: true,
            };
            let state = UpdaterState::state(&app);
            *state.pending.lock().unwrap() = Some((*u).clone());
            // 1.2 (bug 2): a part of THIS release on disk is a paused download this process
            // no longer remembers (the app was restarted while it was paused). Remembered
            // again here, so the next `update_state` names it and its Resume continues.
            if rism_core::updater::paused_on_disk(Some(&u), &update_dir(&app)).is_some() {
                *state.paused_update.lock().unwrap() = Some(*u);
            }
            Ok(Some(info))
        }
    }
}

/// Downloads the update the last check found, reporting `update-progress`
/// `(received, total)` as it goes, then verifies that the APK is this app signed with this
/// app's key. A refused APK is deleted and said so; a verified one waits for [`install`].
pub async fn download(app: AppHandle) -> CmdResult<String> {
    let pending = UpdaterState::state(&app).pending.lock().unwrap().take();
    // A resume after a pause finds the update here (the first `download` took it). After a
    // restart neither remembers it (1.2 review): the part is on disk and the check cache still
    // names the release, so it is taken from there and the download resumes from the part.
    let update = pending
        .or_else(|| UpdaterState::state(&app).paused_update.lock().unwrap().clone())
        .or_else(|| {
            load_cache(&app)
                .last_found
                .filter(|s| s.still_newer_than(&device(&app).map_or(String::new(), |(_, v)| v)))
                .map(|s| s.to_update())
        });
    let Some(update) = update else {
        return Err("nothing_to_download".into());
    };
    // Remembered for the resume, for as long as this update is the one in hand.
    *UpdaterState::state(&app).paused_update.lock().unwrap() = Some(update.clone());
    let dir = update_dir(&app);
    if let Err(e) = std::fs::create_dir_all(&dir) {
        return Err(format!("download_failed:could not write the update: {e}"));
    }
    // A finished APK from an earlier attempt is not trusted: only the one this download
    // verifies is. The `.part` beside it is another matter — those bytes are resumed from.
    let dest = dir.join(format!("rism-{}.apk", update.version));
    let _ = std::fs::remove_file(&dest);
    // A cancel while this runs must not have its result turned into a "ready" APK.
    let generation = {
        let mut g = UpdaterState::state(&app).generation.lock().unwrap();
        *g += 1;
        *g
    };
    let Ok(client) = rism_engine::app_http_client() else {
        return Err("download_failed:no client".into());
    };
    let emitter = app.clone();
    // 1.2 (performance): one event a frame's worth of time, not one per chunk. The core
    // reports after EVERY chunk it reads (500–4000 for one APK on a fast line); each one used
    // to cross the bridge and re-render the sheet. The last byte is always reported, so the
    // sheet never stops short of 100 %.
    let mut gate = rism_core::updater::ProgressGate::new(rism_core::updater::PROGRESS_EVERY_MS);
    let progress: updater::Progress = Box::new(move |received, total| {
        if gate.lets_pass(received, total, now_ms()) {
            let _ = emitter.emit("update-progress", (received, total));
        }
    });
    // A pause ends the wait here; the download future is dropped, and the part it wrote stays
    // for the resume (the core never deletes it on an interrupted attempt). A pause left over
    // from an earlier download is cleared first, so it cannot stop this one.
    let paused = UpdaterState::state(&app).paused.clone();
    let mut is_paused = paused.clear_before_download();
    let download = updater::download(&client, &update, &dest, progress);
    tokio::pin!(download);
    let path = tokio::select! {
        r = &mut download => r.map_err(|e| format!("download_failed:{e}"))?,
        _ = is_paused.wait_for(|p| *p) => {
            return Err("download_paused".into());
        }
    };
    match crate::mobile::commands::android_verify_apk(&path.to_string_lossy()) {
        Ok(status) if status == "ok" => {}
        Ok(status) => {
            let _ = std::fs::remove_file(&path);
            return Err(format!("apk_refused:{status}"));
        }
        Err(e) => {
            let _ = std::fs::remove_file(&path);
            return Err(format!("apk_refused:{e}"));
        }
    }
    // Cancelled while the bytes were coming in: the APK is deleted, nothing becomes ready.
    if *UpdaterState::state(&app).generation.lock().unwrap() != generation {
        let _ = std::fs::remove_file(&path);
        return Err("cancelled".into());
    }
    *UpdaterState::state(&app).ready.lock().unwrap() = Some(path.clone());
    Ok(path.to_string_lossy().into_owned())
}

/// Ends the download in flight and keeps what arrived: the sheet shows "paused", and its
/// Resume calls [`download`] again, which asks the server for the rest.
pub fn pause(app: &AppHandle) {
    UpdaterState::state(app).paused.press();
}

/// A download this process paused, as far as the disk knows it (1.2, bug 2). The UI's memory
/// of a paused update does not outlive the page; its `.part` and the release it belongs to
/// What `rism_core::updater::paused_on_disk` says for this app right now. The remembered update is in memory
/// and gone after a restart (Android kills a backgrounded app as a matter of course), so when
/// it is missing the release is rebuilt from the check cache on disk — the same cache a `304`
/// re-offers the update from. Without this, a download paused before a restart was "found"
/// by nothing: App updates went to Checking and the Resume was gone (1.2 review).
pub fn state(app: &AppHandle) -> Option<rism_core::updater::PausedOnDisk> {
    let remembered = UpdaterState::state(app).paused_update.lock().unwrap().clone();
    let update = remembered.or_else(|| load_cache(app).last_found.map(|s| s.to_update()));
    rism_core::updater::paused_on_disk(update.as_ref(), &update_dir(app))
}

pub(crate) fn update_dir(app: &AppHandle) -> PathBuf {
    app.path()
        .app_cache_dir()
        .or_else(|_| app.path().app_data_dir())
        .unwrap_or_else(|_| std::env::temp_dir())
        .join("updates")
}

/// Hands the verified APK to the system installer. The APK STAYS ready: the installer is a
/// system dialog the user may cancel, and only [`status`] settles what became of it. `Err`
/// carries `needs_install_permission` (ask for it, then call again) or the launcher's reason.
///
/// This used to call a helper that wrapped `spawn_blocking` in `block_on` from inside this
/// async command. Tokio panics on a nested runtime ("Cannot start a runtime from within a
/// runtime"), the command's task died, the invoke was never answered, the sheet hung on
/// "Installing…" forever and the installer was never launched.
pub async fn install(app: AppHandle) -> CmdResult<()> {
    let path = UpdaterState::state(&app)
        .ready
        .lock()
        .unwrap()
        .clone()
        .ok_or("nothing_to_install")?;
    let status = crate::mobile::commands::android_install_apk(&path).await;
    match status.as_str() {
        "ok" => Ok(()),
        "needs_install_permission" => Err("needs_install_permission".into()),
        other => Err(other.to_string()),
    }
}

/// What became of the install, read when the app is back in the foreground: `installed` (this
/// install's version code changed: the app is about to be replaced), `needs_permission`, or
/// `not_installed` (the user cancelled, or the installer refused).
pub async fn install_status(app: AppHandle) -> CmdResult<String> {
    if UpdaterState::state(&app).ready.lock().unwrap().is_none() {
        return Ok("installed".to_string());
    }
    Ok(crate::mobile::commands::android_install_outcome().await)
}

/// The verified APK waiting to be installed, if one is.
pub fn ready_apk(app: &AppHandle) -> Option<PathBuf> {
    UpdaterState::state(app).ready.lock().unwrap().clone()
}

/// Drops what was downloaded: a cancelled or finished update leaves nothing behind.
pub fn discard(app: &AppHandle) {
    // 1.0.0: a download still in flight ends here and now (it is about to have its folder
    // removed from under it). With nothing in flight the press is not remembered, and the
    // next download clears the switch first either way.
    UpdaterState::state(app).paused.press();
    if let Some(path) = UpdaterState::state(app).ready.lock().unwrap().take() {
        let _ = std::fs::remove_file(path);
    }
    let _ = std::fs::remove_dir_all(update_dir(app));
    *UpdaterState::state(app).pending.lock().unwrap() = None;
    *UpdaterState::state(app).paused_update.lock().unwrap() = None;
    // A download still running gets its result thrown away when it lands.
    *UpdaterState::state(app).generation.lock().unwrap() += 1;
}
