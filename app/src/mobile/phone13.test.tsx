// 1.3-beta: the regressions of the 1.2 phone test, as pure rules and source guards. Rez's 1.2
// test (2026-12-26 01:18): the Converting sheet said "Converting to MP3 · 22 %" while the card
// behind it said "Processing · 0.0 % · 0 B / 35.9 MB"; a return from Recents brought the logo
// and a loading screen; app-to-app transitions ghosted. Then (01:23): two speed indicators,
// the header one goes. Each test names the rule it pins; none needs a device.
import { describe, expect, it } from "vitest";

import { bytesLine, progressOf, statusView } from "../lib/present";
import { applyRunReading, initialVideo, reduceVideo } from "./videoStore";
import type { DownloadItem, Progress } from "../lib/types";

declare const process: { getBuiltinModule(id: "node:fs"): { readFileSync(path: URL, encoding: "utf8"): string } };
const src = (rel: string) => process.getBuiltinModule("node:fs").readFileSync(new URL(rel, import.meta.url), "utf8");

/** The 1.2 phone's download while it converts: an AAC track of 35.9 MB, whole, the converter at 22 %. */
const SIZE = 37_626_060;
const ITEM: DownloadItem = {
  id: "c1", kind: "http", url: "https://e/x", fileName: "Big Buck Bunny [aqz-KE-bpKQ].m4a", saveDir: "/Music",
  size: SIZE, downloaded: SIZE, status: "processing", category: "music", description: "", addedAt: 0,
  connections: 0, speedLimit: 0, trashed: false, position: 0, mirrors: [],
};
const converting = (pct: number): Progress => ({
  id: "c1", status: "processing", downloaded: SIZE, speed: 0, connections: 0, fraction: pct / 100, detail: `Converting ${pct}%`,
});
/** A sheet in flight for this download (the reducer reads the run only from a running step). */
const running = () => {
  let s = initialVideo();
  s = reduceVideo(s, { type: "start", duplicateOf: null });
  return reduceVideo(s, { type: "started", itemId: "c1", itemIdList: ["c1"] });
};

describe("A converting download is one reading for the card and the sheet", () => {
  it("the card's bar and percent follow the conversion's share, not 0 of the file's size", () => {
    const { fraction, pct } = progressOf(ITEM, converting(22));
    expect(fraction).toBeCloseTo(0.22, 9);
    expect(pct).toBeCloseTo(22, 9);
  });

  it("the card says Converting, not the fixed Processing, while a conversion runs", () => {
    expect(statusView(ITEM, converting(22)).label).toBe("Converting");
  });

  it("the card's bytes are the whole file — never '0 B / 35.9 MB' beside a 22 % bar", () => {
    expect(bytesLine(ITEM, converting(22))).toBe("35.9 MB");
  });

  it("a processing item with no share (a merge, a cut) shows exactly what it showed before", () => {
    const merging: Progress = { id: "c1", status: "processing", downloaded: SIZE, size: SIZE, speed: 0, connections: 0, detail: "Merging video and audio" };
    expect(statusView(ITEM, merging).label).toBe("Processing");
    expect(progressOf(ITEM, merging).pct).toBe(100);
    expect(bytesLine(ITEM, merging)).toBe("35.9 MB / 35.9 MB");
  });

  it("the sheet reads the same share the card does", () => {
    const s = applyRunReading(running(), [ITEM], { c1: converting(22) });
    expect(s.step).toBe("converting");
    expect(s.convertProgress ?? -1).toBeCloseTo(0.22, 9);
  });

  it("an older core that says the percent only in the text still converts the sheet (and only the sheet)", () => {
    const older: Progress = { ...converting(22), fraction: undefined };
    const s = applyRunReading(running(), [ITEM], { c1: older });
    expect(s.step).toBe("converting");
    expect(s.convertProgress ?? -1).toBeCloseTo(0.22, 9);
  });

  it("several percents in a row: the card and the sheet agree at every one", () => {
    for (const pct of [8, 16, 24, 41, 77, 99]) {
      const p = converting(pct);
      expect(progressOf(ITEM, p).pct, `card at ${pct}`).toBeCloseTo(pct, 9);
      const s = applyRunReading(running(), [ITEM], { c1: p });
      expect(Math.round((s.convertProgress ?? -1) * 100), `sheet at ${pct}`).toBe(pct);
    }
  });

  it("closing and reopening the sheet mid-conversion keeps it in sync with the card", () => {
    // The sheet's own store is thrown away on close; the reading is rebuilt from the list.
    const first = applyRunReading(running(), [ITEM], { c1: converting(22) });
    const closed = reduceVideo(first, { type: "close" });
    expect(closed.step).toBe("idle");
    // Reopened: a new sheet for the same download, in flight again.
    const reopened = applyRunReading({ ...running(), itemIds: ["c1"] }, [ITEM], { c1: converting(31) });
    expect(reopened.step).toBe("converting");
    expect(Math.round((reopened.convertProgress ?? -1) * 100)).toBe(31);
  });
});

describe("One speed indicator: the card's, not the header's", () => {
  const chrome = src("./MobileNavChrome.tsx");
  const app = src("./MobileApp.tsx");
  const css = src("./mobile.css");

  it("the header has no speed pill", () => {
    expect(chrome).not.toMatch(/m-speed-pill/);
    expect(chrome).not.toMatch(/totalSpeed/);
    expect(css).not.toMatch(/\.m-speed-pill/);
  });

  it("the shell no longer derives a total speed, so it does not re-render on every progress tick", () => {
    expect(app).not.toMatch(/totalSpeed/);
    expect(app).not.toMatch(/useApp\(\(s\) => s\.progress\)/);
  });

  it("the search button is there whenever the tab has one, whatever the speeds", () => {
    expect(chrome).toMatch(/showSearchButton \? \(/);
    expect(chrome.match(/aria-label=\{t\("Search"\)\}/g)?.length).toBe(1);
  });

  it("the card keeps its own speed, ETA and connections", () => {
    const card = src("./DownloadCard.tsx");
    expect(card).toContain("<AnimatedSpeed bps={speed}");
    expect(card).toContain("{t(\"{count} conn\", { count: conns })}");
    expect(card).toContain("formatDuration(effectiveEta)");
  });
});
