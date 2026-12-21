import { describe, expect, it } from "vitest";
import { progressOf } from "../lib/present";
import { humanizeError } from "../lib/ui";
import type { DownloadItem, Progress } from "../lib/types";

declare const process: { getBuiltinModule(id: "node:fs"): { readFileSync(path: URL, encoding: "utf8"): string } };
const read = (rel: string) => process.getBuiltinModule("node:fs").readFileSync(new URL(rel, import.meta.url), "utf8");

const SOURCES = import.meta.glob(
  [
    "./AddUrlSheet.tsx",
    "./BottomSheet.tsx",
    "./DownloadCard.tsx",
    "./DownloadsPage.tsx",
    "./FolderSheet.tsx",
    "./ItemDetailsSheet.tsx",
    "./MobileApp.tsx",
    "./PermissionOnboarding.tsx",
    "./SettingsPage.tsx",
    "./SwipeableCard.tsx",
    "./openFile.ts",
    "../lib/win.ts",
  ],
  { query: "?raw", import: "default", eager: true },
) as Record<string, string>;
const src = (name: string) => SOURCES[`./${name}`] ?? SOURCES[`../lib/${name}`] ?? "";

const baseItem = (overrides: Partial<DownloadItem> = {}): DownloadItem => ({
  id: "item-1",
  kind: "http",
  url: "https://example.com/app.apk",
  fileName: "app.apk",
  saveDir: "/storage/emulated/0/Download/Rism/APK",
  size: 10_000,
  downloaded: 2_500,
  status: "downloading",
  category: "apk",
  description: "",
  addedAt: 1_700_000_000_000,
  connections: 32,
  speedLimit: 0,
  trashed: false,
  position: 0,
  mirrors: [],
  ...overrides,
});

