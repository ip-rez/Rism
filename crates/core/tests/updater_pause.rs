//! The updater's Pause/Resume/Cancel, end to end against a real server: the sequence of the
//! 1.0.0 phone (Rez, 2026-12-26). A download was paused, and from then on every Resume came
//! back as "paused" at once and Cancel did not help — only Clear data did. The pause is a
//! `tokio::sync::watch`, and `Sender::send` writes NOTHING when no receiver is left: the pause
//! that ended a download stayed set for good, and the next download's "clear the pause" was a
//! no-op. [`rism_core::updater::PauseSwitch`] is the one way the pause is set and cleared.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use rism_core::updater::{self, PauseSwitch, Update};
use rism_testserver::TestServer;

const SIZE: u64 = 400_000;
const SEED: u64 = 11;
const WAIT: Duration = Duration::from_secs(20);

fn update(url: String) -> Update {
    Update {
        version: "1.0.0".into(),
        notes: String::new(),
        published_at: None,
        asset: updater::Asset {
            name: "Rism-1.0.0-arm64-v8a.apk".into(),
            size: SIZE,
            browser_download_url: url,
            digest: None,
        },
    }
}

/// The file, sent slowly (64 KB/s: 4 KB every 64 ms, so the whole of it takes ~6 s): a pause
/// lands in the middle of it with seconds to spare, on a loaded runner too, and three Pauses
/// in a row each have room. The server lives as long as the test (it is dropped at the end,
/// after the update is built from its address).
async fn slow_update() -> (TestServer, Update) {
    let server = TestServer::start(Default::default()).await.unwrap();
    let url = server.url(&format!(
        "/file/u.apk?size={SIZE}&seed={SEED}&throttle=64K&type=application/vnd.android.package-archive"
    ));
    (server, update(url))
}

/// What the shell does for one Download / Resume: run the download until it is whole, or
/// until the user pauses. `Ok` = the APK's path; `Err("download_paused")` = paused (the part
/// stays for the resume); anything else is a failure.
async fn attempt(
    client: &reqwest::Client,
    u: &Update,
    dest: &Path,
    pause: PauseSwitch,
    seen: Arc<AtomicU64>,
) -> Result<PathBuf, String> {
    let mut is_paused = pause.clear_before_download();
    let download = updater::download_for_test(client, u, dest, Box::new(move |r, _| {
        seen.store(r, Ordering::SeqCst);
    }));
    tokio::pin!(download);
    tokio::select! {
        r = &mut download => r,
        _ = is_paused.wait_for(|p| *p) => Err("download_paused".into()),
    }
}

fn dest(dir: &tempfile::TempDir) -> PathBuf {
    dir.path().join("rism-1.0.0.apk")
}

/// One attempt as a task the test can press Pause on: the task and the byte counter.
fn start(
    client: &reqwest::Client,
    u: &Update,
    dest: &Path,
    pause: PauseSwitch,
) -> (tokio::task::JoinHandle<Result<PathBuf, String>>, Arc<AtomicU64>) {
    let seen = Arc::new(AtomicU64::new(0));
    // The task owns everything it touches (it outlives this call): the references it hands
    // `attempt` are to its own copies, made inside the block.
    let task = tokio::spawn({
        let (client, u, dest, seen) = (client.clone(), u.clone(), dest.to_path_buf(), seen.clone());
        async move { attempt(&client, &u, &dest, pause, seen).await }
    });
    (task, seen)
}

