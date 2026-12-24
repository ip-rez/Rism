// 0.8-beta: the updater regressions of the 0.7 phone test, as pure rules (bug numbers are the
// brief's). No device: the samples are fed as the device reports them.
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { smoothedRate, viewOf, type Smoothed } from "./UpdateSheet";
import { deriveEta, UpdateActions, UpdateBody, type UpdaterView } from "./UpdateBody";
import { forgetInstalled, INSTALLED_KEY } from "./UpdateBanner";
import { isVerifying, reduceUpdater, type UpdaterState } from "./updaterStore";

const INFO = { version: "0.8-beta", current: "0.7-beta", notes: "## What's new\n\n- Zoom fixed.", size: 29_400_000, publishedAt: null, canInstall: true };

declare const process: { getBuiltinModule(id: "node:fs"): { readFileSync(path: URL, encoding: "utf8"): string } };
const readCss = () => process.getBuiltinModule("node:fs").readFileSync(new URL("./mobile.css", import.meta.url), "utf8");
const noopActions = {
  onDownload: () => {},
  onInstall: () => {},
  onCancel: () => {},
  onRetry: () => {},
  onReleases: () => {},
  onPause: () => {},
  onResume: () => {},
  onOpenSettings: () => {},
  onDismiss: () => {},
};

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

  it("a stalled line is not reported as a crawl once it moves again (review finding)", () => {
    // 4 MB/s, then 5 s of nothing, then the line moves again: the first sample after the
    // stall must not divide the few bytes that came by the time spent stalled.
    let s: Smoothed = smoothedRate(null, 0, 0);
    for (let i = 1; i <= 8; i++) s = smoothedRate(s, i * 1_048_576, i * 250);
    expect(s.speed).toBeGreaterThan(3_900_000);
    const after = smoothedRate(s, 8 * 1_048_576 + 262_144, 8 * 250 + 5_000);
    expect(after.speed, "the window starts over: no rate is claimed from one sample").toBe(0);
    // …then reads the line again (the first reading waits for half a second of samples).
    const t0 = 8 * 250 + 5_000;
    let next = smoothedRate(after, 8 * 1_048_576 + 262_144 + 1_048_576, t0 + 250);
    next = smoothedRate(next, 8 * 1_048_576 + 262_144 + 2 * 1_048_576, t0 + 500);
    expect(next.speed, "the line's own 4 MB/s again, not a crawl").toBeGreaterThan(3_900_000);
  });
});

