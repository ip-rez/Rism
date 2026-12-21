// Crash-log logic + wiring guards (bugfix7).
//
// Two in-process loggers (Kotlin uncaught-exception handler, Rust panic hook) cannot see a VM or
// native death — a JNI local-reference overflow, an OOM kill, a native SIGSEGV leave no Java
// exception and no Rust panic. The only witness is the system: ApplicationExitInfo. These tests
// pin the exit-reason classification (values verified against AOSP
// core/java/android/app/ApplicationExitInfo.java) and the wiring that records it on next launch.

import { describe, expect, it } from "vitest";
import { classifyExitReason, exitReasonIsFatal } from "./crashLog";

declare const process: { getBuiltinModule(id: "node:fs"): { readFileSync(path: URL, encoding: "utf8"): string } };
const read = (rel: string) => process.getBuiltinModule("node:fs").readFileSync(new URL(rel, import.meta.url), "utf8");

describe("crash log exit reasons", () => {
  it("treats native crash, Java crash, ANR, signal and low-memory as fatal", () => {
    for (const r of [5, 4, 6, 2, 3]) expect(exitReasonIsFatal(r)).toBe(true); // CRASH_NATIVE, CRASH, ANR, SIGNALED, LOW_MEMORY
  });

  it("does not treat ordinary exits as crashes", () => {
    for (const r of [0, 1, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16]) expect(exitReasonIsFatal(r)).toBe(false);
  });

  it("names the reason in the log line", () => {
    expect(classifyExitReason(5)).toContain("CRASH_NATIVE");
    expect(classifyExitReason(3)).toContain("LOW_MEMORY");
    expect(classifyExitReason(6)).toContain("ANR");
    expect(classifyExitReason(4)).toContain("CRASH");
    expect(classifyExitReason(999)).toContain("UNKNOWN");
  });
});

describe("crash log wiring", () => {
  // Read lazily so one missing file fails its own test instead of the whole suite.
  const main = () => read("../../src-tauri/gen/android/app/src/main/java/app/rism/manager/MainActivity.kt");
  const crash = () => read("../../src-tauri/gen/android/app/src/main/java/app/rism/manager/CrashLog.kt");
  const mod = () => read("../../src-tauri/src/mobile/mod.rs");
  const api = () => read("../lib/api.ts");
  const settings = () => read("./SettingsPage.tsx");

  it("Kotlin records the previous process exit on launch (API 30+)", () => {
    expect(crash()).toMatch(/getHistoricalProcessExitReasons/);
    expect(crash()).toMatch(/ApplicationExitInfo\.REASON_CRASH_NATIVE/);
    expect(crash()).toMatch(/SDK_INT < Build\.VERSION_CODES\.R/);
    // Installed before anything else can throw, and the exit record is read right after.
    expect(main().indexOf("installCrashLogger()")).toBeLessThan(main().indexOf("super.onCreate("));
    expect(main()).toMatch(/CrashLog\.recordPreviousExit\(/);
  });

  it("does not record the same exit twice across restarts", () => {
    expect(crash()).toMatch(/last_exit_recorded_ts/);
    expect(crash()).toMatch(/getLong\(KEY_LAST_EXIT_TS/);
    expect(crash()).toMatch(/putLong\(KEY_LAST_EXIT_TS/);
  });

  it("never compares against numeric reason literals in Kotlin (named constants only)", () => {
    const comparisons = crash().match(/reason\s*(==|!=|in)\s*-?\d/g) ?? [];
    expect(comparisons).toEqual([]);
  });

  it("the Rust panic hook writes to the same file as Kotlin", () => {
    expect(mod()).toMatch(/rism-crash\.log/);
    // The hook must write into Kotlin's filesDir/logs (via the JNI bridge), not a separate Rust data dir.
    expect(mod()).toMatch(/android_files_dir_jni|files_dir_from_kotlin/);
    expect(read("../../src-tauri/src/mobile/commands.rs")).toMatch(/pub fn files_dir\(/);
  });

  it("the commands are registered and exposed to the UI", () => {
    expect(mod()).toContain("commands::mobile_read_crash_log");
    expect(mod()).toContain("commands::mobile_share_crash_log");
    expect(api()).toContain("mobile_read_crash_log");
    expect(api()).toContain("mobile_share_crash_log");
  });

  // `ApplicationExitInfo` has methods in AOSP that are NOT in the public android.jar (getSubReason
  // among them): using one is a compile error the builder machine cannot catch (no Android SDK).
  // Pin the allowlist to the accessors developer.android.com/reference lists, verified 2026-12-20.
  it("uses only public-SDK ApplicationExitInfo accessors", () => {
    const used = [...crash().matchAll(/\blast\.([A-Za-z]+)/g)].map((m) => m[1]);
    expect(used.length).toBeGreaterThan(0);
    const publicAccessors = new Set(["reason", "status", "pss", "rss", "timestamp", "traceInputStream", "description"]);
    expect(used.filter((a) => !publicAccessors.has(a))).toEqual([]);
    expect(crash()).toMatch(/getHistoricalProcessExitReasons\(ctx\.packageName, 0, 1\)/);
  });

  it("Settings exposes a Crash log row that opens the sheet", () => {
    expect(settings()).toContain('kind: "crashLog"');
    expect(settings()).toContain("Crash log");
  });
});
