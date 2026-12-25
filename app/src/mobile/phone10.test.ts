// 1.0-beta: the regressions of the 0.9 phone test, as pure rules. Reza's 0.9 test (2026-12-25):
// the Downloading sheet sat at "0 %" while the card said "13.0 of 37.8 MB"; a "Saved" sheet of
// the PREVIOUS file stayed on screen when a new download began; the speed read "999 MB/s" at
// the start; the Opus and M4A chips showed the source's own 37.8 MB; the FLAC note showed for
// MP3 and was cut off; the header's "1 Active · 2 Downloads" broke into two lines. Each test
// names the rule it pins; none needs a device.
import { describe, expect, it } from "vitest";

import { detailText, videoTitle } from "./VideoSheet";
import {
  CONVERT_FORMATS,
  aggregateRun,
  applyRunReading,
  chipEstimate,
  chipNeedsNoConversion,
  detailPercent,
  findDuplicate,
  formatNote,
  initialVideo,
  reduceVideo,
  runFigures,
  splitFileLabel,
  type VideoState,
} from "./videoStore";
import type { VideoChoice, VideoInfo } from "../lib/api";
import type { DownloadItem } from "../lib/types";

declare const process: { getBuiltinModule(id: "node:fs"): { readFileSync(path: URL, encoding: "utf8"): string } };
const read = (rel: string) => () => process.getBuiltinModule("node:fs").readFileSync(new URL(rel, import.meta.url), "utf8");
const css = read("./mobile.css");
/** The body of the FIRST rule whose selector is exactly `selector`. */
const rule = (selector: string) => {
  const m = new RegExp(`${selector.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}\\s*\\{([^}]*)\\}`).exec(css());
  return m ? m[1] : "";
};
const store = read("./mobileStore.ts");
const sheet = read("./BottomSheet.tsx");

const YT = "https://www.youtube.com/watch?v=aqz-KE-bpKQ";

/** The 0.9 phone's page: an AAC track of 37.8 MB, 41 min 10 s — Reza's own download. */
const M4A: VideoChoice = {
  id: "a-m4a", kind: "audio", label: "Audio · M4A (original AAC)", subLabel: "M4A · ~37.8 MB", hdr: false,
  container: "mp4", audioFormat: "m4a", formatId: "140", estSize: 39_636_480, accelerable: true,
  sourceExt: "m4a", acodec: "mp4a.40.2", needsEncode: false,
};
const INFO = {
  id: "aqz-KE-bpKQ", title: "Big Buck Bunny", extractor: "youtube", webpageUrl: YT,
  duration: 2470, thumbnail: null, formats: [], subtitles: {}, choices: [M4A],
} as unknown as VideoInfo;

const ready = (): VideoState => reduceVideo(reduceVideo(initialVideo(), { type: "detect", url: YT }), { type: "detected", info: INFO });
const running = (): VideoState => {
  let s = ready();
  s = reduceVideo(s, { type: "start" });
  return reduceVideo(s, { type: "started", itemId: "new-1", itemIdList: ["new-1"] });
};

describe("1.0 · bug 2 — the Downloading sheet shows the card's own numbers", () => {
  it("progress is taken while the item is processing, not dropped", () => {
    // The card read 13.0 of 37.8 MB; the sheet read "0 %". The core marks an item
    // `processing` before the finishing stage, the sheet moved to `merging`, and the reducer
    // dropped every progress tick from then on.
    let s = running();
    s = reduceVideo(s, { type: "phase", step: "merging" });
    s = reduceVideo(s, { type: "progress", itemId: "new-1", received: 13_631_488, total: 39_636_480, speed: 4_194_304, eta: 6, now: 10_000 });
    expect(s.received).toBe(13_631_488);
    expect(s.total).toBe(39_636_480);
    expect(s.progress).toBeCloseTo(13_631_488 / 39_636_480, 6);
    expect(s.speed).toBe(4_194_304);
    expect(s.eta).toBe(6);
  });

  it("an unknown size shows the bytes, never a fake 0 %", () => {
    const agg = aggregateRun(["new-1"], { "new-1": { id: "new-1", downloaded: 5_000_000, size: 0 } }, { "new-1": { id: "new-1", downloaded: 5_000_000, size: null, speed: 1_000, etaSecs: null } });
    expect(agg.fraction).toBeNull();
    expect(agg.received).toBe(5_000_000);
    const fig = runFigures({ ...running(), progress: null, received: 5_000_000, total: 0, speed: 1_000, eta: 0 });
    expect(fig.pct).toBe("");
    expect(fig.bytes).toBe("4.8 MB");
  });

  it("the figures come from the same reading the card shows", () => {
    const fig = runFigures({ ...running(), progress: 13_631_488 / 39_636_480, received: 13_631_488, total: 39_636_480, speed: 4_194_304, eta: 6 });
    expect(fig.pct).toBe("34 %");
    expect(fig.bytes).toBe("13.0 MB / 37.8 MB");
    expect(fig.speed).toBe("4.0 MB/s");
    expect(fig.eta).toBe("0:06 left");
  });
});

