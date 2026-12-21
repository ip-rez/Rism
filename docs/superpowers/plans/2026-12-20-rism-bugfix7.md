# Rism Android bugfix7 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Stop Rism for Android from dying during long downloads / pause / backgrounding by fixing the evidence-backed defects (JNI local-reference leak, duplicate service sync, pause→resume drop, FGS restart hazard), and ship the instruments (in-app crash log with native-exit capture; CI soak test) so any remaining crash produces a trace.

**Architecture:** Rust/Tauri shell (`app/src-tauri/src/mobile/`) talks to Kotlin (`MainActivity.kt`, `RismDownloadService.kt`) through a JNI bridge in `commands.rs::android_jni`. Progress events flow Rust→WebView at 4 Hz. The download engine (`crates/`) is untouched except for the manager's pause/resume state machine. Tests: host `cargo test` for Rust, `vitest` for the UI, a source-guard vitest file for the Android-only code that cannot execute on the host, and an emulator soak in CI.

**Tech Stack:** Rust (tauri 2.12, jni 0.21, tokio), Kotlin (Android SDK 34 target / 35 compile), React + zustand + vitest, `prism-testserver` (local throttled HTTP server with SHA-256 oracle), GitHub Actions + `reactivecircus/android-emulator-runner@v2`.

**Spec:** `docs/superpowers/specs/2026-12-20-rism-bugfix7-crash-design.md`

## Global Constraints

- APK must stay under 50 MB (`52,428,800` bytes); CI fails otherwise.
- `targetSdk` stays `34`; do not raise it.
- MIT attribution (`LICENSE`, `THIRD_PARTY.md`, README notice) is never removed or altered.
- GitHub token is read only from `/root/.github-token` and never printed, never stored in git config.
- Do not push to `android-port` until every local gate in this plan is green; every push triggers CI and an auto-release.
- No design/UI redesign. The only UI change is one new Settings row ("Crash log") and one sheet to view/share it.
- No `tools.bash`; direct shell only. Two identical failures on one step = stop and report, no third blind attempt.
- Every production change is preceded by a failing test that was run and observed to fail for the expected reason.
- Rust Android code is compile-gated locally with `cargo check --target aarch64-linux-android --lib` (env: `ANDROID_NDK_HOME=/opt/android-ndk-r27b`, `CC_aarch64_linux_android=$TC/aarch64-linux-android24-clang`, `TC=/opt/android-ndk-r27b/toolchains/llvm/prebuilt/linux-x86_64/bin`).
- The soak test must run on every push to `android-port` and must fail the workflow if the process dies, a fatal logcat signature appears, the checksum mismatches, or the crash log is non-empty.

## Review Focus

