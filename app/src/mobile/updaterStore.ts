// The in-app updater on Android: one state machine from "checking" to "installed". Pure
// (`reduceUpdater`) so every step is tested; `useUpdater` is what the UI reads.
import { t } from "../lib/i18n";
import { create } from "zustand";
import type { UpdateInfo } from "../lib/api";

/** `a` is a later release than `b`, by the same rule as the core's (`rism_core::updater`):
 * the release line decides first (a beta outranks the ended legacy `android` line, a final
 * release outranks a beta), then the core numbers zero-padded (`0.1.10` > `0.1.9`), then the
 * build numbers (`android.100` > `android.99`; `0.1-beta.2` > `0.1-beta`). Shapes:
 * `1.3.4-android.87`, `0.1.0-beta.1`, `0.1-beta`, `0.1-beta.2`, `1.0`. */
export function androidVersionNewer(a: string, b: string): boolean {
  const CHANNEL_RANK: Record<string, number> = { android: 0, beta: 1, "": 2 };
  const parse = (v: string) => {
    const s = v.trim().replace(/^v/, "");
    const dash = s.indexOf("-");
    const core = dash === -1 ? s : s.slice(0, dash);
    const rest = dash === -1 ? "" : s.slice(dash + 1);
    const dot = rest.indexOf(".");
    const name = dot === -1 ? rest : rest.slice(0, dot);
    const builds = dot === -1 ? "" : rest.slice(dot + 1);
    if (!(name in CHANNEL_RANK)) return null;
    const numbers = core.split(".").map((n) => Number.parseInt(n, 10));
    if (numbers.some((n) => !Number.isFinite(n))) return null;
    const build = builds === "" ? [] : builds.split(".").map((n) => Number.parseInt(n, 10));
    if (builds !== "" && build.some((n) => !Number.isFinite(n))) return null;
    // Normalize so one release's display and SemVer forms are the same version: a missing
    // patch number is 0 (`0.1-beta` = `0.1.0-beta`), and the first beta's implicit counter
    // is 1 (`0.1-beta` = `0.1.0-beta.1`).
    while (numbers.length < 3) numbers.push(0);
    if (CHANNEL_RANK[name] === CHANNEL_RANK.beta && build.length === 0) build.push(1);
    return { channel: CHANNEL_RANK[name], numbers, build };
  };
  const cmp = (x: number[], y: number[]) => {
    for (let i = 0; i < Math.max(x.length, y.length); i++) {
      const d = (x[i] ?? 0) - (y[i] ?? 0);
      if (d) return Math.sign(d);
    }
    return 0;
  };
  const p = parse(a);
  const q = parse(b);
  if (!p || !q) return false;
  if (p.channel !== q.channel) return p.channel > q.channel;
  return cmp(p.numbers, q.numbers) > 0 || (cmp(p.numbers, q.numbers) === 0 && cmp(p.build, q.build) > 0);
}

export type UpdaterStep =
  | "idle"
  | "checking"
  | "up_to_date"
  | "available"
  | "downloading"
  | "verifying"
  | "ready"
  | "installing"
  /** The system installer is up and the user has not answered; the APK is still ready. */
  | "awaiting"
  /** The download broke off (no network, the server dropped it). What arrived is kept. */
  | "paused"
  /** The install permission is not granted: the APK is ready, the settings screen is the way on. */
  | "permission"
  /** A new version just opened for the first time: a short welcome, once. */
  | "installed"
  | "error";