describe("1.0 · a Converting stage, said in its own words", () => {
  it("the core's converting line names the stage and its percent", () => {
    expect(detailPercent("Converting 45%")).toBeCloseTo(0.45);
    expect(detailPercent("Converting 100%")).toBe(1);
    // The core's first line names the stage before the converter reports a percent: 0, not null.
    expect(detailPercent("Converting")).toBe(0);
    expect(detailPercent("Muxing with ffmpeg")).toBeNull();
    expect(detailText("Converting 45%")).toBe("Converting");
    expect(detailText("Moving file")).toBe("Finishing up");
  });

  it("a converting detail moves the sheet to its converting step with the percent", () => {
    let s = running();
    s = reduceVideo(s, { type: "phase", step: "merging" });
    s = reduceVideo(s, { type: "detail", text: "Converting 45%" });
    expect(s.step).toBe("converting");
    expect(s.convertProgress).toBeCloseTo(0.45);
    expect(videoTitle(s.step)).toBe("Converting");
    // Progress ticks keep arriving while it converts (the download is whole: 100 %).
    s = reduceVideo(s, { type: "progress", itemId: "new-1", received: 39_636_480, total: 39_636_480, speed: 0, eta: 0, now: 20_000 });
    expect(s.step).toBe("converting");
    expect(s.progress).toBe(1);
  });

  it("a paused download is never 'converting'", () => {
    let s = running();
    s = reduceVideo(s, { type: "item", itemId: "new-1", status: "paused" });
    s = reduceVideo(s, { type: "detail", text: "Converting 45%" });
    expect(s.step).toBe("paused");
  });

  it("stays converting through the events the core really sends (the sheet's own reading)", () => {
    // The reviewer's finding: the core mutates the item's status to `processing` while it
    // converts and a webview-lag resync re-sends the WHOLE list with that status; the sheet
    // used to move back to "merging" and stop reading the converter's line and the bytes.
    const item = (status: string): DownloadItem => ({ id: "new-1", status, url: YT, fileName: "x.mp3", downloaded: 39_636_480, size: 39_636_480, kind: "video" }) as unknown as DownloadItem;
    const live = { "new-1": { id: "new-1", status: "processing", downloaded: 39_636_480, size: 39_636_480, speed: 0, etaSecs: null, detail: "Converting 45%" } } as never;
    let s = running();
    // 1. The core's FIRST line names the stage with no percent yet.
    s = applyRunReading(s, [item("downloading")], { "new-1": { id: "new-1", status: "downloading", downloaded: 39_636_480, size: 39_636_480, speed: 0, etaSecs: null, detail: "Converting" } } as never);
    expect(s.step).toBe("converting");
    expect(s.convertProgress).toBe(0);
    // 2. The resync: the whole list arrives with the item `processing`.
    s = applyRunReading(s, [item("processing")], live);
    expect(s.step, "a resync must not move the sheet back to merging").toBe("converting");
    expect(s.convertProgress).toBeCloseTo(0.45);
    // 3. An item update with an active status (the core re-announces the item).
    s = reduceVideo(s, { type: "item", itemId: "new-1", status: "active" });
    expect(s.step).toBe("converting");
    // 4. The bytes are still read while converting.
    expect(s.received).toBe(39_636_480);
  });
});

