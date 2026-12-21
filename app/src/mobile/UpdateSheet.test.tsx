// What the sheet shows for each state, and the words it uses.
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { humanizeError, Notes, RELEASES_URL, UpdateBody } from "./UpdateBody";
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
    expect(viewOf(s)).toMatchObject({ step: "downloading", progress: 0.1, verifying: false });
    s = reduceUpdater(s, { type: "progress", received: 100, total: 100 });
    expect(viewOf(s)).toMatchObject({ step: "verifying", verifying: true });
    s = reduceUpdater(s, { type: "downloaded", path: "/x.apk" });
    expect(viewOf(s)?.step).toBe("ready");
    s = reduceUpdater(s, { type: "install" });
    expect(viewOf(s)?.step).toBe("installing");
  });

  it("an error names the problem and a way forward", () => {
    expect(humanizeError("download_failed:the download is incomplete: 10 of 100 bytes")).toMatch(/didn't arrive complete.*try again/i);
    expect(humanizeError("apk_refused:signature_mismatch")).toMatch(/not a genuine Rism build/i);
    expect(humanizeError("check_failed:no connection")).toMatch(/offline/i);
    expect(humanizeError("check_failed:rate limited")).toMatch(/limiting requests/i);
    expect(humanizeError("needs_install_permission")).toMatch(/install apps/i);
    // The raw prefix is never shown.
    expect(humanizeError("download_failed:something odd")).not.toMatch(/download_failed/);
  });

  it("the available view shows current → new, the size, and the notes on request", () => {
    const html = renderToStaticMarkup(
      <UpdateBody view={{ step: "available", info: INFO }} onDownload={noop} onInstall={noop} onCancel={noop} onRetry={noop} onReleases={noop} />,
    );
    expect(html).toContain("1.3.4-android.87");
    expect(html).toContain("1.3.4-android.88");
    expect(html).toContain("28.0 MB");
    // Notes are collapsed until asked for: the toggle says so.
    expect(html).toContain("What&#x27;s new");
    expect(html).toContain('aria-expanded="false"');
    expect(html).not.toContain("Subtitles inside");
  });

  it("release notes are plain text: markdown is tidied, HTML never rendered", () => {
    const html = renderToStaticMarkup(<Notes text={"## Title\n- **bold** item\n<script>alert(1)</script>\nlast"} />);
    expect(html).toContain("Title");
    expect(html).toContain("• bold item");
    expect(html).not.toContain("**");
    // The script tag is text, not markup.
    expect(html).not.toContain("<script>");
    expect(html).toContain("&lt;script&gt;");
  });

  it("downloading shows honest numbers and an indeterminate bar when the size is unknown", () => {
    const html = renderToStaticMarkup(
      <UpdateBody view={{ step: "downloading", received: 5, total: 10, progress: 0.5, verifying: false }} onDownload={noop} onInstall={noop} onCancel={noop} onRetry={noop} onReleases={noop} />,
    );
    expect(html).toContain("50 %");
    expect(html).toContain('aria-valuenow="50"');
    const indeterminate = renderToStaticMarkup(
      <UpdateBody view={{ step: "downloading", received: 5, total: 0, progress: null, verifying: false }} onDownload={noop} onInstall={noop} onCancel={noop} onRetry={noop} onReleases={noop} />,
    );
    expect(indeterminate).toContain("m-bar--indeterminate");
    expect(indeterminate).not.toContain("%");
  });

  it("buttons are touch-sized and named for what they do", () => {
    const html = renderToStaticMarkup(
      <UpdateBody view={{ step: "ready" }} onDownload={noop} onInstall={noop} onCancel={noop} onRetry={noop} onReleases={noop} />,
    );
    expect(html).toMatch(/m-btn--primary[^"]*m-btn--lg/);
    expect(html).toContain("Install");
    expect(html).toContain("Later");
  });
});
