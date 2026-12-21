import { renderToStaticMarkup } from "react-dom/server";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { patchSettingsDebounced } from "../lib/actions";
import { counts, handleEvent, resolveMotion, resolveTheme, useApp } from "../lib/store";
import type { DownloadItem, Settings } from "../lib/types";
import { useUi } from "../lib/ui";
import { syncAddedItemToStore } from "./AddUrlSheet";
import { DownloadsPage } from "./DownloadsPage";
import { MobileApp } from "./MobileApp";
import { MobileConnectionsList } from "./ItemDetailsSheet";
import { useMobileUi } from "./mobileStore";
import { openDownloadedFile, resumePendingApkInstall } from "./openFile";
import { buildOnboardingSteps, getSingleStepDef, hasCompletedPermissionOnboarding, markPermissionOnboardingDone } from "./PermissionOnboarding";
import { SettingsPage, snapConnectionsValue } from "./SettingsPage";
import { SwipeableCard } from "./SwipeableCard";

vi.mock("../lib/store", async (importOriginal) => {
  const original = await importOriginal<typeof import("../lib/store")>();
  const boundUseApp = Object.assign(
    (select: (state: ReturnType<typeof original.useApp.getState>) => unknown) => select(original.useApp.getState()),
    original.useApp,
  );
  return { ...original, useApp: boundUseApp };
});

vi.mock("./mobileStore", async (importOriginal) => {
  const original = await importOriginal<typeof import("./mobileStore")>();
  const boundUseMobileUi = Object.assign(
    (select: (state: ReturnType<typeof original.useMobileUi.getState>) => unknown) => select(original.useMobileUi.getState()),
    original.useMobileUi,
  );
  return { ...original, useMobileUi: boundUseMobileUi };
});

const mockInvoke = vi.fn();
vi.mock("../lib/api", async (importOriginal) => {
  const original = await importOriginal<typeof import("../lib/api")>();
  return {
    ...original,
    inTauri: false,
    api: new Proxy(original.api, {
      get(target, prop) {
        if (prop === "updateSettings") return (patch: unknown) => mockInvoke("update_settings", patch);
        if (prop === "mobileGetPermissionStates") return () => mockInvoke("mobile_get_permission_states");
        if (prop === "mobileRequestAndroidPermission") return (p: string) => mockInvoke("mobile_request_android_permission", p);
        if (prop === "openItem") return (id: string) => mockInvoke("open_item", id);
        if (prop === "freeSpace") return () => Promise.resolve(10_000_000_000);
        return (target as Record<string | symbol, unknown>)[prop];
      },
    }),
  };
});

const makeSettings = (): Settings => ({
  general: {
    launchAtStartup: false,
    startMinimized: false,
    closeToTray: false,
    hideTrayIcon: false,
    showCaptureDialog: true,
    skipDialogForCategorized: false,
    showProgressWindow: false,
    progressWindowInBackgroundOnly: false,
    showCompletionDialog: true,
    completionWindowInBackgroundOnly: false,
    notifications: true,
    confirmDelete: true,
    useTrash: false,
    checkUpdates: false,
    language: "",
    removeDeletedFiles: false,
    hideDockIcon: false,
  },
  appearance: {
    theme: "system",
    accent: "prism",
    density: "comfortable",
    motion: "system",
    reduceTransparency: false,
    windowMaterial: false,
    visibleColumns: ["name"],
    compactView: false,
    showCategories: true,
  },
  downloads: {
    secondaryAction: { type: "later" },
    defaultDir: "/storage/emulated/0/Download/Rism",
    useCategoryFolders: true,
    defaultConnections: 8,
    maxConnections: 32,
    conflict: "ask",
    maxRetries: 20,
    maxSimultaneous: 0,
    speedLimit: 0,
    speedLimiterEnabled: false,
    verifyChecksums: true,
    autoStart: true,
    useServerTimestamp: false,
    markOfTheWeb: false,
  },
  connection: {
    userAgent: "",
    connectTimeoutSecs: 15,
    readTimeoutSecs: 30,
    httpVersion: "auto",
    maxConnectionsPerHost: 0,
  },
  proxy: { mode: "none", address: "", username: "", password: "", bypass: [], torrents: false },
  capture: { enabled: true, extensions: [], mimeTypes: [], excludedSites: [], minSizeKb: 0, bypassKey: "alt", videoButton: false, videoMinDurationSecs: 0 },
  sounds: { enabled: true, onComplete: true, onFailed: true, onQueueDone: true, volume: 0.6, completeSound: "classic", customComplete: "", customFailed: "", customQueue: "" },
  clipboard: { monitor: false, ask: false },
  grabber: { defaultDepth: 1, maxPages: 10, concurrentRequests: 2, respectRobots: true },
  antivirus: { enabled: false, kind: "auto", command: "", args: "", extensions: [] },
  video: { ytdlpPath: "", ffmpegPath: "", autoUpdate: false, preferredHeight: 1080, container: "mp4", audioFormat: "m4a", embedSubtitles: false, subtitleLangs: "", embedThumbnail: false, embedMetadata: false, embedChapters: false, sponsorblock: "off", accelerate: true, cookiesFromBrowser: "", fileTemplate: "", numberPlaylistVideos: false },
  huggingFace: { endpoint: "", token: "", folder: "" },
  shortcuts: {},
  onboardingDone: false,
  lastSeenVersion: "1.3.4",
});

