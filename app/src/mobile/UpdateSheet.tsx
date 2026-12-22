// The update sheet: what the user sees, and what each button does. The state is the pure
// machine in `updaterStore`; this connects it to the device (the download's progress events,
// the installer, the just-in-time install permission).
import { useEffect } from "react";
import { t } from "../lib/i18n";
import { api, onAppEvent } from "../lib/api";
import { BottomSheet } from "./BottomSheet";
import { UpdateActions, UpdateBody, RELEASES_URL, humanizeError, type UpdaterView } from "./UpdateBody";
import { dispatch, updaterStepLabel, useUpdater, type UpdaterState } from "./updaterStore";
import { openUrl } from "../lib/links";

/** How long the sheet waits for the user to answer the system installer before it goes back
 *  to Ready (the APK is still there; Install can be tapped again). */
export const INSTALL_WAIT_MS = 120_000;

/** Marks the sheet body that holds an update as scrolling (`upd-scrolls`) while its content is
 *  taller than it is. Reads layout once per state change and on resize; never on scroll. */
function useBodyScrollFade(open: boolean, step: UpdaterState["step"]) {
  useEffect(() => {
    if (!open) return;
    let frame = 0;
    const body = () =>
      Array.from(document.querySelectorAll<HTMLElement>(".m-sheet .m-sheet__body")).find((el) => el.querySelector(".upd"));
    const measure = () => {
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(() => {
        const el = body();
        if (el) el.classList.toggle("upd-scrolls", el.scrollHeight > el.clientHeight + 2);
      });
    };
    measure();
    const ro = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(measure);
    const el = body();
    if (el && ro) ro.observe(el);
    window.addEventListener("resize", measure);
    return () => {
      cancelAnimationFrame(frame);
      ro?.disconnect();
      window.removeEventListener("resize", measure);
    };
  }, [open, step]);
}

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
      return { step: "ready", note: s.installNote };
    case "installing":
      return { step: "installing" };
    case "awaiting":
      return { step: "awaiting" };
    case "error":
      return { step: "error", message: humanizeError(s.error), canRetry: s.info != null };
    default:
      return null;
  }
}

export function UpdateSheet({ open, onClose }: { open: boolean; onClose: () => void }) {
  const state = useUpdater();
  const view = viewOf(state);
  // The sheet's body fades at its edge only while it really scrolls (a long release note
  // under the fixed footer). One observer, re-armed when the state changes the content.
  useBodyScrollFade(open, state.step);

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

  // Back from the system installer (or the "install unknown apps" screen): ask the device
  // what became of the install. A cancelled dialog is a way back to Ready, never a dead end.
  useEffect(() => {
    if (state.step !== "awaiting") return;
    let alive = true;
    let settled = false;
    const settle = async () => {
      if (settled) return;
      let outcome: string;
      try {
        outcome = await api.installUpdateStatus();
      } catch {
        return; // the bridge is not there yet: try again on the next resume
      }
      if (!alive || settled) return;
      if (outcome === "pending") return; // still away: wait for a later resume
      settled = true;
      dispatch({ type: "install_result", outcome: outcome as "installed" | "not_installed" | "needs_permission" });
    };
    const onResume = () => void settle();
    window.addEventListener("rism:resume", onResume);
    void settle();
    // The user may never come back (the installer crashed, the phone was locked): the sheet
    // must not sit on "Confirm the install" for ever.
    const timer = window.setTimeout(() => dispatch({ type: "install_timeout" }), INSTALL_WAIT_MS);
    return () => {
      alive = false;
      window.removeEventListener("rism:resume", onResume);
      window.clearTimeout(timer);
    };
  }, [state.step]);

  const install = async () => {
    dispatch({ type: "install" });
    try {
      await api.installUpdate();
      // The system dialog is up. Nothing is settled until the user answers it.
      dispatch({ type: "installer_open" });
    } catch (e) {
      const message = String(e);
      if (!message.includes("needs_install_permission")) {
        // The launcher itself refused: say why, keep the APK, stay on Ready.
        dispatch({ type: "install_failed", reason: message });
        return;
      }
      // Just-in-time permission: the system screen for "install unknown apps". The command
      // returns when the user is back; it reports what was really granted.
      const granted = await api.mobileRequestAndroidPermission("installPackages").catch(() => false);
      if (granted) {
        try {
          await api.installUpdate();
          dispatch({ type: "installer_open" });
        } catch (e2) {
          dispatch({ type: "install_failed", reason: String(e2) });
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
  const actions = {
    onDownload: () => void download(),
    onInstall: () => void install(),
    onCancel: () => void cancel(),
    onRetry: () => void download(),
    onReleases: () => void openUrl(RELEASES_URL),
  };
  return (
    <BottomSheet
      open={open}
      title={t(updaterStepLabel(state.step))}
      onClose={() => {
        dispatch({ type: "close" });
        onClose();
      }}
      // The buttons sit in the sheet's fixed footer: a long release note scrolls, the one
      // button the user needs never leaves the screen.
      footer={<UpdateActions view={view} {...actions} />}
    >
      <UpdateBody view={view} />
    </BottomSheet>
  );
}
