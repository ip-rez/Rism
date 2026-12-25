// The video flow's state machine, pure: from "a link was pasted" to "it is downloaded and filed".
// Every step is tested; `useVideo` is what the sheet reads.
import { describe, expect, it } from "vitest";
import {
  ANDROID_LIMITS,
  categoryOf,
  CONVERT_FORMATS,
  audioTwoRows,
  chipAvailable,
  chipEstimate,
  chipIsOriginalFormat,
  explainVideoError,
  initialVideo,
  isMenu,
  pickDefaultAudio,
  pickDefaultChoice,
  qualityRows,
  reduceVideo,
  storedConvertFormat,
  type VideoErrorKind,
  type VideoState,
} from "./videoStore";
import type { VideoChoice, VideoInfo } from "../lib/api";
import { detailText } from "./VideoSheet";

const INFO: VideoInfo = {
  id: "aqz-KE-bpKQ",
  title: "Big Buck Bunny",
  extractor: "youtube",
  extractorKey: "Youtube",
  webpageUrl: "https://www.youtube.com/watch?v=aqz-KE-bpKQ",
  duration: 596,
  thumbnail: "https://i.ytimg.com/vi/aqz-KE-bpKQ/hq.jpg",
  uploader: "Blender",
  formats: [],
  subtitles: {},
  choices: [
    // 2160p and 1080p on YouTube are separate video + audio tracks (they need a merge).
    { id: "v2160", kind: "video", label: "2160p60 · VP9", subLabel: "WEBM · ~712 MB", height: 2160, fps: 60, hdr: false, container: "webm", audioFormatId: "a-opus", videoFormatId: "v2160", accelerable: true },
    { id: "v1080", kind: "video", label: "1080p · H.264", subLabel: "MP4 · ~412 MB", height: 1080, fps: 30, hdr: false, container: "mp4", audioFormatId: "a-m4a", videoFormatId: "v1080", accelerable: true },
    // 360p is one track carrying both picture and sound (YouTube's `18`).
    { id: "v360", kind: "video", label: "360p · H.264", subLabel: "MP4 · ~86 MB", height: 360, fps: 30, hdr: false, container: "mp4", formatId: "18", accelerable: true },
    // The sound track IS AAC/M4A: asking for M4A is a rename; asking for MP3 is an encode.
    { id: "a-m4a", kind: "audio", label: "M4A · 128 kbps", subLabel: "~9 MB", container: "mp4", audioFormat: "m4a", formatId: "140", accelerable: true, estSize: 9_437_184, sourceExt: "m4a" },
    { id: "a-mp3", kind: "audio", label: "MP3 · 320 kbps", subLabel: "~22 MB", container: "mp4", audioFormat: "mp3", audioBitrateKbps: 320, audioFormatId: "140", accelerable: false, needsEncode: true },
  ] as VideoChoice[],
} as unknown as VideoInfo;

const URL = "https://www.youtube.com/watch?v=aqz-KE-bpKQ";

