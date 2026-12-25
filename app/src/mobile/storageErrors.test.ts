import { describe, expect, it } from "vitest";
import { classifyStorageError, friendlyDownloadError, isStorageError } from "./storageErrors";

describe("storageErrors", () => {
  it("classifies Android read-only root errors", () => {
    expect(classifyStorageError("create ./Programs: Read-only file system (os error 30)")).toBe("read_only");
    expect(isStorageError("create ./Programs: Read-only file system (os error 30)")).toBe(true);
  });
  it("classifies permission denied errors", () => {
    expect(classifyStorageError("open /storage/emulated/0/Download/x.part: Permission denied (os error 13)")).toBe("permission_denied");
    expect(isStorageError("Permission denied (os error 13)")).toBe(true);
  });
  it("classifies out-of-space errors", () => {
    expect(classifyStorageError("No space left on device (os error 28)")).toBe("no_space");
  });
  it("passes through unrelated errors untouched", () => {
    const raw = "HTTP 404 Not Found";
    expect(classifyStorageError(raw)).toBeNull();
    expect(friendlyDownloadError(raw)).toBe(raw);
    expect(friendlyDownloadError("")).toBe("");
  });
  it("replaces raw OS errors with a friendly message", () => {
    const msg = friendlyDownloadError("create ./Programs: Read-only file system (os error 30)");
    expect(msg).not.toMatch(/os error|Read-only/);
    expect(msg.length).toBeGreaterThan(10);
  });

  it("1.2 · bug 4 — a failed conversion is said in one line, never in ffmpeg's words", () => {
    // Rez's 1.1 phone, on the Failed card: "ffmpeg failed (exit code 234): [AVFormatContext @
    // 0x…] Requested output format 'opus' is not known … Error opening output file
    // /storage/emulated/0/Download/Rism/Music/<title>.rismtmp.opus: Invalid argument".
    const raw =
      "ffmpeg failed (exit code 234): [AVFormatContext @ 0x7a1c2d4e8f10] Requested output format 'opus' is not known. [out#0 @ 0x7a1c2d4e9040] Error initializing the muxer for /storage/emulated/0/Download/Rism/Music/آهنگ 🎵.rismtmp.opus: Invalid argument Error opening output file /storage/emulated/0/Download/Rism/Music/آهنگ 🎵.rismtmp.opus: Error opening output files: Invalid argument";
    const msg = friendlyDownloadError(raw);
    expect(msg).toBe("Converting to Opus didn't work. Try Audio · Original instead.");
    for (const leak of ["ffmpeg", "exit code", "0x", "/storage/", "@", "Invalid argument", "rismtmp"]) {
      expect(msg, `never shows "${leak}"`).not.toContain(leak);
    }
    // Without a format in the text, still one line — never the raw words.
    const bare = friendlyDownloadError("ffmpeg failed (exit code 1): Conversion failed!");
    expect(bare).toBe("The conversion didn't work. Try Audio · Original instead.");
    // Other errors are still said as they were.
    expect(friendlyDownloadError("create ./Programs: Read-only file system (os error 30)")).toContain("read-only");
    expect(friendlyDownloadError("HTTP 403")).toBe("HTTP 403");
    expect(friendlyDownloadError("")).toBe("");
  });
});
