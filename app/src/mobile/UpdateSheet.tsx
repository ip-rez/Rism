// The update sheet: what the user sees, and what each button does. The state is the pure
// machine in `updaterStore`; this connects it to the device (the download's progress events,
// the installer, the just-in-time install permission).
import { useEffect } from "react";
import { t } from "../lib/i18n";
import { api, onAppEvent } from "../lib/api";
import { BottomSheet } from "./BottomSheet";
import { UpdateBody, RELEASES_URL, humanizeError, type UpdaterView } from "./UpdateBody";
import { dispatch, updaterStepLabel, useUpdater, type UpdaterState } from "./updaterStore";
import { openUrl } from "../lib/links";

/** What the sheet draws for a state. */
export function viewOf(s: UpdaterState): UpdaterView | null {
  switch (s.step) {
    case "checking":
      return { step: "checking" };
    case "up_to_date":
      return { step: "up_to_date", current: s.info?.current ?? "" };
    case "available":
      return s.info ? { step: "available", info: s.info } : null;
    case "downloading":
      return { step: "downloading", received: s.received, total: s.total, progress: s.progress, verifying: false };
    case "verifying":
      return { step: "verifying", received: s.received, total: s.total, progress: s.progress, verifying: true };
    case "ready":
      return { step: "ready" };
    case "installing":
      return { step: "installing" };
    case "error":
      return { step: "error", message: humanizeError(s.error), canRetry: s.info != null };
    default:
      return null;
  }
}

export function UpdateSheet({ open, onClose }: { open: boolean; onClose: () => void }) {
  const state = useUpdater();
  const view = viewOf(state);

  // The download's progress comes from the device as it goes (even when the sheet is closed
  // and the download continues behind the home banner).
  useEffect(() => {
    let off: (() => void) | undefined;
    let alive = true;
    void onAppEvent<[number, number]>("update-progress", ([received, total]) => {
      dispatch({ type: "progress", received, total });
    }).then((unlisten) => {
      if (alive) off = unlisten;
      else unlisten();
    });
    return () => {
      alive = false;
      off?.();
    };
  }, []);

  const download = async () => {
    dispatch({ type: "download" });
    try {
      const path = await api.downloadUpdate();
      dispatch({ type: "downloaded", path });
    } catch (e) {
      dispatch({ type: "download_failed", reason: String(e) });
    }
  };

  const install = async () => {
    dispatch({ type: "install" });
    try {
      await api.installUpdate();
      dispatch({ type: "installed" });
    } catch (e) {
      const message = String(e);
      if (!message.includes("needs_install_permission")) {
        dispatch({ type: "download_failed", reason: message });
        return;
      }
      // Just-in-time: the system screen for "install unknown apps", then the installer.
      const granted = await api.mobileRequestAndroidPermission("installPackages").catch(() => false);
      if (granted) {
        try {
          await api.installUpdate();
          dispatch({ type: "installed" });
        } catch (e2) {
          dispatch({ type: "needs_permission" });
        }
      } else {
        dispatch({ type: "needs_permission" });
      }
    }
  };

  const cancel = async () => {
    dispatch({ type: "later" });
    await api.discardUpdate().catch(() => {});
    onClose();
  };

  if (!view) return null;
  return (
    <BottomSheet
      open={open}
      title={t(updaterStepLabel(state.step))}
      onClose={() => {
        dispatch({ type: "close" });
        onClose();
      }}
    >
      <UpdateBody
        view={view}
        onDownload={() => void download()}
        onInstall={() => void install()}
        onCancel={() => void cancel()}
        onRetry={() => void download()}
        onReleases={() => void openUrl(RELEASES_URL)}
      />
    </BottomSheet>
  );
}
