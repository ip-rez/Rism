// The update sheet: what the user sees, and what each button does. The state is the pure
// machine in `updaterStore`; this connects it to the device: the download's progress events
// (from which the speed and the time left are read), the pause and its resume, the
// installer, the just-in-time install permission, and the welcome after an update.
import { useEffect, useRef } from "react";
import { t } from "../lib/i18n";
import { api, onAppEvent } from "../lib/api";
import { BottomSheet } from "./BottomSheet";
import { UpdateActions, UpdateBody, RELEASES_URL, deriveEta, type UpdaterView } from "./UpdateBody";
import { dispatch, isVerifying, updaterStepLabel, useUpdater, type UpdaterState } from "./updaterStore";
import { openUrl } from "../lib/links";
import { haptic } from "./haptics";
import { rememberInstalled } from "./UpdateBanner";

/** How long the sheet waits for the user to answer the system installer before it goes back
 *  to Ready (the APK is still there; Install can be tapped again). */
export const INSTALL_WAIT_MS = 120_000;

/** After this long without a progress event, the speed reads as zero (the line may be stalled). */
const SPEED_STALE_MS = 4_000;

/** 0.8 (bug 7): the speed read over a WINDOW of the samples, not two of them. One interval
 *  between two reports says nothing about a line (a chunk boundary makes it 20× too fast or
 *  too slow): the bytes of the last ~3 s are divided by their own time. Pure: the tests
 *  feed it the samples. */
export interface Smoothed {
  /** The samples still in the window: `[at ms, received bytes]`, oldest first. */
  window: Array<[number, number]>;
  /** The smoothed rate, bytes a second (0 until the window spans at least 500 ms). */
  speed: number;
}

/** How much of the recent samples the speed is read over. */
export const SPEED_WINDOW_MS = 3_000;
/** The first reading waits for this much time, so one burst is never "the speed". */
const SPEED_MIN_SPAN_MS = 500;

export type ProgressSample = { received: number; total: number; speed: number; eta: number | undefined };

/** 1.2 (performance): one store update a frame, whatever the line does. The core reports a
 *  sample after EVERY chunk it reads (500–4000 for one APK on a fast line), and the sheet
 *  used to dispatch — and so re-render itself, its motion shell and its footer — once per
 *  sample. Every sample still feeds the smoothed speed (a reading over a window needs them
 *  all); only the SHOWING is coalesced to one a frame, and the last sample is always the one
 *  shown. Pure over its clock: the tests drive `flush`. */
export function createProgressCoalescer(
  show: (s: ProgressSample) => void,
  now: () => number = () => performance.now(),
  schedule: ((run: () => void) => number) | null = typeof requestAnimationFrame === "function"
    ? (run) => requestAnimationFrame(run)
    : null,
) {
  let smooth: Smoothed | null = null;
  let pending: ProgressSample | null = null;
  let frame = 0;
  const deliver = () => {
    frame = 0;
    const s = pending;
    pending = null;
    if (s) show(s);
  };
  return {
    /** Feeds one sample from the device. */
    push(received: number, total: number) {
      smooth = smoothedRate(smooth, received, now());
      const eta = deriveEta(received, total, smooth.speed);
      pending = { received, total, speed: smooth.speed, eta: eta ?? undefined };
      if (!frame && schedule) frame = schedule(deliver);
    },
    /** A new download, or a resume: the speed is measured from the next sample on. */
    restart() {
      smooth = null;
    },
    /** Shows what is waiting now (the end of a burst, or before the sheet goes away). */
    flush: () =>
      new Promise<void>((resolve) => {
        if (frame && cancel) cancel(frame);
        deliver();
        resolve();
      }),
    stop() {
      if (frame && cancel) cancel(frame);
      frame = 0;
      pending = null;
    },
  };
  function cancel(_id: number) {
    if (typeof cancelAnimationFrame === "function") cancelAnimationFrame(_id);
  }
}

