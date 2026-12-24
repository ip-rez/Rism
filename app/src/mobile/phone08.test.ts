// 0.8-beta: the regressions of the 0.7 phone test, as pure rules. Each test names the bug it
// pins (the number is the one in the 0.8 brief); none of them needs a device or a cache.
import { describe, expect, it } from "vitest";
import type { VideoChoice, VideoInfo } from "../lib/api";
import {
  ANDROID_LIMITS,
  CONVERT_FORMATS,
  aggregateRun,
  audioSelection,
  initialVideo,
  pickDefaultChoice,
  reduceVideo,
  SAFE_DEFAULT_HEIGHT,
  SAFE_DEFAULT_MAX_BYTES,
  type VideoState,
} from "./videoStore";
import { deleteDialogCopy } from "./StatsAndDeleteSheets";

declare const process: { getBuiltinModule(id: "node:fs"): { readFileSync(path: URL, encoding: "utf8"): string } };
const kt = () => process.getBuiltinModule("node:fs").readFileSync(new URL("../../src-tauri/gen/android/app/src/main/java/app/rism/manager/MainActivity.kt", import.meta.url), "utf8");
const html = () => process.getBuiltinModule("node:fs").readFileSync(new URL("../../index.html", import.meta.url), "utf8");

describe("0.8 · bug 1 — the whole app can never be pinch-zoomed", () => {
  const contract = () =>
    process.getBuiltinModule("node:fs").readFileSync(new URL("../../src-tauri/gen/android/app/src/main/java/app/rism/manager/WebViewContract.kt", import.meta.url), "utf8");
  it("the WebView refuses zoom gestures while the page keeps the system's text size", () => {
    // Rez: "why should the app zoom at all?" — in the update video the whole UI was enlarged
    // and cut, and the Add URL button fell off the screen.
    const onCreate = kt().slice(kt().indexOf("override fun onWebViewCreate("), kt().indexOf("override fun onNewIntent("));
    // The activity applies the policy on the WebView the moment it exists (the same function
    // the JVM test covers), and the policy turns zoom off at the WebView itself.
    // Anchored as a code line: a call left behind in a comment must not satisfy this.
    expect(onCreate).toMatch(/^\s*WebViewContract\.applyTo\(webView\)\s*$/m);
    const policy = contract().slice(contract().indexOf("fun applyZoomPolicy("), contract().indexOf("const val PAGE_SCALE_PERCENT"));
    expect(policy).toContain("settings.setZoomSupported(false)");
    // …and the one place the policy meets Android's WebView turns that into the platform's
    // own switch (`setSupportZoom`: gesture AND on-screen controls, per WebSettings).
    expect(contract()).toContain("webView.settings.setSupportZoom(supported)");
    // Accessibility: the text zoom (the system font scale) is left to the system — never 100.
    expect(contract()).not.toMatch(/setTextZoom\(/);
    // …and a zoom left behind by an earlier session starts over at the page's own size.
    expect(contract()).toContain("setInitialScale(PAGE_SCALE_PERCENT)");
    // The viewport never forbids scaling to the browser (that would break accessibility
    // text zoom): the app-sized viewport is kept as it is.
    expect(html()).toContain("width=device-width, initial-scale=1.0");
    expect(html()).not.toMatch(/user-scalable\s*=\s*no/i);
    expect(html()).not.toMatch(/maximum-scale\s*=\s*1/i);
  });
});

const INFO: VideoInfo = {
  id: "aqz-KE-bpKQ",
  title: "Big Buck Bunny",
  webpageUrl: "https://www.youtube.com/watch?v=aqz-KE-bpKQ",
  duration: 596,
  formats: [],
  subtitles: {},
  choices: [
    { id: "v2160", kind: "video", label: "2160p60 · VP9", subLabel: "WEBM · ~4.14 GB", height: 2160, fps: 60, hdr: false, container: "webm", audioFormatId: "a-opus", videoFormatId: "v2160", accelerable: true, estSize: 4_441_964_644 },
    { id: "v1080", kind: "video", label: "1080p · H.264", subLabel: "MP4 · ~412 MB", height: 1080, fps: 30, hdr: false, container: "mp4", audioFormatId: "a-m4a", videoFormatId: "v1080", accelerable: true, estSize: 431_795_968 },
    { id: "v360", kind: "video", label: "360p · H.264", subLabel: "MP4 · ~86 MB", height: 360, fps: 30, hdr: false, container: "mp4", formatId: "18", accelerable: true, estSize: 89_128_960 },
    { id: "a-m4a", kind: "audio", label: "M4A · 128 kbps", subLabel: "~9 MB", container: "mp4", audioFormat: "m4a", formatId: "140", accelerable: true, estSize: 9_437_184, sourceExt: "m4a", acodec: "mp4a.40.2" },
    { id: "a-mp3", kind: "audio", label: "MP3 · 320 kbps", subLabel: "~22 MB", container: "mp4", audioFormat: "mp3", audioBitrateKbps: 320, audioFormatId: "140", accelerable: false, needsEncode: true },
  ] as VideoChoice[],
} as unknown as VideoInfo;

const YT = "https://www.youtube.com/watch?v=aqz-KE-bpKQ";
const M4A = INFO.choices[3];
const V1080 = INFO.choices[1];

/** The sheet as it is when the page's qualities are on screen. */
const ready = (): VideoState => reduceVideo(reduceVideo(initialVideo(), { type: "detect", url: YT }), { type: "detected", info: INFO });

describe("0.8 · bug 3 — one source of truth for the audio pick", () => {
  it("Audio · Original: the button and the plan say the original format, never a remembered chip", () => {
    // Rez: Original (M4A) was selected and the button said "Download MP3" — the file was .m4a.
    let s = ready();
    s = reduceVideo(s, { type: "pick", choice: M4A });
    const sel = audioSelection(s, INFO);
    expect(sel.mode).toBe("original");
    expect(sel.buttonFormat).toBeNull();
    expect(sel.planFormat).toBeNull();
    expect(sel.extension).toBe("m4a");
  });

  it("a chip remembered in the store never overrides the Original row", () => {
    // The store is seeded from Settings (its default is m4a): that must not make the button
    // read "Download M4A"/"Download MP3" while the Original row is the one selected.
    let s: VideoState = { ...ready(), convertFormat: "mp3" };
    s = reduceVideo(s, { type: "pick", choice: M4A });
    expect(audioSelection(s, INFO).mode).toBe("original");
    expect(audioSelection(s, INFO).planFormat).toBeNull();
  });

  it("Audio · Convert: the button, the chip and the plan are one format", () => {
    let s = ready();
    s = reduceVideo(s, { type: "pickConvert", fmt: "mp3" });
    const sel = audioSelection(s, INFO);
    expect(sel.mode).toBe("convert");
    expect(sel.buttonFormat).toBe("mp3");
    expect(sel.planFormat).toBe("mp3");
    for (const fmt of CONVERT_FORMATS) {
      const c = audioSelection({ ...s, convertFormat: fmt }, INFO);
      expect(c.buttonFormat, fmt).toBe(fmt);
    }
    // The chip that is the track's own file type (M4A on an M4A track) saves the same file:
    // the button names it, and the engine is asked for no conversion (never a re-encode).
    const same = audioSelection({ ...s, convertFormat: "m4a" }, INFO);
    expect(same.buttonFormat).toBe("m4a");
    expect(same.planFormat).toBeNull();
    expect(same.extension).toBe("m4a");
  });

  it("picking a video quality clears the sound pick: the button says Download, the plan has no audio format", () => {
    // Rez: 144p selected and the button still said MP3.
    let s = ready();
    s = reduceVideo(s, { type: "pickConvert", fmt: "mp3" });
    s = reduceVideo(s, { type: "pick", choice: V1080 });
    const sel = audioSelection(s, INFO);
    expect(s.choice?.id).toBe("v1080");
    expect(sel.mode).toBe("video");
    expect(sel.buttonFormat).toBeNull();
    expect(sel.planFormat).toBeNull();
  });

  it("going back and forth leaves no stale state", () => {
    let s = ready();
    for (let i = 0; i < 3; i++) {
      s = reduceVideo(s, { type: "pickConvert", fmt: "flac" });
      expect(audioSelection(s, INFO).planFormat).toBe("flac");
      s = reduceVideo(s, { type: "pick", choice: V1080 });
      expect(audioSelection(s, INFO).planFormat).toBeNull();
      s = reduceVideo(s, { type: "pick", choice: M4A });
      expect(audioSelection(s, INFO).planFormat).toBeNull();
    }
  });

  it("a video pick clears the chip (it applies to sound only, and the sheet shows no selected chip)", () => {
    let s = ready();
    s = reduceVideo(s, { type: "pickConvert", fmt: "mp3" });
    s = reduceVideo(s, { type: "pick", choice: V1080 });
    expect(s.convertFormat).toBeNull();
  });

  it("a chip on a page with no sound row never labels a video as Music (review finding)", () => {
    const silent = { ...INFO, choices: [V1080] } as unknown as VideoInfo;
    let s = reduceVideo(reduceVideo(initialVideo(), { type: "detect", url: YT }), { type: "detected", info: silent });
    s = reduceVideo(s, { type: "pickConvert", fmt: "mp3" });
    expect(s.choice?.id).toBe("v1080");
    expect(s.category).toBe("video");
    expect(audioSelection(s, silent).mode).toBe("video");
  });
});

describe("0.8 · bug 13 — a safe default quality", () => {
  it("the default is the best quality at or under 1080p, not the multi-gigabyte 2160p60", () => {
    // Rez: 2160p60 at 4.14 GB was selected from the first moment.
    expect(pickDefaultChoice(INFO, true)?.id).toBe("v1080");
  });

  it("a 1080p file that is itself huge is not the default either: the best one under the cap is", () => {
    const huge = { ...INFO, choices: INFO.choices.map((c) => (c.id === "v1080" ? { ...c, estSize: 9_000_000_000 } : c)) } as VideoInfo;
    expect(pickDefaultChoice(huge, true)?.id).toBe("v360");
  });

  it("when only big files exist the smallest big one is taken, never nothing", () => {
    const big = { ...INFO, choices: [INFO.choices[0]] } as VideoInfo;
    const d = pickDefaultChoice(big, true);
    expect(d?.id).toBe("v2160");
    expect(ANDROID_LIMITS.large(d!)).toBe(true);
  });

  it("the caps are the brief's: 1080p and about a gigabyte", () => {
    expect(SAFE_DEFAULT_HEIGHT).toBe(1080);
    expect(SAFE_DEFAULT_MAX_BYTES).toBeGreaterThan(900_000_000);
    expect(SAFE_DEFAULT_MAX_BYTES).toBeLessThanOrEqual(1_073_741_824);
  });
});

describe("0.8 · bug 6 — the preparing state ends by itself", () => {
  const MENU: VideoInfo = {
    ...INFO,
    formats: [{ format_id: "137", url: null }, { format_id: "140", url: null }] as unknown as VideoInfo["formats"],
    choices: INFO.choices.map((c) => ({ ...c, estSize: undefined, subLabel: "" })),
  } as VideoInfo;

  it("the sheet knows whether its download can start: not while only the menu is here", () => {
    let s = reduceVideo(reduceVideo(initialVideo(), { type: "detect", url: YT }), { type: "detected", info: MENU });
    expect(s.step).toBe("preparing");
    expect(s.canStart).toBe(false);
    s = reduceVideo(s, { type: "resolved", info: INFO });
    expect(s.step).toBe("ready");
    expect(s.canStart).toBe(true);
  });

  it("a preparing sheet whose whole answer never lands says so, with Retry", () => {
    let s = reduceVideo(reduceVideo(initialVideo(), { type: "detect", url: YT }), { type: "detected", info: MENU });
    s = reduceVideo(s, { type: "preparing_expired" });
    expect(s.step).toBe("error");
    expect(s.errorKind).toBe("preparing_timeout");
    s = reduceVideo(s, { type: "retry" });
    expect(s.step).toBe("detecting");
  });

  it("the message goes the moment the answer lands", () => {
    let s = reduceVideo(reduceVideo(initialVideo(), { type: "detect", url: YT }), { type: "detected", info: MENU });
    expect(s.step).toBe("preparing");
    s = reduceVideo(s, { type: "resolved", info: INFO });
    expect(s.step).not.toBe("preparing");
  });
});

describe("0.8 · bug 4 — the sheet shows the download's real numbers", () => {
  it("the total comes from the progress too: an item with no size yet still has a real total", () => {
    // Rez: the card said 13.9 of 101 MB while the sheet's bar was indeterminate at 0 %.
    // 0.7 summed `item.size` only; a video item has its size on the live progress.
    const items = { i1: { id: "i1", status: "downloading", size: null, downloaded: 13_900_000 } } as never;
    const progress = { i1: { id: "i1", status: "downloading", size: 105_906_176, downloaded: 13_900_000, speed: 2_000_000, etaSecs: 46, connections: 8 } } as never;
    const agg = aggregateRun(["i1"], items, progress);
    expect(agg.received).toBe(13_900_000);
    expect(agg.total).toBe(105_906_176);
    expect(agg.fraction).toBeCloseTo(13_900_000 / 105_906_176, 6);
  });

  it("percent and bytes come from the same two numbers", () => {
    const agg = aggregateRun(["i1"], { i1: { id: "i1", status: "downloading", size: 0, downloaded: 40_200_000 } } as never, {
      i1: { id: "i1", status: "downloading", size: 100_000_000, downloaded: 40_200_000, speed: 1, etaSecs: 60, connections: 1 },
    } as never);
    expect(agg.fraction).not.toBeNull();
    expect(Math.round((agg.fraction ?? 0) * 100)).toBe(40);
    expect(agg.received).toBe(40_200_000);
  });

  it("a track whose size is really unknown is indeterminate — said in words, with the bytes", () => {
    const agg = aggregateRun(["i1"], { i1: { id: "i1", status: "downloading", size: null, downloaded: 5_000_000 } } as never, {
      i1: { id: "i1", status: "downloading", size: null, downloaded: 5_000_000, speed: 1, etaSecs: null, connections: 1 },
    } as never);
    expect(agg.total).toBe(0);
    expect(agg.fraction).toBeNull();
    expect(agg.received).toBe(5_000_000);
  });
});

describe("0.8 · bug 6 (review finding) — the whole answer is never cancelled by a step change", () => {
  const sheet = () => process.getBuiltinModule("node:fs").readFileSync(new URL("./VideoSheet.tsx", import.meta.url), "utf8");

  it("the read is cancelled only where the page is left — never in the detect effect's cleanup", () => {
    // The detect effect's deps are [step, url]: its cleanup runs when the quick menu lands
    // (detecting → preparing). Cancelling there killed the core's background poll, the only
    // thing that brings PageResolved — every fresh YouTube link then ended in "took too
    // long to get ready" after 60 s, where 0.7 would have downloaded.
    const src = sheet();
    const effect = src.slice(src.indexOf('if (s.step !== "detecting" || !s.url) return;'), src.indexOf("}, [s.step, s.url]);"));
    expect(effect, "the cleanup must not cancel the page's read").not.toContain("cancelPageRead");
    // …and it is cancelled exactly once, through one function, for the places the page is
    // really left: closed, another link, the sheet reset.
    expect(src.match(/cancelPageRead/g)?.length).toBe(1);
    expect(src).toContain("const leavePage = (url: string | null | undefined) => {");
    const close = src.slice(src.indexOf("const close = () => {"), src.indexOf("const close = () => {") + 600);
    expect(close).toContain("leavePage(s.url)");
    expect(src).toMatch(/dispatchVideo\(\{ type: "reset" \}\)/);
    expect(src.indexOf("leavePage(useVideo.getState().url);") < src.indexOf('dispatchVideo({ type: "reset" });')).toBe(true);
  });
});

describe("0.8 · bug 11 (review finding) — the Rust gate really runs the phone file-name test", () => {
  it("the test the CI names sits inside settings.rs's `mod tests`, so the filter matches it", () => {
    // `cargo test --lib settings::tests::<name>` with a filter that matches NOTHING runs an
    // empty suite and exits 0 — a silent false green. The module used to close early (a
    // stray brace), leaving the last three tests outside it under another path.
    const rs = process
      .getBuiltinModule("node:fs")
      .readFileSync(new URL("../../../crates/core/src/settings.rs", import.meta.url), "utf8");
    const modStart = rs.indexOf("mod tests {");
    expect(modStart).toBeGreaterThan(0);
    const body = rs.slice(modStart);
    const close = body.search(/\n\}\n/);
    expect(close, "the module closes before the file ends").toBeGreaterThan(0);
    const inside = body.slice(0, close);
    const outside = body.slice(close);
    for (const name of ["pre_beta_accent_and_sound_ids_map_onto_the_current_names", "pre_beta_database_file_moves_onto_the_current_name", "the_phone_file_name_drops_the_raw_video_id"]) {
      expect(inside, `${name} is inside mod tests`).toContain(`fn ${name}(`);
      expect(outside, `${name} is not left outside`).not.toContain(`fn ${name}(`);
    }
    // No `#[test]` at all may sit after the module closes.
    expect(outside).not.toContain("#[test]");
  });
});

