// Maps raw OS/filesystem errors (e.g. Android read-only / permission denied) to clear user messages.

import { t } from "../lib/i18n";

export type StorageErrorKind = "read_only" | "permission_denied" | "no_space" | null;

export function classifyStorageError(raw?: string | null): StorageErrorKind {
  if (!raw) return null;
  const s = raw.toLowerCase();
  if (s.includes("read-only file system") || s.includes("os error 30") || s.includes("erofs")) {
    return "read_only";
  }
  if (
    s.includes("permission denied") ||
    s.includes("os error 13") ||
    s.includes("eacces") ||
    s.includes("storage permission is required")
  ) {
    return "permission_denied";
  }
  if (s.includes("no space left") || s.includes("os error 28") || s.includes("enospc") || s.includes("not enough free space")) {
    return "no_space";
  }
  return null;
}

export function isStorageError(raw?: string | null): boolean {
  const kind = classifyStorageError(raw);
  return kind === "read_only" || kind === "permission_denied";
}

/** The audio format a failed conversion was making, read from the output's extension in
 *  ffmpeg's text (`….rismtmp.opus`), as the user knows the chip (OPUS, MP3…). `null` when the
 *  text does not say. */
export function failedConversionFormat(raw: string): "Opus" | "MP3" | "FLAC" | "M4A" | "WAV" | null {
  const m = /\.rismtmp\.(opus|mp3|flac|m4a|wav)\b/i.exec(raw);
  if (!m) return null;
  const ext = m[1].toLowerCase();
  return ext === "opus" ? "Opus" : ext === "mp3" ? "MP3" : ext === "flac" ? "FLAC" : ext === "m4a" ? "M4A" : "WAV";
}

/** Whether a raw error is the converter's own text: ffmpeg's stderr with an exit code, memory
 *  addresses and the full output path. It is for the log, never for the card. */
export function isConversionError(raw: string): boolean {
  return /^ffmpeg failed\b/i.test(raw) || /^conversion failed\b/i.test(raw);
}

export function friendlyDownloadError(raw?: string | null): string {
  if (!raw) return "";
  // 1.2 (bug 4): the 1.1 phone showed "ffmpeg failed (exit code 234): [AVFormatContext @
  // 0x…] … /storage/emulated/0/Download/…rismtmp.opus: Invalid argument" on a Failed card.
  // One sentence names what failed and the way forward; the raw text is for the log.
  if (isConversionError(raw)) {
    console.warn("[rism] conversion failed:", raw);
    const format = failedConversionFormat(raw);
    return format
      ? t("Converting to {format} didn't work. Try Audio · Original instead.", { format })
      : t("The conversion didn't work. Try Audio · Original instead.");
  }
  const kind = classifyStorageError(raw);
  if (kind === "read_only") {
    return t("This download folder is read-only on Android. Choose a writable folder in Settings.");
  }
  if (kind === "permission_denied") {
    return t("Storage permission is needed to save downloads in this folder. Grant access or choose the app folder in Settings.");
  }
  if (kind === "no_space") {
    return t("Not enough free space");
  }
  return raw;
}
