import { describe, expect, it } from "vitest";
import { formatBytes } from "./format";
import { filesSummary, piecesToSegments, ratio, toggleFile, withTimeout, type TorrentFile } from "./torrent";

const files: TorrentFile[] = [
  { index: 0, path: "Movie/movie.mkv", size: 4_600_000_000 },
  { index: 1, path: "Movie/subs/en.srt", size: 42_000 },
  { index: 2, path: "Movie/subs/fa.srt", size: 51_000 },
  { index: 3, path: "Sample.mp4", size: 30_000_000 },
];
const total = files.reduce((a, f) => a + f.size, 0);

describe("torrent file picker", () => {
  it("every file is selected by default, and nothing is when the user clears all", () => {
    expect(filesSummary(files, null)).toEqual({ selected: 4, bytes: total, of: total });
    expect(filesSummary(files, new Set())).toEqual({ selected: 0, bytes: 0, of: total });
    expect(filesSummary(files, new Set([1, 2]))).toEqual({ selected: 2, bytes: 93_000, of: total });
  });

  it("toggling is immutable and flips only the one file", () => {
    const before = new Set([0, 1]);
    const after = toggleFile(before, 1);
    expect([...after]).toEqual([0]);
    expect([...before]).toEqual([0, 1]);
    expect([...toggleFile(after, 3)]).toEqual([0, 3]);
  });

  it("a selection of everything is reported as 'all', so the request can omit onlyFiles", () => {
    const all = new Set(files.map((f) => f.index));
    expect(filesSummary(files, all).selected).toBe(files.length);
    expect(filesSummary(files, all).bytes).toBe(total);
  });

  it("sizes are human-readable and tabular-stable (the same unit for a row's siblings)", () => {
    expect(formatBytes(42_000)).toMatch(/^[\d.,]+ (KB|B)$/);
    expect(formatBytes(4_600_000_000)).toMatch(/GB$/);
  });

  it("the piece map becomes one segment per run, done only when the run is complete", () => {
    const segs = piecesToSegments({ total: 300, done: 150, map: [1, 0, 0.5] });
    expect(segs.map((s) => s.state)).toEqual(["done", "idle", "active"]);
    expect(segs[2].pos).toBeCloseTo(2.5);
    expect(segs.map((s) => s.end)).toEqual([1, 2, 3]);
  });

  it("the ratio prints a real zero and two decimals", () => {
    expect(ratio(0, 500)).toBe("0.00");
    expect(ratio(0, 0)).toBe("0.00");
    expect(ratio(250, 1000)).toBe("0.25");
    expect(ratio(3000, 1000)).toBe("3.00");
  });

  it("a lookup that never answers is cut off with a clear error instead of spinning forever", async () => {
    const never = new Promise<never>(() => {});
    await expect(withTimeout(never, 20, "lookup timed out")).rejects.toThrow("lookup timed out");
    await expect(withTimeout(Promise.resolve("ok"), 1000, "lookup timed out")).resolves.toBe("ok");
  });
});