describe("0.8 · bug 10 — the Delete dialog says what will be removed", () => {
  const item = (status: string, fileName = "Song.m4a") => ({ id: "i1", status, fileName, downloaded: 40, size: 100 }) as never;

  it("a paused download is never called 'completed'", () => {
    // Rez: a download paused at 40.2 % and the dialog said "Remove completed from the list".
    const copy = deleteDialogCopy([item("paused")]);
    expect(copy.body).not.toMatch(/completed/i);
    expect(copy.body).toMatch(/paused|not finished/i);
  });

  it("downloading, failed and completed each get their own sentence", () => {
    expect(deleteDialogCopy([item("downloading")]).body).not.toBe(deleteDialogCopy([item("paused")]).body);
    expect(deleteDialogCopy([item("failed")]).body).toMatch(/failed/i);
    expect(deleteDialogCopy([item("completed")]).body).toMatch(/finished/i);
  });

  it("deleting the files is OFF by default for anything unfinished, and the dialog says so", () => {
    const copy = deleteDialogCopy([item("paused")]);
    expect(copy.filesDefault).toBe(false);
    expect(copy.fileNote).toMatch(/no complete file/i);
  });

  it("a finished file's deletion is OFF by default too — nothing is deleted without a choice", () => {
    expect(deleteDialogCopy([item("completed")]).filesDefault).toBe(false);
  });
});
