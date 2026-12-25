// The unobtrusive home-screen banner: an update is waiting, downloading or paused. One line,
// two actions, dismissible — never a modal on launch. The automatic check lives here too.
import { ltr, t } from "../lib/i18n";
import { api, inTauri, type UpdateInfo } from "../lib/api";
import { Icon } from "../design/icons";
import { formatBytes } from "../lib/format";
import { haptic } from "./haptics";
import { androidVersionNewer, dispatch, isVerifying, reduceUpdater, useUpdater, type UpdaterState } from "./updaterStore";
import type { MobileSheet } from "./mobileStore";

/** Where the release that was just installed is kept, so the next start can say what is new. */
export const INSTALLED_KEY = "rism.installed.v1";

export function UpdateBanner({ openSheet }: { openSheet: (sheet: MobileSheet) => void }) {
  const s = useUpdater();
  if (!s.banner || !s.info) return null;
  const verifying = isVerifying(s);
  const downloading = s.step === "downloading" || s.step === "verifying";
  const paused = s.step === "paused";
  const pct = s.progress == null ? null : Math.round(s.progress * 100);
  return (
    <div className={`m-perm-banner upd-banner${paused ? " is-paused" : ""}`} role="status">
      <span className="m-perm-banner__icon" aria-hidden="true">
        <Icon name={paused ? "pause" : "download"} size={16} />
      </span>
      <span className="m-perm-banner__text m-tnum">
        {downloading
          ? verifying
            ? t("Verifying update…")
            : t("Updating {pct} % · {received}", { pct: ltr(pct ?? "…"), received: ltr(formatBytes(s.received)) })
          : paused
            ? t("Update paused at {pct} %", { pct: ltr(pct ?? 0) })
            : t("Rism {version} is ready", { version: ltr(s.info.version) })}
      </span>
      <button
        type="button"
        className="m-btn m-btn--sm m-btn--tonal"
        onClick={() => {
          haptic("light");
          openSheet({ kind: "update" });
        }}
      >
        {downloading || paused ? t("View") : t("Update")}
      </button>
      {downloading ? null : (
        <button
          type="button"
          className="m-icon-btn m-icon-btn--ghost"
          style={{ width: 44, height: 44 }}
          aria-label={t("Later")}
          onClick={() => {
            haptic("light");
            dispatch({ type: "later" });
          }}
        >
          <Icon name="close" size={16} />
        </button>
      )}
    </div>
  );
}

let lastCheckAt = 0;

/** Looks for a newer release by itself: once a day, quietly. A download, a ready APK or
 * the installer in flight is never disturbed. */
export function autoCheck(): void {
  if (!inTauri) return;
  const s = useUpdater.getState();
  // 1.2 (bug 3): the welcome after an update is not disturbed by a check either.
  const busy = s.step === "downloading" || s.step === "verifying" || s.step === "ready" || s.step === "installing" || s.step === "paused" || s.step === "installed";
  if (busy) return;
  const now = Date.now();
  if (now - lastCheckAt < 24 * 60 * 60 * 1000 && lastCheckAt > 0) return;
  lastCheckAt = now;
  // The core already throttles (an ETag a day): this keeps the UI from asking at all.
  useUpdater.setState((prev) => reduceUpdater(prev, { type: "check", manual: false }));
  void api
    .checkUpdate()
    .then((info) => {
      useUpdater.setState((prev) =>
        reduceUpdater(
          prev,
          info ? { type: "update_available", info } : { type: "up_to_date" },
        ),
      );
    })
    .catch((e) => {
      // Offline, filtered or rate-limited: nothing to say for a check nobody asked for.
      useUpdater.setState((prev) => reduceUpdater(prev, { type: "check_failed", reason: String(e) }));
    });
}

/** The manual check from Settings: says what it found, or why it couldn't. */
export async function manualCheck(openSheet: (sheet: MobileSheet) => void): Promise<void> {
  dispatch({ type: "check", manual: true });
  openSheet({ kind: "update" });
  try {
    const info = await api.checkUpdate();
    if (info) dispatch({ type: "update_available", info });
    else dispatch({ type: "up_to_date" });
  } catch (e) {
    dispatch({ type: "check_failed", reason: String(e) });
  }
  lastCheckAt = Date.now();
}

/** Opens the updater from Settings: an update already in hand (found, downloading, paused,
 *  ready) shows where it is; nothing in hand means a fresh check. 1.2 (bug 2): between the
 *  two, the device is asked whether a paused download is still on disk — its `.part` outlives
 *  this page's memory. The 1.1 phone lost the paused download that way: App updates went to
 *  Checking, GitHub said "available", and there was no Resume anywhere. */
export async function openUpdate(openSheet: (sheet: MobileSheet) => void): Promise<void> {
  const s = useUpdater.getState();
  // Everything with an update in hand shows where it is — the installer steps too (a tap
  // on App updates while the system dialog is up must not start a check behind it).
  if (IN_HAND.has(s.step)) {
    haptic("light");
    dispatch({ type: "open_sheet" });
    openSheet({ kind: "update" });
    return;
  }
  // A second tap while the first is still asking: the one answer serves both.
  if (opening) return opening;
  opening = (async () => {
    const onDisk = await api.updateState().catch(() => null);
    if (onDisk && onDisk.received > 0 && onDisk.total > 0) {
      haptic("light");
      dispatch({ type: "resume_state", version: onDisk.version, received: onDisk.received, total: onDisk.total });
      openSheet({ kind: "update" });
      return;
    }
    await manualCheck(openSheet);
  })();
  try {
    await opening;
  } finally {
    opening = null;
  }
}
let opening: Promise<void> | null = null;

/** The steps that hold an update; App updates shows it, never checks over it. */
const IN_HAND: ReadonlySet<UpdaterState["step"]> = new Set([
  "available",
  "downloading",
  "verifying",
  "paused",
  "ready",
  "installing",
  "awaiting",
  "permission",
]);

/** Remembers the release that is about to be installed, for the welcome after the restart. */
export function rememberInstalled(info: UpdateInfo): void {
  try {
    localStorage.setItem(INSTALLED_KEY, JSON.stringify({ version: info.version, notes: info.notes ?? "", current: info.current }));
  } catch {
    // Storage full or forbidden: the welcome is simply skipped.
  }
}

/** 0.8 (bug 9): the release the user is now running — the app's own version name
 *  (`0.8-beta`). Known at start, before anything reads the remembered install. */
let runningVersion: string | null = null;
export function setRunningVersion(version: string | null): void {
  runningVersion = version;
}

/** The release that was just installed, for the welcome after the restart — read once.
 *  0.8 (bug 9): only when the app is really running that release now (its version name is
 *  the remembered one, or newer): an install the user cancelled left the note behind, and
 *  the next start of the OLD version must not say "updated". The note is forgotten either
 *  way, so a cancelled install is never announced later. */
export function forgetInstalled(running: string | null = runningVersion): UpdateInfo | null {
  try {
    const raw = localStorage.getItem(INSTALLED_KEY);
    if (!raw) return null;
    localStorage.removeItem(INSTALLED_KEY);
    const v = JSON.parse(raw) as Partial<UpdateInfo> | null;
    if (!v?.version) return null;
    // Still the version the update was downloaded on (or older): the install never happened.
    if (!running || (!androidVersionNewer(running, v.current ?? "") && running !== v.version)) return null;
    return {
      // The name the user knows ("0.8-beta" — what Settings shows), not the tag's SemVer.
      version: running,
      current: v.current ?? "",
      notes: v.notes ?? "",
      size: 0,
      publishedAt: null,
      canInstall: true,
    };
  } catch {
    return null;
  }
}
