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
});
