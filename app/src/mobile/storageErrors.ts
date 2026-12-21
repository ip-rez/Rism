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

export function friendlyDownloadError(raw?: string | null): string {
  if (!raw) return "";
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