describe("Rism Android bugfix4 + crash/perm regression guards", () => {
  it("switches progress bar from indeterminate to determinate once size is known", () => {
    const item = baseItem({ size: null, downloaded: 0 });
    const connecting: Progress = { id: item.id, status: "connecting", downloaded: 0, size: null, speed: 0, connections: 0 };
    expect(progressOf(item, connecting).fraction).toBeNull();
    const active = { ...item, size: 10_000, downloaded: 2_500 };
    const dl: Progress = { id: item.id, status: "downloading", downloaded: 2_500, size: 10_000, speed: 1_000, etaSecs: 8, connections: 16 };
    expect(progressOf(active, dl).fraction).toBeCloseTo(0.25);
  });

  it("uses GPU translate3d indeterminate bar with zero backdrop-filter/blur jank and no mode=wait black flash", () => {
    const css = read("./mobile.css");
    expect(css).toContain("@keyframes m-indeterminate");
    expect(css).toMatch(/m-indeterminate[^{]*\{[^}]*translate3d\(-110%, 0, 0\)/);
    expect(css).not.toContain(".m-bar__fill::after");
    const stripped = css.replace(/\/\*[\s\S]*?\*\//g, "");
    expect(stripped).not.toContain("backdrop-filter");
    expect(stripped).not.toMatch(/filter:\s*blur\(/);
    expect(stripped).not.toMatch(/filter:\s*drop-shadow\(/);
    expect(src("MobileApp.tsx")).not.toContain('mode="wait"');
    expect(src("PermissionOnboarding.tsx")).not.toContain('mode="wait"');
  });

  it("#13 & #14: crash-safe Android foreground service (IMMUTABLE PendingIntent), direct completion notify, stopService, and crash hooks", () => {
    const kt = read("../../src-tauri/gen/android/app/src/main/java/app/rism/manager/MainActivity.kt");
    expect(kt).toContain("PendingIntent.FLAG_IMMUTABLE");
    expect(kt).toContain("PendingIntent.getForegroundService");
    expect(kt).toContain("postCompletionNotification(ctx, payloadJson)");
    expect(kt).toContain("ctx.stopService(Intent(ctx, RismDownloadService::class.java))");
    expect(kt).toContain("installCrashLogger()");
    // bugfix7: the file lives in CrashLog.kt (one store for Kotlin, the Rust hook and the
    // previous-exit record); MainActivity still routes its crash log through it.
    const crashLogKt = read("../../src-tauri/gen/android/app/src/main/java/app/rism/manager/CrashLog.kt");
    expect(crashLogKt).toContain("rism-crash.log");
    expect(kt).toContain("CrashLog.record(");
    const modRs = read("../../src-tauri/src/mobile/mod.rs");
    expect(modRs).toContain("install_crash_logger");
    expect(modRs).toContain("fg_service_lock");
    expect(modRs).toContain("RISM_PANIC");
  });

  it("#1: declares ZERO media/legacy-all-files permissions in AndroidManifest and NEVER asks photos/videos in MainActivity", () => {
    const manifest = read("../../src-tauri/gen/android/app/src/main/AndroidManifest.xml");
    expect(manifest).toContain("android.permission.POST_NOTIFICATIONS");
    expect(manifest).toContain("android.permission.FOREGROUND_SERVICE");
    expect(manifest).toContain("android.permission.FOREGROUND_SERVICE_DATA_SYNC");
    expect(manifest).toContain("android.permission.REQUEST_INSTALL_PACKAGES");
    expect(manifest).not.toContain("READ_MEDIA_IMAGES");
    expect(manifest).not.toContain("READ_MEDIA_VIDEO");
    expect(manifest).not.toContain("READ_MEDIA_AUDIO");
    expect(manifest).not.toContain("MANAGE_EXTERNAL_STORAGE");
    expect(manifest).toContain('android:foregroundServiceType="dataSync"');
    expect(manifest).toContain('android:windowSoftInputMode="adjustResize"');
    const kt = read("../../src-tauri/gen/android/app/src/main/java/app/rism/manager/MainActivity.kt");
    expect(kt).not.toContain("READ_MEDIA_IMAGES");
    expect(kt).not.toContain("READ_MEDIA_VIDEO");
    expect(kt).not.toContain("READ_MEDIA_AUDIO");
    expect(kt).toContain("takePersistableUriPermission");
  });

  it("#5 & #6: opens APKs directly via ACTION_VIEW + APK MIME + FileProvider (no chooser), opens folders via DocumentsUI/SAF", () => {
    const cmds = read("../../src-tauri/src/mobile/commands.rs");
    expect(cmds).not.toContain("app.opener().open_path");
    expect(cmds).toContain("android_jni::open_file");
    expect(cmds).toContain("android_jni::open_folder");
    expect(cmds).toContain("android_jni::pick_download_folder");
    const kt = read("../../src-tauri/gen/android/app/src/main/java/app/rism/manager/MainActivity.kt");
    // bugfix8: ACTION_INSTALL_PACKAGE is deprecated and, on Android 16 / HyperOS 3, resolveActivity()
    // answers it with the system resolver; pinning to that threw ActivityNotFoundException.
    expect(kt).not.toContain("Intent.ACTION_INSTALL_PACKAGE");
    expect(kt).not.toMatch(/setPackage\(resolved\w*\.activityInfo\.packageName\)/);
    const build = kt.slice(kt.indexOf("fun buildInstallIntent("), kt.indexOf("fun narrowToHandler("));
    expect(build).toContain("Intent(Intent.ACTION_VIEW)");
    expect(build).toContain('setDataAndType(uri, "application/vnd.android.package-archive")');
    expect(build).toContain("Intent.FLAG_GRANT_READ_URI_PERMISSION");
    const openFolderBody = kt.slice(kt.indexOf("fun openFolder("), kt.indexOf("private fun buildDocumentsUiUri("));
    expect(openFolderBody).not.toContain("FileProvider.getUriForFile");
    expect(openFolderBody).toContain("vnd.android.document/directory");
    expect(kt).toContain("ActivityResultContracts.OpenDocumentTree()");
    expect(kt).not.toContain("getExternalFilesDir(null)");
    const sanitized = humanizeError(
      "Cannot construct instance of app.tauri.opener.OpenArgs (no String-argument constructor)",
      "Could not open the file",
    );
    expect(sanitized).toBe("Could not open the file");
  });

  it("#7 & #8: unifies on /storage/emulated/0/Download/Rism, 1-32 connections slider+presets, clean 32-conn Details table, deduped Settings", () => {
    const kt = read("../../src-tauri/gen/android/app/src/main/java/app/rism/manager/MainActivity.kt");
    expect(kt).toContain("Environment.DIRECTORY_DOWNLOADS");
    expect(kt).toContain("MediaStore.Downloads.RELATIVE_PATH");
    expect(kt).toContain("package app.rism.manager");
    const settings = src("SettingsPage.tsx");
    expect(settings).toContain("const MAX_CONNS = 32");
    expect(settings).toContain("const CONN_PRESETS = [4, 8, 16, 32]");
    expect(settings).toContain('type="range"');
    expect(settings).toContain("patchSettingsDebounced");
    // Download folder appears only ONCE in Settings (deduped!)
    expect(settings.match(/title=\{t\("Download folder"\)\}/g)?.length).toBe(1);
    // Clean mobile connections table (all 32 rows, not desktop .lane)
    const details = src("ItemDetailsSheet.tsx");
    expect(details).toContain("MobileConnectionsList");
    expect(details).toContain("m-conn-table");
    expect(details).not.toContain("ConnectionLanes");
    // Portaled BottomSheet prevents ghosting
    expect(src("BottomSheet.tsx")).toContain("createPortal");
  });

  it("#3 & #11: compact cards with swipe-only slabs (none at rest), NO Trash anywhere, branded logo cold-start splash", () => {
    const swipe = src("SwipeableCard.tsx");
    expect(swipe).toContain("revealed ? (");
    const app = src("MobileApp.tsx");
    expect(app).toContain("Download complete: {name}");
    expect(app).toContain("m-boot-splash");
    expect(app).not.toContain("openTrash");
    expect(app).not.toContain("emptyTrash");
    const splashBg = read("../../src-tauri/gen/android/app/src/main/res/drawable/splash_background.xml");
    expect(splashBg).toContain('android:drawable="@drawable/splash_logo"');
    expect(splashBg).not.toContain("<bitmap");
    expect(splashBg).not.toContain("@mipmap/ic_launcher");
    const kt = read("../../src-tauri/gen/android/app/src/main/java/app/rism/manager/MainActivity.kt");
    expect(kt).toContain("TAG_CRASH = \"RismCrash\"");
    expect(kt.indexOf("installCrashLogger()")).toBeLessThan(kt.indexOf("super.onCreate(savedInstanceState)"));
    const card = src("DownloadCard.tsx");
    expect(card).toContain("CompletionCheck");
  });

  it("#12: warns on duplicate URLs with Open/Download again and offers Overwrite/Rename conflict choice", () => {
    const addUrl = src("AddUrlSheet.tsx");
    expect(addUrl).toContain("m-dup-card");
    expect(addUrl).toContain("Already in your downloads");
    expect(addUrl).toContain("syncAddedItemToStore");
    expect(addUrl).toContain('t("Overwrite")');
    expect(addUrl).toContain('t("Rename")');
    expect(src("win.ts")).toMatch(/export async function readClipboardText[\s\S]*if \(inTauri\)[\s\S]*clipboard_read/);
  });
});