const makeItem = (overrides: Partial<DownloadItem> = {}): DownloadItem => ({
  id: "dl-apk-1",
  kind: "http",
  url: "https://example.com/v2rayNG_2.4.6.apk",
  fileName: "v2rayNG_2.4.6.apk",
  saveDir: "/storage/emulated/0/Download/Rism/APK",
  size: 20_000_000,
  downloaded: 0,
  status: "connecting",
  category: "apk",
  description: "",
  addedAt: Date.now(),
  connections: 32,
  speedLimit: 0,
  trashed: false,
  position: 1,
  mirrors: [],
  ...overrides,
});

beforeEach(() => {
  const store = new Map<string, string>();
  vi.stubGlobal("localStorage", {
    getItem: (k: string) => store.get(k) ?? null,
    setItem: (k: string, v: string) => { store.set(k, v); },
    removeItem: (k: string) => { store.delete(k); },
  });
  mockInvoke.mockReset();
  useUi.setState({ toasts: [] });
  useApp.setState({
    ready: true,
    version: "1.3.4",
    dataDir: "/data/user/0/app.rism.manager/files",
    items: {},
    progress: {},
    categories: [
      { id: "apk", name: "APK", icon: "cat-apk", extensions: ["apk"], builtin: true, position: 0 },
      { id: "video", name: "Video", icon: "cat-video", extensions: ["mp4"], builtin: true, position: 1 },
    ],
    queues: [
      { id: "main", name: "Main queue", maxConcurrent: 3, speedLimit: 0, position: 0, builtin: true, running: false, schedule: { enabled: false, days: [], retryFailed: true, onComplete: { type: "none" }, wake: false } },
    ],
    settings: makeSettings(),
    search: "",
  });
  useMobileUi.setState({
    tab: "downloads",
    filterQueueId: null,
    filterCategoryId: null,
    filterLabel: null,
    filterStatus: "all",
    lastAddedId: null,
    searchOpen: false,
    sheet: null,
    pendingInstallItemId: null,
    pendingInstallFileName: null,
  });
});