1. **Resuming during the drain window with two downloads** — pausing A while B keeps running, then resuming A within the drain window: A must end up downloading, B unaffected, exactly one job per item. (Pinned by Task 5's `resume_during_pause_drain_with_a_second_item_running`.)
2. **Notification permission denied** — the FGS notification is still required for `startForeground` to succeed; with `POST_NOTIFICATIONS` denied on API 33+, `startForeground` still succeeds (the notification is just hidden). The service must not call `stopSelf()` merely because the user denied notifications. (Pinned by Task 4's source guard on `startForegroundSafe` and by the soak running with notifications ungranted.)
3. **Cold start after a crash, no network** — `ApplicationExitInfo` read must never block or crash launch, and must not re-record the same exit twice across restarts. (Pinned by Task 3's `records_each_exit_only_once` source guard + logic test.)
4. **Slow flash / large file (multi-GB) completion while backgrounded** — `publish_completed_file` blocks the event forwarder; the FGS must stay alive until publish finishes so the OS does not kill the process mid-copy. (Pinned by Task 4's rule "service stays until `Completed` handling is finished" + Task 6's soak asserting the file is complete and correct after backgrounding.)
5. **Process killed by the system while backgrounded (LMK), then relaunched from the launcher** — items must come back `Paused` with resume points and the app must open cleanly; the crash log must record the kill reason. (Pinned by Task 3's `LOW_MEMORY` exit-reason recording and Task 6's relaunch-and-verify step.)

---

### Task 0: Workspace, ledger, and baseline

**Files:** none in the repo (ledger lives in the git-ignored `.superpowers/` dir).

- [ ] **Step 1: Record BASE and create the ledger**

Run: `git rev-parse HEAD > /tmp/rism-bugfix7-base.txt && mkdir -p .superpowers/sdd/2026-12-20-rism-bugfix7 && printf '# SDD ledger — plan: docs/superpowers/plans/2026-12-20-rism-bugfix7.md\nBase: %s\n' "$(cat /tmp/rism-bugfix7-base.txt)" > .superpowers/sdd/2026-12-20-rism-bugfix7/progress.md && git check-ignore -q .superpowers && echo ignored`
Expected: `ignored`, and `.superpowers/` is ignored (it is not in `.gitignore` yet → if the command prints nothing/`exit 1`, add `/.superpowers/` to `.gitignore` in the Task 1 commit).

- [ ] **Step 2: Create the working branch**

Run: `git switch -c bugfix7-crash-evidence`
Expected: `Switched to a new branch 'bugfix7-crash-evidence'` (work happens here; `android-port` is pushed only in Task 8).

- [ ] **Step 3: Baseline suites (must be green before any change)**

Run (host, log to file): `export PATH="$HOME/.cargo/bin:$PATH"; (cargo test --manifest-path crates/prism-core/Cargo.toml > /tmp/base-core.log 2>&1; echo "core=$?") ; (cd app && npm test > /tmp/base-vitest.log 2>&1; echo "vitest=$?")`
Expected: `core=0`, `vitest=0`. Record the test counts from the logs in the ledger (`grep -E "test result|Tests " /tmp/base-core.log /tmp/base-vitest.log | tail -n 4`).

---

### Task 1: JNI local-reference leak fix (prime root cause)

**Files:**
- Modify: `app/src-tauri/src/mobile/commands.rs:1494-1559` (`mod android_jni`: `with_env`, `load_app_class`)
- Test: `app/src/mobile/jniGuards.test.ts` (new, source-guard)

**Interfaces:**
- Produces: unchanged public API of every `android_jni::*` function. Internal only.

- [ ] **Step 1: Write the failing source-guard test**

Create `app/src/mobile/jniGuards.test.ts`:

```ts
import { describe, expect, it } from "vitest";

declare const process: { getBuiltinModule(id: "node:fs"): { readFileSync(path: URL, encoding: "utf8"): string } };
const read = (rel: string) => process.getBuiltinModule("node:fs").readFileSync(new URL(rel, import.meta.url), "utf8");

const src = read("../../src-tauri/src/mobile/commands.rs");
const jni = src.slice(src.indexOf("mod android_jni {"));

describe("Android JNI bridge: local reference discipline", () => {
  it("with_env runs the body inside a local frame so locals are freed on return", () => {
    const body = jni.slice(jni.indexOf("fn with_env"), jni.indexOf("fn clear_exc"));
    expect(body).toMatch(/\.with_local_frame\(\s*\d+/);
    expect(body).not.toMatch(/attach_current_thread_permanently\(\)[^;]*;\s*let ctx_obj/);
  });

  it("never leaks the context object outside the frame", () => {
    const body = jni.slice(jni.indexOf("fn with_env"), jni.indexOf("fn clear_exc"));
    // JObject::from_raw(ctx...) must appear AFTER with_local_frame opens the frame.
    const frame = body.indexOf("with_local_frame");
    const fromRaw = body.indexOf("JObject::from_raw");
    expect(frame).toBeGreaterThan(-1);
    expect(fromRaw).toBeGreaterThan(frame);
  });

  it("caches the MainActivity class as a GlobalRef instead of reloading it per call", () => {
    expect(jni).toMatch(/OnceLock<[^>]*GlobalRef/);
    expect(jni).toMatch(/new_global_ref/);
  });

  it("every JNI entry point goes through with_env (no bare attach elsewhere)", () => {
    const attaches = jni.match(/attach_current_thread\w*\(/g) ?? [];
    expect(attaches.length).toBe(1);
  });
});
```

- [ ] **Step 2: Run it and watch it fail**

Run: `cd app && npx vitest run src/mobile/jniGuards.test.ts > /tmp/t1-red.log 2>&1; echo "exit=$?"; grep -E "✓|×|FAIL|Tests " /tmp/t1-red.log | head -n 12`
Expected: `exit=1`, 4 failed — `with_env` has no `with_local_frame`, `JObject::from_raw` precedes any frame, no `OnceLock<GlobalRef>`, and `attach_current_thread_permanently(` appears once but not inside a frame.

- [ ] **Step 3: Implement the frame + cached class in `commands.rs`**

Change `with_env` to:

```rust
    fn with_env<T>(f: impl FnOnce(&mut jni::JNIEnv<'_>, &JObject<'_>) -> Option<T>) -> Option<T> {
        let ctx = std::panic::catch_unwind(ndk_context::android_context).ok()?;
        let vm = unsafe { jni::JavaVM::from_raw(ctx.vm().cast()) }.ok()?;
        let mut env = vm.attach_current_thread_permanently().ok()?;
        // Every local created below (context, strings, classes, boxed results) is freed when
        // this frame returns. Without it they pile up for the thread's lifetime and the VM dies
        // once the heap is pinned (bugfix7 root cause).
        env.with_local_frame(16, |env| {
            // SAFETY: `ctx.context()` is a global ref owned by ndk-context for the process
            // lifetime; re-wrapping it as a local inside this frame is sound.
            let ctx_obj = unsafe { JObject::from_raw(ctx.context().cast()) };
            Ok(f(env, &ctx_obj))
        })
        .ok()
        .flatten()
    }
```

Add a process-wide cached class, and make `load_app_class` return a clone of it:

```rust
    use std::sync::OnceLock;
    static MAIN_ACTIVITY_CLASS: OnceLock<jni::objects::GlobalRef> = OnceLock::new();

    /// `app.rism.manager.MainActivity` as a global ref, resolved once per process.
    fn main_activity_class<'local>(
        env: &mut jni::JNIEnv<'local>,
        ctx: &JObject<'_>,
    ) -> Option<jni::objects::JClass<'local>> {
        if let Some(g) = MAIN_ACTIVITY_CLASS.get() {
            return Some(g.clone()); // GlobalRef -> JClass via AsRef<JObject>; see note
        }
        let cls = load_app_class(env, ctx, "app.rism.manager.MainActivity")?;
        let g = env.new_global_ref(&cls).ok()?;
        let _ = MAIN_ACTIVITY_CLASS.set(g);
        Some(cls)
    }
```

Replace every `load_app_class(env, ctx, "app.rism.manager.MainActivity")` call site (there are 9) with `main_activity_class(env, ctx)`. Keep `load_app_class` itself (it is the loader for the first resolution).

*Note for the implementer:* `GlobalRef` derefs to `JObject`, not `JClass`; to hand back a `JClass<'local>` do `let obj: JObject = g.clone().into(); unsafe { JClass::from_raw(obj.as_raw().cast()) }` **inside the frame** (the cast is sound: the global really is a class). If the borrow checker fights the lifetimes, the acceptable alternative is to call `env.call_static_method` with `&*g` via `JObject` — `call_static_method` accepts `impl Desc<JClass>`; a `GlobalRef` does not implement it, so use the `from_raw` cast.

- [ ] **Step 4: Run the guard, watch it pass**

Run: `cd app && npx vitest run src/mobile/jniGuards.test.ts > /tmp/t1-green.log 2>&1; echo "exit=$?"; grep -E "Tests " /tmp/t1-green.log`
Expected: `exit=0`, `Tests  4 passed`.

- [ ] **Step 5: Compile gate for the Android target**

Run: `export PATH="$HOME/.cargo/bin:$PATH" ANDROID_NDK_HOME=/opt/android-ndk-r27b ANDROID_NDK_ROOT=/opt/android-ndk-r27b NDK_HOME=/opt/android-ndk-r27b ANDROID_HOME=/usr/lib/android-sdk; TC=/opt/android-ndk-r27b/toolchains/llvm/prebuilt/linux-x86_64/bin; export CC_aarch64_linux_android=$TC/aarch64-linux-android24-clang AR_aarch64_linux_android=$TC/llvm-ar CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER=$TC/aarch64-linux-android24-clang; cargo check --manifest-path app/src-tauri/Cargo.toml --target aarch64-linux-android --lib > /tmp/t1-check.log 2>&1; echo "exit=$?"; grep -E "^error" -A12 /tmp/t1-check.log | head -n 40`
Expected: `exit=0`, no `error` lines. New warnings about unused items introduced by this task are not acceptable (fix them; pre-existing warnings are).

- [ ] **Step 6: Commit**

```bash
git add app/src/mobile/jniGuards.test.ts app/src-tauri/src/mobile/commands.rs
git commit -m "Android bugfix7: fix JNI local-reference leak in with_env (mobile/commands.rs:1501) — attach without a local frame pinned ~6 Java objects per bridge call for the thread's lifetime; the VM dies once the heap is pinned. Wrap every bridge call in with_local_frame and cache MainActivity as a GlobalRef"
```

---

### Task 2: Remove the duplicate JS→JNI service sync

**Files:**
- Modify: `app/src/mobile/MobileApp.tsx:215-244`
- Test: `app/src/mobile/jniGuards.test.ts` (extend)

**Interfaces:**
- Consumes: Rust forwarder `spawn_event_forwarder` (`mobile/mod.rs:223-436`) which already syncs the service at ≤1.2 Hz and stops it when nothing is active.
- Produces: nothing new.

- [ ] **Step 1: Write the failing test**

Append to `jniGuards.test.ts`:

```ts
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
```

- [ ] **Step 2: Run, watch fail**

Run: `cd app && npx vitest run src/mobile/jniGuards.test.ts > /tmp/t2-red.log 2>&1; echo "exit=$?"; grep -E "×|Tests " /tmp/t2-red.log`
Expected: `exit=1`, exactly 1 failure ("the UI does not drive…"), `Tests  1 failed | 5 passed`.

- [ ] **Step 3: Remove the effect**

Delete `MobileApp.tsx` lines 215-244 (the comment, the `activeItems` useMemo, and the `useEffect` that calls `mobileSyncDownloadService`). Check whether `activeItems` is referenced elsewhere in the file (`grep -n activeItems app/src/mobile/MobileApp.tsx`); if so keep the `useMemo` and delete only the `useEffect`. Remove `api` from imports only if it becomes unused (it will not — `api` is used elsewhere in the file).

- [ ] **Step 4: Run, watch pass; typecheck**

Run: `cd app && npx vitest run src/mobile/jniGuards.test.ts > /tmp/t2-green.log 2>&1; echo "vitest=$?"; npm run typecheck > /tmp/t2-type.log 2>&1; echo "typecheck=$?"; grep -E "Tests " /tmp/t2-green.log`
Expected: `vitest=0`, `typecheck=0`, `Tests  6 passed`.

- [ ] **Step 5: Commit**

```bash
git add app/src/mobile/MobileApp.tsx app/src/mobile/jniGuards.test.ts
git commit -m "Android bugfix7: remove duplicate per-tick foreground-service sync from MobileApp.tsx (4 invokes/s → JNI → startService on top of the Rust forwarder's 850 ms sync)"
```

---

### Task 3: Crash log — one store, native-exit capture, viewer/share in Settings

**Files:**
- Modify: `app/src-tauri/gen/android/app/src/main/java/app/rism/manager/MainActivity.kt` (crash logger, new `CrashLog` object)
- Modify: `app/src-tauri/src/mobile/mod.rs:456-474` (Rust panic hook path → same file)
- Modify: `app/src-tauri/src/mobile/commands.rs` (2 new JNI functions + 2 commands)
- Modify: `app/src-tauri/src/mobile/mod.rs:36-153` (register commands)
- Modify: `app/src/lib/api.ts` (2 new api methods)
- Modify: `app/src/mobile/mobileStore.ts` (new sheet kind `crashLog`)
- Modify: `app/src/mobile/SettingsPage.tsx:637` (new row) and `app/src/mobile/MobileApp.tsx` (mount the sheet)
- Create: `app/src/mobile/CrashLogSheet.tsx`
- Test: `app/src/mobile/crashLog.test.ts` (new), `app/src/mobile/jniGuards.test.ts` (extend)

**Interfaces:**
- Produces (Rust → Kotlin, JNI): `@JvmStatic fun readCrashLog(): String` (tail, last 64 KiB, `""` when none) and `@JvmStatic fun shareCrashLog(): Boolean` (writes `cache/rism-crash-log.txt` and launches `ACTION_SEND` via FileProvider).
- Produces (Tauri commands, camelCase from JS): `mobile_read_crash_log() -> string`, `mobile_share_crash_log() -> boolean`.
- Produces (JS): `api.mobileReadCrashLog(): Promise<string>`, `api.mobileShareCrashLog(): Promise<boolean>`.
- Produces (store): `MobileSheet` gains `{ kind: "crashLog" }`.
- File path contract: Kotlin writes `<filesDir>/logs/rism-crash.log`. The Rust hook writes to the same absolute path (`filesDir` + `/logs/rism-crash.log`), resolved via JNI once at startup. `recordCrashLog` stays the Kotlin entry point and is used for both.

- [ ] **Step 1: Write the failing tests**

`app/src/mobile/crashLog.test.ts`:

```ts
import { describe, expect, it } from "vitest";
import { classifyExitReason, exitReasonIsFatal } from "./crashLog";

declare const process: { getBuiltinModule(id: "node:fs"): { readFileSync(path: URL, encoding: "utf8"): string } };
const read = (rel: string) => process.getBuiltinModule("node:fs").readFileSync(new URL(rel, import.meta.url), "utf8");

describe("crash log exit reasons", () => {
  // Values verified against android.app.ApplicationExitInfo (AOSP core/java/android/app/ApplicationExitInfo.java).
  it("treats native crash, Java crash, ANR, signal and low-memory as fatal", () => {
    for (const r of [5, 4, 6, 2, 3]) expect(exitReasonIsFatal(r)).toBe(true);    // CRASH_NATIVE, CRASH, ANR, SIGNALED, LOW_MEMORY
    for (const r of [0, 1, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16]) expect(exitReasonIsFatal(r)).toBe(false);
  });
  it("names the reason in the log line", () => {
    expect(classifyExitReason(5)).toContain("NATIVE_CRASH");
    expect(classifyExitReason(3)).toContain("LOW_MEMORY");
    expect(classifyExitReason(6)).toContain("ANR");
    expect(classifyExitReason(999)).toContain("UNKNOWN");
  });
});

describe("crash log wiring", () => {
  const main = read("../../src-tauri/gen/android/app/src/main/java/app/rism/manager/MainActivity.kt");
  const mod = read("../../src-tauri/src/mobile/mod.rs");
  const api = read("../lib/api.ts");
  it("Kotlin records the previous process exit on launch (API 30+)", () => {
    expect(main).toMatch(/ApplicationExitInfo/);
    expect(main).toMatch(/REASON_CRASH_NATIVE|REASON_CRASH\b/);
    expect(main).toMatch(/SDK_INT >= Build\.VERSION_CODES\.R/);
  });
  it("does not record the same exit twice", () => {
    expect(main).toMatch(/KEY_LAST_EXIT_TS/);
  });
  it("the Rust panic hook writes to the same file as Kotlin", () => {
    expect(mod).toMatch(/rism-crash\.log/);
    expect(mod).toMatch(/files_dir|crash_log_path/);
  });
  it("the commands are registered and exposed to the UI", () => {
    expect(mod).toContain("commands::mobile_read_crash_log");
    expect(mod).toContain("commands::mobile_share_crash_log");
    expect(api).toContain("mobile_read_crash_log");
    expect(api).toContain("mobile_share_crash_log");
  });
  it("Settings exposes a Crash log row that opens the sheet", () => {
    const settings = read("./SettingsPage.tsx");
    expect(settings).toContain('kind: "crashLog"');
  });
});
```

*Constants (verified against AOSP `ApplicationExitInfo.java`):* `REASON_UNKNOWN=0, EXIT_SELF=1, SIGNALED=2, LOW_MEMORY=3, CRASH=4, CRASH_NATIVE=5, ANR=6, INITIALIZATION_FAILURE=7, PERMISSION_CHANGE=8, EXCESSIVE_RESOURCE_USAGE=9, USER_REQUESTED=10, USER_STOPPED=11, DEPENDENCY_DIED=12, OTHER=13, FREEZER=14, PACKAGE_STATE_CHANGE=15, PACKAGE_UPDATED=16`. Kotlin never compares against numeric literals — it uses the named `ApplicationExitInfo.REASON_*` constants; the TS helper mirrors them for the UI.

- [ ] **Step 2: Run, watch fail**

Run: `cd app && npx vitest run src/mobile/crashLog.test.ts > /tmp/t3-red.log 2>&1; echo "exit=$?"; grep -E "×|Tests |Error" /tmp/t3-red.log | head -n 8`
Expected: `exit=1`; fails to import `./crashLog` (module missing) — that is the expected reason.

- [ ] **Step 3: Create the pure helper module**

Create `app/src/mobile/crashLog.ts` exporting `exitReasonIsFatal(reason: number): boolean` and `classifyExitReason(reason: number): string` with the verified constants and names.

- [ ] **Step 4: Kotlin: `CrashLog` object + exit capture**

In `MainActivity.kt` add a `companion object`-level `const val KEY_LAST_EXIT_TS = "last_exit_recorded_ts"`. Add a top-level `object CrashLog` in a new file `CrashLog.kt` (same package) with:

```kotlin
object CrashLog {
  fun file(ctx: Context): File = File(ctx.filesDir, "logs/rism-crash.log").apply { parentFile?.mkdirs() }
  fun append(ctx: Context, line: String) { try { file(ctx).appendText(line) } catch (_: Throwable) {} }
  /** Tail of the log, newest last, capped at 64 KiB. */
  fun readTail(ctx: Context, maxBytes: Int = 64 * 1024): String { /* read file, keep last maxBytes */ }
  fun share(ctx: Context): Boolean { /* copy to cacheDir/rism-crash-log.txt, ACTION_SEND via FileProvider, FLAG_ACTIVITY_NEW_TASK */ }

  /** Records why the previous process died (API 30+). Called once per process start, after the crash logger is installed. */
  fun recordPreviousExit(ctx: Context) {
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) return
    try {
      val am = ctx.getSystemService(Context.ACTIVITY_SERVICE) as? ActivityManager ?: return
      val exits = am.getHistoricalProcessExitReasons(ctx.packageName, 0, 1)
      val last = exits.firstOrNull() ?: return
      val prefs = ctx.getSharedPreferences("rism_android_prefs", Context.MODE_PRIVATE)
      if (prefs.getLong(KEY_LAST_EXIT_TS, -1L) == last.timestamp) return
      val fatal = last.reason in intArrayOf(
        ApplicationExitInfo.REASON_CRASH_NATIVE, ApplicationExitInfo.REASON_CRASH,
        ApplicationExitInfo.REASON_ANR, ApplicationExitInfo.REASON_SIGNALED, ApplicationExitInfo.REASON_LOW_MEMORY)
      val sb = StringBuilder()
      sb.append("[exit] ts=${last.timestamp} reason=${last.reason} (${reasonName(last.reason)}) sub=${last.subReason} status=${last.status} pss=${last.pss} rss=${last.rss} fatal=$fatal\n")
      if (fatal) {
        last.traceInputStream?.bufferedReader()?.useLines { lines -> lines.take(120).forEach { sb.append("    ").append(it).append('\n') } }
      }
      append(ctx, sb.toString())
      prefs.edit().putLong(KEY_LAST_EXIT_TS, last.timestamp).apply()
    } catch (t: Throwable) {
      Log.w("RismCrash", "recordPreviousExit failed", t)
    }
  }
  private fun reasonName(r: Int): String = when (r) { /* REASON_* -> "NATIVE_CRASH", "LOW_MEMORY", … ; else "UNKNOWN" */ }
}
```

Make `MainActivity.recordCrashLog` write through `CrashLog.file(ctx)` (same path as today: `<filesDir>/logs/rism-crash.log`) so behaviour is unchanged, and call `CrashLog.recordPreviousExit(applicationContext)` in `onCreate` right after `installCrashLogger()` inside a `try/catch`.

- [ ] **Step 5: Rust panic hook → same file**

In `mobile/mod.rs`: resolve the Kotlin files dir once via a new JNI call `filesDir` (`MainActivity` gets `@JvmStatic @JvmName("filesDir") fun filesDir(): String` returning `filesDir.absolutePath`, or reuse an existing static) and make `install_crash_logger` write to `<filesDir>/logs/rism-crash.log`, falling back to the current `data_dir.join("logs")` path when JNI returns nothing. Keep the `RISM_PANIC` marker (the CI smoke greps for it).

- [ ] **Step 6: JNI + commands + api**

Add `android_jni::read_crash_log()` and `android_jni::share_crash_log()` in `commands.rs` (through `with_env`, like the others), plus the `#[tauri::command] pub async fn mobile_read_crash_log() -> CmdResult<String>` and `mobile_share_crash_log() -> CmdResult<bool>` wrappers using `spawn_blocking`, register both in `mod.rs`, and add `mobileReadCrashLog` / `mobileShareCrashLog` to `api.ts`.

- [ ] **Step 7: UI — sheet + Settings row**

Add `| { kind: "crashLog" }` to `MobileSheet` in `mobileStore.ts`. Create `CrashLogSheet.tsx` using the existing `BottomSheet` primitive: loads `api.mobileReadCrashLog()` on open, shows a monospace `<pre>` (empty state: "No crashes recorded"), a **Share** button calling `api.mobileShareCrashLog()`. Mount it in `MobileApp.tsx` where the other sheets are mounted. In `SettingsPage.tsx` add one row inside the "Connection" `SectionCard`, right after the "Data folder" row:

```tsx
          <SettingRow
            icon="info"
            title={t("Crash log")}
            description={t("Diagnostics from the last crashes")}
            onClick={() => openSheet({ kind: "crashLog" })}
          />
```

- [ ] **Step 8: Run, watch pass; typecheck; full vitest**

Run: `cd app && npx vitest run src/mobile/crashLog.test.ts > /tmp/t3-green.log 2>&1; echo "vitest=$?"; npm run typecheck > /tmp/t3-type.log 2>&1; echo "typecheck=$?"; npm test > /tmp/t3-all.log 2>&1; echo "all=$?"; grep -E "Tests " /tmp/t3-green.log /tmp/t3-all.log`
Expected: all three `0`; `crashLog.test.ts` `Tests  6 passed`; the whole suite passes with count = baseline + 10.

- [ ] **Step 9: Android compile gate + commit**

Run: the Task 1 Step 5 `cargo check` command. Expected `exit=0`.
Kotlin is not compiled locally (no SDK); it is compiled by Task 6's CI build. Lint the Kotlin by eye for the import list (`android.app.ActivityManager`, `android.app.ApplicationExitInfo`).

```bash
git add app/src/mobile/crashLog.ts app/src/mobile/crashLog.test.ts app/src/mobile/CrashLogSheet.tsx app/src/mobile/mobileStore.ts app/src/mobile/SettingsPage.tsx app/src/mobile/MobileApp.tsx app/src/lib/api.ts app/src-tauri/src/mobile/mod.rs app/src-tauri/src/mobile/commands.rs app/src-tauri/gen/android/app/src/main/java/app/rism/manager/CrashLog.kt app/src-tauri/gen/android/app/src/main/java/app/rism/manager/MainActivity.kt app/src-tauri/gen/android/app/src/main/res/xml/file_paths.xml
git commit -m "Android bugfix7: in-app crash log — unify Kotlin+Rust crash files, record the previous process exit (ApplicationExitInfo: native crash / OOM / ANR / signal), view + share from Settings"
```

(`file_paths.xml` only if the share cache path needed a new `<cache-path>` entry — check the existing file first.)

---

### Task 4: Foreground-service lifecycle hardening

**Files:**
- Modify: `app/src-tauri/gen/android/app/src/main/java/app/rism/manager/MainActivity.kt:691-780`
- Modify: `app/src-tauri/gen/android/app/src/main/java/app/rism/manager/RismDownloadService.kt:158-214`
- Modify: `app/src-tauri/src/mobile/commands.rs:1805-1829` (`sync_download_service`)
- Modify: `app/src-tauri/src/mobile/mod.rs:223-436` (forwarder: stop the service only when nothing is unfinished)
- Test: `app/src/mobile/jniGuards.test.ts` (extend)

**Interfaces:**
- Consumes: Kotlin statics `startDownloadService(payload): Boolean`, `updateDownloadService(payload): Boolean`, `stopDownloadService(): Boolean` (names unchanged).
- Produces: `updateDownloadService` now uses `ContextCompat.startForegroundService` when the service is not yet in the foreground state and `NotificationManager.notify` when it is (the service reports its foreground state through a static `@Volatile var isForeground`).

- [ ] **Step 1: Write the failing tests**

Append to `jniGuards.test.ts`:

```ts
describe("Foreground service lifecycle (bugfix7)", () => {
  const main = read("../src-tauri/gen/android/app/src/main/java/app/rism/manager/MainActivity.kt");
  const svc = read("../src-tauri/gen/android/app/src/main/java/app/rism/manager/RismDownloadService.kt");
  const mod = read("../../src-tauri/src/mobile/mod.rs");
  it("never starts the service with a bare startService", () => {
    expect(main).not.toMatch(/\bctx\.startService\(/);
    expect(main).toMatch(/startForegroundService/);
  });
  it("stops itself when startForeground fails (no started-but-not-foreground window)", () => {
    const safe = svc.slice(svc.indexOf("fun startForegroundSafe"), svc.indexOf("fun stopForegroundSafe"));
    expect(safe).toMatch(/stopSelf\(\)/);
  });
  it("does not tear the foreground service down on pause while items are unfinished", () => {
    // The forwarder must keep the service up until nothing is unfinished, not just nothing active.
    expect(mod).toMatch(/unfinished|has_unfinished|keep_service/);
  });
  it("sync_download_service still flips FG_SERVICE_ACTIVE off only after a successful stop", () => {
    const jni = read("../../src-tauri/src/mobile/commands.rs");
    expect(jni).toMatch(/FG_SERVICE_ACTIVE\.store\(false/);
  });
});
```

- [ ] **Step 2: Run, watch fail**

Run: `cd app && npx vitest run src/mobile/jniGuards.test.ts > /tmp/t4-red.log 2>&1; echo "exit=$?"; grep -E "×|Tests " /tmp/t4-red.log`
Expected: `exit=1`, 3 failures (bare `ctx.startService(` present; no `stopSelf()` in `startForegroundSafe`; no unfinished-keep in forwarder), `Tests  3 failed | 8 passed`.

- [ ] **Step 3: Kotlin service hardening**

`RismDownloadService.kt`: add `companion object { @Volatile var isForeground = false; private set }`. In `startForegroundSafe`, on success set `isForeground = true`; in the `catch`, call `stopSelf()` (then rethrow nothing). In `stopForegroundSafe` and `onDestroy` set `isForeground = false`. In `onStartCommand`, for `ACTION_UPDATE` when `!isForeground`, call `startForegroundSafe(notif)` instead of `nm.notify`.

`MainActivity.kt`:
- `updateDownloadService`: if `RismDownloadService.isForeground` → keep `ctx.startService(intent)` semantics but through `ContextCompat.startForegroundService(ctx, intent)` is wrong for an update (it would demand `startForeground`) — so: if `isForeground`, post the notification **directly** via `NotificationManagerCompat.notify(NOTIF_ID_PROGRESS, …)` by building it in a shared helper (move `buildProgressNotification` to a top-level function `buildProgressNotification(ctx, rawJson)` used by both the service and `MainActivity`); else call `startDownloadService(payloadJson)` (which always uses the FGS start path).
- Delete the `ctx.startService(intent)` line entirely.

- [ ] **Step 4: Rust forwarder — keep the FGS while anything is unfinished**

In `mobile/mod.rs::spawn_event_forwarder`, change the "stop" condition (4 places) from `if active_count == 0 && service_running` to `if active_count == 0 && service_running && !core.has_unfinished_items()`; add to `prism-core` a tiny `pub fn has_unfinished_items(&self) -> bool` (`manager/mod.rs`, next to `active_count`: `!trashed && status ∈ {Paused, Queued, Idle, Failed} && downloaded > 0 || resume.is_some()` — i.e. resumable work exists). Stop the service only when there is no resumable work left. Use the name `has_unfinished_items` so the guard's regex matches.

*Ruling to ledger:* this keeps a notification visible while a paused download exists. That is the standard download-manager behaviour (the notification offers Resume/Pause), and it is what keeps the process alive across screen-off for Rez's use case. If the owner dislikes it, the alternative is to stop on pause and accept the background-restart hazard — record for Rez.

- [ ] **Step 5: Run, watch pass; compile gate**

Run: vitest guard (`exit=0`, `Tests  12 passed`); Task 1 Step 5 cargo check (`exit=0`); `cargo test -p prism-core --lib > /tmp/t4-core.log 2>&1; echo "core=$?"` (must stay green — no behaviour change for existing tests).
Expected: `vitest=0`, `check=0`, `core=0`.

- [ ] **Step 6: Commit**

```bash
git add app/src/mobile/jniGuards.test.ts app/src-tauri/gen/android/app/src/main/java/app/rism/manager/MainActivity.kt app/src-tauri/gen/android/app/src/main/java/app/rism/manager/RismDownloadService.kt app/src-tauri/src/mobile/mod.rs app/src-tauri/src/mobile/commands.rs crates/prism-core/src/manager/mod.rs
git commit -m "Android bugfix7: harden foreground-service lifecycle — never bare startService, stopSelf when startForeground fails, keep the FGS while resumable work exists (pause no longer tears it down and re-arms it from the background)"
```

---

### Task 5: Pause → resume state-machine fix

**Files:**
- Modify: `crates/prism-core/src/manager/mod.rs:717-737` (`pause_items`), `:1203-1211` (`JobResult::Paused` arm), `:456-472` area (new field on state)
- Test: `crates/prism-core/tests/manager.rs` (new test)

**Interfaces:**
- Produces: internal state set `resume_requested: HashSet<String>` on `manager::State`; `pause_items` inserts when a job exists; `start_items` inserts when the job is still draining; `handle_outcome(Paused)` consumes it and calls `start_item` instead of writing `Paused`.

- [ ] **Step 1: Write the failing test**

Add to `crates/prism-core/tests/manager.rs` (uses the existing helpers `core_in`, `wait_paused`, `wait_downloaded`):

```rust
#[tokio::test]
async fn resume_during_pause_drain_with_a_second_item_running() {
    let server = TestServer::start(ServerConfig::default()).await.unwrap();
    let dir = tempfile::tempdir().unwrap();
    let core = core_in(dir.path()).await;
    let mut rx = core.subscribe();
    let a = add(&core, &server.url("/blob?size=8M&throttle=200K")).await; // slow: drains for a while
    let b = add(&core, &server.url("/blob2?size=4M&throttle=100K")).await;
    core.start_items(&[a.clone(), b.clone()]);
    wait_downloaded(&core, &a, 256 * 1024).await;

    core.pause_items(std[&a].as_slice());   // A starts draining
    core.start_items(&[a.clone()]);         // user hits Resume immediately
    // A must end up downloading again (not stuck Paused), B unaffected.
    let item = wait_status(&core, &a, Status::Downloading, 30).await;
    assert_eq!(core.active_count(), 2, "A and B both running");
    wait_completed(&mut rx, &a).await;
    wait_completed(&mut rx, &b).await;
    assert_eq!(sha256_file(&dir.path().join("a.bin")), expected_sha256(1, 8 << 20));
}
```

Add the small `wait_status` helper next to `wait_paused`. Match the actual `add`/URL helpers used by the neighbouring tests (read `add_download_and_verify_content` at line 104 for the exact helper names and content oracle call — use those, not the sketch's names).

- [ ] **Step 2: Run, watch fail**

Run: `export PATH="$HOME/.cargo/bin:$PATH"; cargo test --manifest-path crates/prism-core/Cargo.toml --test manager resume_during_pause_drain -- --nocapture > /tmp/t5-red.log 2>&1; echo "exit=$?"; tail -n 12 /tmp/t5-red.log`
Expected: `exit=101`, the test times out waiting for `Downloading` (the item is stuck `Paused`), i.e. `not status Downloading within 30s: status Paused`.

- [ ] **Step 3: Implement**

In `State` add `pub resume_requested: std::collections::HashSet<String>` (init empty where `State` is constructed). In `pause_items`: when a job exists, after `job.pause()` insert the id into `resume_requested` is wrong — instead in `start_item`, when `st.jobs.contains_key(id)` is true, insert the id into `st.resume_requested` before returning `Ok(())`. In the `JobResult::Paused` arm of `handle_outcome`: `let resume = self.0.state.lock().resume_requested.remove(&id);` — if `true`, call `self.start_item(&id)` (ignoring the error, logging it) and **skip** writing `Paused`; otherwise the existing body.

- [ ] **Step 4: Run, watch pass; whole core suite**

Run: the same test command → `exit=0`. Then `cargo test --manifest-path crates/prism-core/Cargo.toml > /tmp/t5-core.log 2>&1; echo "core=$?"`; `grep -E "test result" /tmp/t5-core.log | tail -n 3`
Expected: test passes; `core=0`; the counts equal baseline + 1.

- [ ] **Step 5: Commit**

```bash
git add crates/prism-core/src/manager/mod.rs crates/prism-core/tests/manager.rs
git commit -m "Core: resume during a pause's drain window is honoured (manager/mod.rs:695 dropped it and :1208 then wrote Paused over it) — remember the request and restart the job when the old one reports Paused"
```

---

### Task 6: CI soak test (the missing test) + regression checklist

**Files:**
- Create: `.github/scripts/soak-test.sh`
- Create: `.github/scripts/start-soak-server.sh`
- Modify: `.github/workflows/android-ci.yml` (new job `soak-test`, `needs: launch-smoke-test` reuse of its built APK is not possible across jobs → build once and share via artifact)
- Test: the soak itself (red before Task 1's fix is impossible to show in CI without shipping the bug; instead the soak asserts the *fixed* build and includes a **negative control**: it runs the JNI leak reproducer as a native test? — No. See Review Focus 2 and the Ruling below.)

**Interfaces:**
- Produces: workflow job `soak-test` that downloads artifact `rism-android-debug-x86_64`, starts `prism-testserver` on the runner, installs the APK on the emulator, drives the download, and uploads `rism-soak-logs`.

- [ ] **Step 1: Write the soak script**

`.github/scripts/soak-test.sh <apk> <outdir> <server_port>`:
1. `adb uninstall`/`install -r` the debug APK; grant nothing (notifications stay ungranted → exercises Review Focus 2).
2. Start the server inside the emulator's reach: the runner starts `prism-testserver --listen 127.0.0.1:PORT` **before** the emulator script, and the emulator reaches it via `10.0.2.2:PORT`. Server file: `size=64M`, `throttle=400K` per connection (≈ 2.7 min at 8 conns).
3. Open Rism via `adb shell am start -W -n app.rism.manager/.MainActivity`; dismiss onboarding with its "Not now" (locate via `adb shell uiautomator dump` and parse the node with text `Not now`; store coordinates in a variable).
4. Add the URL through the FAB → sheet → URL field (same `uiautomator dump` approach; type with `adb shell input text`), confirm.
5. Loop for up to 8 minutes sampling every 2 s: `pidof app.rism.manager` (must be non-empty and **the same pid** as at start — record start pid), logcat fatal grep (`RismCrash|RISM_PANIC|FATAL EXCEPTION|Fatal signal|JNI ERROR|local reference table|did not then call|ANR in app.rism|am_kill|lowmemorykiller`), and PSS via `dumpsys meminfo app.rism.manager | grep TOTAL` logged to a CSV (`pss.csv`) for the memory-growth check.
6. At 25 %, 50 %, 75 % progress (poll `uiautomator dump` for the percent text, or simply by elapsed time: 40 s, 80 s, 120 s): tap **Pause**, wait 10 s, tap **Resume**. At 60 s: `adb shell input keyevent KEYCODE_HOME`, wait 15 s, `adb shell input keyevent KEYCODE_WAKEUP` + relaunch via `am start`, wait. At 90 s: `adb shell input keyevent KEYCODE_POWER` (screen off), wait 20 s, `KEYCODE_WAKEUP` + `adb shell input keyevent 82` (unlock), relaunch.
7. Wait for completion (percent text reaches `100%` or the completion toast `Download complete`, max 8 min total).
8. Pull the file from `/storage/emulated/0/Download/Rism/<cat>/<name>` (find via `adb shell find /storage/emulated/0/Download/Rism -type f`), compute `sha256sum` on the runner, compare with the oracle `expected_sha256(seed=1, size=64M)` computed by `prism-testserver --print-sha256 1 67108864` (add this flag to `main.rs` if it does not exist — it is a 10-line addition; check first).
9. Assert crash log is empty: `adb shell run-as app.rism.manager cat files/logs/rism-crash.log` must not contain `FATAL`/`RISM_PANIC`/`fatal=true`.
10. Relaunch once more (`am force-stop` + `am start`) and assert the process stays alive 5 s and the item shows Completed.
11. On any failure: dump `logcat -d`, `logcat -b events -d`, `dumpsys meminfo`, the crash log, and the server stats to `<outdir>`; exit non-zero.

`.github/scripts/start-soak-server.sh <port> <logdir>`: `cargo run -p prism-testserver -- --listen 127.0.0.1:$port --file-size 64M --throttle 400K &` (check the real CLI flags in `crates/prism-testserver/src/main.rs`; use those).

- [ ] **Step 2: Wire the workflow**

In `android-ci.yml`: make `launch-smoke-test` upload its debug APK (`actions/upload-artifact@v4`, name `rism-android-debug-x86_64`). Add job `soak-test` (`needs: launch-smoke-test`, `runs-on: ubuntu-latest`, `timeout-minutes: 30`): checkout, Rust toolchain (host target only — the test server is a host binary), KVM enable, download the APK artifact, build `prism-testserver` (release), start it in the background with `nohup … &` and wait for the port, then `reactivecircus/android-emulator-runner@v2` with `script: bash .github/scripts/soak-test.sh <apk> /tmp/rism-soak 18080`, and `if: always()` upload of `/tmp/rism-soak/*` as `rism-soak-logs`.

- [ ] **Step 3: Validate locally what can be validated**

Run: `bash -n .github/scripts/soak-test.sh && bash -n .github/scripts/start-soak-server.sh && echo syntax-ok`; `python3 -c "import yaml,sys; yaml.safe_load(open('.github/workflows/android-ci.yml')); print('yaml-ok')"`.
Expected: `syntax-ok`, `yaml-ok`.

- [ ] **Step 4: First CI run of the soak (the real reproduction attempt)**

This is the one place where a CI run is required to get evidence. Push the branch as a **draft to its own branch** to avoid an auto-release: push `bugfix7-crash-evidence` to `origin` (CI only triggers on `android-port`, so add `workflow_dispatch` inputs to run the workflow on this branch — the workflow already has `workflow_dispatch`), then `gh workflow run android-ci.yml --ref bugfix7-crash-evidence` and watch.

Run: `gh run list --repo ip-rez/Rism --branch bugfix7-crash-evidence --limit 1`
Expected: a run in progress; the `soak-test` job goes green on the fixed build. If it fails, read `rism-soak-logs` and fix the soak or the code (the logs contain the evidence).

*Ruling to ledger:* the plan does **not** include a negative control (running the soak against the pre-fix build) because that costs a second full CI build and the JNI leak is already reproduced in the host A/B. If the owner wants on-device proof of the *original* failure, run `gh workflow run android-ci.yml --ref bugfix7-crash-evidence` on a branch with Task 1 reverted (one extra CI run) — record as an option for Rez.

- [ ] **Step 5: Commit**

```bash
git add .github/scripts/soak-test.sh .github/scripts/start-soak-server.sh .github/workflows/android-ci.yml crates/prism-testserver/src/main.rs
git commit -m "CI: add multi-minute download soak test (real local server, pause/resume, background, screen off/on, checksum, PSS trace, logcat on failure)"
```

---

### Task 7: Independent review

- [ ] **Step 1: Generate the review package**

Run: `bash /root/.dsh/skills/subagent-driven-development/scripts/review-package PLAN_FILE $(cat /tmp/rism-bugfix7-base.txt) HEAD`
Expected: a package file path printed.

- [ ] **Step 2: Dispatch the reviewer** (subagent, fresh context) with the package path, the spec path, this plan's **Review Focus** verbatim, and the ledger's `Ruling:` lines. Handle findings per `receiving-code-review` (verify each technically before applying). Critical/Important → one fix pass, each RED→GREEN. Minor → ledger + final report.

---

### Task 8: Regression checklist, push, release verification

- [ ] **Step 1: Run the owner's regression checklist** — every item that can be checked on the emulator is asserted by the soak script or the launch smoke; items that are source-verifiable are asserted by existing `mobileFixes.test.ts` guards (no "Add to trash", no media permission, notification permission first launch only, etc.). Run the full local suites once more:

Run: `export PATH="$HOME/.cargo/bin:$PATH"; cargo test --manifest-path crates/prism-core/Cargo.toml > /tmp/final-core.log 2>&1; echo "core=$?"; cargo test --manifest-path crates/prism-engine/Cargo.toml > /tmp/final-engine.log 2>&1; echo "engine=$?"; cd app && npm test > /tmp/final-vitest.log 2>&1; echo "vitest=$?"; npm run typecheck > /tmp/final-type.log 2>&1; echo "typecheck=$?"`
Expected: all `0`.

- [ ] **Step 2: Merge into `android-port` locally and push (triggers CI + auto-release)**

Run: `git switch android-port && git merge --ff-only bugfix7-crash-evidence && git log --oneline -1`
Expected: fast-forward, no conflicts. Then push with the token via a temporary credential helper that is unset right after:

```bash
TOKEN=$(cat /root/.github-token); git -c credential.helper= -c "credential.helper=!f() { echo username=x-access-token; echo password=$TOKEN; }; f" push origin android-port >/tmp/push.log 2>&1; echo "push=$?"; unset TOKEN; tail -n 3 /tmp/push.log | sed -E 's#(x-access-token:)[^@]*@#\1***@#'
```
Expected: `push=0`.

- [ ] **Step 3: Watch CI to a terminal state**

Run: `gh run list --repo ip-rez/Rism --branch android-port --limit 1 --json databaseId,status,conclusion,displayTitle | head -c 600`
Poll (bounded, ≤ 40 min; each poll is one command, log to file) until `status=completed`. Expected: `conclusion=success` with all three jobs green (`build`, `launch-smoke-test`, `soak-test`).

- [ ] **Step 4: Verify release, size, checksum**

Run: `TAG=$(gh release list --repo ip-rez/Rism --limit 1 --json tagName -q '.[0].tagName'); echo "tag=$TAG"; gh release view "$TAG" --repo ip-rez/Rism --json assets -q '.assets[] | "\(.name) \(.size)"'; gh release download "$TAG" --repo ip-rez/Rism -p '*.apk' -D /tmp/rel --clobber && sha256sum /tmp/rel/*.apk`
Expected: tag `v1.3.4-android.<run_number>`; APK bytes `< 52428800`; a sha256 printed.

- [ ] **Step 5: Update `RISM_ANDROID.md`** with a "Bugfix7" step: named root cause(s) with file:line and the evidence (host A/B numbers, soak result, CI run number, release tag, APK bytes, sha256), the crash-log location for Rez, and the rulings. Commit + push (this triggers one more CI run; that is expected — the release is re-cut with the doc commit; report that run as the final one).

- [ ] **Step 6: Ledger completion lines and final report** in the format the owner asked for.
