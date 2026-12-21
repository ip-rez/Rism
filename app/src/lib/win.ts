// Current-window controls. All are no-ops outside Tauri (browser preview).

import { api, inTauri } from "./api";

async function current() {
  if (!inTauri) return null;
  const { getCurrentWindow } = await import("@tauri-apps/api/window");
  return getCurrentWindow();
}

export const win = {
  show: async () => {
    const w = await current();
    if (w) {
      await w.show();
      await w.setFocus();
    }
  },
  /** Closes this window for good (dialogs are destroyed, not kept hidden); the main window
   * goes through the normal close request (to the tray, if enabled). */
  close: async () => {
    if (!inTauri) (await import("./demoHost")).demoHost()?.close(window);
    const w = await current();
    if (!w) return;
    if (w.label === "main") await w.close();
    else await api.disposeWindow().catch(() => w.destroy());
  },
  minimize: async () => (await current())?.minimize(),
  toggleMaximize: async () => (await current())?.toggleMaximize(),
  isMaximized: async () => (await (await current())?.isMaximized()) ?? false,
  onResized: async (cb: () => void) => (await current())?.onResized(cb),
  setAlwaysOnTop: async (on: boolean) => (await current())?.setAlwaysOnTop(on),
};

/** Folder picker (plugin-dialog). Returns null when cancelled or outside Tauri. */
export async function pickFolder(defaultPath?: string): Promise<string | null> {
  if (!inTauri) return null;
  const { open } = await import("@tauri-apps/plugin-dialog");
  const r = await open({ directory: true, multiple: false, defaultPath });
  return typeof r === "string" ? r : null;
}

export async function pickFile(filters: { name: string; extensions: string[] }[]): Promise<string | null> {
  if (!inTauri) return null;
  const { open } = await import("@tauri-apps/plugin-dialog");
  const r = await open({ directory: false, multiple: false, filters });
  return typeof r === "string" ? r : null;
}

export async function pickSavePath(defaultPath: string, filters: { name: string; extensions: string[] }[]): Promise<string | null> {
  if (!inTauri) return null;
  const { save } = await import("@tauri-apps/plugin-dialog");
  return save({ defaultPath, filters });
}

// Try the Web Clipboard API first (works directly inside Android WebView), then fall back
// to the Rust clipboard commands on desktop.
export async function copyText(text: string) {
  try {
    if (navigator.clipboard?.writeText) {
      await Promise.race([
        navigator.clipboard.writeText(text),
        new Promise<never>((_, reject) => setTimeout(() => reject(new Error("timeout")), 250)),
      ]);
      return true;
    }
  } catch {
    /* fall through to Rust clipboard */
  }
  try {
    if (inTauri) {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("clipboard_write", { text });
      return true;
    }
  } catch {
    return false;
  }
  return false;
}

export async function readClipboardText(): Promise<string> {
  // Prefer the native Android/desktop clipboard bridge when running inside Tauri:
  // Android WebView blocks navigator.clipboard.readText() on non-secure http://tauri.localhost origins.
  if (inTauri) {
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      const nativeText = await invoke<string>("clipboard_read");
      if (nativeText && nativeText.trim()) return nativeText;
    } catch {
      /* fall through to Web Clipboard API */
    }
  }
  try {
    if (navigator.clipboard?.readText) {
      const text = await Promise.race([
        navigator.clipboard.readText(),
        new Promise<string>((resolve) => setTimeout(() => resolve(""), 250)),
      ]);
      if (text) return text;
    }
  } catch {
    /* clipboard unavailable */
  }
  return "";
}