describe("1.0 · bug 3 — the sheet follows the items the core started, never a guess", () => {
  it("an old download's completion does not finish the new one's sheet", () => {
    // Three downloads of the same link: an event for the OLD item must not move the sheet.
    let s = running();
    s = reduceVideo(s, { type: "item", itemId: "old-1", status: "completed", path: "/Music/Old.m4a", fileName: "Old.m4a" });
    expect(s.step).toBe("downloading");
    s = reduceVideo(s, { type: "item", itemId: "new-1", status: "completed", path: "/Music/New.mp3", fileName: "New.mp3" });
    expect(s.step).toBe("done");
    expect(s.doneName).toBe("New.mp3");
  });

  it("before the core answers (itemIds empty), a foreign item is ignored", () => {
    // While the sheet is in `starting` (itemIds = []), an event for another download must not
    // move this sheet to `done`.
    const starting = reduceVideo(ready(), { type: "start", duplicateOf: null });
    expect(starting.itemIds).toEqual([]);
    const after = reduceVideo(starting, { type: "item", itemId: "other", status: "completed", path: "/x", fileName: "Other.m4a" });
    expect(after.step).toBe("starting");
    expect(after.doneName).toBeNull();
  });

  it("a started sheet begins at no percent, not at a fake zero", () => {
    const s = running();
    expect(s.progress).toBeNull();
  });
});

describe("1.0 · bug 7 — honest Convert sizes", () => {
  it("every chip is sized from its own bitrate, never from the source's size", () => {
    // 37.8 MB AAC → the chips said OPUS 37.8 MB and M4A 37.8 MB (the source's own size copied).
    expect(chipEstimate(M4A, "mp3", INFO.duration)).toBe("94.2 MB");
    expect(chipEstimate(M4A, "flac", INFO.duration)).toBe("265 MB");
    expect(chipEstimate(M4A, "opus", INFO.duration)).toBe("47.1 MB");
    for (const f of ["mp3", "flac", "opus"] as const) expect(chipEstimate(M4A, f, INFO.duration), f).not.toBe("37.8 MB");
    // M4A at its own rate when it IS a conversion (a non-AAC source); the 37.8 MB AAC asked
    // for as M4A is the same file, and says so (the next test).
    const mp3Source = { ...M4A, sourceExt: "mp3", audioFormat: "mp3" } as VideoChoice;
    expect(chipEstimate(mp3Source, "m4a", INFO.duration)).toBe("75.4 MB");
  });

  it("the M4A chip on an M4A source says no conversion is needed", () => {
    expect(chipNeedsNoConversion(M4A, "m4a")).toBe(true);
    expect(chipNeedsNoConversion(M4A, "mp3")).toBe(false);
    expect(chipNeedsNoConversion(M4A, "flac")).toBe(false);
    const opusSource = { ...M4A, sourceExt: "webm", audioFormat: "opus" } as VideoChoice;
    expect(chipNeedsNoConversion(opusSource, "opus")).toBe(true);
    expect(chipNeedsNoConversion(opusSource, "m4a")).toBe(false);
  });

  it("a chip with no duration and a different size is not shown as the source's size", () => {
    // Nothing is shown without a basis: no duration → no size for the re-encoded chips.
    expect(chipEstimate(M4A, "opus", null)).toBe("");
    const mp3Source = { ...M4A, sourceExt: "mp3", audioFormat: "mp3" } as VideoChoice;
    expect(chipEstimate(mp3Source, "m4a", null)).toBe("");
  });
});