describe("Rism Android bugfix4 behavioral verification", () => {
  it("#1: Fresh-install onboarding asks ONLY Notifications (NO photos/videos media permission, NO APK install)", () => {
    const steps = buildOnboardingSteps({ sdkInt: 34, notifications: false, storage: true, installPackages: false });
    expect(steps.map((s) => s.key)).toEqual(["notifications"]);
    expect(getSingleStepDef("installPackages").key).toBe("installPackages");
    markPermissionOnboardingDone();
    expect(hasCompletedPermissionOnboarding()).toBe(true);
  });

  it("#3: FAB renders ONLY on Downloads tab and SwipeableCard renders ZERO colored slabs at rest", () => {
    for (const tab of ["downloads", "queues", "categories", "settings"] as const) {
      useMobileUi.setState({ tab });
      const html = renderToStaticMarkup(<MobileApp />);
      if (tab === "downloads") {
        expect(html, "FAB button must appear on Downloads tab").toContain('class="m-fab"');
      } else {
        expect(html, `FAB button must NOT appear on ${tab} tab`).not.toContain('class="m-fab"');
      }
    }
    const cardHtml = renderToStaticMarkup(
      <SwipeableCard
        leftLabel="Delete"
        leftIcon="delete"
        leftClass="m-swipe-act--delete"
        onLeftAction={() => {}}
        rightLabel="Pause"
        rightIcon="pause"
        rightClass="m-swipe-act--pause"
        onRightAction={() => {}}
      >
        <div>card body</div>
      </SwipeableCard>,
    );
    expect(cardHtml).not.toContain("m-swipe-bg");
    expect(cardHtml).not.toContain("m-swipe-act--pause");
    expect(cardHtml).not.toContain("m-swipe-act--delete");
  });

  it("#5: Adding a download synchronously produces a visible card regardless of prior filter", () => {
    useMobileUi.setState({ filterStatus: "failed" });
    expect(counts(useApp.getState()).all).toBe(0);
    const created = makeItem();
    syncAddedItemToStore(created, true);
    useMobileUi.getState().setFilterStatus("all");
    useMobileUi.getState().setLastAddedId(created.id);
    expect(counts(useApp.getState()).all).toBe(1);
    useMobileUi.setState({ tab: "downloads" });
    const html = renderToStaticMarkup(<MobileApp />);
    expect(html).toContain("v2rayNG_2.4.6.apk");
    expect(html).toContain('data-item-id="dl-apk-1"');
    expect(useMobileUi.getState().filterStatus).toBe("all");
    expect(useMobileUi.getState().lastAddedId).toBe(created.id);
    expect(html).not.toContain("No downloads yet");
  });

  it("#5: handleEvent itemsAdded also inserts into store immediately", () => {
    const item = makeItem({ id: "dl-ev-2", fileName: "archive.zip" });
    handleEvent({ type: "itemsAdded", payload: [item] });
    expect(useApp.getState().items["dl-ev-2"]?.fileName).toBe("archive.zip");
    expect(counts(useApp.getState()).all).toBe(1);
  });

  it("#8 & #9: Settings deduped (no duplicate Download folder / Notifications / Trash) and empty-state copy is accurate per filter", () => {
    const settingsHtml = renderToStaticMarkup(<SettingsPage onRefresh={async () => {}} />);
    expect(settingsHtml).toContain('type="range"');
    expect(settingsHtml).toContain("m-conn-preset");
    expect(settingsHtml).not.toContain(">Completed<");
    expect(settingsHtml).not.toContain("Use the trash");
    expect(settingsHtml.match(/>Download folder</g)?.length).toBe(1);

    for (const [filterStatus, expectedTitle, forbidden] of [
      ["active", "No active downloads", "open Rism"],
      ["completed", "No completed downloads yet", "Every download has finished"],
      ["paused", "No paused downloads", "open Rism"],
      ["failed", "No failed downloads", "open Rism"],
    ] as const) {
      useApp.setState({ items: { existing: makeItem({ id: "existing", status: "paused" }) } });
      useMobileUi.setState({ filterStatus });
      const html = renderToStaticMarkup(<DownloadsPage onOpenDetails={() => {}} onOpenAddUrl={() => {}} onOpenMenuAction={() => {}} />);
      if (filterStatus === "paused") {
        expect(html).toContain("existing");
      } else {
        expect(html).toContain(expectedTitle);
        expect(html).not.toContain(forbidden);
      }
    }
  });

  it("#7: MobileConnectionsList cleanly formats all 32 connections without run-together text", () => {
    const segs = Array.from({ length: 32 }, (_, i) => ({
      start: i * 1_048_576,
      pos: i * 1_048_576 + 524_288,
      end: (i + 1) * 1_048_576,
      speed: 45_000 + i * 1000,
      state: "active",
    }));
    const html = renderToStaticMarkup(<MobileConnectionsList segments={segs} />);
    expect(html).toContain("#01");
    expect(html).toContain("#32");
    expect(html).toContain("m-conn-row__range");
    expect(html).toContain("m-conn-row__speed");
    expect((html.match(/class="m-conn-row"/g) ?? []).length).toBe(32);
  });

  it("#8: Connections slider snaps cleanly to 4 / 8 / 16 / 32 and patchSettingsDebounced persists once", async () => {
    expect(snapConnectionsValue(5)).toBe(4);
    expect(snapConnectionsValue(7)).toBe(8);
    expect(snapConnectionsValue(16)).toBe(16);
    expect(snapConnectionsValue(31)).toBe(32);
    expect(snapConnectionsValue(99)).toBe(32);
    const updated = { ...makeSettings(), downloads: { ...makeSettings().downloads, defaultConnections: 32, maxConnections: 32 } };
    mockInvoke.mockResolvedValue(updated);
    const p1 = patchSettingsDebounced({ downloads: { defaultConnections: 12, maxConnections: 12 } }, 20);
    const p2 = patchSettingsDebounced({ downloads: { defaultConnections: 32, maxConnections: 32 } }, 20);
    expect(useApp.getState().settings?.downloads.defaultConnections).toBe(32);
    await Promise.all([p1, p2]);
    expect(mockInvoke).toHaveBeenCalledTimes(1);
  });

  it("#8: Theme=System and Motion=System follow OS media preferences accurately", () => {
    expect(resolveTheme("system", true)).toBe("dark");
    expect(resolveTheme("system", false)).toBe("light");
    expect(resolveMotion("system", true)).toBe("reduced");
    expect(resolveMotion("system", false)).toBe("full");
  });

  it("#4 & #5: APK install auto-resumes EVEN while permission sheet is open; truly-missing file shows clean toast with Download again action", async () => {
    const apk = makeItem({ status: "completed" });
    useApp.setState({ items: { [apk.id]: apk } });

    // Simulate user still on the "One-tap APK install" permission sheet when returning from Android Settings!
    useMobileUi.getState().setPendingInstall(apk.id, apk.fileName);
    useMobileUi.getState().openSheet({ kind: "permissionPrompt", permission: "installPackages", itemId: apk.id });
    mockInvoke.mockImplementation((cmd: string) => {
      if (cmd === "mobile_get_permission_states") return Promise.resolve({ sdkInt: 34, notifications: true, storage: true, installPackages: true });
      if (cmd === "open_item") return Promise.resolve(undefined);
      return Promise.resolve(null);
    });
    const resumed = await resumePendingApkInstall();
    expect(resumed).toBe(true);
    expect(useMobileUi.getState().sheet).toBeNull();
    expect(mockInvoke).toHaveBeenCalledWith("open_item", apk.id);
    expect(useMobileUi.getState().pendingInstallItemId).toBeNull();

    // Truly missing file -> clean toast with filename + "Download again" action button
    useUi.setState({ toasts: [] });
    mockInvoke.mockReset();
    mockInvoke.mockImplementation((cmd: string) => {
      if (cmd === "mobile_get_permission_states") return Promise.resolve({ sdkInt: 34, notifications: true, storage: true, installPackages: true });
      if (cmd === "open_item") return Promise.reject(new Error("not_found"));
      return Promise.resolve(null);
    });
    const opened = await openDownloadedFile(apk);
    expect(opened).toBe(false);
    const toasts = useUi.getState().toasts;
    expect(toasts.length).toBe(1);
    expect(toasts[0].body).toContain("v2rayNG_2.4.6.apk");
    expect(toasts[0].action?.label).toBe("Download again");
  });

  it("bugfix8: 'no_app' says no app can open the file; the generic message is only the last resort", async () => {
    const pdf = makeItem({ status: "completed", fileName: "manual.pdf", category: "documents", url: "https://example.com/manual.pdf" });
    useApp.setState({ items: { [pdf.id]: pdf } });
    const openWith = (code: string) => {
      useUi.setState({ toasts: [] });
      mockInvoke.mockReset();
      mockInvoke.mockImplementation((cmd: string) => {
        if (cmd === "mobile_get_permission_states") return Promise.resolve({ sdkInt: 34, notifications: true, storage: true, installPackages: true });
        if (cmd === "open_item") return Promise.reject(new Error(code));
        return Promise.resolve(null);
      });
      return openDownloadedFile(pdf);
    };

    await openWith("no_app");
    let toasts = useUi.getState().toasts;
    expect(toasts.length).toBe(1);
    expect(toasts[0].kind).toBe("error");
    expect(toasts[0].title).toBe("No app can open this file");

    await openWith("open_failed");
    toasts = useUi.getState().toasts;
    expect(toasts.length).toBe(1);
    expect(toasts[0].title).toBe("Could not open the file");
  });
});
