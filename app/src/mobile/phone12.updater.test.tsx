// 1.2-beta: the updater regressions of the 1.1 phone test (Rez's video, 2026-12-25 18:42).
// No device: the states are fed as the device reports them.
import { describe, expect, it, vi } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { UpdateBody } from "./UpdateBody";
import { shouldTween } from "./MobilePrimitives";
import { initialUpdater, reduceUpdater, useUpdater, type UpdaterState } from "./updaterStore";

declare const process: { getBuiltinModule(id: "node:fs"): { readFileSync(path: URL, encoding: "utf8"): string } };
const readCss = () => process.getBuiltinModule("node:fs").readFileSync(new URL("./mobile.css", import.meta.url), "utf8");

/** The percent line's text, as a person reads it: every number in the big percentage. */
const pctTexts = (html: string): string[] =>
  Array.from(html.matchAll(/<div class="upd-dl__pct[^"]*"[^>]*>([\s\S]*?)<\/div>/g)).map((m) => m[1]);

describe("1.2 · bug 1 — the updater's status texts are one layer, in place", () => {
  it("each update shows exactly its own percent — never the previous one under it", () => {
    // Rez: 13 on 14, 24 on 34, 35 on 45 as ghosts while the download ran. The static render
    // proves the tree carries one number; the ghost itself was paint (layers), covered by the
    // two CSS tests below.
    for (const pct of [13, 14, 24, 34, 35, 45, 94]) {
      const html = renderToStaticMarkup(
        <UpdateBody view={{ step: "downloading", received: pct, total: 100, progress: pct / 100, speed: 2_000_000, eta: 3 }} />,
      );
      const texts = pctTexts(html);
      expect(texts.length, `${pct} %: one percent line`).toBe(1);
      expect(texts[0].match(/\d+/g) ?? [], `${pct} %: exactly one number, the current one`).toEqual([String(pct)]);
    }
  });

  it("Starting… is one line, shown only until the first byte is in", () => {
    const starting = renderToStaticMarkup(<UpdateBody view={{ step: "downloading", received: 0, total: 100, progress: null, speed: 0 }} />);
    expect(starting.match(/Starting…/g)?.length ?? 0).toBe(1);
    const started = renderToStaticMarkup(<UpdateBody view={{ step: "downloading", received: 1, total: 100, progress: 0.01, speed: 0 }} />);
    expect(started).not.toContain("Starting…");
  });

  it("the sheet's body does not animate its own text in (an animated ancestor keeps old paints under new ones)", () => {
    const css = readCss();
    const updBlock = css.match(/(?:^|\n)\.upd \{([^}]*)\}/)?.[1] ?? "";
    expect(updBlock, ".upd has no entry animation").not.toMatch(/animation\s*:/);
    expect(css).not.toContain("@keyframes upd-in");
  });

  it("the progress bar next to the texts is not forced onto its own compositor layer", () => {
    const css = readCss();
    const fill = css.match(/(?:^|\n)\.m-bar__fill \{([^}]*)\}/)?.[1] ?? "";
    expect(fill).not.toContain("will-change");
  });

  it("an integer number is shown as it is — the ticker only eases a fraction, never 13 → 14 through 13.2, 13.5…", () => {
    // Every eased frame was a re-render of a 40 px text (sixteen per change, several changes a
    // second). Whole numbers snap; a fraction (a byte count) still eases.
    // The updater's percent opts in: it is shown in whole numbers, so a step is one change.
    expect(shouldTween(13, 14, true), "the percent snaps a whole step").toBe(false);
    expect(shouldTween(13, 13.6, true), "…and eases a fraction").toBe(true);
    expect(shouldTween(94, 94, true), "no change: nothing to animate").toBe(false);
    // Everything else (a card's speed, the nav's total) keeps its easing — whole or not — so
    // the 1.1 "smooth speed, no impossible number" behavior is untouched.
    expect(shouldTween(1_048_576, 2_097_152), "a whole-number speed still eases").toBe(true);
    expect(shouldTween(1_048_576.4, 1_048_576.9), "a fractional speed eases").toBe(true);
    expect(shouldTween(50, 50), "no change: nothing to animate").toBe(false);
  });
});

