// 1.1-beta: the format label regression Reza asked for on the phone (2026-12-25 screenshot).
// The card under the name reads "youtu.be · Audio · M4A (original AAC)" for a finished
// .flac and a finished .mp3 — the SOURCE row's label, not the file the download really
// saved. The label must be the FINAL file's own format: FLAC, MP3, OPUS, M4A — and
// "M4A (original AAC)" only when the file IS the original unconverted track.
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { metaLine } from "../lib/present";
import type { DownloadItem } from "../lib/types";
import { DownloadCard } from "./DownloadCard";

const makeItem = (overrides: Partial<DownloadItem> = {}): DownloadItem => ({
  id: "dl-1",
  kind: "video",
  url: "https://www.youtube.com/watch?v=aqz-KE-bpKQ",
  fileName: "Song.flac",
  saveDir: "/storage/emulated/0/Music/Rism Music",
  size: 31_300_000,
  downloaded: 31_300_000,
  status: "completed",
  category: "music",
  description: "",
  addedAt: Date.now(),
  connections: 8,
  speedLimit: 0,
  trashed: false,
  position: 1,
  mirrors: [],
  media: {
    title: "Song",
    quality: "Audio · M4A (original AAC)",
    site: "youtube.com",
    pageUrl: "https://www.youtube.com/watch?v=aqz-KE-bpKQ",
  },
  ...overrides,
});

/** The card exactly as the Downloads list renders it. */
const card = (item: DownloadItem): string =>
  renderToStaticMarkup(
    <DownloadCard
      item={item}
      categories={[]}
      actions={{
        onOpenDetails: () => {},
        onToggleRun: () => {},
        onOpenFile: () => {},
        onDelete: () => {},
        onMoreActions: () => {},
      }}
    />,
  );

describe("1.1 · the card's format label is the file's real output format", () => {
  it("a .flac card shows FLAC, never the source's M4A (original AAC)", () => {
    const html = card(makeItem({ fileName: "Song.flac" }));
    expect(html).toContain("FLAC");
    expect(html).not.toContain("original AAC");
  });

  it("a .mp3 card shows MP3", () => {
    const html = card(makeItem({ fileName: "Song.mp3", size: 67_900_000 }));
    expect(html).toContain("MP3");
    expect(html).not.toContain("original AAC");
  });

  it("a .opus card shows OPUS", () => {
    const html = card(makeItem({ fileName: "Song.opus" }));
    expect(html).toContain("OPUS");
    expect(html).not.toContain("original AAC");
  });

  it("an .m4a original track keeps M4A (original AAC)", () => {
    const html = card(makeItem({ fileName: "Song.m4a" }));
    expect(html).toContain("M4A (original AAC)");
  });

  it("an .m4a that came from a conversion chip shows plain M4A", () => {
    const html = card(
      makeItem({
        fileName: "Song.m4a",
        media: { quality: "Audio · M4A (AAC 256 kbps)", site: "youtube.com" },
      }),
    );
    expect(html).toContain("M4A");
    expect(html).not.toContain("original AAC");
  });

  it("metaLine itself: flac, mp3 and opus name their own format, not the source", () => {
    for (const [name, want] of [
      ["a.flac", "FLAC"],
      ["a.mp3", "MP3"],
      ["a.opus", "OPUS"],
    ] as const) {
      const item = makeItem({ fileName: name });
      expect(metaLine(item, []), name).toContain(want);
      expect(metaLine(item, []), name).not.toContain("(original AAC)");
    }
  });

  it("the original M4A keeps its richer label in metaLine too", () => {
    const item = makeItem({ fileName: "a.m4a" });
    expect(metaLine(item, [])).toContain("M4A (original AAC)");
  });

  it("an old 1.0 item is repaired from its final file's extension", () => {
    // Stored quality is the source row; the saved file's own extension tells the truth.
    const item = makeItem({
      fileName: "Old.flac",
      media: { quality: "Audio · M4A (original AAC)", site: "youtube.com" },
    });
    expect(metaLine(item, [])).toContain("FLAC");
  });

  it("video rows and unknown extensions keep the stored quality", () => {
    const video = makeItem({
      fileName: "Clip.mp4",
      media: { quality: "2160p · VP9", site: "youtube.com" },
    });
    expect(metaLine(video, [])).toContain("2160p · VP9");
    const unknown = makeItem({
      fileName: "Song.xyz",
      media: { quality: "Audio · Opus (original)", site: "youtube.com" },
    });
    expect(metaLine(unknown, [])).toContain("Audio · Opus (original)");
  });

  it("uppercase extensions, extension-less names and missing media stay honest", () => {
    expect(metaLine(makeItem({ fileName: "Song.FLAC" }), [])).toContain("FLAC");
    const noExt = makeItem({
      fileName: "songfile",
      media: { quality: "Audio · M4A (original AAC)", site: "youtu.be" },
    });
    expect(metaLine(noExt, [])).toContain("Audio · M4A (original AAC)");
    const noMedia = makeItem({ fileName: "Song.flac", media: null });
    expect(metaLine(noMedia, [])).not.toContain("FLAC ·");
  });

  it("the host, the order and the Persian-safe meta structure stay intact", () => {
    // The line is still "host · quality" and the quality part is pure Latin — no new
    // direction rules are needed; the 1.0 RTL rules keep applying untouched.
    const html = card(makeItem({ fileName: "Song.flac" }));
    expect(html).toContain("youtube.com");
    expect(html).toMatch(/m-card__sub/);
  });
});