describe("0.8 · bug 2 — the sheet keeps its shape from checking to installing", () => {
  it("the three stops are RENDERED in every state of the journey, before and after too", () => {
    // Rez: the steps disappeared and the content jumped when the download began. Rendered
    // markup, not a constant: a rail that is unmounted again in a state fails here.
    const views: UpdaterView[] = [
      { step: "checking" },
      { step: "up_to_date", current: "0.8-beta" },
      { step: "available", info: INFO as never },
      { step: "downloading", received: 1, total: 100, progress: 0.01 },
      { step: "verifying", received: 100, total: 100, progress: 1 },
      { step: "paused", received: 40, total: 100, progress: 0.4, reason: "download_paused" },
      { step: "ready", info: INFO as never },
      { step: "installing" },
      { step: "awaiting" },
      { step: "permission" },
      { step: "installed", info: INFO as never },
      { step: "error", message: "download_failed:x", canRetry: true },
    ];
    for (const view of views) {
      const html = renderToStaticMarkup(<UpdateBody view={view} />);
      const rail = html.match(/<ol class="upd-rail"[\s\S]*?<\/ol>/)?.[0] ?? "";
      expect(rail, view.step).toContain('data-step="download"');
      expect(rail, view.step).toContain('data-step="verify"');
      expect(rail, view.step).toContain('data-step="install"');
      expect(rail.match(/<li/g)?.length, `${view.step}: exactly three stops`).toBe(3);
    }
  });

  it("verifying is its own moment after the last byte, never the tail of the download", () => {
    // 0.7 turned "verifying" on the moment progress reached 1, while the command still ran.
    const s = reduceUpdater(downloading(), { type: "progress", received: 100, total: 100 });
    expect(s.step, "all bytes in: still the download's numbers until the core says it verified").toBe("downloading");
    expect(s.progress).toBe(1);
  });

  it("at 100 % the sheet is verifying: no Pause to tap, the stage says Verifying", () => {
    // Review: at 100 % the row still offered Pause + Cancel, the stage said "Downloading
    // update", the banner "Updating 100 %" — while the rail said "verify".
    const at100 = reduceUpdater(downloading(), { type: "progress", received: 100, total: 100 });
    expect(isVerifying(at100)).toBe(true);
    expect(isVerifying(reduceUpdater(downloading(), { type: "progress", received: 99, total: 100 }))).toBe(false);
    const view = viewOf(at100);
    expect(view?.step).toBe("verifying");
    const html = renderToStaticMarkup(<UpdateActions view={view!} {...noopActions} />);
    expect(html).not.toContain("Pause");
    const stage = renderToStaticMarkup(<UpdateBody view={{ step: "verifying", received: 100, total: 100, progress: 1 }} />);
    expect(stage).toContain("Verifying…");
    expect(stage).toContain("is-spinning");
    // …and the sheet hands the dialog the VIEW's step as its accessible name (TalkBack
    // announces "Verifying…", not the store's "Downloading update").
    const sheet = process.getBuiltinModule("node:fs").readFileSync(new URL("./UpdateSheet.tsx", import.meta.url), "utf8");
    expect(sheet).toContain("updaterStepLabel(view.step)");
    expect(sheet).not.toContain("updaterStepLabel(state.step)");
  });

  it("the second action keeps its own width so the primary button is never squeezed", () => {
    // Review (measured in a browser): "Download" was 48 px wide for 88 px of text. The
    // second button's `m-btn--full` width (100 %) was its flex basis.
    const css = readCss();
    const rule = css.match(/\.upd-actions > \.m-btn \+ \.m-btn \{([^}]*)\}/)?.[1] ?? "";
    expect(rule).toContain("width: auto");
    expect(rule).toMatch(/flex: 0 1 auto/);
    // …and when the SECOND label is the long one ("Open releases page"), the primary must
    // still hold its own label: it never shrinks below its content, the second wraps.
    const primary = css.match(/\.upd-actions > \.m-btn \{([^}]*)\}/)?.[1] ?? "";
    expect(primary).toMatch(/flex: 1 0 auto/);
    // …and its `m-btn--full` width (100 %) is taken away from its basis, or it takes the
    // whole row and pushes the second action off the sheet (measured: second button 40 px).
    expect(primary).toMatch(/width: auto/);
    expect(rule).toContain("white-space: normal");
    // …and the updater's footer keeps one row's height even when a state has no button.
    expect(css).toMatch(/\.m-sheet__footer > \.upd-footer \{[^}]*min-height: 92px/);
  });

  it("the sheet's body is a fixed box that really holds: its height is not grown back by the body's flex", () => {
    // Review (measured): the fixed height alone changed nothing — every sheet body is
    // `flex: 1` (grow), so the box grew straight back to the content's height and the sheet
    // still jumped 339 px. The updater's body must opt out of that growth.
    const css = readCss();
    const body = css.match(/\.m-sheet__body:has\(> \.upd\) \{([^}]*)\}/)?.[1] ?? "";
    expect(body).toMatch(/height: min\(\d+dvh, \d+px\)/);
    expect(body).toMatch(/flex: 0 0 auto/);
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

  it("on the device the remembered version is the tag's SemVer and the running one the display name", () => {
    // What really happens: the release's version is "0.8.0-beta.1" (the tag without "v"),
    // the app reports itself as "0.8-beta". The welcome must fire, under the display name.
    localStorage.setItem(INSTALLED_KEY, JSON.stringify({ version: "0.8.0-beta.1", notes: "- Zoom fixed", current: "0.7-beta" }));
    const installed = forgetInstalled("0.8-beta");
    expect(installed, "the update from 0.7 to 0.8 is welcomed").not.toBeNull();
    expect(installed?.version, "…named as the user knows it").toBe("0.8-beta");
    expect(installed?.notes).toContain("Zoom fixed");
  });

  it("an install that did not happen (still the old version) is not welcomed", () => {
    localStorage.setItem(INSTALLED_KEY, JSON.stringify({ version: "0.8-beta", notes: "x", current: "0.7-beta" }));
    expect(forgetInstalled("0.7-beta")).toBeNull();
    expect(localStorage.getItem(INSTALLED_KEY), "…and it is forgotten").toBeNull();
  });
});
