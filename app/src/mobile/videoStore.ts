// The video flow on Android (yt-dlp inside the app): one state machine from "a link was pasted"
// to "it is downloaded and filed in its category". Pure (`reduceVideo`) so every step is
// tested; `useVideo` is what the sheet reads. The category follows the FINAL FILE's type
// (Rez's rule): a video → Video, sound only → Music, whatever the site.
import { t } from "../lib/i18n";
import { create } from "zustand";
import type { VideoChoice, VideoInfo } from "../lib/api";

export type VideoStep = "idle" | "detecting" | "ready" | "starting" | "downloading" | "paused" | "merging" | "done" | "error";

/** What went wrong, in the terms the sheet can act on. For YouTube and Instagram every read
 *  goes through Rism's resolver, so its answers are first: the device is offline, the
 *  resolver can't be reached, didn't answer in time, its secure connection failed, or it
 *  couldn't read the link. There is no "needs a sign-in": the user never signs in anywhere. */
export type VideoErrorKind =
  | "offline"
  | "resolver_unreachable"
  | "resolver_timeout"
  | "resolver_tls"
  | "resolver_refused"
  | "private"
  | "gone"
  | "unsupported"
  | "unknown";

export interface VideoError {
  kind: VideoErrorKind;
  /** In a person's words, in the app's language. */
  message: string;
  /** The engine's own text, for the log. Never shown in the sheet. */
  detail: string;
}

export interface VideoState {
  step: VideoStep;
  url: string;
  /** The page's formats, once read. */
  info: VideoInfo | null;
  /** The quality picked (the default, or the user's). */
  choice: VideoChoice | null;
  /** The category the file will be filed in: `video` or `music`. */
  category: "video" | "music" | null;
  /** The ids of the downloads this flow started (one, or a playlist's). */
  itemIds: string[];
  /** 0..1 across every item. */
  progress: number | null;
  received: number;
  total: number;
  speed: number;
  eta: number;
  error: VideoError | null;
  errorKind: VideoErrorKind | null;
  donePath: string | null;
  doneName: string | null;
  /** When the store last took a progress update (ms): the throttle's clock. */
  lastProgressAt: number;
  /** This build runs the bundled runtime and ships no ffmpeg (Android). */
  embedded: boolean;
}

export type VideoAction =
  | { type: "detect"; url: string }
  | { type: "detected"; info: VideoInfo }
  | { type: "failed"; raw: string; offline: boolean }
  | { type: "pick"; choice: VideoChoice }
  | { type: "start" }
  | { type: "started"; itemId: string; itemIdList: string[] }
  | { type: "progress"; itemId: string; received: number; total: number; speed: number; eta: number; now?: number }
  | { type: "item"; itemId: string; status: "active" | "paused" | "completed" | "error"; path?: string; fileName?: string; message?: string }
  | { type: "phase"; step: "merging" | "downloading" }
  | { type: "retry" }
  | { type: "cancel" }
  | { type: "reset" }
  | { type: "close" };

export const initialVideo = (): VideoState => ({
  step: "idle",
  url: "",
  info: null,
  choice: null,
  category: null,
  itemIds: [],
  progress: null,
  received: 0,
  total: 0,
  speed: 0,
  eta: 0,
  error: null,
  errorKind: null,
  donePath: null,
  doneName: null,
  lastProgressAt: 0,
  // The mobile UI ships only in the Android APK, and that build runs the bundled runtime.
  embedded: true,
});

/** The category a choice lands in: sound only is Music, a video is Video. */
export function categoryOf(choice: VideoChoice | null | undefined): "video" | "music" | null {
  if (!choice) return null;
  return choice.kind === "audio" ? "music" : "video";
}

/** What this build finishes by itself (0.4): separate video + audio tracks ARE usable — the
 *  app puts them together with its own MP4 muxer (no ffmpeg) and saves ONE file. Only a real
 *  audio re-encode (MP3 from AAC, …; the engine's `needsEncode`) stays out: the muxer copies
 *  media bytes, it does not encode. `needsMerge` survives as a fact for labels, not a ban. */