/// The phone's Pause: pressed once the download has shown MORE than `before` bytes. Waits for
/// that, presses, and requires the attempt to end "paused" with its part kept. Returns the
/// bytes kept.
async fn pause_midway(
    task: tokio::task::JoinHandle<Result<PathBuf, String>>,
    seen: Arc<AtomicU64>,
    pause: PauseSwitch,
    part: &Path,
    before: u64,
    round: &str,
) -> u64 {
    let deadline = tokio::time::Instant::now() + WAIT;
    while seen.load(Ordering::SeqCst) <= before {
        assert!(
            tokio::time::Instant::now() < deadline,
            "{round}: no new byte arrived after {before} — the download did not continue"
        );
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    pause.press();
    let r = tokio::time::timeout(WAIT, task)
        .await
        .unwrap_or_else(|_| panic!("{round}: Pause did not end the download"))
        .unwrap();
    assert_eq!(
        r,
        Err("download_paused".into()),
        "{round}: Pause pauses (Ok here = the download finished before the press: the test was too slow)"
    );
    let kept = std::fs::metadata(part).unwrap().len();
    assert!(kept > before && kept <= SIZE, "{round}: paused in the middle: {kept} (was {before})");
    kept
}

/// A download that must FINISH (no Pause pressed): returns the APK's path.
async fn finish(client: &reqwest::Client, u: &Update, dest: &Path, pause: PauseSwitch) -> (PathBuf, u64) {
    let seen = Arc::new(AtomicU64::new(0));
    let r = tokio::time::timeout(WAIT, attempt(client, u, dest, pause, seen.clone()))
        .await
        .unwrap_or_else(|_| panic!("the download neither finished nor answered in time"));
    let path = r.unwrap_or_else(|e| panic!("the download did not finish: {e:?}"));
    (path, seen.load(Ordering::SeqCst))
}

/// Download, Pause, Resume, Pause, Resume, Pause, Resume: every Resume CONTINUES the download
/// (new bytes arrive, more than the part held), and the last one finishes the file. On the
/// phone every Resume came back "paused" at once.
#[tokio::test]
async fn pause_then_resume_really_resumes_three_times_in_a_row() {
    let (_server, u) = slow_update().await;
    let dir = tempfile::tempdir().unwrap();
    let client = reqwest::Client::new();
    let dest = dest(&dir);
    // ONE switch for the whole test: the phone keeps it in the app's state for the process.
    let pause = PauseSwitch::new();
    let body = rism_testserver::expected_bytes(SEED, 0..SIZE);
    let part = updater::part_path(&dest);

    let (task, seen) = start(&client, &u, &dest, pause.clone());
    let mut kept = pause_midway(task, seen, pause.clone(), &part, 0, "the first Pause").await;
    for round in 1..=3 {
        let (task, seen) = start(&client, &u, &dest, pause.clone());
        if round < 3 {
            // The Resume must bring NEW bytes past what the part held, and be pausable again.
            kept = pause_midway(task, seen, pause.clone(), &part, kept, &format!("Resume {round} then Pause")).await;
        } else {
            let r = tokio::time::timeout(WAIT, task).await.unwrap_or_else(|_| panic!("Resume {round} never answered")).unwrap();
            let path = r.unwrap_or_else(|e| panic!("Resume {round} must finish the download, not come back {e:?}"));
            assert_eq!(std::fs::read(&path).unwrap(), body, "byte for byte: saved and new");
            assert!(!part.exists(), "no part is left once whole");
        }
    }
}

/// Pause, Cancel, Download again: the part is thrown away and the download starts clean and
/// finishes. On the phone the download after a Cancel came back "paused" at 0 B.
#[tokio::test]
async fn pause_cancel_then_download_starts_clean() {
    let (_server, u) = slow_update().await;
    let dir = tempfile::tempdir().unwrap();
    let client = reqwest::Client::new();
    let dest = dest(&dir);
    let pause = PauseSwitch::new();
    let body = rism_testserver::expected_bytes(SEED, 0..SIZE);
    let part = updater::part_path(&dest);

    let (task, seen) = start(&client, &u, &dest, pause.clone());
    let _kept = pause_midway(task, seen, pause.clone(), &part, 0, "the Pause").await;
    assert!(part.exists(), "the pause kept its part");
    // Cancel: the shell's `discard` presses the switch (a download in flight would end here;
    // with none in flight the press must not be remembered) and throws the part away.
    pause.press();
    std::fs::remove_dir_all(dir.path()).unwrap();
    std::fs::create_dir_all(dir.path()).unwrap();
    assert!(!part.exists());
    // Download again: from nothing, to the whole file — never "paused". (On the phone this
    // came back "paused" at 0 B, for as long as the process lived.)
    let (path, _) = finish(&client, &u, &dest, pause).await;
    assert_eq!(std::fs::read(&path).unwrap(), body, "byte for byte, from the beginning");
    assert!(!part.exists(), "no part is left once whole");
}

/// The part on disk outlives the page (the app was restarted, or its sheet was closed and
/// reopened): the download that finds it continues from it, on a switch that is not paused.
#[tokio::test]
async fn a_part_left_on_disk_is_resumed_by_a_switch_that_is_not_paused() {
    let (_server, u) = slow_update().await;
    let dir = tempfile::tempdir().unwrap();
    let client = reqwest::Client::new();
    let dest = dest(&dir);
    let body = rism_testserver::expected_bytes(SEED, 0..SIZE);
    let part = updater::part_path(&dest);

    // The old process paused, then was killed: its part is still there.
    let old = PauseSwitch::new();
    let (task, seen) = start(&client, &u, &dest, old.clone());
    let kept = pause_midway(task, seen, old, &part, 0, "the Pause before the restart").await;
    // A new process: a switch that was never pressed, and the part where it was.
    let (path, last) = finish(&client, &u, &dest, PauseSwitch::new()).await;
    assert_eq!(std::fs::read(&path).unwrap(), body, "the saved and the new bytes, whole");
    assert!(last >= kept, "progress ran from the saved bytes on: {last} (saved {kept})");
    assert!(!part.exists(), "no part is left once whole");
}

/// Cancel while the download is running (no Pause first): the shell's `discard` ends the
/// download at once — it must not go on pulling the rest of the file into a folder that is
/// gone — and the download after it starts clean.
#[tokio::test]
async fn cancel_while_downloading_ends_it_at_once_and_the_next_download_is_clean() {
    let (_server, u) = slow_update().await;
    let dir = tempfile::tempdir().unwrap();
    let client = reqwest::Client::new();
    let dest = dest(&dir);
    let pause = PauseSwitch::new();
    let body = rism_testserver::expected_bytes(SEED, 0..SIZE);
    let part = updater::part_path(&dest);

    let (task, seen) = start(&client, &u, &dest, pause.clone());
    let deadline = tokio::time::Instant::now() + WAIT;
    while seen.load(Ordering::SeqCst) == 0 {
        assert!(tokio::time::Instant::now() < deadline, "the download never started");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    // `discard`: the download ends…
    pause.press();
    let r = tokio::time::timeout(WAIT, task)
        .await
        .unwrap_or_else(|_| panic!("Cancel did not end the download"))
        .unwrap();
    assert_eq!(
        r,
        Err("download_paused".into()),
        "Cancel ends the download in flight (Ok here = the download finished before the press: the test was too slow)"
    );
    // …and its folder goes (the shell removes the updates folder).
    std::fs::remove_dir_all(dir.path()).unwrap();
    std::fs::create_dir_all(dir.path()).unwrap();
    assert!(!part.exists());
    // Download again: from nothing, to the whole file.
    let (path, _) = finish(&client, &u, &dest, pause).await;
    assert_eq!(std::fs::read(&path).unwrap(), body, "byte for byte, from the beginning");
    assert!(!part.exists(), "no part is left once whole");
}
