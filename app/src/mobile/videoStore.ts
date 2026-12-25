// The video flow on Android: one state machine from "a link was pasted" to "it is downloaded
// and filed in its category". Pure (`reduceVideo`) so every step is tested; `useVideo` is what
// the sheet reads. The category follows the FINAL FILE's type (Rez's rule): a video → Video,
// sound only → Music, whatever the site.
//
// 0.6: a YouTube link shows its quality MENU the moment the resolver's quick answer lands
// (`preparing`: the title, the picture and the qualities are there, their download sizes are
// still being worked out), and the same sheet is filled in in place when the whole answer
// arrives (`resolved`). A quality picked on the menu downloads as soon as it is ready — the
// user never presses anything again.
import { t } from "../lib/i18n";
import { formatBytes, formatClock, formatSpeed } from "../lib/format";
import { create } from "zustand";
import type { VideoChoice, VideoInfo } from "../lib/api";
import type { DownloadItem, Progress } from "../lib/types";

export type VideoStep = "idle" | "detecting" | "preparing" | "ready" | "starting" | "downloading" | "paused" | "merging" | "converting" | "done" | "error";

/** What went wrong, in the terms the sheet can act on. For YouTube and Instagram every read
 *  goes through Rism's resolver, so its answers are first: the device is offline, the
 *  resolver can't be reached, didn't answer in time, its secure connection failed, it
 *  couldn't read the link, or the page is still being prepared. Then the download's own:
 *  a stream link that expired, an Instagram file neither way could be had, a track that came
 *  short, no room on the phone. There is no "needs a sign-in": the user never signs in anywhere. */
export type VideoErrorKind =
  | "offline"
  | "resolver_unreachable"
  | "resolver_timeout"
  | "resolver_tls"
  | "resolver_refused"
  | "resolver_busy"
  | "preparing_timeout"
  | "stream_expired"
  | "instagram_both_failed"
  | "track_incomplete"
  | "no_space"
  | "merge_failed"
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
  /** The page's formats: the quick menu's first, the whole answer's when it lands. */
  info: VideoInfo | null;
  /** The quality picked (the default, or the user's). */
  choice: VideoChoice | null;
  /** 0.7: the Audio · Convert chip in effect, or null for Audio · Original. */
  convertFormat: ConvertFormat | null;
  /** 0.8: whether Download can start now — only once the page's whole answer is here. Read
   *  with the step, from this one state: a menu lists its qualities but has no bytes yet. */
  canStart: boolean;
  /** The category the file will be filed in: `video` or `music`. */
  category: "video" | "music" | null;
  /** The ids of the downloads this flow started (one, or a playlist's). */
  itemIds: string[];
  /** 1.0 (bug 6): the download already in the list for this page, when Download was tapped
   *  and there is one — the sheet asks before a second copy is taken. Null otherwise. */
  duplicateOf: string | null;
  /** 0..1 across every item. */
  progress: number | null;
  /** 1.0: how far the conversion is (0..1), read from the converter's own reports; null
   *  while nothing is converting. */
  convertProgress: number | null;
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
  /** The download's own one-line state while it runs ("Preparing the video…"). */
  detail: string | null;
}

export type VideoAction =
  | { type: "detect"; url: string }
  | { type: "detected"; info: VideoInfo }
  /** The whole answer behind a quick menu arrived: the same sheet, filled in in place. */
  | { type: "resolved"; info: VideoInfo }
  | { type: "failed"; raw: string; offline: boolean }
  | { type: "pick"; choice: VideoChoice }
  /** Audio · Convert: the chip's format (0.7); null is Audio · Original. */
  | { type: "pickConvert"; fmt: ConvertFormat | null }
  /** 0.8: the whole answer behind a quick menu did not land in time (the sheet's own clock). */
  | { type: "preparing_expired" }
  /** 1.0: `duplicateOf` is the list's own download of this page, when there is one: the
   *  download does not start until the person says so (`startAgain`). */
  | { type: "start"; duplicateOf?: string | null }
  | { type: "startAgain" }
  | { type: "started"; itemId: string; itemIdList: string[] }
  | { type: "progress"; itemId: string; received: number; total: number; speed: number; eta: number; now?: number }
  | { type: "item"; itemId: string; status: "active" | "paused" | "completed" | "error"; path?: string; fileName?: string; message?: string }
  | { type: "phase"; step: "merging" | "downloading" }
  | { type: "detail"; text: string | null }
  | { type: "retry" }
  | { type: "cancel" }
  | { type: "reset" }
  | { type: "close" };