export const ANDROID_LIMITS = {
  /** Video and audio come as two files; the app merges them itself (one final file). */
  needsMerge: (c: VideoChoice) => c.kind === "video" && !c.formatId && !!c.videoFormatId && !!c.audioFormatId,
  /** Sound only whose target format differs from the downloaded track (MP3 from AAC, …);
   *  the engine computes it (`Choice.needsEncode`). */
  needsReencode: (c: VideoChoice) => c.kind === "audio" && !!c.needsEncode,
  usable: (c: VideoChoice) => !ANDROID_LIMITS.needsReencode(c),
  /** Why a row is not offered as-is, in the picker's words — with the working alternative. */
  note: (c: VideoChoice): string | undefined =>
    ANDROID_LIMITS.needsReencode(c) ? t("Needs a conversion this build can't do — pick the original format or a video quality") : undefined,
};

/** The size of a choice in words (from the engine's estimate). */
function sizeOf(c: VideoChoice): string {
  if (c.estSize && c.estSize > 0) {
    const mb = c.estSize / 1_048_576;
    return mb >= 1024 ? `${(mb / 1024).toFixed(2)} GB` : `${mb >= 100 ? mb.toFixed(0) : mb.toFixed(1)} MB`;
  }
  // The sub label carries it as text ("MP4 · ~412 MB"): keep the size part.
  const m = /~?\s*([\d.,]+\s*(?:KB|MB|GB))/i.exec(c.subLabel);
  return m ? `≈ ${m[1]}` : "";
}

export interface QualityRow {
  choice: VideoChoice;
  kind: "video" | "audio";
  /** `1080p`, `Audio`… */
  label: string;
  /** `~412 MB` */
  size: string;
  /** Why this row cannot be used as it is on this build (Android), if it cannot. */
  note?: string;
}

/** The quality menu: simplified on purpose — resolution and size, videos first, then sound
 *  only. Codec details stay in the engine's label for whoever reads them. */
export function qualityRows(info: VideoInfo, embedded: boolean): QualityRow[] {
  const rows = (info.choices ?? []).map((choice) => {
    const note = embedded ? ANDROID_LIMITS.note(choice) : undefined;
    return { choice, kind: choice.kind, label: choice.label.split("·")[0].trim(), size: sizeOf(choice), note };
  });
  // Videos by height (tallest first), sound only last; usable rows before unusable ones.
  const rank = (r: QualityRow) => (r.kind === "audio" ? 1 : 0);
  return rows.sort((a, b) => rank(a) - rank(b) || (b.choice.height ?? 0) - (a.choice.height ?? 0) || (ANDROID_LIMITS.usable(a.choice) ? 0 : 1) - (ANDROID_LIMITS.usable(b.choice) ? 0 : 1));
}

/** The default choice: the best video (merged by the app when the tracks come separately).
 *  Sound only when there is no video at all (a music page). `None` when nothing is usable. */
export function pickDefaultChoice(info: VideoInfo, embedded: boolean): VideoChoice | null {
  const choices = info.choices ?? [];
  const usable = embedded ? choices.filter(ANDROID_LIMITS.usable) : choices;
  const video = usable.filter((c) => c.kind === "video").sort((a, b) => (b.height ?? 0) - (a.height ?? 0))[0];
  if (video) return video;
  return usable.find((c) => c.kind === "audio") ?? null;
}

/** A failed read in a person's words. The resolver's own codes come first (`resolver:…`,
 *  what the core answers for a YouTube or Instagram page): each is one sentence and one way
 *  forward. `offline` wins when the device has no network. The engine's text is kept for the
 *  log and never shown. */