describe("1.2 · bug 2 — App updates finds a paused download again, straight to Resume", () => {
  const INFO = { version: "1.2.0-beta.1", current: "1.1.0-beta.1", notes: "- Fix", size: 29_400_000, publishedAt: null, canInstall: true };
  /** A download paused at 94 %, as the phone was (27.6 MB of 29.4 MB). */
  const pausedAt94 = (): UpdaterState => {
    let s = reduceUpdater({ ...initialUpdater(), later: null }, { type: "update_available", info: INFO });
    s = reduceUpdater(s, { type: "download" });
    s = reduceUpdater(s, { type: "progress", received: 27_636_000, total: 29_400_000, speed: 1_000_000, eta: 2 });
    return reduceUpdater(s, { type: "download_paused", reason: "download_paused" });
  };

  it("a check never erases a paused or downloading update", () => {
    // The only maker of Checking is a check; on a paused store it used to turn the download
    // into "checking", then "available" — the Resume was gone.
    for (const make of [pausedAt94, () => reduceUpdater(reduceUpdater({ ...initialUpdater(), later: null }, { type: "update_available", info: INFO }), { type: "download" })]) {
      const s = make();
      const after = reduceUpdater(s, { type: "check", manual: true });
      expect(after, `${s.step}: a check leaves it alone`).toBe(s);
    }
  });

  it("a late progress event does not move a paused sheet off its percent", () => {
    const s = pausedAt94();
    const after = reduceUpdater(s, { type: "progress", received: 27_700_000, total: 29_400_000, speed: 1_000_000, eta: 1 });
    expect(after.step).toBe("paused");
    expect(after.received).toBe(27_636_000);
    expect(after.progress).toBeCloseTo(0.94, 5);
  });

  it("a fresh page is told about the paused download on disk and shows Resume at the same percent", () => {
    const s = reduceUpdater({ ...initialUpdater(), later: null }, { type: "resume_state", version: "1.2.0-beta.1", received: 27_636_000, total: 29_400_000 });
    expect(s.step).toBe("paused");
    expect(s.open).toBe(true);
    expect(s.banner).toBe(false);
    expect(s.received).toBe(27_636_000);
    expect(s.total).toBe(29_400_000);
    expect(Math.round((s.progress ?? 0) * 100)).toBe(94);
    expect(s.info?.version).toBe("1.2.0-beta.1");
    expect(s.error).toBe("download_paused");
    // And its Resume is the same resume as before.
    expect(reduceUpdater(s, { type: "resume" }).step).toBe("downloading");
  });

  it("resume keeps the numbers on disk until the first event says where the server really is", () => {
    // The Resume button dispatches `download` BEFORE the invoke answers; the sheet must not
    // read "0 %" for the 94 % that are on disk.
    const s = reduceUpdater(pausedAt94(), { type: "download" });
    expect(s.step).toBe("downloading");
    expect(s.received, "the bytes on disk are the starting point, not zero").toBe(27_636_000);
    expect(Math.round((s.progress ?? 0) * 100)).toBe(94);
    expect(s.progress).not.toBeNull();
  });

  it("openUpdate with a paused download on disk opens the sheet on Resume without a check", async () => {
    const { openUpdate } = await import("./UpdateBanner");
    const api = (await import("../lib/api")).api;
    const check = vi.spyOn(api, "checkUpdate");
    const state = vi.spyOn(api, "updateState").mockResolvedValue({ version: "1.2.0-beta.1", received: 27_636_000, total: 29_400_000 });
    useUpdater.setState({ ...initialUpdater(), later: null });
    const opened: unknown[] = [];
    await openUpdate((sheet) => opened.push(sheet));
    expect(opened).toEqual([{ kind: "update" }]);
    expect(check, "no check: nothing to check, the update is in hand on disk").not.toHaveBeenCalled();
    expect(useUpdater.getState().step).toBe("paused");
    expect(Math.round((useUpdater.getState().progress ?? 0) * 100)).toBe(94);
    check.mockRestore();
    state.mockRestore();
  });

  it("1.2 · review — App updates during the installer steps shows the sheet, never a check behind it", async () => {
    const { openUpdate } = await import("./UpdateBanner");
    const api = (await import("../lib/api")).api;
    const state = vi.spyOn(api, "updateState").mockResolvedValue(null);
    const check = vi.spyOn(api, "checkUpdate").mockResolvedValue(null);
    for (const step of ["ready", "installing", "awaiting", "permission"] as const) {
      useUpdater.setState({ ...initialUpdater(), later: null, step, info: INFO, readyPath: "/x.apk" });
      const opened: unknown[] = [];
      await openUpdate((sheet) => opened.push(sheet));
      expect(opened, step).toEqual([{ kind: "update" }]);
      expect(useUpdater.getState().step, `${step}: still where it was`).toBe(step);
    }
    expect(check, "no check over an update in hand").not.toHaveBeenCalled();
    check.mockRestore();
    state.mockRestore();
  });

  it("with nothing on disk, App updates checks as before", async () => {
    const { openUpdate } = await import("./UpdateBanner");
    const api = (await import("../lib/api")).api;
    const state = vi.spyOn(api, "updateState").mockResolvedValue(null);
    const check = vi.spyOn(api, "checkUpdate").mockResolvedValue(null);
    useUpdater.setState({ ...initialUpdater(), later: null });
    const opened: unknown[] = [];
    await openUpdate((sheet) => opened.push(sheet));
    expect(opened).toEqual([{ kind: "update" }]);
    expect(check).toHaveBeenCalledTimes(1);
    expect(useUpdater.getState().step).toBe("up_to_date");
    check.mockRestore();
    state.mockRestore();
  });
});

