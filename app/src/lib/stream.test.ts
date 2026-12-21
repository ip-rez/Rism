import { describe, expect, it } from "vitest";
import {
  defaultVariant,
  describeOutput,
  describeVariant,
  isStreamKind,
  labelForVariants,
  pickVariant,
  type StreamVariant,
} from "./stream";

const variants: StreamVariant[] = [
  { index: 0, bandwidth: 1_200_000, width: 640, height: 360 },
  { index: 1, bandwidth: 2_800_000, width: 960, height: 540 },
  { index: 2, bandwidth: 5_000_000, width: 1280, height: 720 },
  { index: 3, bandwidth: 9_000_000, width: 1920, height: 1080 },
  { index: 4, bandwidth: 16_000_000, width: 3840, height: 2160 },
];

describe("stream kinds", () => {
  it("HLS and DASH are streams; a plain file, FTP or torrent is not", () => {
    expect(isStreamKind("hls")).toBe(true);
    expect(isStreamKind("dash")).toBe(true);
    for (const k of ["http", "ftp", "video", "torrent"]) expect(isStreamKind(k)).toBe(false);
  });
});

describe("variant labels", () => {
  it("prefers the height, with a lowercase p, and no width", () => {
    expect(describeVariant(variants[3])).toBe("1080p");
    expect(describeVariant(variants[4])).toBe("2160p");
  });

  it("falls back to bandwidth rounded in Mbps, then to a position, when no height is declared", () => {
    expect(describeVariant({ index: 0, bandwidth: 2_800_000 })).toBe("2.8 Mbps");
    expect(describeVariant({ index: 0, bandwidth: 9_000_000 })).toBe("9 Mbps");
    expect(describeVariant({ index: 0 })).toBe("Quality 1");
  });

  it("says when a manifest offers only one quality, and nothing when it offers none", () => {
    expect(labelForVariants([])).toBe("");
    // The translator gets the count and the quality as separate, reorderable variables.
    const tr = (k: string, vars?: Record<string, string | number>) =>
      k.replace(/\{(\w+)\}/g, (_m, name) => String(vars?.[name] ?? ""));
    expect(labelForVariants(variants.slice(0, 1), tr)).toBe("360p (the only quality)");
    expect(labelForVariants(variants, tr)).toBe("5 qualities");
  });
});

describe("the default quality", () => {
  it("is the best variant at or below 1080p, never the 4K one on a phone plan", () => {
    expect(defaultVariant(variants)).toBe(3);
  });

  it("takes the tallest under the cap even when a shorter one has more bandwidth", () => {
    // 720p at 6 Mbps vs 1080p at 4 Mbps: resolution first, bandwidth breaks ties.
    const mixed: StreamVariant[] = [
      { index: 0, bandwidth: 3_000_000, height: 720 },
      { index: 1, bandwidth: 6_000_000, height: 720 },
      { index: 2, bandwidth: 4_000_000, height: 1080 },
    ];
    expect(defaultVariant(mixed)).toBe(2);
  });

  it("falls back to the highest one when everything is above the cap", () => {
    const onlyBig = variants.slice(4);
    expect(defaultVariant(onlyBig)).toBe(4);
  });

  it("is nothing when the manifest lists no variants", () => {
    expect(defaultVariant([])).toBeNull();
  });

  it("prefers the most bandwidth among variants of the same height", () => {
    const same: StreamVariant[] = [
      { index: 0, bandwidth: 3_000_000, height: 720 },
      { index: 1, bandwidth: 6_000_000, height: 720 },
    ];
    expect(defaultVariant(same)).toBe(1);
  });
});

describe("the choice sent to the engine", () => {
  it("is a MaxHeight selection while the user keeps the default (the engine re-picks on resume)", () => {
    expect(pickVariant(variants, null)).toEqual({ type: "max_height", value: 1080 });
  });

  it("is an Index selection for a quality the user tapped", () => {
    expect(pickVariant(variants, 1)).toEqual({ type: "index", value: 1 });
  });

  it("ignores a stale index that is no longer in the list", () => {
    expect(pickVariant(variants.slice(0, 2), 4)).toEqual({ type: "max_height", value: 1080 });
  });
});

describe("what the file will be", () => {
  it("tells the user an MPEG-TS stream is saved as .ts and needs a player that reads it", () => {
    const out = describeOutput("hls", "ts");
    expect(out.extension).toBe(".ts");
    expect(out.note).toMatch(/VLC|mx Player/);
  });

  it("tells the user an fMP4 or DASH stream is saved as a regular MP4", () => {
    expect(describeOutput("hls", "mp4").extension).toBe(".mp4");
    expect(describeOutput("dash", "mp4").extension).toBe(".mp4");
    expect(describeOutput("dash", "mp4").note).toBe("");
  });
});
