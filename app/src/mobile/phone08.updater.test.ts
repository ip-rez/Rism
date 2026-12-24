// 0.8-beta: the updater regressions of the 0.7 phone test, as pure rules (bug numbers are the
// brief's). No device: the samples are fed as the device reports them.
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { smoothedRate, type Smoothed } from "./UpdateSheet";
import { deriveEta, FOOTER_ROWS, railSteps } from "./UpdateBody";
import { forgetInstalled, INSTALLED_KEY } from "./UpdateBanner";
import { reduceUpdater, type UpdaterState } from "./updaterStore";

const INFO = { version: "0.8-beta", current: "0.7-beta", notes: "## What's new\n\n- Zoom fixed.", size: 29_400_000, publishedAt: null, canInstall: true };

/** The state while the APK is coming in. */
const downloading = (): UpdaterState =>
  reduceUpdater(reduceUpdater({ step: "available", info: INFO } as unknown as UpdaterState, { type: "download" }), { type: "progress", received: 1, total: 100 });

describe("0.8 · bug 7 — a steady speed and an honest time left", () => {
  it("the speed is smoothed over a window, not read off the last two samples", () => {
    // Rez: 92.1 KB/s one moment, 39.1 MB/s the next, while the line was steady. The device
    // reports every 250 ms; chunk boundaries make single intervals look 20× off.
    let s: Smoothed = smoothedRate(null, 0, 0);
    const rates: number[] = [];
    let received = 0;
    let at = 0;
    const burst = [0, 2_097_152, 0, 2_097_152];
    for (let i = 1; i <= 80; i++) {
      at += 250;
      received += burst[i % 4];
      s = smoothedRate(s, received, at);
      if (i > 12) rates.push(s.speed);
    }
    const min = Math.min(...rates);
    const max = Math.max(...rates);
    expect(max / Math.max(1, min), "the smoothed rate stays within 1.5× of itself").toBeLessThan(1.5);
    expect(max, "…and near the line's real 4 MB/s").toBeGreaterThan(3_000_000);
    expect(max).toBeLessThan(5_500_000);
  });

  it("the time left comes from the smoothed speed and the bytes that remain", () => {
    let s: Smoothed = smoothedRate(null, 0, 0);
    let received = 0;
    let at = 0;
    for (let i = 1; i <= 40; i++) {
      at += 250;
      received += 1_048_576;
      s = smoothedRate(s, received, at);
    }
    expect(s.speed).toBeGreaterThan(3_900_000);
    expect(s.speed).toBeLessThan(4_200_000);
    // A third of the file is left: 20 MB at ~4 MB/s is about 5 s.
    expect(deriveEta(received, 60 * 1_048_576, s.speed)).toBeGreaterThan(4.6);
    expect(deriveEta(received, 60 * 1_048_576, s.speed)).toBeLessThan(5.6);
  });

  it("the time left is never zero while bytes are still missing", () => {
    // Rez: the time left read 0 while the download was at 68–72 %.
    expect(deriveEta(70, 100, 10)).toBe(3);
    expect(deriveEta(70, 100, 0), "no speed known: no time to promise").toBeNull();
    expect(deriveEta(100, 100, 10), "complete").toBe(0);
    expect(deriveEta(0, 0, 10), "size unknown").toBeNull();
  });

  it("percent and bytes always agree: 13.9 of 101 MB is 14 %, never 0 %", () => {
    const s = reduceUpdater(downloading(), { type: "progress", received: 14_575_411, total: 105_906_176 });
    expect(s.progress).toBeCloseTo(14_575_411 / 105_906_176, 6);
    expect(Math.round((s.progress ?? 0) * 100)).toBe(14);
    expect(s.received).toBe(14_575_411);
  });

  it("a resumed download does not read the bytes it already had as a burst of speed", () => {
    let s: Smoothed = smoothedRate(null, 0, 0);
    s = smoothedRate(s, 20_000_000, 0);
    expect(s.speed).toBe(0);
    s = smoothedRate(s, 21_048_576, 250);
    expect(s.speed).toBeLessThan(6_000_000);
  });
});

describe("0.8 · bug 2 — the sheet keeps its shape from checking to installing", () => {
  it("the three stops are on screen in EVERY state of the journey, before and after too", () => {
    // Rez: the steps disappeared and the content jumped when the download began.
    for (const step of ["checking", "up_to_date", "available", "downloading", "verifying", "ready", "installing", "awaiting", "paused", "permission", "installed", "error"] as const) {
      expect(railSteps(step), step).toEqual(["download", "verify", "install"]);
    }
  });

  it("verifying is its own moment after the last byte, never the tail of the download", () => {
    // 0.7 turned "verifying" on the moment progress reached 1, while the command still ran.
    const s = reduceUpdater(downloading(), { type: "progress", received: 100, total: 100 });
    expect(s.step, "all bytes in: still the download's numbers until the core says it verified").toBe("downloading");
    expect(s.progress).toBe(1);
  });

  it("the footer is one button row in every state, so it never changes height", () => {
    expect(FOOTER_ROWS).toBe(1);
  });
});

describe("0.8 · bug 9 — the update is not forgotten when the app restarts into it", () => {
  // The node test environment has no storage: a small in-memory one, as the WebView's.
  beforeEach(() => {
    const data = new Map<string, string>();
    vi.stubGlobal("localStorage", {
      getItem: (k: string) => data.get(k) ?? null,
      setItem: (k: string, v: string) => void data.set(k, v),
      removeItem: (k: string) => void data.delete(k),
    });
  });
  afterEach(() => vi.unstubAllGlobals());

  it("the first start of the new version says what changed, once", () => {
    localStorage.setItem(INSTALLED_KEY, JSON.stringify({ version: "0.8-beta", notes: "Zoom fixed", current: "0.7-beta" }));
    const installed = forgetInstalled("0.8-beta");
    expect(installed?.version).toBe("0.8-beta");
    expect(installed?.notes).toContain("Zoom fixed");
    expect(forgetInstalled("0.8-beta"), "read once").toBeNull();
  });

  it("an install that did not happen (still the old version) is not welcomed", () => {
    localStorage.setItem(INSTALLED_KEY, JSON.stringify({ version: "0.8-beta", notes: "x", current: "0.7-beta" }));
    expect(forgetInstalled("0.7-beta")).toBeNull();
    expect(localStorage.getItem(INSTALLED_KEY), "…and it is forgotten").toBeNull();
  });
});
