// Lightweight UI-only state for the Android mobile interface.
// Domain data (items, progress, queues, categories, settings) stays in lib/store.ts.

import { create } from "zustand";
import type { Category, Queue } from "../lib/types";

export type MobileTab = "downloads" | "queues" | "categories" | "settings";
export type DownloadFilter = "all" | "active" | "completed" | "paused" | "failed";

export type MobileSheet =
  | { kind: "addUrl"; initialUrl?: string }
  | { kind: "video"; initialUrl?: string }
  | { kind: "torrent"; source: import("../lib/api").TorrentSource }
  | { kind: "batch" }
  | { kind: "details"; itemId: string }
  | { kind: "cardActions"; itemId: string }
  | { kind: "queueForm"; queue?: Queue }
  | { kind: "categoryForm"; category?: Category }
  | { kind: "stats" }
  | { kind: "folder" }
  | { kind: "confirmDelete"; ids: string[] }
  | { kind: "speedLimit" }
  | { kind: "crashLog" }
  | { kind: "update" }
  | { kind: "permissionPrompt"; permission: "notifications" | "storage" | "installPackages"; itemId?: string };

interface MobileUiState {
  tab: MobileTab;
  setTab: (tab: MobileTab) => void;
  /** Optional drill-down filter when tapping a queue or category card. */
  filterQueueId: string | null;
  filterCategoryId: string | null;
  filterLabel: string | null;
  filterStatus: DownloadFilter;
  /** Most recently started/added download id — auto-switches filter to All & highlights card. */
  lastAddedId: string | null;
  searchOpen: boolean;
  pendingInstallItemId: string | null;
  pendingInstallFileName: string | null;
  sheet: MobileSheet | null;
  /** 1.0 (bug 5): a sheet was open when another one opened — the old one must not play its
   *  exit beside the new one (two sheets stacked on the 0.9 phone). Cleared by closeSheet. */
  sheetReplaced: boolean;
  setFilterStatus: (f: DownloadFilter) => void;
  setLastAddedId: (id: string | null) => void;
  openQueueItems: (q: Queue, label: string) => void;
  openCategoryItems: (c: Category, label: string) => void;
  clearDrillDown: () => void;
  setSearchOpen: (open: boolean) => void;
  setPendingInstall: (itemId: string | null, fileName?: string | null) => void;
  openSheet: (sheet: MobileSheet) => void;
  closeSheet: () => void;
}

export const useMobileUi = create<MobileUiState>((set) => ({
  tab: "downloads",
  setTab: (tab) => set({ tab }),
  filterQueueId: null,
  filterCategoryId: null,
  filterLabel: null,
  filterStatus: "all",
  lastAddedId: null,
  searchOpen: false,
  pendingInstallItemId: null,
  pendingInstallFileName: null,
  sheet: null,
  sheetReplaced: false,
  setFilterStatus: (filterStatus) => set({ filterStatus }),
  setLastAddedId: (lastAddedId) => set({ lastAddedId }),
  openQueueItems: (q, label) =>
    set({
      tab: "downloads",
      filterQueueId: q.id,
      filterCategoryId: null,
      filterLabel: label,
      filterStatus: "all",
      searchOpen: false,
    }),
  openCategoryItems: (c, label) =>
    set({
      tab: "downloads",
      filterQueueId: null,
      filterCategoryId: c.id,
      filterLabel: label,
      filterStatus: "all",
      searchOpen: false,
    }),
  clearDrillDown: () =>
    set({
      filterQueueId: null,
      filterCategoryId: null,
      filterLabel: null,
    }),
  setSearchOpen: (searchOpen) => set({ searchOpen }),
  setPendingInstall: (pendingInstallItemId, pendingInstallFileName = null) =>
    set({ pendingInstallItemId, pendingInstallFileName }),
  openSheet: (sheet) => set((s) => ({ sheet, sheetReplaced: s.sheet !== null && s.sheet.kind !== sheet.kind })),
  closeSheet: () => set({ sheet: null, sheetReplaced: false }),
}));
