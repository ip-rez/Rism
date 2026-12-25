//! The in-app updater on Android: check GitHub's latest release, download the APK for this
//! device, verify it, and hand it to the installer. Which version, which APK, which address
//! and the download's verification are `rism_core::updater`; this is the glue to the device:
//! its ABI and version, the events the UI shows, the cache between checks, and the installer.

use std::path::PathBuf;
use std::sync::Mutex;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

use rism_core::updater::{self, Abi, Cache, Check, Update};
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

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// How often the download's progress crosses the bridge to the UI (1.2, performance).
pub const PROGRESS_EVERY_MS: u64 = 100;

/// Lets a progress report through at most once every `every_ms`, and always the one that
/// completes the file. Pure over the clock it is handed — the unit tests drive it.
pub struct ProgressGate {
    every_ms: u64,
    last_ms: Option<u64>,
}

impl ProgressGate {
    pub fn new(every_ms: u64) -> Self {
        Self { every_ms, last_ms: None }
    }

    pub fn lets_pass(&mut self, received: u64, total: u64) -> bool {
        self.lets_pass_with(received, total, now_ms())
    }

    fn lets_pass_with(&mut self, received: u64, total: u64, now: u64) -> bool {
        let complete = total > 0 && received >= total;
        if !complete && let Some(last) = self.last_ms && now - last < self.every_ms {
            return false;
        }
        self.last_ms = Some(now);
        true
    }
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
    /// a pause pressed with nothing in flight must not pause the NEXT download.)
    paused: tokio::sync::watch::Sender<bool>,
}

