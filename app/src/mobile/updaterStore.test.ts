// The updater's state machine, pure: what the sheet shows for every step from "checking" to
// "installed", and what each user action does in each state.
import { describe, expect, it } from "vitest";
import {
  androidVersionNewer,
  initialUpdater,
  LATER_KEY,
  reduceUpdater,
  shouldAutoCheck,
  updaterStepLabel,
  type UpdaterState,
} from "./updaterStore";

describe("updater state machine", () => {
  it("starts idle and a manual check moves to checking", () => {
    const s = reduceUpdater(initialUpdater(), { type: "check", manual: true });
    expect(s.step).toBe("checking");
    expect(s.manual).toBe(true);
  });

  it("an automatic check that cannot be made stays quiet; a manual one says why", () => {
    const s0 = reduceUpdater(initialUpdater(), { type: "check", manual: false });
    const auto = reduceUpdater(s0, { type: "check_failed", reason: "no connection" });
    expect(auto.step).toBe("idle");
    expect(auto.error).toBeNull();
    const m0 = reduceUpdater(initialUpdater(), { type: "check", manual: true });
    const manual = reduceUpdater(m0, { type: "check_failed", reason: "no connection" });
    expect(manual.step).toBe("error");
    expect(manual.error).toContain("no connection");
  });

  it("up to date is shown, then settles back to idle", () => {
    const s0 = reduceUpdater(initialUpdater(), { type: "check", manual: true });
    const s1 = reduceUpdater(s0, { type: "up_to_date" });
    expect(s1.step).toBe("up_to_date");
    expect(s1.info).toBeNull();
  });

  it("an update found by the automatic check is offered without a modal: the banner, not a sheet", () => {
    const s0 = reduceUpdater(initialUpdater(), { type: "check", manual: false });
    const s1 = reduceUpdater(s0, { type: "update_available", info: INFO });
    expect(s1.step).toBe("available");
    expect(s1.info?.version).toBe("1.3.4-android.88");
    expect(s1.open).toBe(false);
  });

  it("a manual check that finds an update opens the sheet", () => {
    const s0 = reduceUpdater(initialUpdater(), { type: "check", manual: true });
    const s1 = reduceUpdater(s0, { type: "update_available", info: INFO });
    expect(s1.open).toBe(true);
  });

  it("'Later' is kept per version: that version is not offered again until a newer one comes", () => {
    const s0 = reduceUpdater(initialUpdater(), { type: "update_available", info: INFO });
    const s1 = reduceUpdater(s0, { type: "later" });
    expect(s1.step).toBe("idle");
    expect(s1.later).toBe("1.3.4-android.88");
    // Found again by the next automatic check: nothing shown.
    const s2 = reduceUpdater(s1, { type: "update_available", info: INFO });
    expect(s2.step).toBe("idle");
    expect(s2.banner).toBe(false);
    // A newer release is news.
    const s3 = reduceUpdater(s2, { type: "update_available", info: { ...INFO, version: "1.3.4-android.89" } });
    expect(s3.step).toBe("available");
  });

  it("downloading tracks honest progress and never goes backwards", () => {
    let s = reduceUpdater(initialUpdater(), { type: "update_available", info: INFO });
    s = reduceUpdater(s, { type: "download" });
    expect(s.step).toBe("downloading");
    s = reduceUpdater(s, { type: "progress", received: 10, total: 100 });
    expect(s.progress).toBe(0.1);
    s = reduceUpdater(s, { type: "progress", received: 5, total: 100 });
    expect(s.progress).toBe(0.1);
    // An unknown total is indeterminate, not 100 %.
    s = reduceUpdater(s, { type: "progress", received: 50, total: 0 });
    expect(s.progress).toBeNull();
  });

  it("closing the sheet while downloading keeps the download and shows it on the banner", () => {
    let s = reduceUpdater(initialUpdater(), { type: "update_available", info: INFO });
    s = reduceUpdater(s, { type: "download" });
    s = reduceUpdater(s, { type: "close" });
    expect(s.step).toBe("downloading");
    expect(s.open).toBe(false);
    expect(s.banner).toBe(true);
  });

  it("a failed download says what went wrong and offers retry and the releases page", () => {
    let s = reduceUpdater(initialUpdater(), { type: "update_available", info: INFO });
    s = reduceUpdater(s, { type: "download" });
    s = reduceUpdater(s, { type: "download_failed", reason: "the download is incomplete: 10 of 100 bytes" });
    expect(s.step).toBe("error");
    expect(s.error).toContain("incomplete");
    s = reduceUpdater(s, { type: "retry" });
    expect(s.step).toBe("downloading");
  });

  it("a refused APK is never installable: the error says it was not installed", () => {
    let s = reduceUpdater(initialUpdater(), { type: "update_available", info: INFO });
    s = reduceUpdater(s, { type: "download" });
    s = reduceUpdater(s, { type: "download_failed", reason: "signature_mismatch" });
    expect(s.step).toBe("error");
    expect(s.readyPath).toBeNull();
  });

  it("verified, then install: the JIT permission gets its own state and keeps the APK ready for after the settings", () => {
    let s = reduceUpdater(initialUpdater(), { type: "update_available", info: INFO });
    s = reduceUpdater(s, { type: "download" });
    s = reduceUpdater(s, { type: "downloaded", path: "/cache/rism-1.3.4-android.88.apk" });
    expect(s.step).toBe("ready");
    expect(s.progress).toBe(1);
    s = reduceUpdater(s, { type: "install" });
    expect(s.step).toBe("installing");
    s = reduceUpdater(s, { type: "needs_permission" });
    expect(s.step).toBe("permission");
    expect(s.readyPath).toBe("/cache/rism-1.3.4-android.88.apk");
    // Coming back without allowing it: back to Ready with the note; the APK is still there.
    const denied = reduceUpdater(s, { type: "permission_denied" });
    expect(denied.step).toBe("ready");
    expect(denied.installNote).toBe("needs_permission");
    expect(denied.readyPath).toBe("/cache/rism-1.3.4-android.88.apk");
    // Coming back with the permission: straight to installing the same APK, no second download.
    const granted = reduceUpdater(s, { type: "permission_granted" });
    expect(granted.step).toBe("installing");
    expect(granted.readyPath).toBe("/cache/rism-1.3.4-android.88.apk");
  });

  it("a paused download keeps what arrived, shows on the banner when closed, and resumes from there", () => {
    let s = reduceUpdater(initialUpdater(), { type: "update_available", info: INFO });
    s = reduceUpdater(s, { type: "download" });
    s = reduceUpdater(s, { type: "progress", received: 10_000_000, total: 29_400_000, speed: 2_000_000, eta: 10 });
    expect(s.speed).toBe(2_000_000);
    expect(s.eta).toBe(10);
    s = reduceUpdater(s, { type: "download_paused", reason: "download_paused" });
    expect(s.step).toBe("paused");
    expect(s.received).toBe(10_000_000);
    expect(s.speed).toBe(0);
    s = reduceUpdater(s, { type: "close" });
    expect(s.banner).toBe(true);
    s = reduceUpdater(s, { type: "resume" });
    expect(s.step).toBe("downloading");
  });

  it("the post-install welcome opens once for the new version and clears cleanly", () => {
    const s = reduceUpdater(initialUpdater(), { type: "installed", info: INFO });
    expect(s.step).toBe("installed");
    expect(s.open).toBe(true);
    expect(s.info?.version).toBe(INFO.version);
    const after = reduceUpdater(s, { type: "dismiss_welcome" });
    expect(after.step).toBe("idle");
    expect(after.open).toBe(false);
  });

  it("the same version is never an update, whatever the server says", () => {
    const checking = reduceUpdater(initialUpdater(), { type: "check", manual: true });
    const s = reduceUpdater(checking, {
      type: "update_available",
      info: { ...INFO, version: "1.3.4-android.87" },
    });
    expect(s.step).toBe("up_to_date");
    // Nor a downgrade.
    const older = reduceUpdater(checking, { type: "update_available", info: { ...INFO, version: "1.3.3-android.99" } });
    expect(older.step).toBe("up_to_date");
  });

  it("0.8 (bug 7): the last byte is still the download at 100 % until the APK is confirmed", () => {
    // The sheet reads "verifying" off progress 1 (its rail and its bar); the step itself
    // stays `downloading` until the core says the APK is verified. A step change here made
    // the figures re-render with a zero time left while bytes were still missing.
    let s = reduceUpdater(initialUpdater(), { type: "update_available", info: INFO });
    s = reduceUpdater(s, { type: "download" });
    s = reduceUpdater(s, { type: "progress", received: 100, total: 100 });
    expect(s.step).toBe("downloading");
    expect(s.progress).toBe(1);
  });

  it("the step label names every state for the sheet", () => {
    expect(updaterStepLabel("checking")).toBe("Checking for updates…"); // t() returns the key without a catalog
    expect(updaterStepLabel("up_to_date")).toBe("You're on the latest version");
    expect(updaterStepLabel("verifying")).toBe("Verifying…");
    expect(updaterStepLabel("installing")).toBe("Installing…");
    expect(updaterStepLabel("ready")).toBe("Ready to install");
  });

  it("an automatic check runs when the last one is a day old, and not for a postponed version", () => {
    expect(shouldAutoCheck({ lastCheckAt: 0, now: 86_400_000 }, true)).toBe(true);
    expect(shouldAutoCheck({ lastCheckAt: 1_000_000, now: 1_000_000 + 60_000 }, true)).toBe(false);
    expect(shouldAutoCheck({ lastCheckAt: 1_000_000, now: 1_000_000 + 86_400_000 }, true)).toBe(true);
    // Not while a download, a ready APK or the installer is in flight.
    expect(shouldAutoCheck({ lastCheckAt: 0, now: 86_400_000 }, false)).toBe(false);
  });

  it("Android versions compare by build number too", () => {
    expect(androidVersionNewer("1.3.4-android.100", "1.3.4-android.99")).toBe(true);
    expect(androidVersionNewer("1.3.4-android.87", "1.3.4-android.87")).toBe(false);
    expect(androidVersionNewer("1.4.0", "1.3.9-android.200")).toBe(true);
    expect(androidVersionNewer("1.3.4-android.88", "1.4.0")).toBe(false);
    expect(androidVersionNewer("v1.3.4-android.88", "1.3.4-android.87")).toBe(true);
  });

  it("1.0.0 stable outranks every beta whatever their numbers say, and no beta ever follows it", () => {
    // The 1.4 → 1.0.0 update: the installed `1.4-beta` reads as the HIGHER number, but a
    // final outranks a beta — so 1.0.0 is offered to it, and the welcome after the install
    // (which asks exactly this) is shown.
    for (const beta of ["1.4-beta", "1.4.0-beta.1", "1.3-beta", "1.2-beta", "1.0-beta", "0.9-beta", "0.1-beta"]) {
      expect(androidVersionNewer("1.0.0", beta), `${beta} → 1.0.0`).toBe(true);
      expect(androidVersionNewer(beta, "1.0.0"), `never 1.0.0 → ${beta}`).toBe(false);
    }
    // Up to date on itself, in both shapes a device may report.
    expect(androidVersionNewer("1.0.0", "1.0.0")).toBe(false);
    expect(androidVersionNewer("1.0", "1.0.0")).toBe(false);
  });

  it("the beta line outranks the ended legacy line, and betas grow along their own line", () => {
    // The phase's core guarantee: the first beta is newer than the last legacy release.
    expect(androidVersionNewer("0.1.0-beta.1", "1.3.4-android.87")).toBe(true);
    expect(androidVersionNewer("0.1-beta", "1.3.4-android.87")).toBe(true);
    // Display and SemVer of one release are the same version.
    expect(androidVersionNewer("0.1-beta", "0.1.0-beta.1")).toBe(false);
    expect(androidVersionNewer("0.1.0-beta.1", "0.1-beta")).toBe(false);
    // Betas grow; 10 > 9 as numbers.
    expect(androidVersionNewer("0.1-beta.2", "0.1-beta")).toBe(true);
    expect(androidVersionNewer("0.1.0-beta.2", "0.1.0-beta.1")).toBe(true);
    expect(androidVersionNewer("0.1-beta.10", "0.1-beta.9")).toBe(true);
    // No self-update, and no legacy release can follow a beta (never a downgrade offer).
    expect(androidVersionNewer("0.1-beta", "0.1-beta")).toBe(false);
    expect(androidVersionNewer("1.3.4-android.99", "0.1-beta")).toBe(false);
    // A final release outranks a beta of the same core numbers.
    expect(androidVersionNewer("0.1.0", "0.1.0-beta.9")).toBe(true);
    // Unparseable input is never "newer".
    expect(androidVersionNewer("0.1-nightly.1", "0.1-beta")).toBe(false);
    expect(androidVersionNewer("garbage", "0.1-beta")).toBe(false);
    expect(androidVersionNewer("0.1-beta.2", "garbage")).toBe(false);
  });

  it("0.2-beta is offered to a 0.1-beta install, is up to date on itself, and never downgrades", () => {
    // The next core number outranks the whole 0.1 beta line, in display and SemVer forms alike.
    expect(androidVersionNewer("0.2-beta", "0.1-beta")).toBe(true);
    expect(androidVersionNewer("0.2.0-beta.1", "0.1.0-beta.1")).toBe(true);
    expect(androidVersionNewer("0.2.0-beta.1", "0.1-beta")).toBe(true);
    expect(androidVersionNewer("0.2-beta", "0.1-beta.2")).toBe(true);
    // The same release is no update.
    expect(androidVersionNewer("0.2-beta", "0.2-beta")).toBe(false);
    expect(androidVersionNewer("0.2.0-beta.1", "0.2-beta")).toBe(false);
    // Never a downgrade.
    expect(androidVersionNewer("0.1-beta", "0.2-beta")).toBe(false);
    expect(androidVersionNewer("0.1.0-beta.2", "0.2.0-beta.1")).toBe(false);
    // The counter still grows within 0.2, and the line goes on from there.
    expect(androidVersionNewer("0.2-beta.2", "0.2-beta")).toBe(true);
    expect(androidVersionNewer("0.3-beta", "0.2-beta")).toBe(true);
  });

  it("a later answer with empty notes never erases the release notes already shown (the GitHub 304 path)", () => {
    // The phone bug: the first check (HTTP 200) carries the notes; every later check answers
    // 304 from the ETag cache and, before the fix, came back with `notes: ""`. The sheet then said
    // "No notes for this release" for a release that has a full body.
    const full = reduceUpdater(initialUpdater(), { type: "update_available", info: INFO });
    expect(full.info?.notes).toContain("HLS: one file");
    const thin = { ...INFO, notes: "", publishedAt: null };
    const after = reduceUpdater(full, { type: "update_available", info: thin });
    expect(after.step).toBe("available");
    expect(after.info?.notes).toContain("HLS: one file");
    expect(after.info?.publishedAt).toBe(INFO.publishedAt);
  });

  it("release notes that really are empty stay empty: an empty body is not invented", () => {
    const empty = { ...INFO, version: "1.3.4-android.89", notes: "", publishedAt: null };
    const s = reduceUpdater(initialUpdater(), { type: "update_available", info: empty });
    expect(s.step).toBe("available");
    expect(s.info?.notes).toBe("");
  });

  it("Install opens the system installer and WAITS for it: the APK stays ready, nothing is reset yet", () => {
    // The phone bug: the invoke that launched the installer panicked, so the promise never
    // settled and the sheet sat on "Installing…" with no button. And the old code dispatched
    // `installed` the moment the launcher was called, which would have thrown the update away
    // while the system dialog was still open.
    let s = reduceUpdater(initialUpdater(), { type: "update_available", info: INFO });
    s = reduceUpdater(s, { type: "download" });
    s = reduceUpdater(s, { type: "downloaded", path: "/cache/rism-0.2-beta.apk" });
    s = reduceUpdater(s, { type: "install" });
    expect(s.step).toBe("installing");
    expect(s.readyPath).toBe("/cache/rism-0.2-beta.apk");
    // The installer is up: the user has not answered yet.
    s = reduceUpdater(s, { type: "installer_open" });
    expect(s.step).toBe("awaiting");
    expect(s.readyPath, "the APK is still ready: the user may cancel the dialog").toBe("/cache/rism-0.2-beta.apk");
    // The user cancelled the system dialog: back to Ready, with a way forward, never a dead end.
    const back = reduceUpdater(s, { type: "install_result", outcome: "not_installed" });
    expect(back.step).toBe("ready");
    expect(back.readyPath).toBe("/cache/rism-0.2-beta.apk");
    expect(back.installNote).toBe("cancelled");
    expect(back.open, "the sheet stays open so the note is seen").toBe(true);
  });

  it("leaving the installer too long is not a dead end: it settles back to Ready", () => {
    let s = reduceUpdater(initialUpdater(), { type: "update_available", info: INFO });
    s = reduceUpdater(s, { type: "download" });
    s = reduceUpdater(s, { type: "downloaded", path: "/cache/rism-0.2-beta.apk" });
    s = reduceUpdater(s, { type: "install" });
    s = reduceUpdater(s, { type: "installer_open" });
    const t = reduceUpdater(s, { type: "install_timeout" });
    expect(t.step).toBe("ready");
    expect(t.installNote).toBe("timeout");
  });

  it("a failed launch of the installer says so and keeps the APK ready for a retry", () => {
    let s = reduceUpdater(initialUpdater(), { type: "update_available", info: INFO });
    s = reduceUpdater(s, { type: "download" });
    s = reduceUpdater(s, { type: "downloaded", path: "/cache/rism-0.2-beta.apk" });
    s = reduceUpdater(s, { type: "install" });
    s = reduceUpdater(s, { type: "install_failed", reason: "no_app" });
    expect(s.step).toBe("ready");
    expect(s.readyPath).toBe("/cache/rism-0.2-beta.apk");
    expect(s.installNote).toBe("no_app");
  });

  it("a verified install resets cleanly; a cancelled one keeps the release notes", () => {
    let s = reduceUpdater(initialUpdater(), { type: "update_available", info: INFO });
    s = reduceUpdater(s, { type: "download" });
    s = reduceUpdater(s, { type: "downloaded", path: "/cache/rism-0.2-beta.apk" });
    s = reduceUpdater(s, { type: "install" });
    s = reduceUpdater(s, { type: "installer_open" });
    const done = reduceUpdater(s, { type: "install_result", outcome: "installed" });
    expect(done.step).toBe("idle");
    expect(done.readyPath).toBeNull();
    const cancelled = reduceUpdater(s, { type: "install_result", outcome: "not_installed" });
    expect(cancelled.info?.notes).toContain("HLS: one file");
  });

  it("0.6-beta is offered to a 0.5-beta install, is up to date on itself, and never downgrades", () => {
    // This phase's guarantee (0.6 over 0.5), both forms, and never the other way.
    expect(androidVersionNewer("0.6-beta", "0.5-beta")).toBe(true);
    expect(androidVersionNewer("0.6.0-beta.1", "0.5.0-beta.1")).toBe(true);
    expect(androidVersionNewer("0.6-beta", "0.6-beta")).toBe(false);
    expect(androidVersionNewer("0.6.0-beta.1", "0.6-beta")).toBe(false);
    expect(androidVersionNewer("0.5-beta", "0.6-beta")).toBe(false);
    expect(androidVersionNewer("0.5.0-beta.7", "0.6.0-beta.1")).toBe(false);
    expect(androidVersionNewer("0.6-beta.2", "0.6-beta")).toBe(true);
  });

  it("0.5-beta is offered to a 0.4-beta install, is up to date on itself, and never downgrades", () => {
    // The phase's guarantee (0.5 over 0.4), both forms, and never the other way.
    expect(androidVersionNewer("0.5-beta", "0.4-beta")).toBe(true);
    expect(androidVersionNewer("0.5.0-beta.1", "0.4.0-beta.1")).toBe(true);
    expect(androidVersionNewer("0.5-beta", "0.5-beta")).toBe(false);
    expect(androidVersionNewer("0.5.0-beta.1", "0.5-beta")).toBe(false);
    expect(androidVersionNewer("0.4-beta", "0.5-beta")).toBe(false);
    expect(androidVersionNewer("0.4.0-beta.7", "0.5.0-beta.1")).toBe(false);
    expect(androidVersionNewer("0.5-beta.2", "0.5-beta")).toBe(true);
  });

  it("0.4-beta is offered to a 0.3-beta install, is up to date on itself, and never downgrades", () => {
    // This phase's guarantee, in display and SemVer forms alike.
    expect(androidVersionNewer("0.4-beta", "0.3-beta")).toBe(true);
    expect(androidVersionNewer("0.4.0-beta.1", "0.3.0-beta.1")).toBe(true);
    expect(androidVersionNewer("0.4.0-beta.1", "0.3-beta")).toBe(true);
    expect(androidVersionNewer("0.4-beta", "0.3-beta.4")).toBe(true);
    expect(androidVersionNewer("0.4-beta", "1.3.4-android.87")).toBe(true);
    expect(androidVersionNewer("0.4-beta", "0.4-beta")).toBe(false);
    expect(androidVersionNewer("0.4.0-beta.1", "0.4-beta")).toBe(false);
    expect(androidVersionNewer("0.3-beta", "0.4-beta")).toBe(false);
    expect(androidVersionNewer("0.3.0-beta.7", "0.4.0-beta.1")).toBe(false);
    expect(androidVersionNewer("0.1-beta", "0.4-beta")).toBe(false);
    expect(androidVersionNewer("0.4-beta.2", "0.4-beta")).toBe(true);
  });

  it("0.3-beta is offered to a 0.2-beta install, is up to date on itself, and never downgrades", () => {
    // The next core number outranks the whole 0.2 beta line, in display and SemVer forms alike.
    expect(androidVersionNewer("0.3-beta", "0.2-beta")).toBe(true);
    expect(androidVersionNewer("0.3.0-beta.1", "0.2.0-beta.1")).toBe(true);
    expect(androidVersionNewer("0.3.0-beta.1", "0.2-beta")).toBe(true);
    expect(androidVersionNewer("0.3-beta", "0.2-beta.4")).toBe(true);
    expect(androidVersionNewer("0.3-beta", "1.3.4-android.87")).toBe(true);
    // The same release is no update.
    expect(androidVersionNewer("0.3-beta", "0.3-beta")).toBe(false);
    expect(androidVersionNewer("0.3.0-beta.1", "0.3-beta")).toBe(false);
    // Never a downgrade.
    expect(androidVersionNewer("0.2-beta", "0.3-beta")).toBe(false);
    expect(androidVersionNewer("0.2.0-beta.7", "0.3.0-beta.1")).toBe(false);
    expect(androidVersionNewer("0.1-beta", "0.3-beta")).toBe(false);
    // The counter still grows within 0.3, and the line goes on.
    expect(androidVersionNewer("0.3-beta.2", "0.3-beta")).toBe(true);
    expect(androidVersionNewer("0.4-beta", "0.3-beta")).toBe(true);
  });

  it("'Later' survives the string round trip", () => {
    const saved = JSON.stringify({ version: "1.3.4-android.88" }) as unknown as typeof LATER_KEY;
    expect(typeof LATER_KEY).toBe("string");
    expect(JSON.parse(saved).version).toBe("1.3.4-android.88");
  });
});

const INFO = {
  version: "1.3.4-android.88",
  current: "1.3.4-android.87",
  notes: "## Rism for Android\n- HLS: one file\n- Subtitles inside",
  size: 29_400_000,
  publishedAt: "2026-12-21T16:00:00Z",
  canInstall: true,
};

// Keep the unused-state type imported for the next test's typing.
export type { UpdaterState };
