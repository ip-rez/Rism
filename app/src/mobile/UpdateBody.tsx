// The update sheet: one surface for every state of getting a new version.
//
// DIRECTION (Operate): an update is a short journey with three stops — download, verify,
// install — and the sheet is a stage that keeps its shape while the journey moves. Rism's
// crystal mark sits at the top of every state inside a ring that fills as the bytes arrive;
// nothing above the fold changes size between states, so the sheet never jumps. The one
// moment the sheet owns is Verify → Ready: the ring closes, the accent turns to green and a
// check appears. Everything else stays quiet. The chrome is Rism's own (Inter, the app's
// accent, its surfaces, its icon set); colour does the two jobs it is for — where you are,
// and what to press next. Every error has a name, a sentence and a way forward; no state is
// a dead end, and no message is a bare word.
import { useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { Icon } from "../design/icons";
import { ltr, t } from "../lib/i18n";
import type { UpdateInfo } from "../lib/api";
import { formatBytes, formatDate } from "../lib/format";
import { AnimatedNumber, MobileProgressBar } from "./MobilePrimitives";

/** Where the APKs live, the repository the updater itself downloads from. */
export const RELEASES_URL = "https://github.com/ip-rez/Rism/releases";

/** The states the sheet draws; everything else is the caller's. */
export type UpdaterView =
  | { step: "checking" }
  | { step: "up_to_date"; current: string; checkedAt?: number }
  | { step: "available"; info: UpdateInfo }
  | {
      step: "downloading" | "verifying";
      received: number;
      total: number;
      progress: number | null;
      /** Kept from the first shape of this view; the step already says whether it is verifying. */
      verifying?: boolean;
      /** Bytes a second and seconds left, as the device reports them. */
      speed?: number;
      eta?: number;
    }
  /** The download broke off; what arrived is kept. */
  | { step: "paused"; received: number; total: number; progress: number | null; reason: string }
  | { step: "ready"; info?: UpdateInfo | null; note?: string | null }
  | { step: "installing" }
  | { step: "awaiting" }
  /** The install permission is not granted; the APK is ready. */
  | { step: "permission" }
  /** A new version just opened for the first time. */
  | { step: "installed"; info?: UpdateInfo | null }
  | { step: "error"; message: string; code?: ErrorCode; canRetry: boolean };

/** Why something failed, in the terms the sheet can act on. Stable; never a bare word. */
export type ErrorCode =
  | "offline"
  | "server"
  | "timeout"
  | "rate_limited"
  | "no_release"
  | "incomplete"
  | "no_space"
  | "not_rism"
  | "wrong_address"
  | "install_permission"
  | "no_installer"
  | "file_gone"
  | "installer_refused"
  | "install_failed"
  | "jni"
  | "unknown"
  /** Not a failure: the user paused, or the line broke and the bytes are kept. */
  | "paused";

/** What the user can do about an error. Each is a button on the sheet. */
export type ErrorAction = "retry" | "install_again" | "open_settings" | "download_again" | "close" | "releases";

/** An error in words: a code (stable, for the tests and the styling), a sentence, and the
 *  action(s) that move it forward. The raw text is for the log — it is never shown. */
export interface Explained {
  code: ErrorCode;
  title: string;
  body: string;
  actions: ErrorAction[];
}

/** Reads the core's raw reason into an [`Explained`]. The reasons are the updater's own
 *  strings (`rism_core::updater`, `mobile::updater`, the JNI bridge): matched on their
 *  stable parts, never shown. The order matters: the most specific first. */
export function explainUpdaterError(err: string | null | undefined): Explained {
  const e = err ?? "";
  const has = (re: RegExp) => re.test(e);
  // A pause is not a failure (seen in the first real render as "Something went wrong").
  if (has(/download_paused/))
    return {
      code: "paused",
      title: t("Download paused"),
      body: t("Resume continues from where it stopped."),
      actions: ["retry"],
    };
  if (has(/needs_install_permission/))
    return {
      code: "install_permission",
      title: t("Allow installs to continue"),
      body: t("Rism needs your permission to install apps. Open the settings, allow it, and come back — the update is ready."),
      actions: ["open_settings"],
    };
  if (has(/^jni:/) || has(/no_bridge|no_vm/))
    return {
      code: "jni",
      title: t("The installer couldn't be reached"),
      body: t("Something inside Rism didn't answer. Try again; if it keeps happening, restart Rism."),
      actions: ["install_again", "releases"],
    };
  if (has(/launcher_timeout|no_activity_ref/))
    return {
      code: "install_failed",
      title: t("The installer couldn't be opened"),
      body: t("Rism was not in the foreground when it tried. Tap Install again with Rism open."),
      actions: ["install_again"],
    };
  if (has(/permission_denied/))
    return {
      code: "installer_refused",
      title: t("Android didn't let the installer read the update"),
      body: t("Tap Install to try again, or get the APK from the releases page."),
      actions: ["install_again", "releases"],
    };
  if (has(/no_activity/))
    return {
      code: "installer_refused",
      title: t("The installer didn't open"),
      body: t("Android's installer refused to open. Tap Install to try again."),
      actions: ["install_again", "releases"],
    };
  if (has(/install_failed/))
    return {
      code: "install_failed",
      title: t("The install didn't start"),
      body: t("Android stopped the install before it began. Tap Install to try again."),
      actions: ["install_again", "releases"],
    };
  if (has(/no_app|no_uri/))
    return {
      code: "no_installer",
      title: t("No installer on this phone"),
      body: t("Nothing on this phone can install the update. Get it from the releases page."),
      actions: ["releases"],
    };
  if (has(/not_found/))
    return {
      code: "file_gone",
      title: t("The downloaded update is gone"),
      body: t("The file was removed before it could be installed. Download it again."),
      actions: ["download_again"],
    };
  if (has(/signature_mismatch|other_app|not_an_apk|apk_refused|no_signature|checksum/))
    return {
      code: "not_rism",
      title: t("This isn't a genuine Rism build"),
      body: t("The downloaded file is not a genuine Rism build, so it was not installed. Download it again, or get it from the releases page."),
      actions: ["download_again", "releases"],
    };
  if (has(/not one Rism downloads from|unexpected address/))
    return {
      code: "wrong_address",
      title: t("The update came from somewhere else"),
      body: t("Rism only installs its own releases. Nothing was installed."),
      actions: ["download_again", "releases"],
    };
  if (has(/no space/))
    return {
      code: "no_space",
      title: t("Not enough space"),
      body: t("The phone doesn't have room for the update. Free some space and try again."),
      actions: ["retry"],
    };
  // Two different things, said differently: the line broke mid-way (the bytes that arrived
  // are kept and the next attempt continues), and the server said "that's all" with less
  // than the whole file (nothing is installed until the whole of it has arrived).
  if (has(/stopped|didn't arrive|connection closed|reset by peer/))
    return {
      code: "incomplete",
      title: t("The download was cut off"),
      body: t("What arrived was kept — try again and it continues from where it stopped."),
      actions: ["retry"],
    };
  if (has(/incomplete/))
    return {
      code: "incomplete",
      title: t("The download didn't arrive complete"),
      body: t("The file is incomplete, so it was not installed. Try again and it picks up where it stopped."),
      actions: ["retry"],
    };
  if (has(/timed out|timeout/))
    return {
      code: "timeout",
      title: t("The server didn't answer in time"),
      body: t("The update server took too long. Check your connection and try again."),
      actions: ["retry"],
    };
  if (has(/no connection|unreachable|dns|connect|offline|network/))
    return {
      code: "offline",
      title: t("You seem to be offline"),
      body: t("Check your connection and try again. Nothing was lost."),
      actions: ["retry"],
    };
  if (has(/rate limited|429|403/))
    return {
      code: "rate_limited",
      title: t("Too many requests"),
      body: t("GitHub is limiting requests right now. Try again in a little while."),
      actions: ["close"],
    };
  if (has(/HTTP 5\d\d/))
    return {
      code: "server",
      title: t("The update server isn't answering"),
      body: t("It may be down for a moment. Try again in a little while."),
      actions: ["retry"],
    };
  if (has(/HTTP \d{3}|unreadable|unknown_device|nothing_to_download/))
    return {
      code: "no_release",
      title: t("Couldn't read the release"),
      body: t("The release information was incomplete. Try again, or get the APK from the releases page."),
      actions: ["retry", "releases"],
    };
  return {
    code: "unknown",
    title: t("Couldn't update"),
    body: t("Something went wrong. Try again; if it keeps happening, get the APK from the releases page."),
    actions: ["retry", "releases"],
  };
}

/** An error from the updater in words: what went wrong. (The sentence; the action is on the sheet.) */
export function humanizeError(err: string | null): string {
  return explainUpdaterError(err).body;
}

/** Why the sheet is back on "ready", in words (`installNote` of the store). */
export function installNoteText(note: string | null | undefined): string | null {
  switch (note) {
    case "cancelled":
      return t("The update wasn't installed. Tap Install to try again.");
    case "timeout":
      return t("The install didn't finish in time. Tap Install to try again.");
    case "needs_permission":
      return t("Allow Rism to install apps, then tap Install again.");
    default:
      return note ? humanizeError(note) : null;
  }
}

/** 0.8 (bug 2): the three stops, on screen in every state. The rail is the sheet's one fixed
 *  frame: it used to be unmounted outside the journey (checking, up to date, an error, the
 *  welcome), which is what made the content jump and the steps disappear. */
export const RAIL_STEPS = ["download", "verify", "install"] as const;
export function railSteps(_step: UpdaterView["step"]): readonly string[] {
  return RAIL_STEPS;
}
/** 0.8 (bug 2): the footer holds ONE row of buttons in every state, so it never changes
 *  height while the journey moves; a state's second action sits beside the first. */
export const FOOTER_ROWS = 1;

/** Which of the three stops a state is on (0 = download, 1 = verify, 2 = install), whether
 *  it is being worked on, and whether the whole journey is done. -1: not started yet. The
 *  stops before it are done. */
function railOf(view: UpdaterView): { current: number; active: boolean; done: boolean } {
  switch (view.step) {
    case "checking":
    case "up_to_date":
    case "error":
      return { current: -1, active: false, done: false };
    case "available":
    case "paused":
      return { current: 0, active: false, done: false };
    case "downloading":
      // 0.8 (bug 7): every byte in means the file is being checked (the command still runs).
      return view.progress === 1 ? { current: 1, active: true, done: false } : { current: 0, active: true, done: false };
    case "verifying":
      return { current: 1, active: true, done: false };
    case "ready":
      return { current: 2, active: false, done: false };
    case "installing":
    case "awaiting":
      return { current: 2, active: true, done: false };
    case "permission":
      return { current: 2, active: false, done: false };
    case "installed":
      return { current: 3, active: false, done: true };
    default:
      return { current: -1, active: false, done: false };
  }
}

/** How full the ring around the mark is: a closed ring means "this stop is done". */
function ringOf(view: UpdaterView): { value: number; done: boolean; active: boolean } {
  switch (view.step) {
    case "downloading":
      return { value: view.progress ?? 0, done: false, active: true };
    case "paused":
      return { value: view.progress ?? 0, done: false, active: false };
    case "verifying":
      return { value: 1, done: true, active: true };
    case "ready":
    case "installing":
    case "awaiting":
    case "permission":
      return { value: 1, done: true, active: false };
    default:
      return { value: 0, done: false, active: false };
  }
}

/** The ring's circumference in the 96-unit viewBox (2π·45), less a hair so the ends meet. */
const RING = 283;

export function UpdateBody({ view }: { view: UpdaterView }) {
  const rail = railOf(view);
  const ring = ringOf(view);
  const code = view.step === "error" ? explainUpdaterError(view.message).code : undefined;
  return (
    <div className={`upd upd--${view.step}`} data-code={code}>
      {/* 0.8 (bug 2): always there — the same box, whatever the state. */}
      <StepRail current={rail.current} active={rail.active} done={rail.done} />
      <Stage view={view} ring={ring} />
      {view.step === "up_to_date" ? (
        <p className="upd-status__sub m-tnum">
          {t("Version {version}", { version: ltr(view.current) })}
          {view.checkedAt ? ` · ${t("Checked {when}", { when: ltr(formatDate(view.checkedAt)) })}` : ""}
        </p>
      ) : null}
      {view.step === "available" ? <Available info={view.info} /> : null}
      {view.step === "downloading" || view.step === "verifying" || view.step === "paused" ? <DownloadFigures view={view} /> : null}
      {view.step === "ready" && view.note ? (
        <p className="upd-note" role="note">
          <Icon name="info" size={16} aria-hidden="true" />
          <span>{installNoteText(view.note)}</span>
        </p>
      ) : null}
      {view.step === "ready" && !view.note ? (
        <p className="upd-status__sub">{t("Verified: it is Rism, signed by Rism. Android will ask you to confirm.")}</p>
      ) : null}
      {view.step === "ready" && view.info ? <ReadySummary info={view.info} /> : null}
      {view.step === "permission" ? (
        <p className="upd-status__sub">{t("Android asks this once per app. Turn it on for Rism, then come back — the update is ready and waiting.")}</p>
      ) : null}
      {view.step === "awaiting" ? (
        <p className="upd-status__sub">{t("Android is asking you to install Rism. Rism restarts when it's done.")}</p>
      ) : null}
      {view.step === "error" ? <ErrorFigure message={view.message} /> : null}
      {view.step === "installed" && view.info ? <WelcomeNotes info={view.info} /> : null}
    </div>
  );
}

/** The part of the sheet that keeps one size in every state: the mark, its ring, and one line
 *  saying where things stand. It is the same box in every state, so the content under it never
 *  jumps when the state changes. While something is being done (checking, verifying, opening
 *  the installer) the ring turns slowly: alive, never a bare spinner. */
function Stage({ view, ring }: { view: UpdaterView; ring: { value: number; done: boolean; active: boolean } }) {
  const spinning = view.step === "checking" || view.step === "verifying" || view.step === "installing";
  const isError = view.step === "error";
  const code = isError ? explainUpdaterError(view.message).code : null;
  const filled = Math.max(0, Math.min(1, ring.value));
  return (
    <div
      className={`upd-stage${ring.done ? " is-done" : ""}${ring.active ? " is-active" : ""}${spinning ? " is-spinning" : ""}${isError ? " is-error" : ""}${view.step === "paused" ? " is-paused" : ""}`}
      role={isError ? undefined : "status"}
      aria-live={isError ? undefined : "polite"}
    >
      <div className="upd-stage__orb" aria-hidden="true">
        <span className="upd-stage__aura" />
        {isError ? null : (
        <svg className="upd-stage__ring" viewBox="0 0 96 96">
          <circle className="upd-stage__track" cx="48" cy="48" r="45" />
          <circle
            className="upd-stage__fill"
            cx="48"
            cy="48"
            r="45"
            style={spinning ? undefined : { strokeDashoffset: RING * (1 - filled) }}
          />
        </svg>
        )}
        {isError ? (
          <span className="upd-stage__err">
            <Icon name={errorIcon(code as ErrorCode)} size={28} />
          </span>
        ) : (
          <img src="/rism-logo.png" alt="" className="upd-stage__mark" width={58} height={58} decoding="async" />
        )}
        {ring.done && !isError ? (
          <span className="upd-stage__check">
            <Icon name="check" size={14} />
          </span>
        ) : null}
      </div>
      <div className="upd-stage__text">
        <p className="upd-stage__title">{stageTitle(view)}</p>
        {spinning ? (
          <p className="upd-stage__sub">
            {view.step === "checking"
              ? t("Checking the latest version on GitHub…")
              : view.step === "verifying"
                ? t("Checking that it's really Rism")
                : t("Opening the Android installer…")}
          </p>
        ) : null}
      </div>
    </div>
  );
}

function stageTitle(view: UpdaterView): string {
  switch (view.step) {
    case "checking":
      return t("Checking for updates…");
    case "up_to_date":
      return t("You're on the latest version");
    case "available":
      return t("Rism {version} is ready", { version: ltr(view.info.version) });
    case "downloading":
      return t("Downloading update");
    case "verifying":
      return t("Verifying…");
    case "paused":
      return t("Download paused");
    case "ready":
      return t("Ready to install");
    case "installing":
      return t("Installing…");
    case "awaiting":
      return t("Confirm the install");
    case "permission":
      return t("Allow installs to continue");
    case "installed":
      return view.info ? t("Rism {version} is ready to use", { version: ltr(view.info.version) }) : t("Rism is up to date");
    case "error":
      return explainUpdaterError(view.message).title;
  }
}

/** 0.8 (bug 2): a figure under the bar keeps its slot whether or not it has a value now, so
 *  the line never re-wraps when the speed or the time left appears. */
function Stat({ children }: { children: ReactNode }) {
  return <span className="upd-dl__stat">{children ?? "\u00a0"}</span>;
}

/** The numbers of a download: a big percentage, the bar, the bytes, the speed and the time
 *  left. Each figure is its own left-to-right run, so `62 %` never comes out `% 62` in an RTL
 *  sheet, and the percentage eases between values so the digits never flicker. 0.8 (bug 7):
 *  the percent is the bytes' own (one rounding for all), and the time left is derived here
 *  from the smoothed speed — never a momentary sample's. */
function DownloadFigures({ view }: { view: Extract<UpdaterView, { step: "downloading" | "verifying" | "paused" }> }) {
  const paused = view.step === "paused";
  const speed = "speed" in view ? (view.speed ?? 0) : 0;
  // Same fraction the bar draws (the store's, from received/total): one rounding for all.
  const pct = view.progress == null ? null : Math.round(Math.min(1, Math.max(0, view.progress)) * 100);
  const verifying = view.step === "verifying" || pct === 100;
  const eta = paused || verifying ? null : deriveEta(view.received, view.total, speed);
  return (
    <div className={`upd-dl${paused ? " is-paused" : ""}`}>
      <div className="upd-dl__pct m-tnum" aria-hidden="true">
        {pct == null ? <span className="upd-dl__pct-unknown">—</span> : <AnimatedNumber value={pct} format={(n) => ltr(`${Math.round(n)} %`)} />}
      </div>
      <MobileProgressBar
        fraction={view.progress}
        state={paused ? "paused" : verifying ? "completed" : "active"}
        label={paused ? t("Update download, paused") : t("Update download")}
      />
      <div className="upd-dl__stats m-tnum">
        <Stat>
          {view.total
            ? t("{received} of {size}", { received: ltr(formatBytes(view.received)), size: ltr(formatBytes(view.total)) })
            : ltr(formatBytes(view.received))}
        </Stat>
        <Stat>{!paused && speed > 0 ? formatRate(speed) : null}</Stat>
        <Stat>{eta != null && eta > 0 ? t("{time} left", { time: formatEta(eta) }) : null}</Stat>
      </div>
      {paused ? (
        <p className="upd-note" role="note">
          <Icon name="pause" size={16} aria-hidden="true" />
          <span>{explainUpdaterError(view.reason).body}</span>
        </p>
      ) : null}
      {view.step === "downloading" && speed === 0 && view.received === 0 ? <p className="upd-status__sub">{t("Starting…")}</p> : null}
    </div>
  );
}

/** A speed in bytes a second, in the app's words. The unit is called straight through `t()`
 *  so every catalog carries it (a catalogue key has to be a literal in the code). */
function formatRate(bps: number): string {
  const steps: Array<[number, () => string]> = [
    [1024 ** 3, () => t("GB/s")],
    [1024 ** 2, () => t("MB/s")],
    [1024, () => t("KB/s")],
  ];
  for (const [size, unit] of steps) {
    if (bps >= size) {
      const n = bps / size;
      return ltr(`${n >= 100 ? n.toFixed(0) : n.toFixed(1)} ${unit()}`);
    }
  }
  return ltr(`${Math.round(bps)} ${t("B/s")}`);
}

/** 0.8 (bug 7): the time left, from the bytes that remain and the smoothed speed. `null`
 *  when nothing can be promised (no speed yet, or the size unknown); `0` only when every
 *  byte is in. Never the device's own momentary guess. */
export function deriveEta(received: number, total: number, speed: number): number | null {
  if (total <= 0) return null;
  const left = total - received;
  if (left <= 0) return 0;
  if (speed <= 0) return null;
  return left / speed;
}

/** Seconds left, as "2m 10s": minutes and seconds, never a bare number. */
export function formatEta(secs: number): string {
  const s = Math.max(0, Math.round(secs));
  // A time reads as one left-to-right run ("2m 10s") in every language.
  if (s < 60) return ltr(t("{n}s", { n: s }));
  const m = Math.floor(s / 60);
  if (m < 60) return ltr(t("{m}m {s}s", { m, s: s % 60 }));
  return ltr(t("{h}h {m}m", { h: Math.floor(m / 60), m: m % 60 }));
}

/** An error's sentence. The title is already on the stage above (said once, not three
 *  times — the first real render showed it as header, stage and figure). */
function ErrorFigure({ message }: { message: string }) {
  const e = explainUpdaterError(message);
  return (
    <div className="upd-error" role="alert">
      <p className="upd-error__text">{e.body}</p>
    </div>
  );
}

/** Each error carries a picture from Rism's own icon set, saying which kind it is. */
function errorIcon(code: ErrorCode): "warning" | "shield" | "globe" | "clock" | "file" | "hard-drive" | "lock-closed" {
  switch (code) {
    case "offline":
      return "globe";
    case "timeout":
      return "clock";
    case "server":
    case "rate_limited":
    case "no_release":
      return "globe";
    case "incomplete":
    case "file_gone":
      return "file";
    case "no_space":
      return "hard-drive";
    case "not_rism":
    case "wrong_address":
      return "shield";
    case "install_permission":
      return "lock-closed";
    default:
      return "warning";
  }
}

/** Where the update is: Download → Verify → Install. It says the position, nothing more.
 *  0.8 (bug 2): the same box in every state (see [`railOf`]) — before the journey every stop
 *  is still to do, after it every stop is done. */
function StepRail({ current, active, done }: { current: number; active: boolean; done: boolean }) {
  return (
    <ol className="upd-rail" aria-label={t("Update steps")}>
      {RAIL_STEPS.map((id, i) => {
        const state = done || i < current ? "is-done" : i === current ? "is-current" : "is-todo";
        return (
          <li
            key={id}
            className={`upd-rail__step ${state}${active && i === current ? " is-active" : ""}`}
            data-step={id}
            aria-current={i === current ? "step" : undefined}
          >
            <span className="upd-rail__dot" aria-hidden="true">
              {i < current ? <Icon name="check" size={12} /> : null}
            </span>
            <span className="upd-rail__name">{id === "download" ? t("Download") : id === "verify" ? t("Verify") : t("Install")}</span>
          </li>
        );
      })}
    </ol>
  );
}

function Available({ info }: { info: UpdateInfo }) {
  return (
    <>
      <div className="upd__version" aria-label={t("Version {current} to {version}", { current: info.current, version: info.version })}>
        <span className="upd__from m-tnum">{ltr(info.current)}</span>
        <Icon name="arrow-right" size={18} aria-hidden="true" className="upd__arrow" />
        <span className="upd__to m-tnum">{ltr(info.version)}</span>
      </div>
      <p className="upd__meta m-tnum">
        {info.size ? <span>{t("APK, {size}", { size: ltr(formatBytes(info.size)) })}</span> : null}
        {info.size && info.publishedAt ? " · " : ""}
        {info.publishedAt ? <span>{ltr(formatDate(Date.parse(info.publishedAt) || null))}</span> : null}
      </p>
      <section className="upd__notes" aria-label={t("What's new")}>
        <h3 className="upd__notes-title">{t("What's new")}</h3>
        {info.notes?.trim() ? (
          <div className="upd__notes-body m-selectable">
            <Notes text={info.notes} collapsed />
          </div>
        ) : (
          <p className="m-row__desc upd__notes-empty">{t("No notes for this release.")}</p>
        )}
      </section>
      <p className="m-row__desc upd__trust">
        <Icon name="shield" size={16} aria-hidden="true" />
        {t("Downloaded from github.com/ip-rez/Rism and checked: only Rism, signed by Rism, is installed.")}
      </p>
    </>
  );
}

/** The first sentence of a release note, without its markdown. */
function firstLine(notes?: string | null): string | null {
  const line = (notes ?? "")
    .split(/\r?\n/)
    .map((l) => l.replace(/^#+\s*/, "").replace(/^[-*+]\s+/, "").replace(/[*_`]/g, "").trim())
    .find((l) => l.length > 0);
  return line || null;
}

/** Ready to install: the version, its size, and one line of what is new. */
function ReadySummary({ info }: { info: UpdateInfo }) {
  const first = firstLine(info.notes);
  return (
    <dl className="upd-ready">
      <div className="upd-ready__row">
        <dt>{t("Version")}</dt>
        <dd className="m-tnum">{ltr(info.version)}</dd>
      </div>
      {info.size ? (
        <div className="upd-ready__row">
          <dt>{t("Size")}</dt>
          <dd className="m-tnum">{ltr(formatBytes(info.size))}</dd>
        </div>
      ) : null}
      {first ? (
        <div className="upd-ready__row upd-ready__row--wide">
          <dt>{t("What's new")}</dt>
          <dd>{first}</dd>
        </div>
      ) : null}
    </dl>
  );
}

/** A new version's first open: what changed, in full, read here. */
function WelcomeNotes({ info }: { info: UpdateInfo }) {
  return (
    <section className="upd__notes" aria-label={t("What's new")}>
      <h3 className="upd__notes-title">{t("What's new")}</h3>
      {info.notes?.trim() ? (
        <div className="upd__notes-body m-selectable">
          <Notes text={info.notes} />
        </div>
      ) : (
        <p className="m-row__desc upd__notes-empty">{t("No notes for this release.")}</p>
      )}
    </section>
  );
}

type Actions = {
  onDownload: () => void;
  onInstall: () => void;
  onCancel: () => void;
  onRetry: () => void;
  onReleases: () => void;
  /** Pauses the download in flight (the bytes so far are kept). */
  onPause?: () => void;
  /** Continues a paused download from where it stopped. */
  onResume?: () => void;
  /** Opens the system settings for "install unknown apps". */
  onOpenSettings?: () => void;
  /** Closes the welcome after an update. */
  onDismiss?: () => void;
};

/** What an error's button says. Called directly through `t()` so every catalog carries it. */
function actionLabel(a: ErrorAction): string {
  switch (a) {
    case "retry":
      return t("Retry");
    case "install_again":
      return t("Install again");
    case "open_settings":
      return t("Open settings");
    case "download_again":
      return t("Download again");
    case "close":
      return t("Close");
    case "releases":
      return t("Open releases page");
  }
}

const ACTION_ICON: Partial<Record<ErrorAction, "retry" | "external" | "download" | "shield">> = {
  retry: "retry",
  download_again: "download",
  install_again: "shield",
  open_settings: "external",
  releases: "external",
};

/** The buttons of a state. They live in the sheet's fixed footer, under the scrolling body, so
 *  a long release note can never push the one button the user needs out of the sheet. A state
 *  without an action renders nothing here. The first button of a state is the primary one. */
export function UpdateActions({ view, ...handlers }: { view: UpdaterView } & Actions) {
  const h = handlers;
  let buttons: ReactNode = null;
  switch (view.step) {
    case "available":
      buttons = (
        <>
          <button type="button" className="m-btn m-btn--primary m-btn--full m-btn--lg" onClick={h.onDownload}>
            <Icon name="download" size={18} />
            {t("Download")}
          </button>
          <button type="button" className="m-btn m-btn--ghost m-btn--full" onClick={h.onCancel}>
            {t("Not now")}
          </button>
        </>
      );
      break;
    case "downloading":
      buttons = (
        <>
          <button type="button" className="m-btn m-btn--tonal m-btn--full" onClick={h.onPause}>
            <Icon name="pause" size={18} />
            {t("Pause")}
          </button>
          <button type="button" className="m-btn m-btn--ghost m-btn--full" onClick={h.onCancel}>
            {t("Cancel")}
          </button>
        </>
      );
      break;
    case "verifying":
      buttons = (
        <button type="button" className="m-btn m-btn--ghost m-btn--full" onClick={h.onCancel} disabled>
          {t("Cancel")}
        </button>
      );
      break;
    case "paused":
      buttons = (
        <>
          <button type="button" className="m-btn m-btn--primary m-btn--full m-btn--lg" onClick={h.onResume}>
            <Icon name="resume" size={18} />
            {t("Resume")}
          </button>
          <button type="button" className="m-btn m-btn--ghost m-btn--full" onClick={h.onCancel}>
            {t("Cancel")}
          </button>
        </>
      );
      break;
    case "ready":
      buttons = (
        <>
          <button type="button" className="m-btn m-btn--primary m-btn--full m-btn--lg" onClick={h.onInstall}>
            <Icon name="shield" size={18} />
            {t("Install")}
          </button>
          <button type="button" className="m-btn m-btn--ghost m-btn--full" onClick={h.onCancel}>
            {t("Later")}
          </button>
        </>
      );
      break;
    case "permission":
      buttons = (
        <>
          <button type="button" className="m-btn m-btn--primary m-btn--full m-btn--lg" onClick={h.onOpenSettings}>
            <Icon name="external" size={18} />
            {t("Open settings")}
          </button>
          <button type="button" className="m-btn m-btn--ghost m-btn--full" onClick={h.onCancel}>
            {t("Later")}
          </button>
        </>
      );
      break;
    case "awaiting":
      buttons = (
        <button type="button" className="m-btn m-btn--tonal m-btn--full" onClick={h.onCancel}>
          {t("I cancelled it")}
        </button>
      );
      break;
    case "installed":
      buttons = (
        <button type="button" className="m-btn m-btn--primary m-btn--full m-btn--lg" onClick={h.onDismiss}>
          {t("Let's go")}
        </button>
      );
      break;
    case "error": {
      // What the error can do, in the order the explanation names; at most two buttons, the
      // first one primary. An action with no handler is not offered.
      const doIt: Record<ErrorAction, (() => void) | undefined> = {
        retry: h.onRetry,
        install_again: h.onInstall,
        open_settings: h.onOpenSettings,
        download_again: h.onDownload,
        close: h.onCancel,
        releases: h.onReleases,
      };
      const [primary, ...rest] = explainUpdaterError(view.message).actions.filter((a) => doIt[a]).slice(0, 2);
      buttons = primary ? (
        <>
          <button type="button" className="m-btn m-btn--primary m-btn--full m-btn--lg" onClick={doIt[primary]}>
            {ACTION_ICON[primary] ? <Icon name={ACTION_ICON[primary] as "retry"} size={18} /> : null}
            {actionLabel(primary)}
          </button>
          {rest.map((a) => (
            <button key={a} type="button" className="m-btn m-btn--ghost m-btn--full" onClick={doIt[a]}>
              {actionLabel(a)}
            </button>
          ))}
        </>
      ) : null;
      break;
    }
    default:
      buttons = null;
  }
  return buttons ? <div className="upd-actions">{buttons}</div> : null;
}

// ---- release notes -----------------------------------------------------------------------------

/** A block of release notes: a heading, a paragraph, or a list. */
type Block = { kind: "h" | "p"; text: string } | { kind: "ul"; items: string[] };

const HEADING = /^#{1,6}\s+(.*?)\s*#*\s*$/;
const BULLET = /^[-*+]\s+(.*)$/;
const ORDERED = /^\d+[.)]\s+(.*)$/;

/** GitHub-flavoured markdown, the subset a release note uses: headings, paragraphs, bullet
 *  and numbered lists, bold, italic, inline code, links. Everything else is text. */
export function parseNotes(markdown: string): Block[] {
  const blocks: Block[] = [];
  let paragraph: string[] = [];
  let list: string[] | null = null;
  const flushParagraph = () => {
    if (paragraph.length) blocks.push({ kind: "p", text: paragraph.join(" ") });
    paragraph = [];
  };
  const flushList = () => {
    if (list) blocks.push({ kind: "ul", items: list });
    list = null;
  };
  for (const raw of markdown.split(/\r?\n/)) {
    const line = raw.trimEnd();
    const heading = HEADING.exec(line);
    if (heading) {
      flushParagraph();
      flushList();
      blocks.push({ kind: "h", text: heading[1] });
      continue;
    }
    const bullet = BULLET.exec(line) ?? ORDERED.exec(line);
    if (bullet) {
      flushParagraph();
      (list ??= []).push(bullet[1]);
      continue;
    }
    flushList();
    if (line.trim() === "") flushParagraph();
    else paragraph.push(line.trim());
  }
  flushParagraph();
  flushList();
  return blocks;
}

/** Only http(s) addresses may be links: never `javascript:`, `data:` or another scheme. */
function safeHref(href: string): string | null {
  const trimmed = href.trim();
  if (!/^https?:\/\//i.test(trimmed)) return null;
  return trimmed;
}

/** One inline run: `code`, **bold**, *italic*, [text](https://…) and bare addresses. The output
 *  is React nodes, so the text of the note is never parsed as HTML. */
function Inline({ text }: { text: string }) {
  const out: React.ReactNode[] = [];
  const re = /`([^`]+)`|\*\*([^*]+)\*\*|\*([^*]+)\*|\[([^\]]+)\]\(([^)\s]+)\)|(https?:\/\/[^\s<>()]+)|<([a-z][^>]*?)>/gi;
  let last = 0;
  let m: RegExpExecArray | null;
  let key = 0;
  while ((m = re.exec(text))) {
    if (m.index > last) out.push(text.slice(last, m.index));
    const [whole, code, bold, italic, linkText, linkHref, bare, tag] = m;
    if (code) out.push(<code key={key++}>{code}</code>);
    else if (bold) out.push(<strong key={key++}>{bold}</strong>);
    else if (italic) out.push(<em key={key++}>{italic}</em>);
    else if (linkText) {
      const href = safeHref(linkHref);
      out.push(
        href ? (
          <a key={key++} href={href} target="_blank" rel="noopener noreferrer">
            {linkText}
          </a>
        ) : (
          linkText
        ),
      );
    } else if (bare) out.push(<a key={key++} href={safeHref(bare) ?? "#"} target="_blank" rel="noopener noreferrer">{bare}</a>);
    // An HTML tag in the note stays the text it is.
    else if (tag) out.push(whole);
    last = m.index + whole.length;
  }
  if (last < text.length) out.push(text.slice(last));
  return <>{out}</>;
}

/** The release notes, cut to a few lines while collapsed, with a "Show all" that opens the
 *  rest. Static markup (the tests, the first paint) shows them collapsed; the toggle is
 *  offered only once the collapsed box really overflows (measured after layout). */
export function Notes({ text, collapsed = false }: { text: string; collapsed?: boolean }) {
  const [open, setOpen] = useState(false);
  const ref = useRef<HTMLDivElement | null>(null);
  const [overflows, setOverflows] = useState(false);
  // Only offer the toggle when the clamped text really is cut.
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el || !collapsed) return;
    setOverflows(el.scrollHeight > el.clientHeight + 2);
  }, [collapsed, text]);
  const blocks = parseNotes(text);
  return (
    <>
      <div ref={ref} className={`upd-notes${collapsed && !open ? " upd-notes--clamp" : ""}`}>
        {blocks.map((b, i) => {
          if (b.kind === "h") return <h3 key={i}><Inline text={b.text} /></h3>;
          if (b.kind === "ul")
            return (
              <ul key={i}>
                {b.items.map((item, j) => (
                  <li key={j}>
                    <Inline text={item} />
                  </li>
                ))}
              </ul>
            );
          return (
            <p key={i}>
              <Inline text={b.text} />
            </p>
          );
        })}
      </div>
      {collapsed && !open && overflows ? (
        <button type="button" className="upd-notes__more" aria-expanded={false} onClick={() => setOpen(true)}>
          {t("Show all")}
        </button>
      ) : null}
    </>
  );
}
