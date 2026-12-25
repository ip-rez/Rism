// 1.2-beta: the updater regressions of the 1.1 phone test (Rez's video, 2026-12-25 18:42).
// No device: the states are fed as the device reports them.
import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { UpdateBody, type UpdaterView } from "./UpdateBody";
import { shouldTween } from "./MobilePrimitives";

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
    expect(shouldTween(13, 14), "a whole-number step snaps").toBe(false);
    expect(shouldTween(13, 13.6), "a fraction eases").toBe(true);
    // Byte counts are whole numbers too: they snap (a speed's bytes/s is the fraction that eases).
    expect(shouldTween(13_841_981, 13_842_004), "a byte count snaps").toBe(false);
    expect(shouldTween(94, 94), "no change: nothing to animate").toBe(false);
    expect(shouldTween(2_097_152.4, 2_097_152.9), "a fractional speed eases").toBe(true);
  });
});
