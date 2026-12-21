// BitTorrent on Android: the file picker's pure logic (the sheet itself is TorrentSheet.tsx).

import type { TorrentMeta } from "./api";
import type { SegmentInfo, TorrentPieces } from "./types";

export type TorrentFile = TorrentMeta["files"][number];

/** What the picker shows about the current selection. `selection` of `null` means "all". */
export function filesSummary(
  files: TorrentFile[],
  selection: Set<number> | null,
): { selected: number; bytes: number; of: number } {
  const of = files.reduce((a, f) => a + f.size, 0);
  if (selection === null) return { selected: files.length, bytes: of, of };
  let bytes = 0;
  let selected = 0;
  for (const f of files) {
    if (selection.has(f.index)) {
      selected += 1;
      bytes += f.size;
    }
  }
  return { selected, bytes, of };
}

/** A new set with `index` flipped; the input is never mutated (React state safety). */
export function toggleFile(selection: Set<number> | null, index: number, all?: number[]): Set<number> {
  const base = selection === null ? new Set(all ?? []) : new Set(selection);
  if (base.has(index)) base.delete(index);
  else base.add(index);
  return base;
}

/** The file name a torrent will have: a single file keeps its name; several files go into a
 *  folder named after the torrent (the engine does the same; this is only for display). */
export function downloadName(meta: TorrentMeta): string {
  return meta.files.length === 1 ? meta.files[0].path.split("/").pop() || meta.name : meta.name;
}

/** The piece map as segments for the shared `FileMap` bar: one segment per run, positioned
 *  by its share, done when the run is fully downloaded. */
export function piecesToSegments(pieces: TorrentPieces): SegmentInfo[] {
  return pieces.map.map((share, i) => {
    const start = i;
    const end = i + 1;
    const done = share >= 1;
    return { start, end, pos: done ? end : start + share, speed: 0, state: done ? "done" : share > 0 ? "active" : "idle" };
  });
}

/** Upload/download ratio with two decimals; a real zero is `0.00`, never a dash. */
export function ratio(uploaded: number, downloaded: number): string {
  if (downloaded <= 0) return "0.00";
  return (uploaded / downloaded).toFixed(2);
}

/** How long a magnet lookup may take before the sheet says so (the core allows 30 s to fetch a
 *  `.torrent`; resolving a magnet through the DHT needs a little more). */
export const LOOKUP_TIMEOUT_MS = 45_000;

/** `promise`, rejected with `message` when it hasn't answered in `ms`. */
export function withTimeout<T>(promise: Promise<T>, ms: number, message: string): Promise<T> {
  return new Promise<T>((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error(message)), ms);
    promise.then(
      (v) => {
        clearTimeout(timer);
        resolve(v);
      },
      (e) => {
        clearTimeout(timer);
        reject(e);
      },
    );
  });
}