export function smoothedRate(prev: Smoothed | null, received: number, at: number): Smoothed {
  const lastAt = prev?.window[prev.window.length - 1]?.[0] ?? 0;
  // A new download (or a resume): the bytes on disk are a starting point, not a burst.
  // 0.8 (review): a STALL is the same — after a gap longer than half the window the line
  // was not running, and counting the gap as time would report a crawl (4 MB/s → 0.3 MB/s)
  // until the stall scrolled out. The window starts over from this sample.
  if (!prev || received < prev.window[prev.window.length - 1]?.[1] || at - lastAt > SPEED_WINDOW_MS / 2) {
    return { window: [[at, received]], speed: 0 };
  }
  const window = ([...prev.window, [at, received]] as Array<[number, number]>).filter(
    ([t]) => at - t <= SPEED_WINDOW_MS,
  );
  const first = window[0];
  const span = (at - first[0]) / 1000;
  const speed = span >= SPEED_MIN_SPAN_MS / 1000 ? (received - first[1]) / span : 0;
  return { window, speed };
}

/** Marks the sheet body that holds an update as scrolling (`upd-scrolls`) while its content is
 *  taller than it is. Reads layout once per state change and on resize; never on scroll. */
function useBodyScrollFade(open: boolean, step: UpdaterState["step"], notes: string | null | undefined) {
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
    // `notes` too: a longer note can arrive for the same release (a cached check answers
    // without them, a fresh one with them) without the step changing.
  }, [open, step, notes]);
}

/** What the sheet draws for a state. */
export function viewOf(s: UpdaterState): UpdaterView | null {
  switch (s.step) {
    case "checking":
      return { step: "checking" };
    case "up_to_date":
      return { step: "up_to_date", current: s.info?.current ?? "", checkedAt: s.checkedAt };
    case "available":
      return s.info ? { step: "available", info: s.info } : null;
    case "downloading":
    case "verifying":
      return {
        // 0.8 (review): the sheet draws "verifying" the moment every byte is in (the core
        // still checks the APK) — one fact read by the stage, the rail, the buttons, the
        // banner and the Settings row (`isVerifying`).
        step: isVerifying(s) ? "verifying" : "downloading",
        received: s.received,
        total: s.total,
        progress: s.progress,
        speed: s.speed,
        eta: s.eta,
      };
    case "paused":
      return { step: "paused", received: s.received, total: s.total, progress: s.progress, reason: s.error ?? "" };
    case "permission":
      return { step: "permission" };
    case "ready":
      return { step: "ready", info: s.info, note: s.installNote };
    case "installing":
      return { step: "installing" };
    case "awaiting":
      return { step: "awaiting" };
    case "installed":
      return { step: "installed", info: s.info };
    case "error":
      return { step: "error", message: s.error ?? "", canRetry: s.info != null };
    default:
      return null;
  }
}