export interface UpdaterState {
  step: UpdaterStep;
  /** The update that was found, while there is one to get. */
  info: UpdateInfo | null;
  /** The sheet is open. */
  open: boolean;
  /** The unobtrusive banner on the home screen: an update is waiting, or downloading. */
  banner: boolean;
  /** 0..1, or null when the size is unknown (indeterminate). */
  progress: number | null;
  received: number;
  total: number;
  /** Momentary speed (bytes/s) and the seconds left, from the progress events. */
  speed: number;
  eta: number;
  /** Why the last step failed: the raw reason (`download_failed:…`, a code). The sheet turns it
   *  into words with `explainUpdaterError`; the raw text itself is never shown. */
  error: string | null;
  /** When the last check answered (ms); 0 = never. Shown with "You're on the latest version". */
  checkedAt: number;
  /** The verified APK waiting for the installer. */
  readyPath: string | null;
  /** The version the user said "Later" to. */
  later: string | null;
  /** Why the sheet is back on "ready" after an install attempt (`cancelled`, `timeout`, or the
   *  launcher's status): said in words on the sheet, cleared by the next attempt. */
  installNote: string | null;
  /** The last check was asked for by the user (says why it failed; opens the sheet). */
  manual: boolean;
  /** 1.0.0: which download is the one in flight. Every Download/Resume is a new one; an
   *  answer that names another (`attempt`) is from a download that is over. */
  attempt: number;
}

export type UpdaterAction =
  | { type: "check"; manual: boolean }
  | { type: "check_failed"; reason: string }
  | { type: "up_to_date" }
  | { type: "update_available"; info: UpdateInfo; current?: string }
  | { type: "download" }
  | { type: "progress"; received: number; total: number; speed?: number; eta?: number }
  /** `attempt` is the download the answer belongs to (`state.attempt` when it was asked). */
  | { type: "downloaded"; path: string; attempt?: number }
  | { type: "download_failed"; reason: string; attempt?: number }
  /** The download broke off; what arrived is kept and the next attempt resumes from it. */
  | { type: "download_paused"; reason: string; attempt?: number }
  | { type: "resume" }
  /** 1.2 (bug 2): the device reports a download that was paused and is still on disk (its
   *  `.part`), for a page whose memory does not know about it. */
  | { type: "resume_state"; version: string; received: number; total: number }
  | { type: "install" }
  /** The installer was launched: the system dialog is on screen. */
  | { type: "installer_open" }
  /** The installer could not be launched (`no_app`, `not_found`, …); the APK stays ready. */
  | { type: "install_failed"; reason: string }
  /** What became of the install, read when the app comes back to the foreground. */
  | { type: "install_result"; outcome: "installed" | "not_installed" | "needs_permission" }
  /** The user has not come back from the installer for a long time. */
  | { type: "install_timeout" }
  | { type: "needs_permission" }
  /** The user came back from the "install unknown apps" screen without allowing it. */
  | { type: "permission_denied" }
  /** The installer is launched again after the permission was granted. */
  | { type: "permission_granted" }
  /** A new version opened for the first time (`info` = what is new); said once, then cleared. */
  | { type: "installed"; info?: UpdateInfo }
  | { type: "dismiss_welcome" }
  | { type: "retry" }
  | { type: "later" }
  | { type: "open_sheet" }
  | { type: "close" };

/** "Later" lasts per version, across restarts. */
export const LATER_KEY = "rism.updateLater.v1";

export function initialUpdater(): UpdaterState {
  return {
    step: "idle",
    info: null,
    open: false,
    banner: false,
    progress: null,
    received: 0,
    total: 0,
    speed: 0,
    eta: 0,
    error: null,
    checkedAt: 0,
    readyPath: null,
    later: readLater(),
    installNote: null,
    manual: false,
    attempt: 0,
  };
}

/** 0.8 (bug 2/7, review): whether the APK is being CHECKED right now — every byte is in
 *  and the core has not yet said it is verified. One reader for the whole UI: the sheet's
 *  stage, rail and buttons, the home banner and the Settings row all ask this, so none of
 *  them can say "downloading" while another says "verifying". */
export function isVerifying(s: Pick<UpdaterState, "step" | "progress">): boolean {
  return s.step === "verifying" || (s.step === "downloading" && s.progress != null && s.progress >= 1);
}

function readLater(): string | null {
  try {
    const v = JSON.parse(localStorage.getItem(LATER_KEY) ?? "null") as { version?: string } | null;
    return v?.version ?? null;
  } catch {
    return null;
  }
}

