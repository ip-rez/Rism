// HLS/DASH streams on Android: the quality picker and what the file will be.
// Pure helpers, no React, so the choice sent to the engine is unit-tested.

import type { ItemKind } from "./types";

/** One quality a manifest declares (HLS variant / DASH representation). */
export interface StreamVariant {
  /** Position in the manifest's list; what `VariantSelection::Index` expects. */
  index: number;
  bandwidth?: number | null;
  width?: number | null;
  height?: number | null;
}

/** The engine's `VariantSelection`, tagged the way serde serializes it. */
export type VariantChoice = { type: "max_height"; value: number } | { type: "index"; value: number };

/** Above this the default stays off: a 4K download on a phone plan is never the default. */
export const DEFAULT_MAX_HEIGHT = 1080;

export function isStreamKind(kind: ItemKind | string | undefined): boolean {
  return kind === "hls" || kind === "dash";
}

/** `1080p`; else the bandwidth (`2.8 Mbps`); else the position, when a manifest declares neither. */
export function describeVariant(v: StreamVariant): string {
  if (v.height) return `${v.height}p`;
  if (v.bandwidth && v.bandwidth > 0) {
    const mbps = v.bandwidth / 1_000_000;
    return `${Number.isInteger(mbps) ? mbps : mbps.toFixed(1)} Mbps`;
  }
  return `Quality ${v.index + 1}`;
}

/** A short line for the picker's header. */
export function labelForVariants(
  variants: StreamVariant[],
  tr: (key: string, vars?: Record<string, string | number>) => string = (k) => k,
): string {
  const n = variants.length;
  if (n === 0) return "";
  if (n === 1) {
    return tr("{quality} (the only quality)", { quality: describeVariant(variants[0]) });
  }
  return tr("{count} qualities", { count: n });
}

/** The variant to pre-select: the tallest at or under `DEFAULT_MAX_HEIGHT`, and among those of the
 *  same height the one with the most bandwidth; when every variant is taller, the tallest there
 *  is (the user still gets the stream). */
export function defaultVariant(variants: StreamVariant[]): number | null {
  if (variants.length === 0) return null;
  const fits = variants.filter((v) => (v.height ?? Infinity) <= DEFAULT_MAX_HEIGHT);
  const pool = fits.length > 0 ? fits : variants;
  const rank = (v: StreamVariant) => v.height ?? 0;
  const best = pool.reduce((a, b) =>
    rank(b) > rank(a) || (rank(b) === rank(a) && (b.bandwidth ?? 0) > (a.bandwidth ?? 0)) ? b : a,
  );
  return best.index;
}

/** What the engine is asked for. A tapped quality is pinned by index; the default is a height cap
 *  so the engine re-picks sensibly if the manifest changes before a resume. A stale index (the
 *  manifest shrank) falls back to the default. */
export function pickVariant(variants: StreamVariant[], picked: number | null): VariantChoice {
  if (picked !== null && variants.some((v) => v.index === picked)) {
    return { type: "index", value: picked };
  }
  return { type: "max_height", value: DEFAULT_MAX_HEIGHT };
}

/** What the user gets on disk. Without ffmpeg (Android ships none) the engine saves the tracks as
 *  they come: fragmented MP4 for DASH and fMP4 HLS, MPEG-TS for TS HLS. */
export function describeOutput(kind: ItemKind | string | undefined, trackExt: "ts" | "mp4"): {
  extension: ".ts" | ".mp4";
  note: string;
} {
  if (trackExt === "ts") {
    return {
      extension: ".ts",
      note: "Saved as .ts. VLC or mx Player plays it; some phone players do not.",
    };
  }
  return { extension: ".mp4", note: kind === "dash" || kind === "hls" ? "" : "" };
}
