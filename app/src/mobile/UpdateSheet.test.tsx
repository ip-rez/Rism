// What the sheet shows for each state, and the words it uses.
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { explainUpdaterError, humanizeError, Notes, RELEASES_URL, UpdateActions, UpdateBody } from "./UpdateBody";
import { viewOf } from "./UpdateSheet";
import { initialUpdater, reduceUpdater } from "./updaterStore";

const INFO = {
  version: "1.3.4-android.88",
  current: "1.3.4-android.87",
  notes: "## Rism for Android (v1.3.4-android.88)\n- **HLS**: one file\n- Subtitles inside\n\nThanks!",
  size: 29_400_000,
  publishedAt: "2026-12-21T16:00:00Z",
  canInstall: true,
};

const noop = () => {};

declare const process: { getBuiltinModule(id: "node:fs"): { readFileSync(path: URL, encoding: "utf8"): string } };
const fs = () => process.getBuiltinModule("node:fs");
const readCss = () => fs().readFileSync(new URL("./mobile.css", import.meta.url), "utf8");
const readJson = (code: string) => fs().readFileSync(new URL(`../locales/${code}.json`, import.meta.url), "utf8");

describe("update sheet", () => {
  it("the releases page is this repository's, never another", () => {
    expect(RELEASES_URL).toBe("https://github.com/ip-rez/Rism/releases");
  });

  it("every state has a view, idle has none", () => {
    expect(viewOf(initialUpdater())).toBeNull();
    let s = reduceUpdater(initialUpdater(), { type: "check", manual: true });
    expect(viewOf(s)?.step).toBe("checking");
    s = reduceUpdater(s, { type: "update_available", info: INFO });
    expect(viewOf(s)).toMatchObject({ step: "available", info: { version: "1.3.4-android.88" } });
    s = reduceUpdater(s, { type: "download" });
    s = reduceUpdater(s, { type: "progress", received: 10, total: 100 });
    // The step itself says whether it is verifying (one field, not two to keep in step).
    expect(viewOf(s)).toMatchObject({ step: "downloading", progress: 0.1 });
    s = reduceUpdater(s, { type: "progress", received: 100, total: 100 });
    // 0.8 (bug 7, review): the store stays `downloading` at 100 % until the core confirms
    // the APK, and the VIEW says "verifying" from that one fact (`isVerifying`) — the stage,
    // the rail, the buttons, the banner and the Settings row all read the same.
    expect(s.step).toBe("downloading");
    expect(viewOf(s)).toMatchObject({ step: "verifying", progress: 1 });
    s = reduceUpdater(s, { type: "downloaded", path: "/x.apk" });
    expect(viewOf(s)?.step).toBe("ready");
    s = reduceUpdater(s, { type: "install" });
    expect(viewOf(s)?.step).toBe("installing");
  });

  it("an error names the problem and a way forward", () => {
    // A file that arrived short is said to be incomplete and not installed — and a cut line
    // is said to be kept (two different things, two sentences).
    // The title names the problem (cut off / didn't arrive complete); the sentence says what
    // became of the bytes and what to do — it never repeats the title.
    const cut = explainUpdaterError("download_failed:the download stopped: no connection");
    expect(cut.title).toMatch(/cut off/i);
    expect(cut.body).toMatch(/kept.*try again.*continues/i);
    const short = explainUpdaterError("download_failed:the download is incomplete: 10 of 100 bytes");
    expect(short.title).toMatch(/didn't arrive complete/i);
    expect(short.body).toMatch(/incomplete.*not installed.*try again/i);
    // The updater's own codes: each names its problem, none shows the code or the raw text.
    for (const [raw, re] of [
      ["download_failed:could not write the update: no space left on the device", /space/i],
      ["needs_install_permission", /install apps/i],
      ["jni:NoSuchMethodError", /try again/i],
      ["permission_denied", /try again/i],
      ["no_app", /no app|installer|releases page/i],
      ["not_found", /gone|download it again/i],
      ["check_failed:timed out", /too long/i],
      ["check_failed:HTTP 503", /down for a moment/i],
    ] as const) {
      const e = explainUpdaterError(raw);
      expect(e.body, raw).toMatch(re);
      expect(`${e.title} ${e.body}`, raw).not.toMatch(/download_failed:|check_failed:|^jni:|NoSuchMethodError|HTTP 503/);
      expect(e.actions.length, raw).toBeGreaterThan(0);
    }
    expect(humanizeError("apk_refused:signature_mismatch")).toMatch(/not a genuine Rism build/i);
    // The title says "offline"; the sentence says what to do (it does not repeat the title).
    expect(explainUpdaterError("check_failed:no connection").title).toMatch(/offline/i);
    expect(humanizeError("check_failed:no connection")).toMatch(/connection.*try again/i);
    expect(humanizeError("check_failed:rate limited")).toMatch(/limiting requests/i);
    expect(humanizeError("needs_install_permission")).toMatch(/install apps/i);
    // The raw prefix is never shown.
    expect(humanizeError("download_failed:something odd")).not.toMatch(/download_failed/);
    // A pause is said as a pause (the first real render showed it as "Something went wrong").
    expect(explainUpdaterError("download_paused").code).toBe("paused");
    expect(explainUpdaterError("download_paused").title).toMatch(/paused/i);
    expect(humanizeError("download_paused")).toMatch(/resume.*where it stopped/i);
  });

  it("the available view shows current → new, the size, and the notes on request", () => {
    const html = renderToStaticMarkup(
      <UpdateBody view={{ step: "available", info: INFO }} />,
    );
    expect(html).toContain("1.3.4-android.87");
    expect(html).toContain("1.3.4-android.88");
    expect(html).toContain("28.0 MB");
    // The notes are THERE, read without a tap: the phone bug was a "What's new" nobody saw.
    expect(html).toContain("What&#x27;s new");
    expect(html).toContain("Subtitles inside");
    expect(html).toContain("HLS");
  });

  it("release notes keep their shape: paragraphs, bullets, links and code, and never render HTML", () => {
    const html = renderToStaticMarkup(
      <Notes text={"## Rism 0.4-beta\n\nresolver + merge.\n\n- **YouTube** and Instagram\n- video → Video\n\nSee [the releases](https://github.com/ip-rez/Rism/releases) and run `yt-dlp --version`.\n<script>alert(1)</script>"} />,
    );
    // A heading, a paragraph, bullets as a list.
    expect(html).toMatch(/<h3[^>]*>Rism 0\.4-beta<\/h3>/);
    expect(html).toMatch(/<p[^>]*>resolver \+ merge\.<\/p>/);
    expect(html).toMatch(/<ul[^>]*>[\s\S]*<li[^>]*>[\s\S]*YouTube[\s\S]*<\/ul>/);
    expect(html).toContain("Instagram");
    // A link is a real link to that address, and nothing else; code is code.
    expect(html).toMatch(/<a [^>]*href="https:\/\/github\.com\/ip-rez\/Rism\/releases"[^>]*>the releases<\/a>/);
    expect(html).toMatch(/<code[^>]*>yt-dlp --version<\/code>/);
    expect(html).not.toContain("**");
    // The script tag is text, never markup; a javascript: link is never a link.
    expect(html).not.toContain("<script>");
    expect(html).toContain("&lt;script&gt;");
    const evil = renderToStaticMarkup(<Notes text={"[x](javascript:alert(1))"} />);
    expect(evil).not.toContain("javascript:");
    expect(evil).toContain("x");
  });

  it("a really empty release says so, in one quiet line", () => {
    const html = renderToStaticMarkup(
      <UpdateBody view={{ step: "available", info: { ...INFO, notes: "", publishedAt: null } }} />,
    );
    expect(html).toContain("No notes for this release");
  });

  it("the sheet shows where it is: the step rail names Download, Verify and Install", () => {
    const html = renderToStaticMarkup(
      <UpdateBody view={{ step: "ready" }} />,
    );
    expect(html).toContain("upd-rail");
    for (const s of ["Download", "Verify", "Install"]) expect(html).toContain(s);
    // Ready to install: the first two are done, the third is current.
    const cls = (id: string) => new RegExp(`<li class="upd-rail__step (is-[a-z]+)" data-step="${id}"`);
    expect(html.match(cls("download"))?.[1]).toBe("is-done");
    expect(html.match(cls("verify"))?.[1]).toBe("is-done");
    expect(html.match(cls("install"))?.[1]).toBe("is-current");
    // Only the current step is marked for assistive technology.
    expect(html.match(/aria-current="step"/g)?.length).toBe(1);
  });

  it("no dead end while the system installer is up: a way back is always on screen", () => {
    const body = renderToStaticMarkup(<UpdateBody view={{ step: "awaiting" }} />);
    expect(body).toContain("Confirm the install");
    const actions = renderToStaticMarkup(<UpdateActions view={{ step: "awaiting" }} onDownload={noop} onInstall={noop} onCancel={noop} onRetry={noop} onReleases={noop} />);
    expect(actions).toMatch(/m-btn[^"]*"[^>]*>[^<]*cancelled/i);
    expect(actions).not.toMatch(/<button[^>]*disabled/);
  });

  it("coming back without installing says why and offers Install again", () => {
    const cancelled = renderToStaticMarkup(
      <UpdateBody view={{ step: "ready", note: "cancelled" }} />,
    );
    expect(cancelled).toMatch(/wasn&#x27;t installed|not installed/i);
    expect(renderToStaticMarkup(<UpdateActions view={{ step: "ready", note: "cancelled" }} onDownload={noop} onInstall={noop} onCancel={noop} onRetry={noop} onReleases={noop} />)).toContain("Install");
    const timeout = renderToStaticMarkup(
      <UpdateBody view={{ step: "ready", note: "timeout" }} />,
    );
    expect(timeout).toMatch(/took (too )?long|didn&#x27;t finish/i);
    const permission = renderToStaticMarkup(
      <UpdateBody view={{ step: "ready", note: "needs_permission" }} />,
    );
    expect(permission).toMatch(/install apps/i);
    const noApp = renderToStaticMarkup(
      <UpdateBody view={{ step: "ready", note: "no_app" }} />,
    );
    expect(noApp).toMatch(/no app|installer|releases page/i);
  });

  it("release notes keep their shape and HTML never renders", () => {
    const html = renderToStaticMarkup(<Notes text={"## Title\n- **bold** item\n\n<script>alert(1)</script>\n\nlast"} />);
    expect(html).toMatch(/<h3>Title<\/h3>/);
    expect(html).toMatch(/<li><strong>bold<\/strong> item<\/li>/);
    expect(html).not.toContain("**");
    // The script tag is text, not markup.
    expect(html).not.toContain("<script>");
    expect(html).toContain("&lt;script&gt;");
    expect(html).toMatch(/<p>last<\/p>/);
  });

  it("downloading shows honest numbers and an indeterminate bar when the size is unknown", () => {
    const html = renderToStaticMarkup(
      <UpdateBody view={{ step: "downloading", received: 5, total: 10, progress: 0.5 }} />,
    );
    expect(html).toContain("50 %");
    expect(html).toContain('aria-valuenow="50"');
    const indeterminate = renderToStaticMarkup(
      <UpdateBody view={{ step: "downloading", received: 5, total: 0, progress: null }} />,
    );
    expect(indeterminate).toContain("m-bar--indeterminate");
    expect(indeterminate).not.toContain("%");
  });

  it("buttons are touch-sized, named for what they do, and live in the sheet's footer", () => {
    const body = renderToStaticMarkup(<UpdateBody view={{ step: "ready" }} />);
    // A long note must never push the button out of the sheet: the buttons are in the footer.
    expect(body).not.toContain("<button");
    const actions = renderToStaticMarkup(<UpdateActions view={{ step: "ready" }} onDownload={noop} onInstall={noop} onCancel={noop} onRetry={noop} onReleases={noop} />);
    expect(actions).toMatch(/^<div class="upd-actions">/);
    expect(actions).toMatch(/m-btn--primary[^"]*m-btn--lg/);
    expect(actions).toContain("Install");
    expect(actions).toContain("Later");
  });

  it("every state that needs one has a way forward in the footer", () => {
    const A = (view: Parameters<typeof UpdateActions>[0]["view"]) =>
      renderToStaticMarkup(<UpdateActions view={view} onDownload={noop} onInstall={noop} onCancel={noop} onRetry={noop} onReleases={noop} />);
    expect(A({ step: "available", info: INFO })).toContain("Download");
    expect(A({ step: "downloading", received: 1, total: 2, progress: 0.5 })).toContain("Cancel");
    expect(A({ step: "verifying", received: 2, total: 2, progress: 1 })).toMatch(/<button[^>]*disabled/);
    expect(A({ step: "ready" })).toContain("Install");
    expect(A({ step: "awaiting" })).toContain("I cancelled it");
    expect(A({ step: "error", message: "x", canRetry: true })).toContain("Retry");
    expect(A({ step: "error", message: "x", canRetry: false })).toContain("Open releases page");
    // Nothing to press while the installer opens or while the sheet checks.
    expect(A({ step: "installing" })).toBe("");
    expect(A({ step: "checking" })).toBe("");
  });
});

describe("what the first real renders showed (fa/en × light/dark)", () => {
  const css = readCss();
  // A pause is a state with its own sentence, never "Something went wrong".
  it("a pause is said as a pause", () => {
    expect(explainUpdaterError("download_paused").code).toBe("paused");
  });
  // The title lives in the stage (said once); the body figures never repeat it.
  it("no error sentence opens by repeating its own title", () => {
    for (const raw of [
      "download_failed:the download stopped: no connection",
      "download_failed:the download is incomplete: 1 of 2 bytes",
      "check_failed:no connection",
      "download_paused",
    ]) {
      const e = explainUpdaterError(raw);
      expect(e.body.startsWith(e.title), raw).toBe(false);
    }
  });
  // The footer is a flex row: the actions must take all of it (a lone "Retry" was 115px wide).
  // 0.8 (bug 2): the actions are ONE row of a fixed height in every state — the first button
  // takes the space (alone: all of it), a second sits beside it.
  it("the actions take the whole footer, and their block is in the stylesheet", () => {
    expect(css).toMatch(/\.m-sheet__footer > \.upd-actions\s*\{\s*flex: 1 1 100%/);
    expect(css).toMatch(/\.upd-actions\s*\{[^}]*flex-direction: row[^}]*min-height: 48px/);
    expect(css).toMatch(/\.upd-actions > \.m-btn\s*\{[^}]*flex: 1 0 auto/);
  });
  // Persian showed `beta-0.5`, `MB 26.0` and an untranslated "Verify".
  it("figures are isolated left-to-right runs and the rail stops are Persian", () => {
    const fa = JSON.parse(readJson("fa")) as Record<string, string>;
    expect(fa["Verify"]).toBe("تأیید");
    expect(css).toMatch(/\.upd-ready__row dd\.m-tnum,[\s\S]*?direction: ltr/);
  });
  // English release notes inside a Persian sheet were right-aligned (full stop at the line start).
  it("release notes take each block's own direction and alignment", () => {
    expect(css).toMatch(/\.upd-notes p, \.upd-notes li, \.upd-notes h3[\s\S]*?\{\s*unicode-bidi: plaintext;/);
    expect(css).toMatch(/\.upd-notes p, \.upd-notes li, \.upd-notes h3[^\{]*\{\s*text-align: start;/);
  });
});

describe("the update sheet's styles exist", () => {
  // A bad text edit once deleted half of this block silently; only a rendered screenshot showed
  // the sheet without its rail, its version pill and its spinner. This pins every class the
  // sheet renders to a rule in the stylesheet.
  const css = readCss();
  it("every class the update sheet uses has a rule", () => {
    const used = new Set<string>();
    for (const view of [
      { step: "checking" }, { step: "ready" }, { step: "awaiting" }, { step: "installing" }, { step: "up_to_date", current: "1" },
      { step: "downloading", received: 1, total: 2, progress: 0.5 }, { step: "paused", received: 1, total: 2, progress: 0.5, reason: "download_paused" },
      { step: "permission" }, { step: "installed" }, { step: "error", message: "x", canRetry: true },
    ] as const) {
      // The buttons live in `UpdateActions`, not the body: their classes must be read too (the
      // whole `.upd-actions` block was once lost from the stylesheet and nothing noticed).
      for (const node of [renderToStaticMarkup(<UpdateBody view={view as never} />), renderToStaticMarkup(<UpdateActions view={view as never} onDownload={noop} onInstall={noop} onCancel={noop} onRetry={noop} onReleases={noop} onPause={noop} onResume={noop} onOpenSettings={noop} onDismiss={noop} />)])
        for (const m of node.matchAll(/class="([^"]+)"/g))
          // `upd--<step>` is a state marker, not a style; `.upd-rail__name` inherits from its step.
          for (const c of m[1].split(/\s+/)) if (c.startsWith("upd") && !c.startsWith("upd--") && c !== "upd-rail__name") used.add(c);
    }
    expect(used.size).toBeGreaterThan(12);
    for (const c of used) expect(css, `.${c}`).toMatch(new RegExp(`\\.${c.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}[\\s.{:,]`));
  });
});
