// 0.8-beta (bug 12): the clipboard is never read without the user's say-so.
import { beforeEach, describe, expect, it, vi } from "vitest";
import { CLIPBOARD_AUTO_READ_KEY, clipboardAutoRead, setClipboardAutoRead, suggestClipboardLink } from "./clipboardPolicy";

describe("0.8 · bug 12 — the clipboard is read only when the user asks for it", () => {
  beforeEach(() => {
    const data = new Map<string, string>();
    vi.stubGlobal("localStorage", {
      getItem: (k: string) => data.get(k) ?? null,
      setItem: (k: string, v: string) => void data.set(k, v),
      removeItem: (k: string) => void data.delete(k),
    });
  });

  it("the automatic read is OFF unless the user turned it on", () => {
    expect(clipboardAutoRead()).toBe(false);
    setClipboardAutoRead(true);
    expect(clipboardAutoRead()).toBe(true);
    setClipboardAutoRead(false);
    expect(clipboardAutoRead()).toBe(false);
  });

  it("with the read off, nothing is read: no call, no suggestion", async () => {
    const read = vi.fn(async () => "https://www.youtube.com/watch?v=abc");
    expect(await suggestClipboardLink(read)).toBeNull();
    expect(read).not.toHaveBeenCalled();
  });

  it("with the read on, the clipboard is read once and only a link is offered", async () => {
    setClipboardAutoRead(true);
    const read = vi.fn(async () => "  https://www.youtube.com/watch?v=abc?t=3  ");
    expect(await suggestClipboardLink(read)).toBe("https://www.youtube.com/watch?v=abc?t=3");
    const words = vi.fn(async () => "buy milk");
    expect(await suggestClipboardLink(words)).toBeNull();
  });

  it("the same link already in the field is not offered again (no surprise paste)", async () => {
    setClipboardAutoRead(true);
    const read = vi.fn(async () => "https://x.test/a");
    expect(await suggestClipboardLink(read, "https://x.test/a")).toBeNull();
  });

  it("the key is one, named, and versioned", () => {
    expect(CLIPBOARD_AUTO_READ_KEY).toBe("rism.clipboardAutoRead.v1");
  });
});