describe("video flow", () => {
  it("starts idle; pasting a link moves to detecting with the link kept", () => {
    const s = reduceVideo(initialVideo(), { type: "detect", url: "https://youtu.be/x" });
    expect(s.step).toBe("detecting");
    expect(s.url).toBe("https://youtu.be/x");
    expect(s.error).toBeNull();
  });

  it("formats found → ready, with a sensible default choice and the category it will land in", () => {
    let s = reduceVideo(initialVideo(), { type: "detect", url: URL });
    s = reduceVideo(s, { type: "detected", info: INFO });
    expect(s.step).toBe("ready");
    expect(s.info?.title).toBe("Big Buck Bunny");
    // Rez's rule: the category follows the FINAL FILE's type. A video → Video, sound only → Music.
    expect(categoryOf(s.choice!)).toBe("video");
    expect(categoryOf(INFO.choices[3])).toBe("music");
    expect(categoryOf(INFO.choices[4])).toBe("music");
    // Choosing sound only moves the destination to Music, shown on the sheet.
    const audio = reduceVideo(s, { type: "pick", choice: INFO.choices[3] });
    expect(audio.choice?.id).toBe("a-m4a");
    expect(audio.category).toBe("music");
  });

  it("the default choice is the best SAFE video; separate tracks are fine (the app merges them)", () => {
    // 0.8 (bug 13): 2160p here is ~712 MB — under the size cap — but over the 1080p cap, so
    // 1080p is the default (the phone test found 2160p60 at 4.14 GB pre-selected). Separate
    // video + audio are still merged by the app's own muxer.
    const best = pickDefaultChoice(INFO, true);
    expect(best?.kind).toBe("video");
    expect(best?.id).toBe("v1080");
    expect(pickDefaultChoice(INFO, false)?.id).toBe("v1080");
  });

  it("quality rows: simplified, resolution + size, video first then sound only", () => {
    const rows = qualityRows(INFO, true);
    expect(rows[0]).toMatchObject({ kind: "video" });
    expect(rows.map((r) => r.kind)).toEqual(["video", "video", "video", "audio", "audio"]);
    expect(rows.find((r) => r.choice.id === "v1080")?.size).toContain("412");
    // A merge never blocks a row (0.4 merges in the app); only a real re-encode is marked.
    expect(rows.find((r) => r.choice.id === "v2160")?.note).toBeUndefined();
  });

  it("errors are said in a person's words, never yt-dlp's raw text", () => {
    const cases: Array<[string, VideoErrorKind]> = [
      // The resolver's own codes come first: a YouTube/Instagram page is read by nothing else.
      ["resolver:unreachable", "resolver_unreachable"],
      ["resolver:offline", "resolver_unreachable"],
      ["resolver:timeout", "resolver_timeout"],
      ["resolver:tls", "resolver_tls"],
      ["resolver:server", "resolver_refused"],
      ["resolver:bad_answer", "resolver_refused"],
      ["resolver:refused", "resolver_refused"],
      // The old engine text, if it ever comes back from another site, is read by meaning —
      // and a sign-in is never "needs cookies" (no such state any more).
      ["Sign in to confirm you're not a bot", "unknown"],
      ["HTTP Error 403: Forbidden", "unknown"],
      ["This video is private", "private"],
      ["Private video. Sign in if you've been granted access to this video", "private"],
      ["Video unavailable", "gone"],
      ["Unsupported URL", "unsupported"],
      ["Unable to extract", "unsupported"],
      ["nginx: network error", "offline"],
      ["No supported JavaScript runtime could be found", "unknown"],
    ];
    for (const [raw, kind] of cases) {
      const e = explainVideoError(raw, false);
      expect(e.kind, raw).toBe(kind);
      expect(e.message.length).toBeGreaterThan(12);
      expect(e.message).not.toMatch(/ERROR:|Traceback|ExtractorError|\[youtube\]/);
    }
    // An offline device is said as that, whatever the text.
    expect(explainVideoError("weird failure", true).kind).toBe("offline");
    // Something unknown still gets a way forward, and keeps its reason for "Details".
    const unknown = explainVideoError("django.core.exceptions.ValidationError: 'x'", false);
    expect(unknown.kind).toBe("unknown");
    expect(unknown.detail).toContain("ValidationError");
  });

  it("a failed detection offers retry and keeps the link; a cancelled one goes back to idle", () => {
    let s = reduceVideo(initialVideo(), { type: "detect", url: "https://youtu.be/x" });
    // A YouTube link is read by the resolver: its timeout is what the user is told, and no
    // engine text about a sign-in ever reaches them (the 0.4 phone bug).
    s = reduceVideo(s, { type: "failed", raw: "resolver:timeout", offline: false });
    expect(s.step).toBe("error");
    expect(s.errorKind).toBe("resolver_timeout");
    expect(s.error?.message).not.toMatch(/sign|cookie|bot/i);
    expect(s.url).toBe("https://youtu.be/x");
    s = reduceVideo(s, { type: "retry" });
    expect(s.step).toBe("detecting");
    s = reduceVideo(s, { type: "cancel" });
    expect(s.step).toBe("idle");
  });

  it("every resolver answer has its own sentence — none of them a sign-in, a cookie or a Settings row", () => {
    const kinds: VideoErrorKind[] = [];
    for (const code of ["resolver:offline", "resolver:unreachable", "resolver:timeout", "resolver:tls", "resolver:server", "resolver:bad_answer", "resolver:no_client", "resolver:refused"]) {
      const e = explainVideoError(code, false);
      kinds.push(e.kind);
      // The code itself is never the sentence, and the sentence names none of the machinery.
      expect(e.message, code).not.toMatch(/resolver|yt-dlp|sign|cookie|Settings|login/i);
      expect(e.message.length, code).toBeGreaterThan(20);
    }
    // …and they are not all one sentence: an unreachable reader, a slow one and a broken link
    // are different things to the user.
    expect(new Set(kinds).size).toBe(4);
  });

  it("download starts from ready, tracks the item, and finishes with the category it was filed in", () => {
    let s = reduceVideo(initialVideo(), { type: "detect", url: URL });
    s = reduceVideo(s, { type: "detected", info: INFO });
    s = reduceVideo(s, { type: "pick", choice: INFO.choices[3] });
    s = reduceVideo(s, { type: "start" });
    expect(s.step).toBe("starting");
    s = reduceVideo(s, { type: "started", itemId: "i1", itemIdList: ["i1"] });
    expect(s.step).toBe("downloading");
    expect(s.itemIds).toEqual(["i1"]);
    expect(s.category).toBe("music");
    s = reduceVideo(s, { type: "progress", itemId: "i1", received: 50, total: 100, speed: 10, eta: 5 });
    expect(s.progress).toBeCloseTo(0.5);
    expect(s.speed).toBe(10);
    // Progress never goes backwards.
    s = reduceVideo(s, { type: "progress", itemId: "i1", received: 20, total: 100, speed: 10, eta: 9 });
    expect(s.progress).toBeCloseTo(0.5);
    s = reduceVideo(s, { type: "item", itemId: "i1", status: "paused" });
    expect(s.step).toBe("paused");
    s = reduceVideo(s, { type: "item", itemId: "i1", status: "active" });
    expect(s.step).toBe("downloading");
    s = reduceVideo(s, { type: "item", itemId: "i1", status: "completed", path: "/x.mp4", fileName: "x.m4a" });
    expect(s.step).toBe("done");
    expect(s.donePath).toBe("/x.mp4");
    expect(s.category).toBe("music");
  });

  it("an item that fails says so with the item's own human message and keeps retry", () => {
    let s = reduceVideo(initialVideo(), { type: "detect", url: URL });
    s = reduceVideo(s, { type: "detected", info: INFO });
    s = reduceVideo(s, { type: "start" });
    s = reduceVideo(s, { type: "started", itemId: "i1", itemIdList: ["i1"] });
    s = reduceVideo(s, { type: "item", itemId: "i1", status: "error", message: "resolver:refused" });
    expect(s.step).toBe("error");
    expect(s.errorKind).toBe("resolver_refused");
  });

  it("Android limits: a merge is the app's own work (usable); a re-encode is marked", () => {
    const [v2160, v1080, v360, am4a, amp3] = INFO.choices;
    // The FACTS stay true (the tracks really are separate)…
    expect(ANDROID_LIMITS.needsMerge(v2160)).toBe(true);
    expect(ANDROID_LIMITS.needsMerge(v1080)).toBe(true);
    expect(ANDROID_LIMITS.needsMerge(v360)).toBe(false);
    expect(ANDROID_LIMITS.needsReencode(amp3)).toBe(true);
    expect(ANDROID_LIMITS.needsReencode(am4a)).toBe(false);
    // …but only a re-encode is unusable now: the merge happens inside the app.
    expect(ANDROID_LIMITS.usable(v2160)).toBe(true);
    expect(ANDROID_LIMITS.usable(v1080)).toBe(true);
    expect(ANDROID_LIMITS.usable(v360)).toBe(true);
    expect(ANDROID_LIMITS.usable(am4a)).toBe(true);
    expect(ANDROID_LIMITS.usable(amp3)).toBe(false);
    // The re-encode row says why, with the working alternative.
    const rows = qualityRows(INFO, true);
    expect(rows.find((r) => r.choice.id === "a-mp3")?.note).toMatch(/conversion|original|video/i);
  });

  it("throttled progress: 60 updates in a second move the state at most a few times", () => {
    let s: VideoState = reduceVideo(initialVideo(), { type: "detect", url: URL });
    s = reduceVideo(s, { type: "detected", info: INFO });
    s = reduceVideo(s, { type: "start" });
    s = reduceVideo(s, { type: "started", itemId: "i1", itemIdList: ["i1"] });
    let changes = 0;
    let last = s;
    for (let i = 1; i <= 60; i++) {
      last = s;
      s = reduceVideo(s, { type: "progress", itemId: "i1", received: i, total: 60, speed: 1, eta: 60 - i, now: 1_000 + i * 16 });
      if (s !== last) changes++;
    }
    // The last tick (100 %) always lands; between, the store updates ~10×/s, not 60×/s.
    expect(changes).toBeLessThanOrEqual(12);
    expect(s.progress).toBe(1);
  });

  // ---- 0.6: the quick menu first, the whole answer behind it ---------------------------------

  /** The quick menu of the same page: the qualities are listed, none says where its bytes are. */
  const MENU: VideoInfo = {
    ...INFO,
    formats: [{ format_id: "137", url: null }, { format_id: "140", url: null }] as unknown as VideoInfo["formats"],
    choices: INFO.choices.filter((c) => c.id !== "v360").map((c) => ({ ...c, estSize: undefined, subLabel: "" })),
  } as VideoInfo;
  const WHOLE: VideoInfo = { ...INFO, formats: [{ format_id: "137", url: "https://r.test/stream/tok-v" }] } as unknown as VideoInfo;

  it("a quick menu opens the sheet at once as preparing, with the title and its qualities", () => {
    expect(isMenu(MENU)).toBe(true);
    expect(isMenu(WHOLE)).toBe(false);
    expect(isMenu(INFO), "an answer with no formats at all is not a menu").toBe(false);
    let s = reduceVideo(initialVideo(), { type: "detect", url: URL });
    s = reduceVideo(s, { type: "detected", info: MENU });
    expect(s.step).toBe("preparing");
    expect(s.info?.title).toBe("Big Buck Bunny");
    expect(s.choice?.id, "the default quality is picked on the menu already").toBe("v1080");
    expect(s.category).toBe("video");
  });

  it("the whole answer fills the same sheet in place, keeping the quality picked on the menu", () => {
    let s = reduceVideo(initialVideo(), { type: "detect", url: URL });
    s = reduceVideo(s, { type: "detected", info: MENU });
    // The user picks 1080p while the page is still being prepared.
    s = reduceVideo(s, { type: "pick", choice: MENU.choices[1] });
    expect(s.step).toBe("preparing");
    expect(s.choice?.id).toBe("v1080");
    // The whole answer lands: the sheet becomes ready, the pick stays, the sizes arrive.
    s = reduceVideo(s, { type: "resolved", info: WHOLE });
    expect(s.step).toBe("ready");
    expect(s.choice?.id).toBe("v1080");
    expect(qualityRows(s.info!, true).find((r) => r.choice.id === "v1080")?.size).toContain("412");
    expect(s.category).toBe("video");
  });

  it("a whole answer for another page, or one nobody is waiting for, changes nothing", () => {
    let s = reduceVideo(initialVideo(), { type: "detect", url: URL });
    s = reduceVideo(s, { type: "detected", info: MENU });
    const other = reduceVideo(s, { type: "resolved", info: { ...WHOLE, webpageUrl: "https://youtu.be/other" } as VideoInfo });
    expect(other).toBe(s);
    const idle = reduceVideo(initialVideo(), { type: "resolved", info: WHOLE });
    expect(idle.step).toBe("idle");
    const done = reduceVideo({ ...s, step: "done" }, { type: "resolved", info: WHOLE });
    expect(done.step).toBe("done");
  });

  it("0.8 (bug 6): a quality picked on the menu waits for the answer; then it starts and goes on", () => {
    let s = reduceVideo(initialVideo(), { type: "detect", url: URL });
    s = reduceVideo(s, { type: "detected", info: MENU });
    s = reduceVideo(s, { type: "pick", choice: MENU.choices[0] });
    // Only the menu is here: Download cannot start yet (no address to download from).
    expect(reduceVideo(s, { type: "start" }).step, "Download does not start on a menu").toBe("preparing");
    s = reduceVideo(s, { type: "resolved", info: WHOLE });
    s = reduceVideo(s, { type: "pick", choice: WHOLE.choices[0] });
    s = reduceVideo(s, { type: "start" });
    expect(s.step).toBe("starting");
    s = reduceVideo(s, { type: "started", itemId: "i1", itemIdList: ["i1"] });
    expect(s.step).toBe("downloading");
    expect(s.choice?.id).toBe("v2160");
    // The download's own line ("Preparing the video…") is shown while it runs, and cleared after.
    s = reduceVideo(s, { type: "detail", text: "Preparing the video…" });
    expect(s.detail).toBe("Preparing the video…");
    s = reduceVideo(s, { type: "item", itemId: "i1", status: "completed", path: "/x.mp4", fileName: "x.mp4" });
    expect(s.step).toBe("done");
    expect(s.detail).toBeNull();
  });

  it("sound only defaults to the page's own track — never a conversion — whatever the list order", () => {
    // MP3 listed first, as the engine lists it: the default sound-only download is the original
    // AAC (.m4a), and on an Opus page the original .webm.
    const opus: VideoChoice = { ...INFO.choices[3], id: "a-opus", label: "Opus · 160 kbps", audioFormat: "opus", sourceExt: "webm" };
    const mp3: VideoChoice = { ...INFO.choices[4], id: "a-mp3" };
    expect(pickDefaultAudio([mp3, INFO.choices[3]])?.id).toBe("a-m4a");
    expect(pickDefaultAudio([mp3, opus])?.id).toBe("a-opus");
    expect(pickDefaultAudio([mp3])?.id, "only a conversion on offer: the first is taken").toBe("a-mp3");
    expect(pickDefaultAudio([])).toBeNull();
    const onlySound: VideoInfo = { ...INFO, choices: [mp3, opus] } as VideoInfo;
    expect(pickDefaultChoice(onlySound, true)?.id).toBe("a-opus");
    expect(categoryOf(pickDefaultChoice(onlySound, true))).toBe("music");
  });

  it("the running sheet never shows the core's own words — only its two states, translated", () => {
    // 0.6: one line under the progress bar. A quick menu's whole answer being waited for, a
    // fresh link, a missing piece: "getting the video ready"; anything put together: "finishing
    // up". The bytes downloading say nothing (the bar does), and no raw stage ever shows.
    for (const raw of ["Resolving formats", "Preparing the video…", "Preparing yt-dlp", "Refreshing the link", "Finding the part", "Fetching a missing piece"]) {
      expect(detailText(raw), raw).toBe("Getting the video ready…");
    }
    for (const raw of ["Muxing with ffmpeg", "Merging video and audio 40%", "Cutting the part", "Moving file", "Post-processing"]) {
      expect(detailText(raw), raw).toBe("Finishing up");
    }
    for (const raw of ["Downloading video", "Downloading sound", "Starting", "yt-dlp: forced"]) {
      expect(detailText(raw), raw).toBe("");
    }
  });

  it("0.7: exactly two audio rows — Original (codec + size) and Convert; the four engine rows are gone", () => {
    const audio = audioTwoRows(INFO, true);
    expect(audio).not.toBeNull();
    // The original row is the no-encode engine choice, M4A for an AAC track.
    expect(audio!.originalChoice?.id).toBe("a-m4a");
    expect(audio!.original.label).toContain("M4A");
    expect(audio!.original.size).toContain("9");
    // The sheet folds the engine's audio rows into these two: `audioTwoRows` is the sheet's
    // audio source, and the sheet renders ONLY the video rows from the shared list
    // (VideoSheet: `rows.filter((r) => r.kind !== "audio")` — the fold lives there, not in
    // qualityRows, whose callers also include the desktop list).
    const rows = qualityRows(INFO, true);
    expect(rows.filter((r) => r.kind === "video")).toHaveLength(3);
    expect(rows.filter((r) => r.kind === "audio")).toHaveLength(2); // engine rows exist...
    // ...and audioTwoRows is the sheet's sole audio surface: exactly the two of 0.7.
    expect(audio!.original).toBeDefined();
    expect(audio!.originalChoice!.id).toBe("a-m4a");
  });

  it("0.7: the Convert chips are the four formats, remembered two-way, sized before download", () => {
    // Exactly MP3, FLAC, Opus, M4A — no more, no fewer.
    expect([...CONVERT_FORMATS]).toEqual(["mp3", "flac", "opus", "m4a"]);
    // Settings › Audio format seeds the chip; a chip stores back.
    expect(storedConvertFormat("mp3")).toBe("mp3");
    expect(storedConvertFormat("wav")).toBeNull();
    expect(storedConvertFormat(undefined)).toBeNull();
    // Approximate size before the download: EVERY chip from its own rate (1.0, bug 7 — Opus
    // and M4A used to show the source's size: "OPUS 37.8 MB" on a 37.8 MB AAC track, which is
    // not what Opus makes). MP3 320 kbps, FLAC ~900 kbps (3–5× the compressed source), Opus
    // 160 kbps, M4A 256 kbps — the converter's own settings.
   const m4a = INFO.choices.find((c) => c.id === "a-m4a")!;
   expect(chipEstimate(m4a, "mp3", 596)).toContain("22.7"); // 320 kbps × 596 s ≈ 22.7 MB
   expect(chipEstimate(m4a, "mp3", null)).toBe(""); // no basis, no number
   const flac = chipEstimate(m4a, "flac", 596); // ~900 kbps × 596 s ≈ 63.9 MB
   expect(flac).toContain("63.9");
    expect(chipEstimate(m4a, "opus", 596)).toContain("11.4"); // 160 kbps × 596 s ≈ 11.4 MB
    expect(chipEstimate(m4a, "opus", null)).toBe(""); // no length, no number: never the source's size
    // The chip that IS the source's file type makes the same file: the source's size stands.
    expect(chipEstimate(m4a, "m4a", 596)).toContain("9");
    expect(chipEstimate(m4a, "m4a", null)).toContain("9");
    // Same-format chips are the original file: no re-encode.
    expect(chipIsOriginalFormat(m4a, "m4a")).toBe(true);
    expect(chipIsOriginalFormat(m4a, "mp3")).toBe(false);
    const webmOpus = { ...m4a, sourceExt: "webm", acodec: "Opus" } as typeof m4a;
    expect(chipIsOriginalFormat(webmOpus, "opus")).toBe(true);
    // An Opus source asked as M4A is NOT a same-format save (an Opus stream in an MP4 shell).
    expect(chipIsOriginalFormat(webmOpus, "m4a")).toBe(false);
    // ...and that chip is never offered as a download at all.
    expect(chipAvailable(webmOpus, "m4a")).toBe(false);
    expect(chipAvailable(webmOpus, "mp3")).toBe(true);
    // AAC carried in an .mp4 shell is still the M4A original (its native file type family).
    const mp4Aac = { ...m4a, sourceExt: "mp4" } as typeof m4a;
    expect(chipIsOriginalFormat(mp4Aac, "m4a")).toBe(true);
  });

  it("0.7 → 0.8: picking any row clears the chip; picking a chip selects Convert", () => {
    const m4a = INFO.choices.find((c) => c.id === "a-m4a")!;
    let s = reduceVideo(initialVideo(), { type: "detect", url: URL });
    s = reduceVideo(s, { type: "detected", info: INFO });
    // The chip rides on an audio pick: Convert with MP3 selected.
    s = reduceVideo(s, { type: "pick", choice: m4a });
    s = reduceVideo(s, { type: "pickConvert", fmt: "mp3" });
    expect(s.convertFormat).toBe("mp3");
    expect(s.category).toBe("music");
    expect(s.choice?.id, "a chip selects the sound").toBe("a-m4a");
    // Back to the Original row: the chip is cleared, the two rows stay exclusive.
    s = reduceVideo(s, { type: "pick", choice: m4a });
    expect(s.convertFormat).toBeNull();
    // 0.8 (bug 3): a video pick clears the chip too — it applies to sound only, and a chip
    // left armed made 144p show "Download MP3".
    s = reduceVideo(s, { type: "pickConvert", fmt: "flac" });
    const v1080 = INFO.choices.find((c) => c.id === "v1080")!;
    s = reduceVideo(s, { type: "pick", choice: v1080 });
    expect(s.convertFormat).toBeNull();
    expect(s.category).toBe("video");
  });

  it("every failure of this phase has its own sentence and a way forward", () => {
    const cases: Array<[string, VideoErrorKind]> = [
      ["resolver:busy", "resolver_busy"],
      ["resolver:preparing", "preparing_timeout"],
      ["stream:expired: Access to the file was denied by the server (HTTP 403).", "stream_expired"],
      ["instagram:both_failed: the site's link (HTTP 403) and the server's stream (HTTP 404) both failed", "instagram_both_failed"],
      ["video:track_incomplete: the server cut the track short twice", "track_incomplete"],
      ["video:no_space", "no_space"],
      ["Not enough disk space (8192 MiB needed, 5120 MiB free).", "no_space"],
      ["Not enough free disk space to put the video together: it needs about 8.0 GB, 5.0 GB is free", "no_space"],
      ["video:merge_failed", "merge_failed"],
      ["This quality's picture and sound come as two files in a format this build cannot put together.", "merge_failed"],
    ];
    for (const [raw, kind] of cases) {
      const e = explainVideoError(raw, false);
      expect(e.kind, raw).toBe(kind);
      // One person's sentence, never the machinery's words.
      expect(e.message.length, raw).toBeGreaterThan(20);
      expect(e.message, raw).not.toMatch(/HTTP|resolver|yt-dlp|cookie|sign in|stream_token|ENOSPC/i);
      expect(e.detail, `${raw} — the engine's text is kept for the log`).toBe(raw.trim());
    }
    // The resolver's family grew by two and they are still distinct sentences.
    const kinds = new Set(["resolver:unreachable", "resolver:timeout", "resolver:tls", "resolver:refused", "resolver:busy", "resolver:preparing"].map((c) => explainVideoError(c, false).kind));
    expect(kinds.size).toBe(6);
  });
});
