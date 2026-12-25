// 0.9-beta: the regressions of the 0.8 phone test, as pure rules. The owner's screenshot
// (2026-12-25 01:41 Tehran, Downloads in 0.8): the whole interface enlarged, the header under
// the clock, the bottom navigation cut in half — "why is it still zoomed, why did it get this
// bad?". Each test names the layer it pins; none needs a device.
import { describe, expect, it } from "vitest";

declare const process: { getBuiltinModule(id: "node:fs"): { readFileSync(path: URL, encoding: "utf8"): string } };
const read = (rel: string) => () => process.getBuiltinModule("node:fs").readFileSync(new URL(rel, import.meta.url), "utf8");
const kt = read("../../src-tauri/gen/android/app/src/main/java/app/rism/manager/MainActivity.kt");
const contract = read("../../src-tauri/gen/android/app/src/main/java/app/rism/manager/WebViewContract.kt");
const html = read("../../index.html");
const css = read("./mobile.css");
const cargoToml = read("../../../Cargo.toml");
const pkg = read("../../package.json");
const tauriConf = read("../../src-tauri/tauri.conf.json");
const tauriAndroid = read("../../src-tauri/tauri.android.conf.json");
const ci = read("../../../.github/workflows/android-ci.yml");
const readme = read("../../../README.md");

/** A Kotlin block from its signature to the next top-level member, comments dropped. */
const kotlinBlock = (src: string, from: string, to: string) => src.slice(src.indexOf(from), src.indexOf(to));
const code = (src: string) => src.replace(/\/\*[\s\S]*?\*\//g, "").replace(/\/\/.*$/gm, "");

describe("0.9 · one source for the version", () => {
  const version = () => cargoToml().match(/^version = "([^"]+)"/m)![1];
  const display = (v: string) => v.replace(/\.0-beta\.1$/, "-beta");

  it("every file that names the version names the workspace's", () => {
    // Cargo.toml is the one source (0.8's rule). The Tauri configs and package.json follow it;
    // a drift here is an APK whose updater refuses its own next release.
    const v = version();
    expect(v).toMatch(/^\d+\.\d+\.0-beta\.1$/);
    expect(JSON.parse(pkg()).version).toBe(v);
    expect(JSON.parse(tauriConf()).version).toBe(v);
    expect(JSON.parse(tauriAndroid()).version).toBe(v);
    expect(JSON.parse(tauriAndroid()).bundle.android.versionCode % 1000).toBe(1);
  });

  it("the versionCode went one step up from the previous beta's, and never back", () => {
    // The documented ladder (Cargo.toml): 0.4-beta = 2003001 … 0.9-beta = 2008001 — each beta
    // step is one thousand, so the step after 0.9-beta is 2009001. The ladder counts beta
    // STEPS, whatever the version's first number says (1.0-beta = 2009001): a 0.x-only formula
    // would go BELOW 0.9's code, and the 0.9 → 1.0 update would be refused.
    const code = JSON.parse(tauriAndroid()).bundle.android.versionCode;
    const [major, minor] = version().split(".").map(Number);
    expect(code).toBeGreaterThanOrEqual(2009001);
    expect((code - 1) % 1000).toBe(0);
    expect(cargoToml()).toContain(`${major}.${minor}-beta = ${code})`);
    expect(major).toBeGreaterThanOrEqual(1);
    // …and this release is the step AFTER 0.9-beta (2008001): an update from the 0.9 phone
    // installs only over a higher code.
    expect(code).toBeGreaterThan(2008001);
  });

  it("the release step publishes this version as a normal release with the updater's file names", () => {
    const v = version();
    const step = ci().slice(ci().indexOf("- name: Publish GitHub Release"));
    expect(step).toContain(`TAG: v${v}`);
    expect(step).toContain(`VERSION_DISPLAY: ${display(v)}`);
    expect(step).toContain(`VERSION_DISPLAY="${display(v)}"`);
    // Normal, Latest, never a draft or a prerelease: the 0.8 updater only sees a final release.
    expect(step).not.toMatch(/--prerelease|--draft/);
    expect(step).toMatch(/gh release create "\$TAG"/);
  });

  it("the README names the same release", () => {
    const v = version();
    expect(readme()).toContain(`**Rism ${display(v)}** (\`v${v}\`)`);
    expect(readme()).toContain(`Rism-${display(v)}-<abi>.apk`);
  });
});