export function explainVideoError(raw: string, offline: boolean): VideoError {
  const detail = raw.trim();
  if (offline || /network is unreachable|temporary failure in name resolution|could not resolve|no route to host|connection refused|timed out|network error|ERR_NAME_NOT_RESOLVED|ERR_INTERNET_DISCONNECTED/i.test(detail)) {
    return { kind: "offline", message: t("You seem to be offline. Check your connection and try again."), detail };
  }
  if (/^resolver:offline|resolver:unreachable/.test(detail)) {
    return { kind: "resolver_unreachable", message: t("Rism's reader can't be reached right now. Check your connection and try again."), detail };
  }
  if (/resolver:timeout/.test(detail)) {
    return { kind: "resolver_timeout", message: t("Rism's reader took too long with this link. Try again."), detail };
  }
  if (/resolver:tls/.test(detail)) {
    return { kind: "resolver_tls", message: t("Rism couldn't make a secure connection to its reader. Try again, or switch networks."), detail };
  }
  if (/resolver:(server|bad_answer|no_client)/.test(detail)) {
    return { kind: "resolver_refused", message: t("Rism's reader couldn't answer right now. Try again in a little while."), detail };
  }
  if (/resolver:refused/.test(detail)) {
    return { kind: "resolver_refused", message: t("Rism couldn't read this link. It may be private, removed, or not a video — check it and try again."), detail };
  }
  if (/private video|is private|members-only|join this channel|purchase|paid content/i.test(detail)) {
    return { kind: "private", message: t("This video is private. It can only be downloaded by someone who can watch it."), detail };
  }
  if (/video unavailable|this video is unavailable|has been removed|no longer available|deleted|does not exist|not found|404/i.test(detail)) {
    return { kind: "gone", message: t("This video is gone: it was removed, or the link is wrong."), detail };
  }
  if (/unsupported url|no video formats|unable to extract|is not a valid url|unable to recognize/i.test(detail)) {
    return { kind: "unsupported", message: t("Rism can't read this link. Check it, or try the page's video itself."), detail };
  }
  return { kind: "unknown", message: t("Rism couldn't read this page."), detail };
}

/** How often the store takes a progress update (ms). The last one (100 %) always lands. */
export const PROGRESS_EVERY_MS = 100;

export function reduceVideo(s: VideoState, a: VideoAction): VideoState {
  switch (a.type) {
    case "detect":
      return { ...initialVideo(), step: "detecting", url: a.url };
    case "detected": {
      // The default quality is picked here (the best one this build can finish), so the sheet
      // never shows a choice the download would then refuse.
      const choice = pickDefaultChoice(a.info, s.embedded);
      return { ...s, step: "ready", info: a.info, choice, category: categoryOf(choice), error: null, errorKind: null };
    }
    case "failed":
      return { ...s, step: "error", error: explainVideoError(a.raw, a.offline), errorKind: explainVideoError(a.raw, a.offline).kind };
    case "pick":
      return s.step === "ready" ? { ...s, choice: a.choice, category: categoryOf(a.choice) } : s;
    case "start":
      return s.step === "ready" && s.choice ? { ...s, step: "starting", progress: null, received: 0, total: 0, speed: 0, eta: 0 } : s;
    case "started":
      return { ...s, step: "downloading", itemIds: a.itemIdList, progress: 0 };
    case "progress": {
      if (s.step !== "downloading" && s.step !== "paused") return s;
      const done = a.total > 0 && a.received >= a.total;
      const now = a.now ?? Date.now();
      // Throttled: the WebView re-renders at most ~10×/s; the final tick is never dropped.
      if (!done && now - s.lastProgressAt < PROGRESS_EVERY_MS) return s;
      const progress = a.total > 0 ? Math.min(1, Math.max(s.progress ?? 0, a.received / a.total)) : s.progress;
      return { ...s, step: "downloading", progress, received: a.received, total: a.total, speed: a.speed, eta: a.eta, lastProgressAt: now };
    }
    case "item":
      if (a.status === "completed") {
        return { ...s, step: "done", progress: 1, donePath: a.path ?? null, doneName: a.fileName ?? null };
      }
      if (a.status === "error") {
        const err = explainVideoError(a.message ?? "", false);
        return { ...s, step: "error", error: err, errorKind: err.kind };
      }
      return { ...s, step: a.status === "paused" ? "paused" : "downloading" };
    case "phase":
      // "Finishing up" (the item is processing) and back; only while a download is in flight.
      if (s.step !== "downloading" && s.step !== "paused" && s.step !== "merging") return s;
      return { ...s, step: a.step === "merging" ? "merging" : s.progress == null ? "downloading" : "downloading" };
    case "retry":
      return s.step === "error" && s.url ? { ...initialVideo(), step: "detecting", url: s.url } : s;
    case "reset":
      // The sheet opened for a new link: a finished or failed flow starts over; a download in
      // flight is left alone (the home screen still shows it).
      return s.step === "downloading" || s.step === "paused" || s.step === "merging" || s.step === "starting" ? s : initialVideo();
    case "cancel":
    case "close":
      return { ...initialVideo(), url: a.type === "cancel" ? "" : s.url };
    default:
      return s;
  }
}

export const useVideo = create<VideoState>(() => initialVideo());

export function dispatchVideo(a: VideoAction) {
  useVideo.setState(reduceVideo(useVideo.getState(), a));
}