export function reduceUpdater(s: UpdaterState, a: UpdaterAction): UpdaterState {
  switch (a.type) {
    case "check":
      // 1.2 (bug 2): a check never comes over an update that is in hand — a download in
      // flight or paused. It used to turn a paused download into "checking" and then
      // "available": the Resume was gone and the user was left on Settings.
      if (s.step === "downloading" || s.step === "verifying" || s.step === "paused" || s.step === "installing" || s.step === "awaiting") return s;
      // 1.2 (bug 3): the welcome after an update is the user's to close. The 5 s automatic
      // check used to come over it and its answer redrew the open sheet as "You're on the
      // latest version · Checked today" — a sheet nobody asked for.
      if (s.step === "installed" && !a.manual) return s;
      // An automatic check never opens anything: what it finds is the banner's to say.
      // 1.4 (review): while the sheet is open on a check the USER asked for, an automatic
      // check (the 5 s launch one, on a slow line) must not take it over — its answer then
      // read as nobody's and the sheet went blank. The manual flag stays with an open sheet.
      if (!a.manual) return { ...s, step: s.open ? s.step : "checking", error: null, manual: s.manual, open: s.open };
      return { ...s, step: "checking", error: null, manual: true, open: true };
    case "check_failed":
      // Quiet for an automatic check (offline is normal); said, with a way forward, for a
      // manual one. 1.2 (bug 3): never over the welcome either.
      if (s.step === "installed") return s;
      return s.manual
        ? { ...s, step: "error", error: a.reason, open: s.open }
        : { ...s, step: "idle", manual: false };
    case "up_to_date":
      // 1.2 (bug 3): an answer to the automatic check never comes over the welcome (it was
      // asked before the sheet opened, and lands after).
      if (s.step === "installed" && !s.manual) return s;
      return { ...s, step: "up_to_date", info: null, banner: false, manual: false, checkedAt: Date.now() };
    case "update_available": {
      // 1.2 (bug 3): the automatic check's answer lands as the banner, never over the welcome.
      if (s.step === "installed") return { ...s, checkedAt: Date.now() };
      // Never the same version, never a downgrade, whatever the server says.
      const current = a.current ?? a.info.current;
      // Not newer, or newer in the other direction (a downgrade): no update.
      if (!androidVersionNewer(a.info.version, current)) {
        return { ...s, step: s.manual ? "up_to_date" : "idle", manual: false };
      }
      // 1.4: "Not now" puts a release off for the automatic check (the banner stays quiet
      // for it). A check the USER asked for is always answered: App updates used to say
      // "Checking…" and then nothing, for as long as that release was the latest, and only
      // Clear data brought the sheet back.
      if (!s.manual && s.later === a.info.version) {
        // 1.4 (review): a LATE automatic answer must not close a download sheet the user
        // opened — only a release nobody is looking at goes quiet.
        if (s.step === "available") return { ...s, checkedAt: Date.now() };
        return { ...s, step: "idle", banner: false, manual: false };
      }
      return {
        ...s,
        step: "available",
        // A later answer for the same release never knows less than the one before: a cached
        // check (GitHub answers 304) may come without the notes or the date, and those must not
        // erase what the sheet already shows. A different release starts clean.
        info: mergeInfo(s.info, a.info),
        error: null,
        open: s.manual,
        banner: !s.manual,
        manual: false,
        checkedAt: Date.now(),
      };
    }
    case "download": {
      // A retry after a break-off resumes: the numbers start at what is already on disk, and
      // the first progress event will say where that is. 1.2 (bug 2): what is on disk is
      // KNOWN when the store is paused — it is kept, so the sheet never reads 0 % for the
      // 94 % that are already there while the device answers.
      const resuming = s.step === "paused" && s.received > 0 && s.progress != null;
      return {
        ...s,
        step: "downloading",
        progress: resuming ? s.progress : null,
        received: resuming ? s.received : 0,
        total: resuming && s.total > 0 ? s.total : (s.info?.size ?? 0),
        speed: 0,
        eta: 0,
        error: null,
        attempt: s.attempt + 1,
      };
    }
    case "resume_state":
      // The device has a paused download on disk and this page's memory does not: the same
      // calm state a pause leaves, with the percent and the size as they really are.
      return {
        ...s,
        step: "paused",
        info: s.info ?? { version: a.version, current: "", notes: null, size: a.total, publishedAt: null, canInstall: true },
        received: a.received,
        total: a.total,
        progress: a.total > 0 ? Math.min(1, a.received / a.total) : null,
        speed: 0,
        eta: 0,
        error: "download_paused",
        open: true,
        banner: false,
        manual: false,
      };
    case "progress": {
      if (s.step !== "downloading" && s.step !== "verifying") return s;
      const progress = a.total > 0 ? Math.min(1, a.received / a.total) : null;
      const next = {
        ...s,
        received: Math.max(s.received, a.received),
        total: a.total || s.total,
        progress: progress === null ? null : Math.max(s.progress ?? 0, progress),
        // 0.8 (bug 7): the speed is the sheet's own smoothed reading; the time left is
        // derived from it and the bytes that remain, never taken from the device's guess.
        speed: a.speed ?? 0,
        eta: a.eta ?? 0,
      };
      // 0.8 (bug 2): all the bytes in is still the download (at 100 %) until the core says
      // the APK is verified (`downloaded`). The sheet reads "verifying" off the progress.
      return next;
    }
    // 1.0.0 (the phone): an answer belongs to the download it was asked of. One that was
    // cancelled (its sheet closed) answers later anyway — "paused" (Cancel presses the pause
    // switch), "cancelled", a failure, even "downloaded" — and used to reopen the closed sheet
    // on it, or land on the download that came after it. Only the download in flight has an
    // answer to hear, and an answer that names another download is not this one's.
    case "downloaded":
      if (s.step !== "downloading" || (a.attempt != null && a.attempt !== s.attempt)) return s;
      // The core verified the APK (this app, signed alike) before saying so: it is ready.
      return { ...s, step: "ready", progress: 1, received: s.total, speed: 0, eta: 0, readyPath: a.path };
    case "download_failed":
      if (s.step !== "downloading" || (a.attempt != null && a.attempt !== s.attempt)) return s;
      return { ...s, step: "error", error: a.reason, readyPath: null, progress: null, speed: 0, eta: 0, open: true, banner: false };
    case "download_paused":
      if (s.step !== "downloading" || (a.attempt != null && a.attempt !== s.attempt)) return s;
      // The connection broke but what arrived is kept (the core resumes from it): a calm
      // state with the reason and a Resume, not a red error.
      return { ...s, step: "paused", error: a.reason, speed: 0, eta: 0, open: true, banner: false };
    case "resume":
      return s.step === "paused" ? reduceUpdater({ ...s, error: null }, { type: "download" }) : s;
    case "install":
      // The APK is NOT taken here: it stays ready until the installer has answered, so a
      // cancelled or failed install finds it still there.
      return s.readyPath ? { ...s, step: "installing", installNote: null } : s;
    case "installer_open":
      return s.step === "installing" ? { ...s, step: "awaiting" } : s;
    case "install_failed":
      // The launcher itself refused: nothing was asked of the user, so the sheet says why and
      // stays on Ready with the same APK.
      return { ...s, step: "ready", installNote: a.reason, open: true };
    case "install_result":
      if (a.outcome === "installed") return { ...initialUpdater(), later: s.later };
      if (s.step !== "awaiting" && s.step !== "installing") return s;
      // Cancelled, refused or failed in the system dialog: back to Ready, the APK still there.
      return {
        ...s,
        step: "ready",
        installNote: a.outcome === "needs_permission" ? "needs_permission" : "cancelled",
        open: true,
      };
    case "install_timeout":
      return s.step === "awaiting" ? { ...s, step: "ready", installNote: "timeout", open: true } : s;
    case "needs_permission":
      // Its own state, not a note on Ready: the sheet explains and offers the settings screen.
      return { ...s, step: "permission", installNote: null, open: true };
    case "permission_granted":
      // Back from Settings with the permission: the same APK, straight to the installer.
      return s.step === "permission" && s.readyPath ? { ...s, step: "installing", installNote: null } : s;
    case "permission_denied":
      // Came back without allowing it: the APK is still there, said on Ready.
      return s.step === "permission" ? { ...s, step: "ready", installNote: "needs_permission" } : s;
    case "installed":
      // The new version is running: a short welcome with what is new, once.
      return { ...initialUpdater(), step: "installed", info: a.info ?? null, open: true, later: s.later };
    case "dismiss_welcome":
      return s.step === "installed" ? { ...initialUpdater(), later: s.later } : s;
    case "retry":
      return s.info ? { ...reduceUpdater({ ...s, step: "idle" }, { type: "download" }), open: true } : { ...s, step: "idle", error: null };
    case "later":
      saveLater(s.info?.version ?? null);
      return { ...s, step: "idle", open: false, banner: false, later: s.info?.version ?? null };
    case "open_sheet":
      return s.step === "idle" || s.step === "up_to_date" ? s : { ...s, open: true, banner: false };
    case "close":
      // A download in flight goes on; the banner shows it. A paused one waits on the banner too.
      return s.step === "downloading" || s.step === "verifying" || s.step === "installing" || s.step === "awaiting" || s.step === "paused"
        ? { ...s, open: false, banner: true }
        : { ...s, open: false };
    default:
      return s;
  }
}