describe("1.2 · bug 3 — after an update only What's new; the latest-version sheet only when the user checks", () => {
  const INFO = { version: "1.2.0-beta.1", current: "1.1.0-beta.1", notes: "- Fix", size: 29_400_000, publishedAt: null, canInstall: true };

  it("an automatic check never redraws the welcome sheet", () => {
    // Rez: What's new showed, and one or two seconds later "You're on the latest version ·
    // Checked today" came over it. Nobody had tapped App updates: the 5 s automatic check did.
    const welcome = reduceUpdater({ ...initialUpdater(), later: null }, { type: "installed", info: INFO });
    expect(welcome.open).toBe(true);
    const checked = reduceUpdater(welcome, { type: "check", manual: false });
    expect(checked.step, "the automatic check leaves the welcome alone").toBe("installed");
    const answered = reduceUpdater(checked, { type: "up_to_date" });
    expect(answered.step, "…and so does its answer").toBe("installed");
    expect(answered.info?.version, "What's new is still there").toBe(INFO.version);
    expect(answered.open).toBe(true);
  });

  it("an automatic check's answer never opens a sheet", () => {
    const idle = { ...initialUpdater(), later: null, open: false };
    const checked = reduceUpdater(idle, { type: "check", manual: false });
    expect(checked.open, "a check nobody asked for opens nothing").toBe(false);
    expect(reduceUpdater(checked, { type: "up_to_date" }).open).toBe(false);
    const found = reduceUpdater(checked, { type: "update_available", info: INFO });
    expect(found.open).toBe(false);
    expect(found.banner, "the banner says it quietly").toBe(true);
  });

  it("a user's check shows the latest-version sheet", () => {
    const checked = reduceUpdater({ ...initialUpdater(), later: null }, { type: "check", manual: true });
    expect(checked.open).toBe(true);
    const answered = reduceUpdater(checked, { type: "up_to_date" });
    expect(answered.step).toBe("up_to_date");
    expect(answered.open).toBe(true);
    expect(answered.manual).toBe(false);
  });
});

