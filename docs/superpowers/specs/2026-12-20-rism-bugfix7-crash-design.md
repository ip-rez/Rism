# Rism Android bugfix7 — download/pause crash: evidence-first debug design

**Owner:** Rez. **Builder:** lead. **Date:** 2026-12-20. **Branch:** `android-port` (run 62, `af1fe0e`).

## Intent and why

On a POCO X6 Pro (Android 16 / HyperOS 3) Rism dies after a few minutes of downloading, on pause, or when backgrounded. No trace exists. The owner's core complaint is that every fix breaks something else, so regression discipline is part of acceptance, not optional. This round buys **evidence** first (in-app crash log, CI soak), then fixes only what the evidence names.

## Investigation result (Phase 1, hypotheses checked 6/6)

| # | Hypothesis | Verdict | Key evidence |
|---|---|---|---|
| 1 | FGS lifecycle | Real defect (system kill, not a Kotlin crash) | `MainActivity.kt:740` `updateDownloadService` uses `ctx.startService()`; pause → `stopService()` (`:774`); resume re-arms the FGS from a possibly background app (`:707-718`); `RismDownloadService.kt:211` swallows `startForeground` failure, leaving a started-but-never-foreground service → uncatchable "did not then call Service.startForeground()". |
| 2 | Pause/resume race | No Rust panic. PROVEN state bug. | `manager/mod.rs:695-697` drops a resume while the old job drains; `:1208-1210` then writes `Paused` over the user's resume. Pause is cooperative (`segmented/worker.rs:352-411`). |
| 3 | Progress flood | Not supported as a flood. Real duplicate. | 4 Hz batched (`manager/mod.rs:1018,1084`). But `MobileApp.tsx:221-244` fires `mobileSyncDownloadService` on every tick (4/s) on top of the Rust forwarder's 850 ms sync (`mobile/mod.rs:249-281`). |
| 4 | Notification/PendingIntent | Not supported | Every call wrapped in `catch(Throwable)`; immutable PIs, fixed request codes. |
| 5 | DB/WAL | Not supported | Single connection, `busy_timeout=5000` (`db.rs:83-88`), 2 s batched writes, all DB errors swallowed. |
| 6 | Buffers → OOM | Not supported as stated | Engine memory hard-capped at 32 MiB on Android (`manager/jobs.rs:374-379`). |
| **A** | **JNI local-reference leak (new)** | **PROVEN by code + dependency source; REPRODUCED on host JVM** | `mobile/commands.rs:1501-1507` `with_env` attaches and never pushes/pops a local frame; 16 entry points, zero frame management in the repo. Each call pins ~6 Java objects for the thread's lifetime. Controlled A/B (only variable = `Push/PopLocalFrame`): unframed → +413 MB Java heap in 2 s, exit 134 (SIGSEGV in `jni_GetStringUTFChars`); framed → flat heap, 31 M iterations, exit 0. |

**Why A is the prime candidate:** it is the only finding that explains all three symptoms (minutes in, pause, background) *and* the absence of any Java/Rust trace — it is a VM death, not an exception. It is **not yet** named *the* root cause of Rez's crash until the soak reproduces it on-device; the plan treats on-device reproduction as a required step.

## Goals

1. The next phone crash yields a stack trace or a native-death signature, viewable and shareable from Settings.
2. CI proves a multi-minute download with pause/resume/background/screen cycles stays alive with a correct checksum.
3. The JNI leak, the duplicate service sync, the pause→resume drop, and the pause→FGS-restart hazard are fixed, each behind a failing test that was watched to fail.
4. Full regression checklist passes; APK stays < 50 MB; MIT attribution untouched; auto-release on green.

## Non-goals

- No redesign, no new features beyond the crash-log viewer.
- No raising `targetSdk` (34 → 35/36 changes FGS rules; out of scope and risky).
- No changing the engine's download algorithm.

## Anti-goals (failure even if CI is green)

- A "fix" for a hypothesis the evidence did not support.
- Any regression in the owner's checklist (launch, swipe cards, permissions, installer, slider, folder, duplicate warning, clipboard, onboarding).
- Shipping without the soak test running in CI.

## Constraints

