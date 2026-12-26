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

  it("before the encoder's first percent the card already says Converting — the core's first line names the stage", () => {
    // The core's first report of the finishing stage has no percent yet (and a source with no
    // known duration never gets one): `detail = "Converting"`, no fraction. The card must not
    // say "Processing" over a full bar then — the stage is named, so the label follows it.
    const first: Progress = { id: "c1", status: "processing", downloaded: SIZE, speed: 0, connections: 0, detail: "Converting" };
    expect(statusView(ITEM, first).label).toBe("Converting");
    expect(bytesLine(ITEM, first)).toBe("35.9 MB");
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

  it("the Downloads page does not re-render on every progress tick either — each card reads only its own live progress", () => {
    // Measured (1.3 review, the real store): with the page subscribed to the WHOLE progress map,
    // a downloading tick cost 17 React commits (the page: filter tabs, chips, every card). The
    // page needs only each item's STATUS (filtering, ordering); the bytes/speed belong to the
    // card, which subscribes to its own entry and nothing else.
    const page = src("./DownloadsPage.tsx");
    expect(page).not.toMatch(/useApp\(\(s\) => s\.progress\)/);
    expect(page).toMatch(/useApp\(progressStatuses\)/);
    const card = src("./DownloadCard.tsx");
    expect(card).toMatch(/useApp\(\(s\) => s\.progress\?\.\[item\.id\]\)/);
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

describe("A return from Recents shows the previous screen — no logo, no splash, no ghost", () => {
  // The native layers cannot run on the host; these pin the code the phone runs (the JVM
  // unit tests in WebViewContractTest cover the pure half).
  const android = (rel: string) => src(`../../src-tauri/gen/android/app/src/main/${rel}`);
  const activity = android("java/app/rism/manager/MainActivity.kt");
  const themeDay = android("res/values/themes.xml");
  const themeNight = android("res/values-night/themes.xml");
  const manifest = android("AndroidManifest.xml");
  const contract = android("java/app/rism/manager/WebViewContract.kt");
  // The code without its strings and comments: the guards are about what RUNS, not what a
  // comment recalls or a literal contains (MainActivity.kt holds a literal star-slash-star).
  // Strings are removed first, so a comment opener inside one can neither open a comment nor
  // hide the code after it.
  const code = (s: string) =>
    s.replace(/"(?:\\.|[^"\\\n])*"/g, '""').replace(/\/\*[\s\S]*?\*\//g, "").replace(/^\s*\/\/.*$/gm, "");

  it("the window behind the page is a flat colour in both themes — never the branded splash", () => {
    for (const [name, theme] of [["day", themeDay], ["night", themeNight]] as const) {
      expect(theme, name).toMatch(/android:windowBackground">(@color\/rism_window_bg)/);
      expect(theme, name).not.toMatch(/splash_background/);
      expect(theme, name).not.toMatch(/splash_logo/);
    }
    expect(android("res/values/colors.xml")).toMatch(/rism_window_bg">#F2F4F9</);
    expect(android("res/values-night/colors.xml")).toMatch(/rism_window_bg">#090A0F</);
  });

  it("the application theme is the flat one; the branded one exists only for a cold start", () => {
    expect(manifest).toMatch(/android:theme="@style\/Theme\.rism"/);
    expect(manifest).not.toMatch(/Theme\.rism\.Splash/);
  });

  it("the window follows the page's theme, which the page already reports to Android", () => {
    expect(activity).toMatch(/window\.setBackgroundDrawable\(/);
    expect(activity).toMatch(/WebViewContract\.windowBackground\(barsDark, nightMode\)/);
    expect(contract).toContain("fun windowBackground(pageDark: Boolean?, systemNight: Boolean): Int");
    // The page's own splash (shown only while `ready` is false) is not repainted on a resume:
    // inside `init`, `ready` only ever turns true (its initial `false` is the first line of the
    // store's state, before any document shows).
    const store = code(src("../lib/store.ts"));
    const init = store.slice(store.indexOf("init: async () => {"), store.indexOf("setView: (view) =>"));
    expect(init.length, "the init body is found").toBeGreaterThan(200);
    expect(init).not.toMatch(/ready:\s*false/);
  });

  it("a renderer that dies is handled: priority never waived, the page rebuilt, never the app killed", () => {
    expect(activity).toMatch(/webView\.setRendererPriorityPolicy\(\s*WebView\.RENDERER_PRIORITY_IMPORTANT,\s*WebViewContract\.RENDERER_WAIVED_WHEN_NOT_VISIBLE,?\s*\)/);
    expect(contract).toContain("const val RENDERER_WAIVED_WHEN_NOT_VISIBLE: Boolean = false");
    expect(activity).toMatch(/class RendererGuard\(/);
    expect(activity).toMatch(/override fun onRenderProcessGone\(view: WebView, detail: RenderProcessGoneDetail\): Boolean/);
    expect(activity).toMatch(/onGone\(detail\.didCrash\(\)\)\s+return true/);
    expect(contract).toContain("fun recreateAfterRendererGone(didCrash: Boolean): Boolean = true");
    // The guard is installed AFTER wry's own client, and only around it. `onWebViewCreate` runs
    // from the middle of wry's `create_webview`, before it calls setWebViewClient(RustWebViewClient)
    // — a guard set right there wraps Android's empty default client and is replaced a moment
    // later (the 1.3 review found exactly that: the fix was silently inert on the phone). So:
    // the install waits for wry's class, and never happens inline in onWebViewCreate.
    const onCreate = activity.slice(activity.indexOf("override fun onWebViewCreate("), activity.indexOf("override fun onNewIntent("));
    expect(onCreate).not.toMatch(/webView\.webViewClient = RendererGuard\(/);
    expect(onCreate).toMatch(/installRendererGuard\(webView, attempts = 0\)/);
    const install = activity.slice(activity.indexOf("private fun installRendererGuard("), activity.indexOf("fun takePendingShare("));
    expect(install.length, "the installRendererGuard body is found").toBeGreaterThan(200);
    expect(install).toMatch(/val current = webView\.webViewClient/);
    expect(install).toMatch(/if \(current is RustWebViewClient\)/);
    expect(install).toMatch(/webView\.webViewClient = RendererGuard\(current\) \{ crashed ->/);
    expect(install).toMatch(/RendererGuard not installed/);
    for (const cb of ["shouldInterceptRequest", "shouldOverrideUrlLoading", "onPageStarted", "onPageFinished", "onReceivedError"]) {
      expect(activity, cb).toMatch(new RegExp(`inner\\.${cb}\\(`));
    }
  });

  it("nothing recreates the activity on a plain resume, and no splash-screen API is used", () => {
    const onResume = activity.slice(activity.indexOf("override fun onResume("), activity.indexOf("override fun onWindowFocusChanged("));
    expect(onResume.length, "the onResume body is found").toBeGreaterThan(200);
    expect(onResume).not.toMatch(/recreate\(\)/);
    expect(onResume).not.toMatch(/loadUrl\(/);
    expect(activity).not.toMatch(/installSplashScreen|androidx\.core\.splashscreen/);
    // `recreate()` appears exactly once in the file: the renderer-gone recovery.
    expect(activity.match(/\brecreate\(\)/g)?.length).toBe(1);
  });

  it("the 0.9 viewport rule stays: no initial page scale anywhere", () => {
    expect(code(activity)).not.toMatch(/setInitialScale/);
    expect(code(contract)).not.toMatch(/setInitialScale/);
    // The stripper itself. A `//` inside a string (a URL) is not a comment: the code after it stays.
    expect(code('val u = "https://a.b/x"; setInitialScale(100)')).toMatch(/setInitialScale/);
    // A comment opener inside a string is not a comment either (it used to swallow the rest).
    expect(code('x = "/*"; setInitialScale(100)')).toMatch(/setInitialScale/);
    // A real line comment and a real block comment are removed, with the code inside them.
    expect(code('// setInitialScale(100)\nfoo()')).not.toMatch(/setInitialScale/);
    expect(code('/* setInitialScale(100) */ foo()')).not.toMatch(/setInitialScale/);
  });
});

describe("The version is 1.0.0 stable from the one mapping", () => {
  it("every file that carries the version says 1.0.0, and the Android versionCode is one step up", () => {
    const root = (rel: string) => src(`../../../${rel}`);
    expect(root("Cargo.toml")).toMatch(/^version = "1\.0\.0"$/m);
    expect(root("app/package.json")).toMatch(/"version": "1\.0\.0"/);
    expect(root("app/src-tauri/tauri.conf.json")).toMatch(/"version": "1\.0\.0"/);
    const android = root("app/src-tauri/tauri.android.conf.json");
    expect(android).toMatch(/"version": "1\.0\.0"/);
    expect(android).toMatch(/"versionCode": 2014001/);
    // The release step publishes exactly this tag and display name, as a normal release.
    const ci = root(".github/workflows/android-ci.yml");
    // Anchored: `v1.0.0-beta.1` must not pass for `v1.0.0`, nor `1.0-beta` for `1.0.0`.
    expect(ci).toMatch(/^[ \t]*TAG: v1\.0\.0$/m);
    expect(ci).toMatch(/^[ \t]*VERSION_DISPLAY: 1\.0\.0$/m);
    expect(ci).toMatch(/^[ \t]*VERSION_DISPLAY="1\.0\.0"$/m);
    // The versionName the phone shows is exactly `1.0.0`: gradle passes a final through as
    // written (no patch-zero dropping for a final: the `X.Y.0 → X.Y` mapping is gone).
    const gradle = root("app/src-tauri/gen/android/app/build.gradle.kts");
    expect(gradle).not.toContain('Regex("^(\\\\d+)\\\\.(\\\\d+)\\\\.0$")');
    expect(ci).not.toMatch(/--prerelease/);
    expect(ci).not.toMatch(/--draft/);
  });
});
