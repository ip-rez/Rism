// The video flow's state machine, pure: from "a link was pasted" to "it is downloaded and filed".
// Every step is tested; `useVideo` is what the sheet reads.
import { describe, expect, it } from "vitest";
import {
  ANDROID_LIMITS,
  categoryOf,
  explainVideoError,
  initialVideo,
  pickDefaultChoice,
  qualityRows,
  reduceVideo,
  type VideoErrorKind,
  type VideoState,
} from "./videoStore";
import type { VideoChoice, VideoInfo } from "../lib/api";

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
    { id: "a-m4a", kind: "audio", label: "M4A · 128 kbps", subLabel: "~9 MB", container: "mp4", audioFormat: "m4a", formatId: "140", accelerable: true },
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

  it("the default choice is the best video; separate tracks are fine (the app merges them)", () => {
    // 0.4: the app puts separate video + audio together with its own muxer, so 2160p (the
    // tallest) is the default, exactly as on a desktop.
    const best = pickDefaultChoice(INFO, true);
    expect(best?.kind).toBe("video");
    expect(best?.id).toBe("v2160");
    expect(pickDefaultChoice(INFO, false)?.id).toBe("v2160");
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
});