describe("0.9 · the page scale is 100 % — the WebView never overrides it", () => {
  it("the WebView never sets an initial page scale", () => {
    // Chromium divides setInitialScale(percent) by the device's dip scale
    // (aw_settings.cc: `initial_page_scale_percent / dip_scale / 100.0f`) and Blink never
    // multiplies it back (web_view_impl.cc: it becomes the user-agent constraints' initial
    // scale as is). "100" on a 3.25× phone is therefore a 0.308 page scale on a 1220 CSS px
    // canvas: the interface laid out desktop-wide and shrunk — the 0.8 regression. Code lines
    // only: a mention in a comment must not fail or satisfy this.
    expect(code(contract())).not.toMatch(/setInitialScale\(/);
    expect(code(contract())).not.toMatch(/PAGE_SCALE_PERCENT/);
  });

  it("every zoom switch is written; none is left to a WebView default", () => {
    // supportZoom=false alone leaves the decision to the provider's defaults. The pinch gesture
    // needs supportZoom AND builtInZoomControls (AwSettings.supportsMultiTouchZoomLocked), and
    // the on-screen zoom buttons must never show. `code()`: a commented-out call is no call.
    const policy = code(kotlinBlock(contract(), "fun applyViewportPolicy(", "fun applyTo("));
    expect(policy).toContain("setZoomSupported(false)");
    expect(policy).toContain("setBuiltInZoomControls(false)");
    expect(policy).toContain("setDisplayZoomControls(false)");
    expect(policy).toContain("setUseWideViewPort(false)");
    expect(policy).toContain("setLoadWithOverviewMode(false)");
  });

  it("the one entry the Activity calls is applyTo, on the WebView the moment it exists", () => {
    const onCreate = kt().slice(kt().indexOf("override fun onWebViewCreate("), kt().indexOf("override fun onNewIntent("));
    expect(onCreate).toMatch(/^\s*WebViewContract\.applyTo\(webView\)\s*$/m);
  });

  it("the system's text size keeps applying: the text zoom is never written", () => {
    // Accessibility. The text zoom is a separate factor Blink applies to text only; the page
    // scale above is the whole interface.
    expect(code(contract())).not.toMatch(/setTextZoom\(/);
    expect(code(contract())).not.toMatch(/setDefaultFontSize\(/);
    expect(code(contract())).not.toMatch(/setMinimumFontSize\(/);
    expect(code(contract())).not.toMatch(/setForceDark\(/);
  });
});

describe("0.9 · the viewport locks the page scale from the web side", () => {
  const viewportMeta = () => {
    const m = html().match(/<meta\s+name="viewport"\s+content="([^"]*)"/i);
    expect(m, "index.html has a viewport meta").not.toBeNull();
    return Object.fromEntries(
      m![1].split(",").map((p) => p.trim().split("=")).map(([k, v]) => [k.toLowerCase(), (v ?? "").toLowerCase()]),
    );
  };

  it("user-scalable=no with initial-scale=1 is min = max = 1", () => {
    // Blink: "If user-scalable = no, lock the min/max scale to the computed initial scale"
    // (viewport_description.cc). No gesture can change the page scale, whatever the WebView's
    // own switches are — a second, independent lock behind the Kotlin one.
    const v = viewportMeta();
    expect(v.width).toBe("device-width");
    expect(v["initial-scale"]).toBe("1.0");
    expect(v["minimum-scale"]).toBe("1.0");
    expect(v["maximum-scale"]).toBe("1.0");
    expect(v["user-scalable"]).toBe("no");
    expect(v["viewport-fit"]).toBe("cover");
  });

  it("the text stays at its own size: nothing in the page scales the root", () => {
    // The page scale is locked; the root's own font and any `zoom` are not where a fix belongs.
    const root = code(css()).match(/html,\s*body,\s*#root\s*\{[^}]*\}/);
    expect(root, "the root rule exists").not.toBeNull();
    expect(root![0]).toMatch(/font-size:\s*15px/);
    expect(root![0]).not.toMatch(/\bzoom\s*:/);
    expect(code(css())).not.toMatch(/^\s*(html|body|#root)[^{]*\{[^}]*transform:\s*scale\(/m);
  });
});

describe("0.9 · the safe area reaches the first document", () => {
  it("the insets are kept on the Activity whatever the WebView's state when they arrive", () => {
    // 0.8 on the phone: the header under the clock, the bottom navigation cut. The values were
    // pushed by evaluateJavascript from onWebViewCreate — against about:blank, before the real
    // document existed — and an inset that arrived while no WebView existed was dropped. The
    // WebView is created from tao's own thread, queued onto the main looper, while the first
    // inset dispatch rides the first traversal: neither order is guaranteed, so the values are
    // kept on the Activity either way.
    expect(code(kt())).toMatch(/private var (insetTopPx|lastTopPx|topInsetPx)\s*:/);
    expect(code(kt())).toMatch(/private var (insetBottomPx|lastBottomPx|bottomInsetPx)\s*:/);
  });

  it("a script that runs when a document begins to load applies them to every document", () => {
    // WebViewCompat.addDocumentStartJavaScript runs "when the document begins to load" — the
    // one channel that survives navigation. It is registered wherever the insets are pushed
    // (not only when the WebView is created: the insets can change at any time), and only when
    // the provider supports the feature.
    const push = kotlinBlock(code(kt()), "private fun pushInsets(", "private fun dispatchResumeEvent(");
    expect(push).toMatch(/WebViewFeature\.isFeatureSupported\(WebViewFeature\.DOCUMENT_START_SCRIPT\)/);
    expect(push).toMatch(/WebViewCompat\.addDocumentStartJavaScript\(/);
    expect(push).toMatch(/WebViewContract\.documentStartScript\(insetTopPx, insetBottomPx, density\)/);
    // Replace, never stack: an older script would keep writing the old values into new documents.
    expect(push).toMatch(/insetsScriptHandle\?\.remove\(\)/);
    // The values are in CSS px inside the script (a new document has a new window: nothing can be
    // read from the old one), so the script carries the density-converted insets themselves.
    expect(code(contract())).toContain("fun documentStartScript(topPx: Int, bottomPx: Int, density: Float): String");
    // At document start the root element does not exist yet: the script waits for it.
    expect(code(contract())).toMatch(/MutationObserver/);
  });

  it("the page that is already showing gets them the moment they change", () => {
    const push = kotlinBlock(code(kt()), "private fun pushInsets(", "private fun dispatchResumeEvent(");
    expect(push).toMatch(/WebViewContract\.pushInsets\(/);
    expect(code(contract())).toContain("fun safeAreaScript(topPx: Int, bottomPx: Int, density: Float): String");
    expect(code(contract())).toContain("fun pushInsets(");
    // …and the WebView that was just created gets the insets Android reported before it existed.
    const onCreate = code(kt()).slice(code(kt()).indexOf("override fun onWebViewCreate("), code(kt()).indexOf("override fun onNewIntent("));
    expect(onCreate).toMatch(/^\s*try \{ pushInsets\(\) \} catch \(t: Throwable\) \{\s*$/m);
  });

  it("the document-start script is replaced only when its values change, never on every inset frame", () => {
    // Independent review (0.9): every keyboard-animation frame delivers new insets, and each
    // add/remove of a document-start script flushes the back-forward cache and cancels
    // prerenders (AwContents). The script only matters to documents about to load.
    const push = kotlinBlock(code(kt()), "private fun pushInsets(", "private fun dispatchResumeEvent(");
    expect(push).toMatch(/if \(!WebViewContract\.scriptIsCurrent\(insetsScriptFor, insetTopPx, insetBottomPx, density\)\) \{/);
    expect(code(contract())).toContain("fun scriptIsCurrent(registered: Triple<Int, Int, Float>?, topPx: Int, bottomPx: Int, density: Float): Boolean");
    // …and the handle and the values it was built with are kept together, reset with the WebView.
    expect(code(kt())).toMatch(/private var insetsScriptFor: Triple<Int, Int, Float>\? = null/);
  });

  it("the old path — a value that lives only in the current document — is gone", () => {
    expect(code(kt())).not.toMatch(/syncSafeAreaCssVars/);
  });

  it("the insets are CSS pixels, kept fractional, never truncated to a whole pixel", () => {
    // 88 physical px at density 3.25 is 27.08 CSS px. `toInt()` made it 27 on every device whose
    // status bar does not divide by the density — the header that much under the clock.
    expect(code(contract())).not.toMatch(/toInt\(\)/);
    expect(code(contract())).toContain("fun cssPx(px: Int, density: Float): String");
    expect(code(contract())).toContain("\"%.2f\"");
    // The JS strings carry the converted values, with a decimal point whatever the locale.
    expect(code(contract())).toContain("Locale.ROOT");
    expect(code(contract()).match(/'\$\{cssPx\(topPx, density\)\}px'/)).not.toBeNull();
    expect(code(contract()).match(/'\$\{cssPx\(bottomPx, density\)\}px'/)).not.toBeNull();
  });

  it("the keyboard still lifts the page: the IME inset is part of both insets", () => {
    // The 0.8 rule stays: top = max(status bar, keyboard), bottom = max(nav bar, keyboard).
    expect(code(contract())).toContain("fun insetTop(systemBarTop: Int, imeTop: Int): Int");
    expect(code(contract())).toContain("fun insetBottom(systemBarBottom: Int, imeBottom: Int): Int");
    const applyInsets = kotlinBlock(code(kt()), "private fun applyInsets(", "private fun pushInsets(");
    expect(applyInsets).toMatch(/WebViewContract\.insetTop\(sys\.top, ime\.top\)/);
    expect(applyInsets).toMatch(/WebViewContract\.insetBottom\(sys\.bottom, ime\.bottom\)/);
  });
});

describe("0.9 · the shell is built on the insets the native side sets", () => {
  it("the top bar and the bottom navigation sit on --m-sat and --m-sab", () => {
    const s = css();
    expect(s).toMatch(/--m-sat:\s*max\(var\(--native-sat,\s*0px\),\s*env\(safe-area-inset-top,\s*0px\)\)/);
    expect(s).toMatch(/--m-sab:\s*max\(var\(--native-sab,\s*0px\),\s*env\(safe-area-inset-bottom,\s*0px\)\)/);
    const topbar = s.slice(s.indexOf(".m-topbar {"), s.indexOf(".m-topbar__logo"));
    expect(topbar).toMatch(/padding:\s*calc\(var\(--m-sat\) \+ 14px\) 16px 10px/);
    const nav = s.slice(s.indexOf(".m-nav {"), s.indexOf(".m-nav__item {"));
    expect(nav).toMatch(/height:\s*calc\(var\(--m-nav-h\) \+ var\(--m-sab\)\)/);
    expect(nav).toMatch(/padding:\s*6px 8px calc\(var\(--m-sab\) \+ 6px\)/);
  });

  it("every fixed layer that meets a screen edge clears the insets", () => {
    // Sheets, dialogs, toasts and the menu are position: fixed. The ones that touch the top
    // use --m-sat, the ones that touch the bottom use --m-sab (a fixed layer cannot scroll).
    const s = css();
    // A bottom sheet never reaches the top bar…
    expect(s).toMatch(/\.m-sheet\s*\{[^}]*max-height:\s*calc\(100% - var\(--m-sat\) - 12px\)/s);
    // …and its footer clears the gesture area.
    expect(s).toMatch(/\.m-sheet\s*\{[^}]*padding-bottom:\s*var\(--m-sab\)/s);
    expect(s).toMatch(/\.m-menu\s*\{[^}]*top:\s*calc\(var\(--m-sat\) \+ 58px\)/s);
    // 0.8 (bug 12): toasts sit under the top bar — so they need the top inset too.
    expect(s).toMatch(/\.m-toast-stack\s*\{[^}]*top:\s*calc\(var\(--m-sat\) \+ 12px\)/s);
  });

  it("the header keeps its title on a narrow phone; the speed pill gives way, never the title", () => {
    // Measured in the 0.9 render matrix: the title had 57 px at 375, 42 px at 360 and 2 px at 320
    // — the speed pill does not shrink (flex-shrink: 0), so the title's `min-width: 0` took the
    // loss. The title has a floor; the pill truncates instead.
    const titles = css().match(/\.m-topbar__titles\s*\{[^}]*\}/s);
    expect(titles![0]).toMatch(/min-width:\s*max\(56px,\s*fit-content\)/);
    const pill = css().match(/\.m-speed-pill\s*\{[^}]*\}/s);
    expect(pill![0]).toMatch(/min-width:\s*0/);
    expect(pill![0]).toMatch(/overflow:\s*hidden/);
    // …and the pill truncates with an ellipsis, so the number — the part that matters — stays.
    // Without this the pill clipped mid-glyph and, in RTL, cut the leading digits (independent
    // review: "s 70.4" instead of "70.4 MB/s"). The pill is left-to-right whatever the page's
    // direction: the number is first and the unit — what an ellipsis gives up — is last.
    expect(pill![0]).toMatch(/direction:\s*ltr/);
    expect(pill![0]).toMatch(/white-space:\s*nowrap/);
    const pillText = css().match(/\.m-speed-pill \.m-tnum\s*\{[^}]*\}/s);
    expect(pillText![0]).toMatch(/min-width:\s*0/);
    expect(pillText![0]).toMatch(/text-overflow:\s*ellipsis/);
  });

  it("on a 320 px phone the speed number is still whole — the bar and its gaps give way", () => {
    // Measured in the 0.9 render matrix at 320×568 (Downloads, the tab WITH the search
    // button): the pill's fixed chrome (a 7 px dot, two 7 px gaps, a 15 px icon, 24 px of
    // padding) left its label 25 px, and the number alone needs 27.6 — so "70.6 MB/s" came
    // out as "7…" (both directions): the one part the pill is for, cut. At 360 the label had
    // 58 px ("71.4 M…", the number whole). There is nothing else to give on that width but the
    // bar's own padding and gaps, so below 340 px they tighten; 360 and up are untouched.
    const narrow = css().match(/@media \(max-width:\s*340px\)\s*\{[^}]*\.m-topbar\s*\{[^}]*\}/s);
    expect(narrow, "a ≤340 px block tightens the top bar").not.toBeNull();
    expect(narrow![0]).toMatch(/padding:\s*calc\(var\(--m-sat\) \+ 14px\) 12px 10px/);
    const bar = css().match(/\.m-topbar\s*\{[^}]*\}/s);
    expect(bar![0]).toMatch(/gap:\s*10px/);
    expect(narrow![0]).toMatch(/gap:\s*8px/);
    // …and the pill's own padding: the whole number — "73.2", the decimal included — is 36 px,
    // so the bar alone (38 px for the label) left it as "73.…". With 8 px side padding the
    // label has 46: the number whole, the unit what gives.
    const narrowPill = css().match(/@media \(max-width:\s*340px\)\s*\{[^}]*\}\s*\.m-speed-pill\s*\{[^}]*\}/s);
    expect(narrowPill, "the ≤340 px block tightens the pill too").not.toBeNull();
    expect(narrowPill![0]).toMatch(/padding:\s*0 8px/);
    // …and nothing above 340 px changes: the rule is the only width query in the sheet.
    expect(css().match(/@media \(max-width:/g)?.length).toBe(1);
  });

  it("the title fits on every tab, with or without the search button", () => {
    // Independent review, measured on the live code: on tabs other than Downloads there is no
    // search button, and the title's flat floor lost: at 375 in Persian "دسته‌بندی‌ها" had 111
    // of 123 px (the owner's phone), at 360 "Categories" 96 of 105, at 320 every tab.
    const pill = css().match(/\.m-speed-pill\s*\{[^}]*\}/s);
    // The pill gives way first and most…
    expect(pill![0]).toMatch(/flex-shrink:\s*999/);
    // …and the title's floor is the title's own width, the summary left out of it (its inline
    // size is contained). Measured after: the title 123 of 123 at 375, the pill 124 → 112.
    const titles = css().match(/\.m-topbar__titles\s*\{[^}]*\}/s);
    expect(titles![0]).toMatch(/min-width:\s*max\(56px,\s*fit-content\)/);
    expect(css()).toMatch(/\.m-topbar__sub\s*\{[^}]*contain:\s*inline-size/s);
  });

  it("the updater sheet's buttons clear the navigation bar on a short phone", () => {
    // Independent review, measured: at 360×640 with a 48 px three-button bar the footer's
    // buttons sat 22.8 px under the bar (the sheet's content could not shrink, so the 119 px
    // footer fell off the sheet's max-height); at 320×568, 10.2 px. The sheet's body shrinks
    // instead of pushing the footer out.
    const body = css().match(/\.m-sheet__body:has\(> \.upd\)\s*\{[^}]*\}/s);
    expect(body, "the updater body rule exists").not.toBeNull();
    expect(body![0]).toMatch(/min-height:\s*0/);
    expect(body![0]).toMatch(/flex:\s*0 1 auto/);
    // …while its height stays the one fixed box on a tall phone (0.8, bug 2: no jumping).
    expect(body![0]).toMatch(/height:\s*min\(62dvh,\s*540px\)/);
  });

  it("the status filter never stacks one label over another on a narrow phone", () => {
    // Same matrix at 320: five equal buttons at 52 px each with labels that need ~60 —
    // "Active 8" landed on "Finished 9". A button is never squeezed below its label.
    const btn = css().match(/\.m-seg__btn\s*\{[^}]*\}/s);
    expect(btn![0]).toMatch(/flex:\s*1 0 auto/);
    expect(btn![0]).toMatch(/white-space:\s*nowrap/);
    const seg = css().match(/\.m-seg\s*\{[^}]*\}/s);
    expect(seg![0]).toMatch(/overflow-x:\s*auto/);
  });

  it("the first-launch onboarding never clips its buttons on a short phone", () => {
    // Seen in the 0.9 render matrix (320×568 CSS px, 20/16 insets): the overlay is a fixed,
    // overflow:hidden column, the card cannot shrink, and "Skip" fell off the bottom edge — the
    // owner's 0.7 words: "the button fell off the screen". The overlay itself clears the
    // insets, and when the content is taller than the screen it scrolls instead of clipping.
    const overlay = css().match(/\.m-onb-overlay\s*\{[^}]*\}/s);
    expect(overlay, "the overlay rule exists").not.toBeNull();
    expect(overlay![0]).toMatch(/padding:\s*calc\(var\(--m-sat\) \+ 18px\) 22px calc\(var\(--m-sab\) \+ 22px\)/);
    expect(overlay![0]).toMatch(/overflow-y:\s*auto/);
    expect(overlay![0]).not.toMatch(/overflow:\s*hidden/);
    // The buttons never shrink; the stage and the card give back the room on a short screen…
    expect(css()).toMatch(/\.m-onb__actions\s*\{[^}]*flex-shrink:\s*0/s);
    const short = css().match(/@media \(max-height:\s*640px\)\s*\{[\s\S]*?\n\}/);
    expect(short, "a short-height rule for the onboarding exists").not.toBeNull();
    for (const sel of [".m-onb__stage", ".m-onb__crystal-card", ".m-onb__card", ".m-onb__title", ".m-onb__desc", ".m-onb__stage-wrap"]) {
      expect(short![0], `${sel} is compacted on a short screen`).toContain(sel);
    }
    // …and the result, measured in the 0.9 render matrix at 320×568 with 20/16 insets: the
    // overlay's scrollHeight equals its clientHeight and "Skip" ends 44 px above the safe edge.
  });
});
