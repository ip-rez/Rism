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
const readCss = () => process.getBuiltinModule("node:fs").readFileSync(new URL("./mobile.css", import.meta.url), "utf8");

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
    expect(viewOf(s)).toMatchObject({ step: "verifying", progress: 1 });
    s = reduceUpdater(s, { type: "downloaded", path: "/x.apk" });
    expect(viewOf(s)?.step).toBe("ready");
    s = reduceUpdater(s, { type: "install" });
    expect(viewOf(s)?.step).toBe("installing");
  });

  it("an error names the problem and a way forward", () => {
    // A file that arrived short is said to be incomplete and not installed — and a cut line
    // is said to be kept (two different things, two sentences).
    expect(humanizeError("download_failed:the download is incomplete: 10 of 100 bytes")).toMatch(/didn't arrive complete/i);
    expect(humanizeError("download_failed:the download stopped: no connection")).toMatch(/cut off.*kept/i);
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
    expect(humanizeError("check_failed:no connection")).toMatch(/offline/i);
    expect(humanizeError("check_failed:rate limited")).toMatch(/limiting requests/i);
    expect(humanizeError("needs_install_permission")).toMatch(/install apps/i);
    // The raw prefix is never shown.
    expect(humanizeError("download_failed:something odd")).not.toMatch(/download_failed/);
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
      <UpdateBody view={{ step: "downloading", received: 5, total: 10, progress: 0.5, verifying: false }} />,
    );
    expect(html).toContain("50 %");
    expect(html).toContain('aria-valuenow="50"');
    const indeterminate = renderToStaticMarkup(
      <UpdateBody view={{ step: "downloading", received: 5, total: 0, progress: null, verifying: false }} />,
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
    expect(A({ step: "downloading", received: 1, total: 2, progress: 0.5, verifying: false })).toContain("Cancel");
    expect(A({ step: "verifying", received: 2, total: 2, progress: 1, verifying: true })).toMatch(/<button[^>]*disabled/);
    expect(A({ step: "ready" })).toContain("Install");
    expect(A({ step: "awaiting" })).toContain("I cancelled it");
    expect(A({ step: "error", message: "x", canRetry: true })).toContain("Retry");
    expect(A({ step: "error", message: "x", canRetry: false })).toContain("Open releases page");
    // Nothing to press while the installer opens or while the sheet checks.
    expect(A({ step: "installing" })).toBe("");
    expect(A({ step: "checking" })).toBe("");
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
      { step: "downloading", received: 1, total: 2, progress: 0.5, verifying: false }, { step: "error", message: "x", canRetry: true },
    ] as const) {
      for (const m of renderToStaticMarkup(<UpdateBody view={view as never} />).matchAll(/class="([^"]+)"/g))
        // `upd--<step>` is a state marker for tests and future per-state motion, not a style.
        // `upd--<step>` is a state marker, not a style; `.upd-rail__name` inherits from its step.
        for (const c of m[1].split(/\s+/)) if (c.startsWith("upd") && !c.startsWith("upd--") && c !== "upd-rail__name") used.add(c);
    }
    expect(used.size).toBeGreaterThan(12);
    for (const c of used) expect(css, `.${c}`).toMatch(new RegExp(`\\.${c.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}[\\s.{:,]`));
  });
});
