// Theme contract on Android (Rez's phone, 2026-12-21): an explicit Light must be light even when
// the phone is in dark mode, an explicit Dark must be dark when the phone is light, only System
// follows the phone (live, both ways), and the label, the selected option and the rendered theme
// always agree. The flash on switching is pinned too: no per-element colour animation during a
// theme switch, so no frame mixes the old and the new palette.
import { describe, expect, it } from "vitest";
import { resolveTheme, themeLabel, themeSwitchIsAtomic } from "../lib/theme";

/** phoneDark = Android uiMode night; pref = Rism's setting. */
const cases: Array<[string, "dark" | "light" | "system", boolean, "dark" | "light"]> = [
  ["phone dark + Light  => light (the bug: it stayed dark)", "light", true, "light"],
  ["phone dark + Dark   => dark", "dark", true, "dark"],
  ["phone dark + System => dark", "system", true, "dark"],
  ["phone light + Light => light", "light", false, "light"],
  ["phone light + Dark  => dark (the bug: it went white)", "dark", false, "dark"],
  ["phone light + System => light", "system", false, "light"],
];

describe("the explicit choice wins over the phone; only System follows it", () => {
  for (const [name, pref, phoneDark, want] of cases) {
    it(name, () => expect(resolveTheme(pref, phoneDark)).toBe(want));
  }
});

describe("what the Settings page shows agrees with what is rendered", () => {
  it("the label names the selected option, never the resolved value (System stays 'System')", () => {
    // Before: the label was resolveTheme(pref), so System on a dark phone read "Dark" while the
    // pill said "System" (the desync in the recording).
    expect(themeLabel("system", true)).toBe("system");
    expect(themeLabel("system", false)).toBe("system");
    expect(themeLabel("light", true)).toBe("light");
    expect(themeLabel("dark", false)).toBe("dark");
  });
});

describe("switching theme is atomic", () => {
  it("a theme switch disables colour transitions before the palette changes and restores them after", () => {
    const log: string[] = [];
    const el = {
      classList: {
        add: (c: string) => log.push(`+${c}`),
        remove: (c: string) => log.push(`-${c}`),
      },
      // the forced style pass that makes the new palette land in one frame
      get offsetWidth() {
        log.push("reflow");
        return 0;
      },
    };
    let raf: (() => void) | null = null;
    const g = globalThis as unknown as { requestAnimationFrame: (cb: () => void) => number };
    const real = g.requestAnimationFrame;
    g.requestAnimationFrame = (cb: () => void) => {
      raf = cb;
      return 1;
    };
    try {
      themeSwitchIsAtomic(el as unknown as HTMLElement, () => log.push("set data-theme"), () => log.push("flush"));
      // While the palette changes, transitions are OFF; the new theme is painted before they return.
      expect(log).toEqual(["+theme-switching", "set data-theme", "reflow", "flush"]);
      expect(raf, "transitions stay off through the first paint").toBeTypeOf("function");
      raf!();
      // After ONE frame the rule is still in place: rAF callbacks run before that frame's paint.
      expect(log).toEqual(["+theme-switching", "set data-theme", "reflow", "flush"]);
      expect(raf, "a second frame is scheduled").toBeTypeOf("function");
      raf!();
      expect(log).toEqual(["+theme-switching", "set data-theme", "reflow", "flush", "-theme-switching"]);
    } finally {
      g.requestAnimationFrame = real;
    }
  });

  it("if applying the theme throws, transitions are restored anyway (never stuck off)", () => {
    const log: string[] = [];
    const el = { classList: { add: (c: string) => log.push(`+${c}`), remove: (c: string) => log.push(`-${c}`) }, offsetWidth: 0 };
    let raf: (() => void) | null = null;
    const g = globalThis as unknown as { requestAnimationFrame: (cb: () => void) => number };
    const real = g.requestAnimationFrame;
    g.requestAnimationFrame = (cb: () => void) => {
      raf = cb;
      return 1;
    };
    try {
      expect(() => themeSwitchIsAtomic(el as unknown as HTMLElement, () => { throw new Error("boom"); }, () => {})).toThrow("boom");
      expect(raf).toBeTypeOf("function");
      raf!();
      raf!();
      expect(log).toContain("-theme-switching");
    } finally {
      g.requestAnimationFrame = real;
    }
  });

  it("the stylesheet rule really turns transitions off under .theme-switching, and nothing else", () => {
    const css = readCss();
    // The rule's selector list and declarations (comments between them are fine).
    const rule = css.match(/(\.theme-switching[^{]*\{[^}]*\})/)?.[1] ?? "";
    expect(rule).toMatch(/^\.theme-switching,\s*\.theme-switching \*,/);
    expect(rule).toMatch(/transition:\s*none\s*!important/);
    // Transitions only: `animation: none` for one frame re-triggers every spinner (m-spin,
    // m-indeterminate) and one-shot check draws when it is removed.
    expect(rule).not.toMatch(/animation:\s*none/);
  });
});