/** What is known about a release after two answers: the newer one's, with anything it left
 *  blank taken from the earlier one when both describe the same release. */
function mergeInfo(earlier: UpdateInfo | null, latest: UpdateInfo): UpdateInfo {
  if (!earlier || earlier.version !== latest.version) return latest;
  const notes = latest.notes?.trim() ? latest.notes : earlier.notes;
  const publishedAt = latest.publishedAt ?? earlier.publishedAt;
  const size = latest.size || earlier.size;
  return { ...latest, notes, publishedAt, size };
}

function saveLater(version: string | null) {
  try {
    if (version) localStorage.setItem(LATER_KEY, JSON.stringify({ version }));
    else localStorage.removeItem(LATER_KEY);
  } catch {
    // Storage full or forbidden: "Later" lasts for this run, then.
  }
}

/** The store the UI reads. Actions go through the reducer. */
export const useUpdater = create<UpdaterState>(() => initialUpdater());

export function dispatch(a: UpdaterAction) {
  useUpdater.setState(reduceUpdater(useUpdater.getState(), a));
}

/** The next state (for the tests and for the store): `reduceUpdater`. */
export function nextUpdater(s: UpdaterState, a: UpdaterAction): UpdaterState {
  return reduceUpdater(s, a);
}

/** What the sheet's title says in a step. */
export function updaterStepLabel(step: UpdaterStep): string {
  switch (step) {
    case "checking":
      return t("Checking for updates…");
    case "up_to_date":
      return t("You're on the latest version");
    case "available":
      return t("Update available");
    case "downloading":
      return t("Downloading update");
    case "verifying":
      return t("Verifying…");
    case "ready":
      return t("Ready to install");
    case "installing":
      return t("Installing…");
    case "awaiting":
      return t("Confirm the install");
    case "paused":
      return t("Download paused");
    case "permission":
      return t("One more thing");
    case "installed":
      return t("Rism is up to date");
    case "error":
      return t("Couldn't update");
    default:
      return t("Rism is up to date");
  }
}

/** Whether an automatic check is due now: at most one a day, and never while an update is
 * in flight (a download, a ready APK or the installer would be disturbed). */
export function shouldAutoCheck(
  env: { lastCheckAt: number; now: number },
  idle: boolean,
  everyMs = 24 * 60 * 60 * 1000,
): boolean {
  return idle && env.now - env.lastCheckAt >= everyMs;
}
