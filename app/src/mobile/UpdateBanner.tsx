// The unobtrusive home-screen banner: an update is waiting, or downloading in the background.
// One line, two actions, dismissible — never a modal on launch.
import { t } from "../lib/i18n";
import { api, inTauri } from "../lib/api";
import { Icon } from "../design/icons";
import { formatBytes } from "../lib/format";
import { haptic } from "./haptics";
import { dispatch, reduceUpdater, useUpdater } from "./updaterStore";
import type { MobileSheet } from "./mobileStore";

export function UpdateBanner({ openSheet }: { openSheet: (sheet: MobileSheet) => void }) {
  const s = useUpdater();
  if (!s.banner || !s.info) return null;
  const downloading = s.step === "downloading" || s.step === "verifying";
  const pct = s.progress == null ? null : Math.round(s.progress * 100);
  return (
    <div className="m-perm-banner upd-banner" role="status">
      <span className="m-perm-banner__icon" aria-hidden="true">
        <Icon name="download" size={16} />
      </span>
      <span className="m-perm-banner__text m-tnum">
        {downloading
          ? s.step === "verifying"
            ? t("Verifying update…")
            : t("Updating {pct} % · {received}", { pct: pct ?? "…", received: formatBytes(s.received) })
          : t("Rism {version} is ready", { version: s.info.version })}
      </span>
      <button
        type="button"
        className="m-btn m-btn--sm m-btn--tonal"
        onClick={() => {
          haptic("light");
          openSheet({ kind: "update" });
        }}
      >
        {downloading ? t("View") : t("Update")}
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
  const busy = s.step === "downloading" || s.step === "verifying" || s.step === "ready" || s.step === "installing";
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