- Local machine: no KVM, no emulator, 1.9 GB RAM. Rust host tests run locally; Android compile is gated by `cargo check --target aarch64-linux-android` (NDK at `/opt/android-ndk-r27b`); anything needing a device runs in CI only.
- Release APK has `usesCleartextTraffic=false`; the soak uses the **debug** APK (cleartext allowed) against the local test server, as the existing launch smoke does.
- CI runner: `ubuntu-latest`, emulator via `reactivecircus/android-emulator-runner@v2` (API 34 x86_64).
- APK < 50 MB (52,428,800 bytes). Token read from `/root/.github-token`, never printed.
- `RISM_ANDROID.md` is the project log (the brief's `ANDROID_PORT.md` was renamed in Step 9).

## Approaches considered

**Approach 1 — fix the prime candidate only, rely on the owner's next phone test.** Cheapest. Rejected: it repeats the pattern the owner complained about (guess-and-ship), and leaves no instrument if the guess is wrong.

**Approach 2 — instrument only (crash log + soak), no fixes this round.** Purest evidence-first. Rejected: the JNI leak is reproduced in a controlled A/B; shipping a known VM-killing defect when the fix is a 3-line frame discipline is not defensible, and the owner asked for a fix.

**Approach 3 — instrument first, then fix every evidence-backed defect, each behind a test, verified by a soak that must fail-before/pass-after.** Chosen. Order matters: the crash log and soak come first so the soak can demonstrate the failure on-device (turning "reproduced on host JVM" into "reproduced on Android"), then each fix lands with the soak as its gate.

## Decisions (builder's calls unless marked owner)

- **D1 JNI fix shape:** wrap every `with_env` body in `env.with_local_frame(capacity, …)` (the jni crate's idiomatic frame API) rather than manual `delete_local_ref` per object — fewer places to get wrong, and it also covers error paths. Cache the `MainActivity` `JClass` as a `GlobalRef` once per process to stop re-doing `getClassLoader`/`loadClass` per call. *(Surgical: the 16 call sites keep their bodies; only `with_env` and `load_app_class` change.)*
- **D2 Remove the JS-side service sync** (`MobileApp.tsx:215-244`) entirely; the Rust forwarder is the single source of truth. Regression-discipline note: the JS sync also sends `active:false` when nothing is active — the Rust forwarder already does that on Completed/Failed/ItemUpdated/ItemsRemoved, so behaviour is preserved.
- **D3 Pause→resume:** `pause_items` marks the item `Paused` immediately and records that a resume was requested while the old job drains; `handle_outcome(Paused)` must not overwrite a newer resume. Implementation confined to `manager/mod.rs`.
- **D4 FGS:** stop tearing the service down on pause. Keep the FGS alive while the app has any unfinished (paused/failed/queued) item and a session is "armed"; and route *every* service start through `startForegroundService` (never bare `startService`) so the service always reaches `startForeground`. If `startForeground` throws, call `stopSelf()` so the system never sees a started-but-not-foreground service.
- **D5 Crash log:** one file, `<filesDir>/logs/rism-crash.log`, written by the Kotlin handler, the Rust panic hook, **and** a native-death watcher: on next launch, read `ApplicationExitInfo` (API 30+) for the previous exit — if `REASON_CRASH_NATIVE` / `REASON_CRASH` / `REASON_ANR` / `REASON_LOW_MEMORY` / `REASON_SIGNALED`, record the reason, sub-reason, and the tombstone/trace `InputStream` head. This is the piece that makes a JNI/VM death visible, since nothing in-process can catch it.
- **D6 Soak test:** debug APK + local `prism-testserver` on the emulator host loopback, throttled to run minutes, driven through the real UI with `adb shell input` taps. Assertions: process alive at every sample, zero fatal signatures, final SHA-256 equals the server oracle, crash log empty.
- **D7 The `activeItems` JS sync is also the only thing that keeps the notification's percent fresh when the Rust forwarder throttles to 850 ms.** Verified not user-visible (850 ms refresh is well within perceptual limits), so removing it changes nothing the owner can see.

## What is left to the builder

Exact tap coordinates / UI-automation strategy for the soak (UIAutomator dump vs fixed coordinates), the `ApplicationExitInfo` trace extraction details, and CI time budgets.