describe("Android never darkens the page itself", () => {
  it("algorithmic darkening is off for Rism: it paints both palettes, the WebView must not override Light", () => {
    const main = readKotlin();
    const body = main.slice(main.indexOf("private fun applyWebViewAlgorithmicDarkening"));
    // the whole function: up to the next `private fun`
    const end = body.indexOf("\n  private fun ", 1);
    const fn = body.slice(0, end < 0 ? undefined : end);
    expect(fn).toContain("setAlgorithmicDarkeningAllowed(wv.settings, false)");
    expect(fn).not.toMatch(/nightMode\)/);
  });
});

describe("every @JvmStatic the JNI bridge calls lives inside the companion object", () => {
  it("setBarsTheme, readTorrentBytes, takePendingTorrent, takePendingShare are companion members", () => {
    // Kotlin only allows @JvmStatic inside a companion/object, and the bridge calls them
    // statically. The companion spans from `companion object {` to the first instance member.
    const main = readKotlin();
    const from = main.indexOf("  companion object {");
    const to = main.indexOf("\n  private val pickFolderLauncher");
    const companion = main.slice(from, to);
    for (const fn of ["setBarsTheme", "readTorrentBytes", "takePendingTorrent", "takePendingShare", "filesDir"]) {
      const at = main.indexOf(`fun ${fn}(`);
      expect(at, fn).toBeGreaterThan(from);
      expect(at, `${fn} must be in the companion`).toBeLessThan(to);
    }
    expect(companion).toContain("private var barsDark");
    // the instance method reads the companion's flag, not the phone's mode alone
    const apply = main.slice(main.indexOf("private fun applySystemBarAppearance"), main.indexOf("private fun applyWebViewAlgorithmicDarkening"));
    expect(apply).toContain("val barsDark = barsDark ?: nightMode");
  });
});

describe("the system bars follow Rism's rendered theme, not the phone", () => {
  it("Kotlin exposes setBarsTheme(dark) and the JS calls it whenever the theme is applied", () => {
    // Status/navigation-bar icon colour used to follow the phone's night mode, so an explicit
    // Light on a dark phone got white icons on a white page.
    const main = readKotlin();
    expect(main).toContain("fun setBarsTheme(dark: Boolean)");
    const store = read("../lib/store.ts");
    expect(store).toMatch(/mobileSetBarsTheme|setBarsTheme\(/);
  });

  it("the bars' appearance is driven by that flag, and the phone's night mode no longer decides it", () => {
    const main = readKotlin();
    const fn = main.slice(main.indexOf("private fun applySystemBarAppearance"), main.indexOf("private fun applyWebViewAlgorithmicDarkening"));
    expect(fn).toMatch(/isAppearanceLightStatusBars = !barsDark/);
    expect(fn).not.toMatch(/= !nightMode/);
  });
});

declare const process: { getBuiltinModule(id: "node:fs"): { readFileSync(path: URL, encoding: "utf8"): string } };
const read = (rel: string) => process.getBuiltinModule("node:fs").readFileSync(new URL(rel, import.meta.url), "utf8");
const readCss = () => read("./mobile.css");
const readKotlin = () => read("../../src-tauri/gen/android/app/src/main/java/app/rism/manager/MainActivity.kt");