export const initialVideo = (): VideoState => ({
  step: "idle",
  url: "",
  info: null,
  choice: null,
  convertFormat: null,
  canStart: false,
  category: null,
  itemIds: [],
  duplicateOf: null,
  progress: null,
  convertProgress: null,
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
  detail: null,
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
  /** 0.8 (bug 13): a file big enough to be asked about before it is taken by default. */
  large: (c: VideoChoice): boolean => (c.estSize ?? 0) > SAFE_DEFAULT_MAX_BYTES,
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

/** Whether an answer is only the quick menu: its qualities are listed, but none says yet
 *  where its bytes are (the page is still being prepared behind it). */
export function isMenu(info: VideoInfo): boolean {
  const formats = info.formats as Array<{ url?: string | null }> | undefined;
  if (!formats || formats.length === 0) return false;
  return formats.every((f) => !f || !f.url);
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

/** The two audio rows (0.7): Audio · Original (the track as the page has it, codec and size
 *  beside the row) and Audio · Convert (the chip sheet lives inside the same sheet — the
 *  chips are rendered from `convertFormat`, not as rows). The four old audio rows are gone.
 *  The Original row's choice is the engine's best no-encode audio choice (M4A for AAC, Opus
 *  for an Opus-only source); `null` when the page has no sound. */
export function audioTwoRows(
  info: VideoInfo,
  embedded: boolean,
): { original: QualityRow; originalChoice: VideoChoice | null } | null {
  const choices = info.choices ?? [];
  const usable = embedded ? choices.filter(ANDROID_LIMITS.usable) : choices;
  const audio = usable.filter((c) => c.kind === "audio");
  if (audio.length === 0) return null;
  // The engine computes every audio choice from ONE best source: any row carries its size
  // and codec; the original one is the no-encode row when it exists.
  const original = audio.find((c) => !c.needsEncode) ?? audio[0] ?? null;
  const labelSrc = original?.sourceExt?.toLowerCase();
  const codecLabel =
    (original?.acodec ?? "").toUpperCase() ||
    (labelSrc === "webm" || labelSrc === "ogg" || labelSrc === "opus" ? "Opus" : labelSrc ? "AAC" : "");
  const name = codecLabel === "Opus" ? "Opus" : "M4A";
  return {
    originalChoice: original,
    original: {
      choice: original as VideoChoice,
      kind: "audio",
      label: t("Audio · Original — {name}", { name }),
      size: sizeOf(original as VideoChoice),
    },
  };
}

/** The sound-only choice a download saves when none was picked (0.6): the original track —
 *  the first sound row that needs no conversion, saved exactly as the page has it (an `.m4a`
 *  for AAC, a `.webm` for Opus) in Music. Only when every sound row is a conversion is the
 *  first row taken. Mirrors the engine's `default_audio`. */
export function pickDefaultAudio(choices: VideoChoice[]): VideoChoice | null {
  const audio = choices.filter((c) => c.kind === "audio");
  return audio.find((c) => !c.needsEncode) ?? audio[0] ?? null;
}

/** The four Audio · Convert formats (0.7), in chip order. */
export const CONVERT_FORMATS = ["mp3", "flac", "opus", "m4a"] as const;
export type ConvertFormat = (typeof CONVERT_FORMATS)[number];

/** The stored Audio · Convert format (null = Audio · Original). Settings › Audio format
 *  seeds it the first time; picking a chip stores it back for the next sheet. */
export function storedConvertFormat(settingsAudio: string | null | undefined): ConvertFormat | null {
  const f = (settingsAudio ?? "").toLowerCase() as ConvertFormat;
  return CONVERT_FORMATS.includes(f) ? f : null;
}

/** The default Audio row's codec-and-size line, from the engine's own estimates. */
export function audioOriginalSub(choice: VideoChoice): string {
  const codec = (choice.acodec ?? "").toUpperCase() || undefined;
  const size = sizeOf(choice);
  const parts = [codec, size ? `≈ ${size.replace(/^≈\s*/, "")}` : null].filter(Boolean);
  return parts.join(" · ") || t("original quality");
}

/** Whether the Convert chip's format is what the original track already is (its file type):
 *  picking it converts nothing — the original file is saved under its own type. AAC rides
 *  in `.m4a`/`.mp4`/`.aac` shells; Opus in `.webm`/`.opus`/`.ogg`/`.oga` (a YouTube Opus
 *  track IS a WebM). An Opus source asked as M4A is not included: an Opus stream in an MP4
 *  shell plays almost nowhere, so that one is a real (refused) conversion. */
export function chipIsOriginalFormat(choice: VideoChoice | null | undefined, fmt: ConvertFormat): boolean {
  if (!choice) return false;
  const src = (choice.sourceExt ?? "").toLowerCase();
  const aacShell = src === "m4a" || src === "mp4" || src === "aac";
  const opusShell = src === "webm" || src === "opus" || src === "ogg" || src === "oga";
  return (fmt === "m4a" && aacShell) || (fmt === "opus" && opusShell) || src === fmt;
}

/** Whether the engine's converter can actually produce `fmt` from this track. The one
 *  impossible chip is Opus → M4A (an Opus stream in an MP4 shell plays almost nowhere):
 *  shown disabled, never offered as a download. */
export function chipAvailable(choice: VideoChoice | null | undefined, fmt: ConvertFormat): boolean {
  if (!choice) return false;
  const src = (choice.sourceExt ?? "").toLowerCase();
  const opusShell = src === "webm" || src === "opus" || src === "ogg" || src === "oga";
  return !(fmt === "m4a" && opusShell);
}

/** The rate each Convert chip's output is written at — the app's own encoder settings, the
 *  same numbers the converter is given (`build_ffmpeg_args`): MP3 320 kbps, Opus 160 kbps,
 *  M4A 256 kbps; FLAC from its typical lossless rate (~900 kbps, 3–5× a compressed source). */
const CHIP_RATE: Record<ConvertFormat, number> = { mp3: 320_000, flac: 900_000, opus: 160_000, m4a: 256_000 };

/** Whether the chip IS the source's own file type: picking it converts nothing. */
export function chipNeedsNoConversion(choice: VideoChoice | null | undefined, fmt: ConvertFormat): boolean {
  return chipIsOriginalFormat(choice, fmt);
}

/** The approximate size of a Convert chip's output (before the download): every chip from
 *  its OWN bitrate × the length (1.0: Opus and M4A used to copy the source's size — "OPUS
 *  37.8 MB" on a 37.8 MB AAC track, which is not what Opus makes). Nothing is shown without
 *  a basis: no length, no size. */
export function chipEstimate(
  choice: VideoChoice | null | undefined,
  fmt: ConvertFormat,
  duration: number | null | undefined,
): string {
  // The chip that is the track's own file type makes the same file: its size is the source's.
  if (choice && chipNeedsNoConversion(choice, fmt)) {
    const srcSize = choice.estSize && choice.estSize > 0 ? choice.estSize : null;
    if (!srcSize) return "";
    const mb = srcSize / 1_048_576;
    return mb >= 1024 ? `${(mb / 1024).toFixed(2)} GB` : `${mb >= 100 ? mb.toFixed(0) : mb.toFixed(1)} MB`;
  }
  if (!duration) return "";
  const mb = ((CHIP_RATE[fmt] / 8) * duration) / 1_048_576;
  return mb >= 1024 ? `${(mb / 1024).toFixed(2)} GB` : `${mb >= 100 ? mb.toFixed(0) : mb.toFixed(1)} MB`;
}

/** The converter's own percent out of the core's line ("Converting 45%"); null when the line
 *  is not a converting one or carries no percent yet. */
export function detailPercent(detail: string | null | undefined): number | null {
  const m = /^Converting\s+(\d+(?:\.\d+)?)%\s*$/i.exec((detail ?? "").trim());
  if (m) return Math.min(1, Number(m[1]) / 100);
  // The core's first line names the stage before the converter reports a percent.
  return /^Converting\s*$/i.test((detail ?? "").trim()) ? 0 : null;
}

/** The one-line note under the chips, for the SELECTED chip only (1.0: the FLAC note used to
 *  show for every chip and to be cut off under the footer). Each says what the person is
 *  choosing; the chip that is the source's own type says no conversion is needed. */
export function formatNote(fmt: ConvertFormat | null, choice: VideoChoice | null | undefined): string | null {
  if (!fmt) return null;
  if (choice && chipNeedsNoConversion(choice, fmt)) {
    return t("Same as the source: saved as it is, no conversion.");
  }
  switch (fmt) {
    case "mp3":
      return t("MP3 plays everywhere and stays small. It is re-encoded from the source.");
    case "flac":
      return t("FLAC keeps every sample the source has but is far bigger; from a compressed source it adds no quality.");
    case "opus":
      return t("Opus is small and good; best in apps that play it, not in every car or TV.");
    case "m4a":
      return t("M4A plays almost everywhere. It is re-encoded at 256 kbps.");
    default:
      return null;
  }
}

/** What the Downloading sheet shows, from ONE reading of the run (the card's own numbers):
 *  the percent, the bytes, the speed and the time left — never a 0 % the card contradicts. */
export function runFigures(s: Pick<VideoState, "progress" | "received" | "total" | "speed" | "eta">): { pct: string; bytes: string; speed: string; eta: string } {
  const pct = s.progress == null ? "" : `${Math.round(s.progress * 100)} %`;
  const bytes = s.total ? `${formatBytes(s.received)} / ${formatBytes(s.total)}` : s.received ? formatBytes(s.received) : "";
  const speed = s.speed > 0 ? formatSpeed(s.speed) : "";
  const eta = s.speed > 0 && s.eta > 0 ? `${formatClock(s.eta)} ${t("left")}` : "";
  return { pct, bytes, speed, eta };
}

/** The download already in the list for this page (1.0, bug 6): the newest one that is not
 *  in Trash, by the page link the job filed it under. A person who taps Download three times
 *  used to get three same-name copies; the sheet asks instead. */
export function findDuplicate(items: Record<string, Pick<DownloadItem, "id" | "media" | "trashed" | "addedAt" | "url" | "status"> | undefined>, pageUrl: string): DownloadItem | null {
  let best: DownloadItem | null = null;
  for (const i of Object.values(items)) {
    if (!i || i.trashed) continue;
    // A download that failed or never started is not "already downloaded": it can be retried.
    if (i.status === "failed" || i.status === "idle") continue;
    if (i.media?.pageUrl !== pageUrl && i.url !== pageUrl) continue;
    if (!best || (i.addedAt ?? 0) > (best.addedAt ?? 0)) best = i as DownloadItem;
  }
  return best;
}

/** ONE reading of the sheet's own downloads, from the items and their live progress (1.0).
 *  The sheet's effect calls this on every store change; it is pure, so the order of what
 *  it says is tested. The converter's line and the bytes are read BEFORE the "processing"
 *  branch returns: the core marks an item `processing` while it converts, and a resync
 *  re-sends the whole list with that status — the sheet used to fall back to "Finishing up"
 *  and stop reading the converter's percent and the bytes for the rest of the conversion. */
export function applyRunReading(
  s: VideoState,
  list: DownloadItem[],
  progress: Record<string, Pick<Progress, "id" | "downloaded" | "size" | "speed" | "etaSecs" | "detail"> | undefined>,
): VideoState {
  if (list.length === 0 || s.step === "done" || s.step === "error") return s;
  const failed = list.find((i) => i.status === "failed");
  if (failed) return reduceVideo(s, { type: "item", itemId: failed.id, status: "error", message: failed.error ?? "" });
  if (list.every((i) => i.status === "completed")) {
    const last = list[list.length - 1];
    return reduceVideo(s, { type: "item", itemId: last.id, status: "completed", path: itemPath(last), fileName: last.fileName });
  }
  const allPaused = list.every((i) => i.status === "paused");
  if (allPaused) return reduceVideo(s, { type: "item", itemId: list[0].id, status: "paused" });
  // The core's own line for the item ("Converting 45%", "Getting the video ready…"): first,
  // whatever the item's status says.
  const first = list[0];
  const detailNow = progress?.[first.id]?.detail ?? null;
  let next = detailNow && detailNow.trim() ? reduceVideo(s, { type: "detail", text: detailNow }) : s;
  const agg = aggregateRun(
    list.map((i) => i.id),
    Object.fromEntries(list.map((i) => [i.id, i])),
    progress,
  );
  next = reduceVideo(next, { type: "progress", itemId: first.id, received: agg.received, total: agg.total, speed: agg.speed, eta: agg.eta });
  // The item is processing and nothing said "Converting" yet: the finishing stage.
  if (list.some((i) => i.status === "processing") && next.step !== "converting") {
    next = reduceVideo(next, { type: "phase", step: "merging" });
  }
  return next;
}

/** Where a finished item says its file is (its folder, or the name alone). */
function itemPath(i: DownloadItem): string {
  const dir = i.saveDir?.replace(/[\\/]+$/, "");
  return dir ? `${dir}/${i.fileName}` : i.fileName;
}

/** A file name in the two pieces a Persian reader needs it in (1.0, bug 10): the title, and
 *  the tail that must never be cut or re-ordered — "[aqz-KE-bpKQ].m4a", the page's id and the
 *  extension. Laid out as one left-to-right, unbreakable run, the tail stays whole on whichever
 *  line it falls; cut at its hyphens it came out as "… | m4a.]KE-bpKQ[" on the 0.9 phone. A
 *  name with only an extension keeps that as its tail; one with none is a single piece. */
export function splitFileLabel(name: string): { head: string; tail: string } {
  const withId = /^(.*?)\s*(\[[^\]]*\]\.[^\s.]+)$/.exec(name);
  if (withId) return { head: withId[1], tail: withId[2] };
  // Only a real extension: the LAST word of a name that carries a dot ("Song.flac",
  // "(1m23s–2m45s).mp4") — never a word without one, so an address's last part
  // ("example.com/watch") is not taken for a file's tail.
  const withExt = /^(.*\s)(\S*\.\S+)$/.exec(name);
  if (withExt) return { head: withExt[1].trimEnd(), tail: withExt[2] };
  return { head: name, tail: "" };
}

/** 0.8 (bug 13): the default quality never goes past 1080p…
 *  (Rez's 0.7 test: 2160p60 at 4.14 GB was selected from the first moment). */
export const SAFE_DEFAULT_HEIGHT = 1080;
/** …nor past about a gigabyte: the tallest file under both caps is the one selected. */
export const SAFE_DEFAULT_MAX_BYTES = 1_000_000_000;

/** The default choice (0.8): the best video at or under [`SAFE_DEFAULT_HEIGHT`] and
 *  [`SAFE_DEFAULT_MAX_BYTES`] (merged by the app when the tracks come separately); when every
 *  video is over a cap, the smallest of them — never nothing. Sound only when there is no
 *  video at all (a music page). `None` when nothing is usable. */
export function pickDefaultChoice(info: VideoInfo, embedded: boolean): VideoChoice | null {
  const choices = info.choices ?? [];
  const usable = embedded ? choices.filter(ANDROID_LIMITS.usable) : choices;
  const videos = usable.filter((c) => c.kind === "video");
  const safe = videos
    .filter((c) => (c.height ?? 0) <= SAFE_DEFAULT_HEIGHT && !ANDROID_LIMITS.large(c))
    .sort((a, b) => (b.height ?? 0) - (a.height ?? 0));
  const video = safe[0] ?? videos.sort((a, b) => (a.estSize ?? 0) - (b.estSize ?? 0))[0];
  if (video) return video;
  return pickDefaultAudio(usable);
}

/** 0.8 (bug 3): THE one description of what the sheet will download, built from the state
 *  every time. The selected row, the pressed chip, the button's name and the engine's plan
 *  all read this, so they can never disagree. `mode` is `video` while a video quality is the
 *  pick (sound has no say then, whatever chip is remembered), `original` for the Audio ·
 *  Original row, `convert` for the Convert row. `buttonFormat` is what the button names
 *  (`null`: "Download"); `planFormat` rides to the engine as `audioFormat` (`null`: no
 *  override, the track is saved as it is); `extension` is the file the download saves. */
export function audioSelection(
  s: Pick<VideoState, "choice" | "convertFormat">,
  info: VideoInfo | null,
): { mode: "video" | "original" | "convert"; buttonFormat: ConvertFormat | null; planFormat: ConvertFormat | null; extension: string | null } {
  const choice = s.choice;
  // The chip is in effect only while a sound row is the pick: any row pick clears it, so a
  // chip that is still armed here means the user tapped it (Convert is the selection).
  const fmt = s.convertFormat;
  const page: VideoInfo = info ?? ({ choices: choice ? [choice] : [] } as unknown as VideoInfo);
  const original = audioTwoRows(page, true)?.originalChoice ?? null;
  if (!fmt || !original) {
    if (!choice || choice.kind !== "audio") return { mode: "video", buttonFormat: null, planFormat: null, extension: null };
    const source = (choice.sourceExt ?? "").toLowerCase();
    return { mode: "original", buttonFormat: null, planFormat: null, extension: source || choice.audioFormat || null };
  }
  // The chip that IS the original's file type saves that same file: no format to name.
  const sameFile = chipIsOriginalFormat(original, fmt);
  return {
    mode: "convert",
    // The button always names the chip the user pressed (0.8: "Convert + chip = Download
    // <chip>"); for the original's own file type the engine is asked for nothing — the track
    // is saved as it is, never re-encoded.
    buttonFormat: fmt,
    planFormat: sameFile ? null : fmt,
    extension: sameFile ? (original.sourceExt ?? null) || fmt : fmt,
  };
}

/** 0.8 (bug 3): the output options the engine plans from — the audio selection's format, or
 *  nothing (Audio · Original and every video quality send no override at all). */
export function planOptions(s: Pick<VideoState, "choice" | "convertFormat">, info: VideoInfo | null): { audioFormat?: ConvertFormat } {
  const planFormat = audioSelection(s, info).planFormat;
  return planFormat ? { audioFormat: planFormat } : {};
}

/** The same quality in a fresh list of choices (by id), so a pick made on the quick menu
 *  survives the whole answer replacing the menu in place. */
function sameChoice(choices: VideoChoice[], picked: VideoChoice | null): VideoChoice | null {
  if (!picked) return null;
  return choices.find((c) => c.id === picked.id && c.kind === picked.kind) ?? null;
}

/** How long a quick menu may stay "preparing" before the sheet says the page is taking too
 *  long (ms). The core's poll stops on its own; this is what the user is told. */
export const PREPARING_TIMEOUT_MS = 60_000;

/** A failed read or download in a person's words. The resolver's own codes come first
 *  (`resolver:…`, what the core answers for a YouTube or Instagram page), then the download's
 *  own (`stream:expired`, `instagram:both_failed`, `video:track_incomplete`, a full disk): each
 *  is one sentence and one way forward. `offline` wins when the device has no network. The
 *  engine's text is kept for the log and never shown. */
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
  if (/resolver:busy/.test(detail)) {
    return { kind: "resolver_busy", message: t("Rism's reader is busy right now. Wait a moment and try again."), detail };
  }
  if (/resolver:preparing/.test(detail)) {
    return { kind: "preparing_timeout", message: t("This video took too long to get ready. Try again in a minute."), detail };
  }
  if (/resolver:(server|bad_answer|no_client)/.test(detail)) {
    return { kind: "resolver_refused", message: t("Rism's reader couldn't answer right now. Try again in a little while."), detail };
  }
  if (/resolver:refused/.test(detail)) {
    return { kind: "resolver_refused", message: t("Rism couldn't read this link. It may be private, removed, or not a video — check it and try again."), detail };
  }
  if (/stream:expired/.test(detail)) {
    return { kind: "stream_expired", message: t("The download link for this video ran out. Retry and Rism gets a fresh one."), detail };
  }
  if (/instagram:both_failed/.test(detail)) {
    return { kind: "instagram_both_failed", message: t("Instagram wouldn't give this file, either way Rism tried. Retry, or try again a little later."), detail };
  }
  if (/video:track_incomplete/.test(detail)) {
    return { kind: "track_incomplete", message: t("The video arrived incomplete, so Rism saved nothing. Retry — it continues from what it already has."), detail };
  }
  if (/video:no_space|not enough (free )?(disk )?space|disk full|no space left|ENOSPC/i.test(detail)) {
    return { kind: "no_space", message: t("There isn't enough room on your phone for this file. Free some space and try again."), detail };
  }
  if (/video:merge|could not (put|merge)|cannot put together|two files in a format/i.test(detail)) {
    return { kind: "merge_failed", message: t("Rism couldn't put this video's picture and sound together. Pick another quality — 1080p or lower usually works."), detail };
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

/** 0.8 (bug 4): what the sheet shows for the downloads it started — ONE reading of the
 *  items and their live progress, so the percent, the bytes, the speed and the time left can
 *  never disagree. 0.7 summed `item.size` only: a video item has its size on the live
 *  progress (`Progress.size`), so the total was 0, the fraction never moved and the bar sat
 *  indeterminate at "0 %" while the card below said "13.9 of 101 MB". A track whose size is
 *  really unknown (neither says) is `fraction: null`, with the bytes it has. */
export function aggregateRun(
  itemIds: string[],
  items: Record<string, Pick<DownloadItem, "id" | "downloaded" | "size"> | undefined>,
  progress: Record<string, Pick<Progress, "id" | "downloaded" | "size" | "speed" | "etaSecs"> | undefined>,
): { received: number; total: number; fraction: number | null; speed: number; eta: number } {
  let received = 0;
  let total: number | null = 0;
  let speed = 0;
  let eta = 0;
  for (const id of itemIds) {
    const item = items[id];
    const live = progress?.[id];
    if (!item) continue;
    received += live?.downloaded ?? item.downloaded ?? 0;
    const size = live?.size ?? item.size ?? null;
    if (size == null || size <= 0) total = null;
    else if (total != null) total += size;
    speed += live?.speed ?? 0;
    eta += live?.etaSecs ?? 0;
  }
  return { received, total: total ?? 0, fraction: total == null || total <= 0 ? null : Math.min(1, received / total), speed, eta };
}

/** The steps a download goes through once it started. */
const RUNNING: ReadonlySet<VideoStep> = new Set(["starting", "downloading", "paused", "merging", "converting"]);
/** Whether a download is in flight in this step (it goes on when the sheet closes). */
export function inFlight(step: VideoStep): boolean {
  return RUNNING.has(step);
}
/** The steps in which the download's own progress ticks are taken (1.0: `merging` used to
 *  drop them, so the sheet sat at "0 %" while the card counted the bytes). */
const TICKING: ReadonlySet<VideoStep> = new Set(["downloading", "paused", "merging", "converting"]);

export function reduceVideo(s: VideoState, a: VideoAction): VideoState {
  switch (a.type) {
    case "detect":
      return { ...initialVideo(), step: "detecting", url: a.url };
    case "detected": {
      // The default quality is picked here (the best one this build can finish), so the sheet
      // never shows a choice the download would then refuse. A quick menu opens the sheet at
      // once, marked as still being prepared; a whole answer opens it ready.
      const choice = pickDefaultChoice(a.info, s.embedded);
      const menu = isMenu(a.info);
      return { ...s, step: menu ? "preparing" : "ready", canStart: !menu, info: a.info, choice, category: categoryOf(choice), error: null, errorKind: null };
    }
    case "resolved": {
      // Only for the page this sheet is on, and only while the menu is what it shows (or a
      // download is under way from it): the same sheet, filled in in place. The quality the
      // user picked on the menu is kept when the whole answer still has it.
      if (!a.info.webpageUrl || a.info.webpageUrl !== s.url) return s;
      if (s.step !== "preparing" && !RUNNING.has(s.step)) return s;
      const picked = sameChoice(a.info.choices ?? [], s.choice);
      const choice = picked ?? pickDefaultChoice(a.info, s.embedded);
      const wasPreparing = s.step === "preparing";
      return { ...s, step: wasPreparing ? "ready" : s.step, canStart: true, info: a.info, choice, category: categoryOf(choice) };
    }
    case "preparing_expired": {
      // 0.8 (bug 6): the whole answer never landed. The sheet says so, with a way forward,
      // instead of "Getting the video ready…" for ever beside a Download that cannot start.
      if (s.step !== "preparing") return s;
      const err = explainVideoError("resolver:preparing", false);
      return { ...s, step: "error", error: err, errorKind: err.kind };
    }
    case "failed":
      return { ...s, step: "error", error: explainVideoError(a.raw, a.offline), errorKind: explainVideoError(a.raw, a.offline).kind };
    case "pick":
      // 0.8 (bug 3): picking a row is picking the row — no chip is in effect from then on,
      // be it the Original row or a video quality. (A video pick used to leave the chip
      // armed: 144p then showed "Download MP3".) Tapping a chip re-arms it; its format stays
      // in Settings for the next sound-only sheet.
      if (s.step !== "ready" && s.step !== "preparing") return s;
      // 1.0: another choice is another download — the duplicate prompt is asked again for it.
      return { ...s, choice: a.choice, convertFormat: null, duplicateOf: null, category: categoryOf(a.choice) };
    case "pickConvert":
      if (s.step !== "ready" && s.step !== "preparing") return s;
      // 0.8: a chip is a sound-only choice; it selects the sound (the Original row's track).
      const sound = a.fmt ? (s.info && audioTwoRows(s.info, s.embedded)?.originalChoice) || null : null;
      return {
        ...s,
        convertFormat: a.fmt,
        duplicateOf: null,
        choice: sound ?? s.choice,
        // The category follows the pick, as everywhere (a page with no sound row keeps its
        // video pick and its Video category — never a video labelled Music).
        category: sound ? "music" : categoryOf(s.choice),
      };
    case "start": {
      // From the menu too: the download waits for the whole answer by itself and goes on.
      if (s.step !== "ready" || !s.canStart || !s.choice) return s;
      // 1.0 (bug 6): this page is already in the list — ask before a second copy is taken.
      if (a.duplicateOf && s.duplicateOf !== a.duplicateOf) return { ...s, duplicateOf: a.duplicateOf };
      return { ...s, step: "starting", duplicateOf: null, progress: null, convertProgress: null, received: 0, total: 0, speed: 0, eta: 0, detail: null };
    }
    case "startAgain":
      // The person chose to download it again knowing it is in the list.
      if (s.step !== "ready" || !s.canStart || !s.choice) return s;
      return { ...s, step: "starting", duplicateOf: null, progress: null, convertProgress: null, received: 0, total: 0, speed: 0, eta: 0, detail: null };
    case "started":
      // 1.0: no percent until the first byte is read — a 0 here read as "0 %" beside a card
      // that was already counting (the indeterminate bar is what "nothing yet" looks like).
      return { ...s, step: "downloading", itemIds: a.itemIdList, progress: null };
    case "progress": {
      if (!TICKING.has(s.step)) return s;
      const done = a.total > 0 && a.received >= a.total;
      const now = a.now ?? Date.now();
      // Throttled: the WebView re-renders at most ~10×/s; the final tick is never dropped.
      if (!done && now - s.lastProgressAt < PROGRESS_EVERY_MS) return s;
      // 0.8 (bug 4): the fraction is the bytes' own, monotonic; a size that is unknown keeps
      // the bar indeterminate (null) instead of freezing an earlier, smaller reading.
      const progress =
        a.total > 0
          ? Math.min(1, Math.max(s.progress ?? 0, a.received / a.total))
          : (s.progress ?? 0) > 0 && s.total > 0
            ? s.progress
            : null;
      // The stage stays what it is while converting or finishing: only a paused download
      // is woken back to "downloading" by a tick.
      const step: VideoStep = s.step === "paused" ? "downloading" : s.step;
      return { ...s, step, progress, received: a.received, total: a.total, speed: a.speed, eta: a.eta, lastProgressAt: now };
    }
    case "item":
      // 1.0: only the items THIS sheet started. An event for another download of the same
      // link (a person who tapped Download twice) used to finish the sheet with that file.
      // An allow-list: before the core answers (no ids yet) nothing is this sheet's.
      if (!s.itemIds.includes(a.itemId)) return s;
      if (a.status === "completed") {
        return { ...s, step: "done", progress: 1, convertProgress: null, donePath: a.path ?? null, doneName: a.fileName ?? null, detail: null };
      }
      if (a.status === "error") {
        const err = explainVideoError(a.message ?? "", false);
        return { ...s, step: "error", error: err, errorKind: err.kind, detail: null, convertProgress: null };
      }
      // A conversion keeps its stage through the core's own re-announcements of the item.
      if (s.step === "converting" && a.status !== "paused") return { ...s, step: "converting" };
      return { ...s, step: a.status === "paused" ? "paused" : "downloading" };
    case "phase":
      // "Finishing up" (the item is processing) and back; only while a download is in flight.
      if (s.step !== "downloading" && s.step !== "paused" && s.step !== "merging" && s.step !== "converting") return s;
      // …and never out of the converting stage (a resync re-sends the item as `processing`).
      if (s.step === "converting") return s;
      return a.step === "merging" ? { ...s, step: "merging" } : s;
    case "detail":
      // The download's own one line ("Preparing the video…"): only while it runs. The
      // converter's line ("Converting 45%") names the converting stage and its percent (1.0).
      if (!RUNNING.has(s.step) || s.step === "paused") return s;
      const pct = detailPercent(a.text);
      if (pct != null) return { ...s, step: "converting", convertProgress: pct, detail: a.text };
      return { ...s, step: s.step === "converting" ? "converting" : s.step, detail: a.text };
    case "retry":
      return s.step === "error" && s.url ? { ...initialVideo(), step: "detecting", url: s.url } : s;
    case "reset":
      // The sheet opened for a new link: a finished or failed flow starts over; a download in
      // flight is left alone (the home screen still shows it).
      return RUNNING.has(s.step) ? s : initialVideo();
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