describe("1.0 · bug 8 — the format note belongs to its format alone", () => {
  it("each chip has its own note, shown only while that chip is selected", () => {
    expect(formatNote("flac", M4A)).toMatch(/FLAC/);
    expect(formatNote("mp3", M4A)).toMatch(/MP3/);
    expect(formatNote("opus", M4A)).toMatch(/Opus/);
    expect(formatNote("m4a", M4A)).toMatch(/no conversion/i);
    expect(formatNote(null, M4A)).toBeNull();
  });

  it("the note is one short sentence that fits the sheet's width", () => {
    for (const f of CONVERT_FORMATS) {
      const n = formatNote(f, M4A)!;
      expect(n.length, f).toBeLessThan(110);
      expect(n.includes("\n"), f).toBe(false);
    }
  });

  it("the four chips stay in two rows on a narrow phone, the note above the footer", () => {
    // Seen in the real render at 320×640: the chips stacked one per row, the fourth chip and
    // the note slid under the fixed footer. The Convert row has no size column (its chips take
    // the whole width), and on a narrow phone the chips are compact.
    expect(rule("div.vid-row")).toMatch(/grid-template-columns:\s*auto 1fr/);
    // …inside the one width query the sheet already has (0.9: nothing above 340 px changes).
    const narrow = css().slice(css().indexOf("@media (max-width: 340px)"));
    expect(narrow.slice(0, narrow.indexOf("\n}\n"))).toMatch(/\.vid-chip\s*\{[^}]*padding:\s*4px 8px/);
    expect(css().match(/@media \(max-width:/g)?.length).toBe(1);
  });
});

describe("1.0 · bug 10 — a one-line header and clean RTL", () => {
  it("the header's summary stays on one line", () => {
    const sub = rule(".m-topbar__sub");
    expect(sub).toMatch(/white-space:\s*nowrap/);
    expect(sub).not.toMatch(/-webkit-line-clamp/);
    expect(sub).toMatch(/text-overflow:\s*ellipsis/);
  });

  it("a title with an emoji and an extension keeps its order in RTL", () => {
    for (const sel of [".m-card__name", ".vid-card__title", ".upd-status__name"]) {
      // One direction for the whole name (from `dir="auto"`), never one per line.
      expect(rule(sel), sel).toMatch(/unicode-bidi:\s*isolate/);
    }
  });

  it("the card's second line wraps instead of being cut", () => {
    const sub = rule(".m-card__sub");
    expect(sub).toMatch(/flex-wrap:\s*wrap/);
    expect(sub).not.toMatch(/overflow:\s*hidden/);
  });

  it("a number with a Latin unit keeps its own order in RTL", () => {
    // Seen in the real render: "MB 37.8", "MB/s 4.0", a chip's "MB 94.2" — the unit jumped in
    // front of the number in Persian. Every figure reads left to right, on its own.
    for (const sel of [".m-card__stats > span", ".m-card__stat-chip", ".m-card__speed", ".m-card__pct", ".m-speed-pill .m-tnum"]) {
      expect(rule(sel), sel).toMatch(/unicode-bidi:\s*isolate/);
      expect(rule(sel), sel).toMatch(/direction:\s*ltr/);
    }
    // The chip's size sits in a span of its own, direction fixed by its container rule.
    expect(css()).toMatch(/\.vid-chip \.m-chip__n[^{]*\{[^}]*direction:\s*ltr/);
  });

  it("a file name takes one direction for the whole name", () => {
    // Seen in the real render: a Persian name broke as "… | m4a.[KE-bpKQ]" — the second line
    // started on the Latin id and was laid out on its own. The name is one `dir="auto"` run.
    const card = read("./DownloadCard.tsx")();
    expect(card).toMatch(/className="m-card__name m-clamp2" dir="auto"/);
  });

  it("a file name breaks between words, never inside its id or extension", () => {
    // Seen in the real render: "[aqz-KE-bpKQ].m4a" was cut mid-id across the two lines and the
    // pieces took directions of their own ("… | m4a.[KE-bpKQ]"). A word only breaks when it is
    // longer than a whole line.
    const clamp = rule(".m-clamp2");
    expect(clamp).not.toMatch(/word-break:\s*break-(word|all)/);
    expect(clamp).toMatch(/overflow-wrap:\s*break-word/);
  });

  it("the id and the extension of a file name are one unbreakable piece", () => {
    // The 0.9 phone: a Persian title came out as "… | m4a.]KE-bpKQ[" — the id was cut at a
    // hyphen across two lines and its brackets mirrored.
    expect(splitFileLabel("آهنگ 🎵 تست تبدیل صدا [aqz-KE-bpKQ].m4a")).toEqual({ head: "آهنگ 🎵 تست تبدیل صدا", tail: "[aqz-KE-bpKQ].m4a" });
    expect(splitFileLabel("Big Buck Bunny [aqz-KE-bpKQ].mp3")).toEqual({ head: "Big Buck Bunny", tail: "[aqz-KE-bpKQ].mp3" });
    expect(splitFileLabel("Lecture (1m23s–2m45s).mp4")).toEqual({ head: "Lecture", tail: "(1m23s–2m45s).mp4" });
    expect(splitFileLabel("01 - Song.flac")).toEqual({ head: "01 -", tail: "Song.flac" });
    // One Latin word: nothing to re-order.
    expect(splitFileLabel("Lecture.mp4")).toEqual({ head: "Lecture.mp4", tail: "" });
    // No extension (a stream saved under a bare name): one piece, nothing invented.
    expect(splitFileLabel("https://example.com/watch?v=1")).toEqual({ head: "https://example.com/watch?v=1", tail: "" });
    expect(splitFileLabel(".hidden")).toEqual({ head: ".hidden", tail: "" });
  });
});

describe("1.0 · bug 5 — one sheet at a time", () => {
  it("a sheet that is replaced leaves at once: no exit animation beside the new one", () => {
    // Two sheets stacked on the phone: the old one played its 200 ms exit while the new one
    // entered. AnimatePresence keeps an exiting child's last props, so a faster exit could
    // not reach the leaving sheet (measured in the real render: two sheets for ~200 ms). A
    // replaced sheet now renders nothing at all from the moment it is replaced.
    expect(sheet()).toMatch(/useMobileUi\(\(s\) => s\.sheetReplaced\)/);
    expect(sheet()).toMatch(/if \(!open && replaced\) return null;/);
    // …and it comes after every hook (React's rules of hooks).
    expect(sheet().indexOf("if (!open && replaced) return null;")).toBeGreaterThan(sheet().lastIndexOf("useEffect("));
  });

  it("opening a sheet while another is open marks the swap", () => {
    expect(store()).toMatch(/sheetReplaced: s\.sheet !== null && s\.sheet\.kind !== sheet\.kind/);
  });
});

describe("1.0 · bug 6 — a repeated download is asked about", () => {
  const old = (id: string, pageUrl: string | undefined, extra: Partial<DownloadItem> = {}): DownloadItem =>
    ({ id, url: pageUrl ?? YT, fileName: `Big Buck Bunny [aqz-KE-bpKQ].m4a`, status: "completed", kind: "video", media: pageUrl === undefined ? undefined : { pageUrl }, trashed: false, addedAt: 1, ...extra }) as unknown as DownloadItem;

  it("finds the newest download of the same page that is still in the list", () => {
    const items = {
      a: old("a", YT, { addedAt: 1 }),
      b: old("b", YT, { addedAt: 2, fileName: "B.mp3" }),
      c: old("c", "https://www.youtube.com/watch?v=other"),
      t: old("t", YT, { addedAt: 3, trashed: true }),
    };
    expect(findDuplicate(items, YT)?.id).toBe("b");
    expect(findDuplicate({ c: items.c }, YT)).toBeNull();
    expect(findDuplicate({}, YT)).toBeNull();
  });

  it("Download on a page already in the list asks first instead of starting", () => {
    let s = ready();
    s = reduceVideo(s, { type: "start", duplicateOf: "b" });
    expect(s.step).toBe("ready");
    expect(s.duplicateOf).toBe("b");
  });

  it("Download again starts it; a page with no earlier download starts at once", () => {
    let s = reduceVideo(ready(), { type: "start", duplicateOf: "b" });
    s = reduceVideo(s, { type: "startAgain" });
    expect(s.step).toBe("starting");
    expect(s.duplicateOf).toBeNull();
    s = reduceVideo(ready(), { type: "start", duplicateOf: null });
    expect(s.step).toBe("starting");
  });

  it("a failed download of the same page is not a duplicate: it can be retried", () => {
    // The sheet's own failed item stays in the list; Retry must not be told "already downloaded".
    const failed = old("f", YT, { status: "failed", addedAt: 5 });
    expect(findDuplicate({ f: failed }, YT)).toBeNull();
    const idle = old("i", YT, { status: "idle", addedAt: 6 });
    expect(findDuplicate({ i: idle }, YT)).toBeNull();
  });

  it("changing the quality after the duplicate prompt asks again for the new choice", () => {
    let s = reduceVideo(ready(), { type: "start", duplicateOf: "b" });
    s = reduceVideo(s, { type: "pickConvert", fmt: "flac" });
    expect(s.duplicateOf).toBeNull();
    expect(s.convertFormat).toBe("flac");
  });
});
