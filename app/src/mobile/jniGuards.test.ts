// Source guards for the Android-only JNI bridge (app/src-tauri/src/mobile/commands.rs, mod android_jni).
// That module is `cfg(target_os = "android")` so it cannot execute on the host; these guards pin the
// invariants that keep it from killing the VM, and the Android compile gate (cargo check) proves it builds.

import { describe, expect, it } from "vitest";

declare const process: { getBuiltinModule(id: "node:fs"): { readFileSync(path: URL, encoding: "utf8"): string } };
const read = (rel: string) => process.getBuiltinModule("node:fs").readFileSync(new URL(rel, import.meta.url), "utf8");

const src = read("../../src-tauri/src/mobile/commands.rs");
const jni = src.slice(src.indexOf("mod android_jni {"));
const withEnv = () => jni.slice(jni.indexOf("fn with_env"), jni.indexOf("fn clear_exc"));

describe("Android JNI bridge: local reference discipline", () => {
  it("with_env runs the body inside a local frame so locals are freed on return", () => {
    expect(withEnv()).toMatch(/\.with_local_frame\(\s*\d+/);
  });

  it("creates the context object inside the frame, never before it", () => {
    const body = withEnv();
    const frame = body.indexOf("with_local_frame");
    const fromRaw = body.indexOf("JObject::from_raw");
    expect(frame).toBeGreaterThan(-1);
    expect(fromRaw).toBeGreaterThan(frame);
  });

  it("caches the MainActivity class as a GlobalRef instead of reloading it per call", () => {
    expect(jni).toMatch(/OnceLock<[^>]*GlobalRef/);
    expect(jni).toMatch(/new_global_ref/);
  });

  it("every JNI entry point goes through with_env (a single attach site, inside the frame)", () => {
    const attaches = jni.match(/attach_current_thread\w*\(/g) ?? [];
    expect(attaches.length).toBe(1);
  });

  it("no bridge call site resolves the class by name on the hot path", () => {
    // Only the one-time loader may name the class; the call sites use the cached resolver.
    expect((jni.match(/load_app_class\(env, ctx, "app\.rism\.manager\.MainActivity"\)/g) ?? []).length).toBe(1);
    expect((jni.match(/main_activity_class\(env, ctx\)/g) ?? []).length).toBeGreaterThanOrEqual(9);
  });

  it("the cached resolver loads through load_app_class, never through itself (no recursion)", () => {
    const body = jni.slice(jni.indexOf("fn main_activity_class"), jni.indexOf("fn call_static_string"));
    expect(body).toContain('load_app_class(env, ctx, "app.rism.manager.MainActivity")');
    expect(body).not.toContain("main_activity_class(env, ctx)");
  });
});

describe("Foreground-service sync has a single owner", () => {
  it("the UI does not drive mobileSyncDownloadService per progress tick", () => {
    const app = read("./MobileApp.tsx");
    expect(app).not.toContain("mobileSyncDownloadService");
  });

  it("the Rust forwarder is the only sync owner and throttles it", () => {
    const mod = read("../../src-tauri/src/mobile/mod.rs");
    expect(mod).toMatch(/from_millis\(850\)/);
    expect((mod.match(/sync_download_service\(/g) ?? []).length).toBeGreaterThanOrEqual(4);
  });
});

describe("Foreground service lifecycle (bugfix7)", () => {
  const main = () => read("../../src-tauri/gen/android/app/src/main/java/app/rism/manager/MainActivity.kt");
  const svc = () => read("../../src-tauri/gen/android/app/src/main/java/app/rism/manager/RismDownloadService.kt");
  const mod = () => read("../../src-tauri/src/mobile/mod.rs");

  it("never starts the service with a bare startService", () => {
    // On Android 8+ every start is a foreground-service start. A bare startService is allowed
    // only before Android 8, where startForegroundService does not exist.
    const m = main();
    const oBranch = m.indexOf("if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {");
    const fallback = m.indexOf("} else {", oBranch);
    const bare = m.indexOf("ctx.startService(");
    expect(oBranch).toBeGreaterThan(-1);
    expect(bare).toBeGreaterThan(fallback);
    // `updateDownloadService` must not start a service at all.
    const update = m.slice(m.indexOf("fun updateDownloadService"), m.indexOf("fun notifyDownloadComplete"));
    expect(update).not.toContain("startService(");
    expect(update).toMatch(/RismDownloadService\.isForeground/);
  });

  it("stops itself when startForeground fails (no started-but-not-foreground window)", () => {
    const safe = svc().slice(svc().indexOf("fun startForegroundSafe"), svc().indexOf("fun stopForegroundSafe"));
    expect(safe).toMatch(/stopSelf\(\)/);
  });

  it("keeps the foreground service up across job transitions, but not for a user-paused download", () => {
    // Between one job ending and the next starting, the service stays (no background re-arm).
    expect((mod().match(/active_count == 0 && service_running && !core\.has_pending_work\(\)/g) ?? []).length).toBe(4);
    // The predicate is "work on its way" (a job present, or an item queued) — NOT "resumable":
    // a paused item with bytes must not pin a stale "Downloading" notification forever.
    const core = read("../../../crates/prism-core/src/manager/mod.rs");
    const body = core.slice(core.indexOf("pub fn has_pending_work"), core.indexOf("pub fn item("));
    expect(body).toMatch(/!st\.jobs\.is_empty\(\)/);
    expect(body).toMatch(/Status::Queued/);
    expect(body).not.toMatch(/resume\.is_some|downloaded > 0|Status::Paused/);
    expect(core).not.toContain("has_unfinished_items");
  });
});