impl UpdaterState {
    /// The state with its pause channel open (nothing is paused).
    pub fn new() -> Self {
        let (paused, _) = tokio::sync::watch::channel(false);
        Self {
            pending: Mutex::new(None),
            ready: Mutex::new(None),
            generation: Mutex::new(0),
            paused,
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
            *state.pending.lock().unwrap() = Some(u.clone());
            // 1.2 (bug 2): a part of THIS release on disk is a paused download this process
            // no longer remembers (the app was restarted while it was paused). Remembered
            // again here, so the next `update_state` names it and its Resume continues.
            if paused_on_disk(Some(&u), &update_dir(&app)).is_some() {
                *state.paused_update.lock().unwrap() = Some(u);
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
    // A resume after a pause finds the update here (the first `download` took it).
    let update = pending.or_else(|| UpdaterState::state(&app).paused_update.lock().unwrap().clone());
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
    let mut gate = ProgressGate::new(PROGRESS_EVERY_MS);
    let progress: updater::Progress = Box::new(move |received, total| {
        if gate.lets_pass(received, total) {
            let _ = emitter.emit("update-progress", (received, total));
        }
    });
    // A pause ends the wait here; the download future is dropped, and the part it wrote stays
    // for the resume (the core never deletes it on an interrupted attempt). A pause left over
    // from an earlier download is cleared first, so it cannot stop this one.
    let _ = UpdaterState::state(&app).paused.send(false);
    let mut is_paused = UpdaterState::state(&app).paused.subscribe();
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
    let _ = UpdaterState::state(app).paused.send(true);
}

/// A download this process paused, as far as the disk knows it (1.2, bug 2). The UI's memory
/// of a paused update does not outlive the page; its `.part` and the release it belongs to
/// outlive it here. Read from the disk, never remembered: a part that was deleted is not a
/// paused download. Pure over its inputs — the tests feed it a folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PausedOnDisk {
    pub version: String,
    pub received: u64,
    pub total: u64,
}

pub fn paused_on_disk(update: Option<&Update>, dir: &std::path::Path) -> Option<PausedOnDisk> {
    let update = update?;
    let dest = dir.join(format!("rism-{}.apk", update.version));
    let received = std::fs::metadata(rism_core::updater::part_path(&dest)).ok()?.len();
    // Nothing on disk is not a paused download: the sheet would show "Resume" at 0 %.
    (received > 0 && update.asset.size > 0).then_some(PausedOnDisk {
        version: update.version.clone(),
        received: received.min(update.asset.size),
        total: update.asset.size,
    })
}

/// What [`paused_on_disk`] says for this app right now.
pub fn state(app: &AppHandle) -> Option<PausedOnDisk> {
    let update = UpdaterState::state(app).paused_update.lock().unwrap().clone();
    paused_on_disk(update.as_ref(), &update_dir(app))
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

/// Removes every finished update APK under `dir` — nothing else (1.2). The update file must
/// not outlive its install: "the app gets heavier and heavier". Called once at startup, so
/// the first run of a new version clears what the old process could not (it was replaced
/// while installing). A `.part` is NOT touched: it is a paused download's bytes, which the
/// next start finds again with [`paused_on_disk`] and resumes (1.2, bug 2). Pure over its
/// folder — the tests feed it one. Returns how many files went.
pub fn sweep_updates_dir(dir: &std::path::Path) -> usize {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    entries
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().to_ascii_lowercase().ends_with(".apk"))
        .filter(|e| {
            e.path().is_file() && std::fs::remove_file(e.path()).is_ok()
        })
        .count()
}

/// Drops what was downloaded: a cancelled or finished update leaves nothing behind.
pub fn discard(app: &AppHandle) {
    if let Some(path) = UpdaterState::state(app).ready.lock().unwrap().take() {
        let _ = std::fs::remove_file(path);
    }
    let _ = std::fs::remove_dir_all(update_dir(app));
    *UpdaterState::state(app).pending.lock().unwrap() = None;
    *UpdaterState::state(app).paused_update.lock().unwrap() = None;
    // A download still running gets its result thrown away when it lands.
    *UpdaterState::state(app).generation.lock().unwrap() += 1;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn update(version: &str, size: u64) -> Update {
        Update {
            version: version.into(),
            notes: String::new(),
            published_at: None,
            asset: rism_core::updater::Asset {
                name: format!("Rism-{version}-arm64-v8a.apk"),
                size,
                browser_download_url: String::new(),
                digest: None,
            },
        }
    }

    fn write(path: &std::path::Path, len: usize) {
        std::fs::write(path, vec![0u8; len]).unwrap();
    }

    #[test]
    fn a_paused_download_is_read_from_the_disk() {
        // 1.2 (bug 2): the 1.1 phone paused at 94 % of 29.4 MB.
        let dir = tempfile::tempdir().unwrap();
        let u = update("1.2.0-beta.1", 29_400_000);
        assert_eq!(paused_on_disk(Some(&u), dir.path()), None, "nothing on disk yet");
        write(&dir.path().join("rism-1.2.0-beta.1.apk.part"), 27_636_000);
        assert_eq!(
            paused_on_disk(Some(&u), dir.path()),
            Some(PausedOnDisk { version: "1.2.0-beta.1".into(), received: 27_636_000, total: 29_400_000 })
        );
        assert_eq!(paused_on_disk(None, dir.path()), None, "no release remembered: not a paused download");
    }

    #[test]
    fn a_part_that_is_longer_than_the_file_or_empty_is_no_paused_download() {
        let dir = tempfile::tempdir().unwrap();
        let u = update("1.2.0-beta.1", 1_000);
        write(&dir.path().join("rism-1.2.0-beta.1.apk.part"), 0);
        assert_eq!(paused_on_disk(Some(&u), dir.path()), None, "an empty part is nothing to resume");
        write(&dir.path().join("rism-1.2.0-beta.1.apk.part"), 5_000);
        // Longer than the file: a corrupt part. Capped to the size (the core refuses it on resume).
        assert_eq!(paused_on_disk(Some(&u), dir.path()).map(|p| p.received), Some(1_000));
    }

    #[test]
    fn the_sweep_removes_a_finished_update_apk_and_nothing_else() {
        // 1.2: the update APK must not stay after the install — "the app gets heavier and
        // heavier". Only a finished APK under the updates folder goes.
        let root = tempfile::tempdir().unwrap();
        let updates = root.path().join("updates");
        std::fs::create_dir_all(&updates).unwrap();
        let apk = updates.join("rism-1.1.0-beta.1.apk");
        write(&apk, 30_000_000);
        let music = root.path().join("Download").join("Rism").join("Music");
        std::fs::create_dir_all(&music).unwrap();
        let song = music.join("song.mp3");
        write(&song, 500_000);
        let unrelated = updates.join("notes.txt");
        write(&unrelated, 10);
        let kept_apk = music.join("Rism-1.2.0-beta.1-arm64-v8a.apk");
        write(&kept_apk, 30_000_000);
        assert_eq!(sweep_updates_dir(&updates), 1, "the one finished APK");
        assert!(!apk.exists());
        assert!(song.exists(), "a download is never touched");
        assert!(kept_apk.exists(), "an APK the USER downloaded is not the updater's to remove");
        assert!(unrelated.exists(), "only APKs go");
    }

    #[test]
    fn the_sweep_keeps_a_paused_download_part() {
        // A paused download's bytes outlive the page (bug 2): the sweep at startup must not
        // take away what the next Resume continues from.
        let root = tempfile::tempdir().unwrap();
        let part = root.path().join("rism-1.2.0-beta.1.apk.part");
        write(&part, 27_636_000);
        assert_eq!(sweep_updates_dir(root.path()), 0);
        assert_eq!(std::fs::metadata(&part).unwrap().len(), 27_636_000, "the part stays, whole");
    }

    #[test]
    fn the_progress_gate_lets_a_burst_through_once_and_the_last_byte_always() {
        // 1.2 (performance): 1,000 chunks read within the same 100 ms must not become 1,000
        // bridge events. The gate is driven by a clock it is handed, so this is exact.
        let mut g = ProgressGate::new(100);
        let mut clock = 0u64;
        let mut passed = 0;
        let mut last_shown = 0;
        for i in 1..=1000u64 {
            clock += 0; // the whole burst inside one window
            if g.lets_pass_with(i * 30_000, 30_000_000, clock) {
                passed += 1;
                last_shown = i * 30_000;
            }
        }
        assert_eq!(passed, 1, "one event for the burst");
        assert_eq!(last_shown, 30_000, "…the first sample; the sheet coalesces the rest");
        // The window passes: the next one goes through.
        clock += 100;
        assert!(g.lets_pass_with(60_000, 30_000_000, clock));
        // Inside the window again: held back…
        clock += 10;
        assert!(!g.lets_pass_with(90_000, 30_000_000, clock));
        // …but the byte that completes the file is never held.
        assert!(g.lets_pass_with(30_000_000, 30_000_000, clock + 1), "the last byte always crosses");
        // An unknown size never reads as complete (received >= 0 would always be true).
        clock += 1;
        assert!(!g.lets_pass_with(123, 0, clock), "no size: not complete, held by the window");
    }

    #[test]
    fn the_sweep_of_a_missing_folder_is_quiet() {
        let root = tempfile::tempdir().unwrap();
        assert_eq!(sweep_updates_dir(&root.path().join("nope")), 0);
    }
}
