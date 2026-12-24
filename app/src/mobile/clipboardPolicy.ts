// 0.8 (bug 12): the clipboard is the user's. Nothing in Rism reads it until they say so.
//
// Rez's 0.7 test: opening Add URL pasted the clipboard's link and started reading it, and a
// toast landed on the Download button. No row in Settings mentioned any of this. So: the
// automatic read is a setting, OFF until it is turned on, and even then the link is only
// OFFERED — it is read and downloaded when the user taps it. The Clipboard button (an explicit
// tap) reads the clipboard whatever the setting says, as it always did.

/** Where the setting lives (`localStorage`: the UI's own, so it needs no core round trip). */
export const CLIPBOARD_AUTO_READ_KEY = "rism.clipboardAutoRead.v1";

/** Whether Rism may look at the clipboard for a link when Add URL opens. Off by default. */
export function clipboardAutoRead(): boolean {
  try {
    return localStorage.getItem(CLIPBOARD_AUTO_READ_KEY) === "1";
  } catch {
    return false;
  }
}

export function setClipboardAutoRead(on: boolean): void {
  try {
    if (on) localStorage.setItem(CLIPBOARD_AUTO_READ_KEY, "1");
    else localStorage.removeItem(CLIPBOARD_AUTO_READ_KEY);
  } catch {
    // Storage full or forbidden: the setting lasts for this run, off.
  }
}

/** The one link in `text`, trimmed of the punctuation around it, or null. */
export function linkIn(text: string): string | null {
  const m = /(?:https?|ftps?|magnet):[^\s<>"']+/i.exec(text ?? "");
  if (!m) return null;
  return m[0].replace(/[.,;)\]]+$/, "") || null;
}

/** The link to OFFER when a sheet opens (never read without the setting, never the link
 *  already in the field). `read` is the clipboard read; it is not called unless allowed. */
export async function suggestClipboardLink(read: () => Promise<string>, current: string = ""): Promise<string | null> {
  if (!clipboardAutoRead()) return null;
  const link = linkIn(await read());
  if (!link || link === current.trim()) return null;
  return link;
}