export function UpdateSheet({ open, onClose }: { open: boolean; onClose: () => void }) {
  const state = useUpdater();
  const view = viewOf(state);
  // The sheet's body fades at its edge only while it really scrolls (a long release note
  // under the fixed footer). One observer, re-armed when the state changes the content.
  useBodyScrollFade(open, state.step, state.info?.notes);

  // The download's progress comes from the device as it goes (even when the sheet is closed
  // and the download continues behind the home banner). 0.8 (bug 7): the speed is read over
  // a window of the samples (`smoothedRate`), never off the last two — the pair-reading made
  // it swing between 92 KB/s and 39 MB/s on a steady line, and the time left with it. A new
  // download or a resume starts the window over.
  const coalesce = useRef<ReturnType<typeof createProgressCoalescer> | null>(null);
  useEffect(() => {
    let off: (() => void) | undefined;
    let alive = true;
    let stale = 0;
    const c = createProgressCoalescer((s) => {
      dispatch({ type: "progress", received: s.received, total: s.total, speed: s.speed, eta: s.eta });
      // No event for a while: the speed is not "the last one for ever".
      window.clearTimeout(stale);
      if (s.speed > 0) stale = window.setTimeout(() => dispatch({ type: "progress", received: s.received, total: s.total, speed: 0, eta: 0 }), SPEED_STALE_MS);
    });
    coalesce.current = c;
    void onAppEvent<[number, number]>("update-progress", ([received, total]) => c.push(received, total)).then(
      (unlisten) => {
        if (alive) off = unlisten;
        else unlisten();
      },
    );
    return () => {
      alive = false;
      off?.();
      c.stop();
      coalesce.current = null;
      window.clearTimeout(stale);
    };
  }, []);
  const step = state.step;
  useEffect(() => {
    // A new download, or a resume from paused: the speed is measured from the next sample on
    // (1.2: a resume keeps the bytes on disk, so "received === 0" is no longer the signal).
    if (step === "downloading") coalesce.current?.restart();
  }, [step]);

  const download = async () => {
    coalesce.current?.restart();
    await askDownload();
  };

  const pause = async () => {
    haptic("light");
    await api.pauseUpdate().catch(() => {});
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
      // The app is about to be replaced: the verified APK on disk and the update kept for a
      // resume are of no further use.
      if (outcome === "installed") void api.discardUpdate().catch(() => {});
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

  const launch = async (): Promise<"open" | "needs_permission" | "failed"> => {
    try {
      await api.installUpdate();
      // The system dialog is up. Nothing is settled until the user answers it.
      dispatch({ type: "installer_open" });
      return "open";
    } catch (e) {
      const message = String(e);
      if (message.includes("needs_install_permission")) return "needs_permission";
      // The launcher itself refused: say why, keep the APK, stay on Ready.
      dispatch({ type: "install_failed", reason: message });
      return "failed";
    }
  };

  const install = async () => {
    haptic("light");
    dispatch({ type: "install" });
    // If this install goes through, the next start is a new version: remember what is new for it.
    const info = useUpdater.getState().info;
    if (info) rememberInstalled(info);
    const first = await launch();
    if (first !== "needs_permission") return;
    // Just-in-time permission: the system screen for "install unknown apps". The command
    // returns when the user is back; it reports what was really granted.
    dispatch({ type: "needs_permission" });
  };

  const openSettings = async () => {
    haptic("light");
    // The sheet shows the permission state while the system screen is up; the command
    // returns when the user comes back and says what was really granted.
    const granted = await api.mobileRequestAndroidPermission("installPackages").catch(() => false);
    if (granted) {
      dispatch({ type: "permission_granted" });
      await launch();
    } else {
      dispatch({ type: "permission_denied" });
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
    onRetry: () => void retryFor(view),
    onReleases: () => void openUrl(RELEASES_URL),
    onPause: () => void pause(),
    onResume: () => void download(),
    onOpenSettings: () => void openSettings(),
    onDismiss: () => {
      dispatch({ type: "dismiss_welcome" });
      onClose();
    },
  };
  return (
    <BottomSheet
      open={open}
      // The stage inside the body says where things stand, in large type; the header would
      // only repeat it. It still names the dialog for screen readers.
      // 0.8 (review): the dialog's accessible name comes from the VIEW's step — at 100 %
      // the store still says `downloading` while the sheet says "Verifying…", and TalkBack
      // must announce what the user sees.
      title={t(updaterStepLabel(view.step))}
      quietHeader
      onClose={() => {
        dispatch({ type: "close" });
        onClose();
      }}
      // The buttons sit in the sheet's fixed footer: a long release note scrolls, the one
      // button the user needs never leaves the screen.
      // 0.8 (bug 2, review): the footer is the same box in every state — a reserved row for
      // the buttons, kept when a state has none (it used to collapse to its padding).
      footer={
        <div className="upd-footer">
          <UpdateActions view={view} {...actions} />
        </div>
      }
    >
      <UpdateBody view={view} />
    </BottomSheet>
  );
}

/** What "Retry" does after a failure: a failed check is checked again, a failed download is
 *  downloaded again (from the bytes already on disk, when there are any — the core resumes). */
function retryFor(view: UpdaterView): void {
  const s = useUpdater.getState();
  if (view.step === "error" && !s.info) {
    // Nothing was found to download (the check itself failed): check again.
    dispatch({ type: "check", manual: true });
    void api
      .checkUpdate()
      .then((info) => dispatch(info ? { type: "update_available", info } : { type: "up_to_date" }))
      .catch((e) => dispatch({ type: "check_failed", reason: String(e) }));
    return;
  }
  void askDownload("retry");
}

/** Asks the device for the update and brings its answer back (1.0.0). The answer belongs to
 *  the download this call started and to no other: the download's number is read right after
 *  the dispatch that starts it — before it, it would be the last download's, and the answer
 *  to this one would be thrown away (the sheet sat on "downloading" for good). */
export async function askDownload(start: "download" | "retry" = "download"): Promise<void> {
  dispatch({ type: start });
  const attempt = useUpdater.getState().attempt;
  try {
    const path = await api.downloadUpdate();
    dispatch({ type: "downloaded", path, attempt });
    haptic("success");
  } catch (e) {
    const message = String(e);
    // A pause is not a failure: the bytes that arrived are kept and the sheet says so.
    if (message.includes("download_paused")) dispatch({ type: "download_paused", reason: message, attempt });
    else dispatch({ type: "download_failed", reason: message, attempt });
  }
}