describe("1.2 · performance — the update sheet does not re-render once per network chunk", () => {
  // Evidence: the core reports progress on EVERY chunk (rism_core::updater, `on_progress`
  // after each `Response::chunk`), and the sheet dispatched — and so re-rendered the whole
  // sheet, its motion shell and its footer — once per event: ~500–4000 times for one APK.
  it("a burst of progress events becomes one store update per flush, and the last sample is never lost", async () => {
    const { createProgressCoalescer } = await import("./UpdateSheet");
    let updates = 0;
    const shown: Array<{ received: number; total: number; speed: number }> = [];
    const flush = vi.fn((s: { received: number; total: number; speed: number }) => {
      updates += 1;
      shown.push(s);
    });
    // No scheduler (the test env has no requestAnimationFrame): nothing is shown until flushed.
    const c = createProgressCoalescer(flush, () => 0 /* now */, null);
    // 1,000 chunks in the same frame, as a fast line delivers them.
    for (let i = 1; i <= 1000; i++) c.push(i * 30_000, 30_000_000);
    expect(flush).not.toHaveBeenCalled();
    await c.flush();
    expect(updates, "one update for the burst").toBe(1);
    const last = shown[shown.length - 1];
    expect(last?.received, "the newest sample is the one shown").toBe(30_000_000);
    expect(last?.total).toBe(30_000_000);
    c.stop();
  });

  it("the speed is read from every sample, not only the ones that were shown", async () => {
    const { createProgressCoalescer } = await import("./UpdateSheet");
    const seen: number[] = [];
    let now = 0;
    const c = createProgressCoalescer(
      (s) => seen.push(s.speed),
      () => now,
      null,
    );
    // Four samples 250 ms apart at a steady 4 MB/s (1 MB per 250 ms).
    for (let i = 1; i <= 4; i++) {
      now += 250;
      c.push(i * 1_048_576, 60 * 1_048_576);
      await c.flush();
    }
    expect(seen.length).toBe(4);
    expect(seen[3]).toBeGreaterThan(3_900_000);
    expect(seen[3]).toBeLessThan(4_200_000);
    c.stop();
  });

  it("the stylesheet still parses: every block is closed (a lost brace silently unstyles everything after it)", () => {
    // Seen in the first real render of 1.2: an edit left `.upd {` unclosed, every test was
    // green (they read the CSS with regular expressions), and the browser threw
    // "Unclosed block" — nothing after line 2198 was styled.
    const css = readCss().replace(/\/\*[\s\S]*?\*\//g, "");
    let depth = 0;
    for (const ch of css) {
      if (ch === "{") depth += 1;
      if (ch === "}") depth -= 1;
      expect(depth, "a block closes before the file ends").toBeGreaterThanOrEqual(0);
    }
    expect(depth, "every block is closed").toBe(0);
  });

  it("1.2 · review — on a short phone the scrolling body keeps its last figures clear of the fade", () => {
    // Independent UI review, 320×640: the 28 px fade sat over the progress bar itself (the
    // bar measured #a77e37 instead of #f4b443) and the size/speed line was under it with no
    // scroll cue. The scrolling body now pads its end by the fade's height, so a scrolled
    // state shows its last line whole, above the fade.
    const css = readCss();
    const scrolls = css.match(/(?:^|\n)\.m-sheet__body\.upd-scrolls \{([^}]*)\}/)?.[1] ?? "";
    expect(scrolls, "the fade exists").toContain("mask-image");
    expect(scrolls, "…and the content is padded past it").toMatch(/padding-bottom:\s*(calc\([^)]*\)|\d+px)/);
    const value = /padding-bottom:\s*([^;]+);/.exec(scrolls)?.[1] ?? "";
    const pad = [...value.matchAll(/(\d+)px/g)].reduce((sum, m) => sum + Number(m[1]), 0);
    expect(pad, `at least the fade's 28 px (${value.trim()})`).toBeGreaterThanOrEqual(28);
  });

  it("1.2 · review — the stage title takes its direction from its own text (the version reads before the name in RTL)", () => {
    // Independent UI review, Persian "installed": `ریسم` left of `1.2.0-beta.1` read as
    // "1.2.0-beta.1 Rism is ready to use" — the reverse of the catalog. `unicode-bidi` is not
    // inherited; the title <p> never had it.
    const css = readCss();
    const title = css.match(/(?:^|\n)\.upd-stage__title \{([^}]*)\}/)?.[1] ?? "";
    expect(title).toMatch(/unicode-bidi:\s*plaintext/);
  });

  it("1.2 · review — a list item's bullet sits in front of its own text, whatever the sheet's direction", () => {
    // Independent UI review, Persian sheet with an English release note: the bullets were on
    // the far right (~x 334) while the English lines started on the far left (~x 36) — 300 px
    // apart. The list's `::marker` follows the LIST's direction; the text, being plaintext,
    // follows its own first strong character. The bullet is now drawn inside the text's own
    // run, so it is always in front of the line it labels.
    const css = readCss();
    const ul = css.match(/(?:^|\n)\.upd-notes ul \{([^}]*)\}/)?.[1] ?? "";
    expect(ul, "no list markers: the bullet is the item's own").toContain("list-style: none");
    const before = css.match(/(?:^|\n)\.upd-notes li::before \{([^}]*)\}/)?.[1] ?? "";
    expect(before).toContain('content: "•"');
  });
});
