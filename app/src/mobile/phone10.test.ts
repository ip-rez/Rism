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
  chipEstimate,
  chipNeedsNoConversion,
  detailPercent,
  findDuplicate,
  formatNote,
  initialVideo,
  reduceVideo,
  runFigures,
  type VideoState,
} from "./videoStore";
import type { VideoChoice, VideoInfo } from "../lib/api";
import type { DownloadItem } from "../lib/types";

declare const process: { getBuiltinModule(id: "node:fs"): { readFileSync(path: URL, encoding: "utf8"): string } };
const read = (rel: string) => () => process.getBuiltinModule("node:fs").readFileSync(new URL(rel, import.meta.url), "utf8");
const css = read("./mobile.css");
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
    expect(detailPercent("Converting")).toBeNull();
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
});

describe("1.0 · bug 10 — a one-line header and clean RTL", () => {
  const rule = (selector: string) => {
    const m = new RegExp(`${selector.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}\\s*\\{([^}]*)\\}`).exec(css());
    return m ? m[1] : "";
  };

  it("the header's summary stays on one line", () => {
    const sub = rule(".m-topbar__sub");
    expect(sub).toMatch(/white-space:\s*nowrap/);
    expect(sub).not.toMatch(/-webkit-line-clamp/);
    expect(sub).toMatch(/text-overflow:\s*ellipsis/);
  });

  it("a title with an emoji and an extension keeps its order in RTL", () => {
    for (const sel of [".m-card__name", ".vid-card__title", ".upd-status__name"]) {
      expect(rule(sel), sel).toMatch(/unicode-bidi:\s*plaintext/);
    }
  });

  it("the card's second line wraps instead of being cut", () => {
    const sub = rule(".m-card__sub");
    expect(sub).toMatch(/flex-wrap:\s*wrap/);
    expect(sub).not.toMatch(/overflow:\s*hidden/);
  });
});

describe("1.0 · bug 5 — one sheet at a time", () => {
  it("a sheet that is replaced leaves at once: no exit animation beside the new one", () => {
    // Two sheets stacked on the phone: the old one played its 200 ms exit while the new one
    // entered. A replaced sheet renders nothing from the moment it is replaced.
    expect(sheet()).toMatch(/useMobileUi\(\(s\) => s\.sheetReplaced\)/);
    // Both the scrim and the sheet leave with a zero-length exit when they were replaced.
    expect(sheet().match(/exitNow \? \{[^}]*transition: \{ duration: 0 \} \}/g)?.length).toBe(2);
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
});
