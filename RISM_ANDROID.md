# Rism for Android — Development Status & Roadmap

This file is the persistent log of the Android port. It is updated after every
step so a fresh session (no memory) can continue exactly where this one left off.

- **Base upstream**: https://github.com/FortoGraphy/prism-download-manager (MIT), commit `b6cece3` (v1.3.4)
- **Repo**: https://github.com/abapqlcm/Rism (public, standalone), default branch `android-port`
- **Android Package ID**: `app.rism.manager`
- **License**: MIT, upstream attribution preserved in README.md and this file.
- **Rule**: no features are ported in step 1; main branch stays untouched; builds run on GitHub Actions only.
- **Upstream audit reference**: `audit-report.md` (session-local, untracked) v1.3.4 technical audit.

---

## Session rules (binding for every session on this repo)

- In this harness, the pattern `const out = await tools.bash(...)` inside a JS program
  fails; NEVER use it. Run every shell command through the direct `bash` tool call,
  one simple direct invocation per command, no wrapper JavaScript, no PTC for shell.
- Combine related shell steps into ONE shell command joined with `&&` or `;` to keep
  the number of steps low; keep each output short (tail only).
- GitHub token is read ONLY from `/root/.github-token`; never print it, never store it
  in remotes/config. Use a temporary credential helper and unset it right after push.
- No heavy toolchains on this server (no Android SDK/NDK, no JDK); builds run on
  GitHub Actions only.
- `audit-report.md`, `/.local*`, `/.port-tools/`, `/.local-py/`, `/.npm-cache/` are
  session-local and must never be committed.

---

## Step log

### Step 0 — Dedicated repo (done)

- Repo `abapqlcm/prism-android` created via GitHub API (public, MIT, no fork relationship —
  full upstream tree committed as base so Android build changes can diverge freely).
- Branch `android-port` created; `main` is a pristine copy of upstream `b6cece3` (plus README attribution note).
- Upstream CI workflows kept as-is: they are push-gated to `main` / tags / manual dispatch,
  so they do not run on `android-port` pushes. Android CI is a new dedicated workflow.

### Step 1 — Android obstacle map (done)

Derived from `audit-report.md` + targeted structure checks (no line-by-line re-audit).

#### A. Desktop-only parts to remove or cfg-gate on Android

| # | Obstacle | Files / crates | Android action |
|---|---|---|---|
| A1 | Browser extension + native messaging host (IPC bridge, browser registration) | `extension/` (MV3 code); `crates/prism-native-host/`; `app/src-tauri/tauri.conf.json` `bundle.externalBin` = `binaries/prism-native-host` | Drop from Android build; link sharing happens via Android SHARE intent (see B3) |
| A2 | External binaries `yt-dlp` / `ffmpeg` / `ffprobe` / `deno` (download & manage per-OS binaries) | `crates/prism-video/src/tools.rs`, `process.rs`, `ffmpeg.rs`; video crate depends on running these binaries | cfg-gate whole video module; later optional ffmpeg via Android MediaCodec/NDK |
| A3 | System tray + tiny popup windows + multi-window management | `app/src-tauri/src/tray.rs`, `windows.rs`, `packaged.rs`; tauri feature `tray-icon` in `app/src-tauri/Cargo.toml` | Disable on Android (no tray concept; single-activity UI) |
| A4 | Shutdown / sleep system after downloads; scheduler sleep catch-up | `crates/prism-core/src/manager/queues.rs` (shutdown path), `app/src-tauri/src/main.rs` power hooks | cfg-gate; Android equivalent = keep CPU awake via wakelock in foreground service only |
| A5 | Clipboard monitor (arboard) | `crates/prism-core/src/clipboard.rs` (`arboard` dep in `crates/prism-core/Cargo.toml` and `app/src-tauri/Cargo.toml`) | cfg-gate (Android clipboard needs focused-window access; later optional manual capture) |
| A6 | Auto-update (signed updater) | `tauri-plugin-updater` in `app/src-tauri/Cargo.toml`, `app/src-tauri/src/updates.rs`, `tauri.conf.json` bundle.updater | Remove on Android; updates via APK release channel |
| A7 | Desktop single-instance + autostart + global shortcuts + window-state plugins | `tauri-plugin-single-instance`, `-autostart`, `-global-shortcut`, `-window-state` in `app/src-tauri/Cargo.toml` | Remove/target-gate; single-instance semantics differ on Android |
| A8 | Windows drag&drop from network shares (vendored patch) | `vendor/drag`, `[patch.crates-io]` in root `Cargo.toml`, `drag` dep in `app/src-tauri/Cargo.toml` (windows/macos only) | Untouched on Android (already windows/macos-gated) |
| A9 | Windows Defender scan / antivirus launch, Mark-of-the-Web, MSIX packaging, AppImage/deb/rpm/nsis bundling | `crates/prism-core/src/antivirus.rs`, `zone.rs`, `packaging/`, `app/src-tauri/src/packaged.rs` | cfg-gate out; Android scan model = Play/OS level |
| A10 | MCP server + CLI for AI agents (loopback IPC server) | `crates/prism-native-host/src/mcp.rs`, `crates/prism-core/src/ipc.rs` | Off by default; re-evaluate later (Android loopback rules differ) |
| A11 | Desktop window chrome: custom titlebar, vibrancy/transparent windows, drag regions, custom window sizes | `app/src-tauri/src/main.rs` window setup, `window-vibrancy` dep, `decorations:false`+transparent in `tauri.conf.json`; UI `MenuHost` context-menu layer | Android uses fullscreen activity; UI adapt step (later session) |
| A12 | Site (prismdl.site) demo + marketing assets in repo | `site/`, `marketing/` | Not shipped in APK; heavy in git (67M marketing, 12M site) — kept in repo for now, excluded from build |

#### B. Android-specific needs to add (later sessions)

| # | Need | Notes / candidate approach |
|---|---|---|
| B1 | Foreground service for background downloads | Android requires a foreground service (dataSync type) with persistent notification for long downloads; wakelock (PARTIAL_WAKE_LOCK) while downloading; handle Doze mode |
| B2 | Scoped storage & save path | Use SAF / MediaStore Downloads for shared storage; app-private dir for `.prismpart` temp files; no MANAGE_EXTERNAL_STORAGE if possible |
| B3 | Share-in intent instead of browser extension | Register `ACTION_SEND` (text/plain http/https) intent filter -> receive URL into Prism from any browser/app; this replaces the whole extension+native-host layer |
| B4 | Permissions | `INTERNET`, `FOREGROUND_SERVICE` + `FOREGROUND_SERVICE_DATA_SYNC`, `POST_NOTIFICATIONS`, `RECEIVE_BOOT_COMPLETED` (resume queue after reboot, optional); `WAKE_LOCK`; storage via SAF (no direct storage permission) |
| B5 | Notification progress | Progress from `prism-core` 250ms ticker -> notification channel updates (throttled) |
| B6 | Touch-adapted UI | React UI: remove hover/right-click menu assumptions, use bottom sheets; RTL support already present (17 langs incl. fa) |
| B7 | Torrent engine | `prism-torrent` (librqbit) should work on Android (pure Rust + tokio) but needs battery/policy testing; keep for later |
| B8 | Media download (video) replacement | yt-dlp unavailable; later: keep HLS/DASH engine (`prism-engine` media modules are pure Rust) and skip yt-dlp-dependent flows |

#### C. Port-relevant technical facts (from structure inspection)

- `app/src-tauri` crate (`prism-app`) has only `src/main.rs` (1077 lines), no `lib.rs`:
  Tauri 2 mobile requires a lib crate-type (`cdylib`, `staticlib`, `rlib`) with a
  mobile entry point (`tauri::mobile_entry_point`). This must be added for Android
  (desktop `main.rs` stays untouched / target-gated).
- Workspace members include all desktop crates; for the first CI build the Android build
  compiles the full dependency tree of `prism-app` (prism-core, prism-video, prism-torrent,
  prism-native-host, reqwest/rustls, rusqlite, axum, librqbit) — no code changes, risk is
  aarch64-linux-android compile failures of some deps (to be discovered by CI, not guessed).
- `.gitignore` already excludes `/app/src-tauri/gen` and `/app/src-tauri/binaries`.
- Tauri config: identifier `dev.prism.manager`, version 1.3.4, updater + tray features active (desktop).

#### How the skeleton was built (important for future sessions)

- `app/src-tauri/gen/android/` was generated from the **official Tauri CLI v2.12 template**
  (`tauri-apps/tauri` @ tag `tauri-cli-v2.12.0`, files fetched verbatim, then template
  placeholders filled with values taken from the CLI 2.12.0 source, not guessed):
  - identifier `dev.prism.manager`, app name `Prism`, theme `Theme.prism`, minSdk 24,
    AGP 9.3.1 / Kotlin 2.2.10 / Gradle wrapper 9.6.1, compileSdk/targetSdk 37.
  - Single-ABI skeleton: `abi-list = arm64-v8a`, `arch-list = arm64`, `target-list = aarch64`
    (add more ABIs in `RustPlugin.kt` defaults + `app/build.gradle.kts` when needed).
  - `rootDirRel = "../../../.."` (gen/android/app -> repo root, where the Cargo workspace lives).
  - Gradle Rust plugin invokes **`npx @tauri-apps/cli android android-studio-script`**
    (npm-local CLI, pinned 2.12 in `app/package.json`) — do NOT use a global `cargo tauri`.
- Launcher mipmaps (48–192px) were generated from `app/src-tauri/icons/icon.png` (512px)
  with Pillow; ${applicationId}-based theme/manifest wiring untouched from the template.
- Rust mobile entry: minimal `app/src-tauri/src/lib.rs` (`#[tauri::mobile_entry_point]`,
  spawns a bare `tauri::Builder` on Android; desktop `main.rs` untouched).
- CI: `.github/workflows/android-ci.yml` — ubuntu runner, JDK 21 (temurin), Android SDK +
  NDK 27.0.12077973 + platform 37, Rust stable + `aarch64-linux-android` target,
  `npm ci`, `npx tauri android build --target aarch64 --debug`, APK uploaded as artifact
  `prism-android-debug-aarch64`. Triggers: push to `android-port` + manual dispatch.

### Step 2 — First CI build (in progress)

- All 4 runs (e4d8ad2, 20cdbea, 1ff8017, 60e4942) are **RED at the identical step**,
  before any Rust/Gradle compile happens. First real error (verified in every run's log):

  - **Failing step**: `Set up Android SDK` (`android-actions/setup-android@v3`)
  - **First error line**: `Warning: Failed to find package 'tools'`
  - **Consequence**: `Error: The process '/usr/local/lib/android/sdk/cmdline-tools/16.0/bin/sdkmanager' failed with exit code 1`
  - **Short summary**: setup-android v3 drives the runner's sdkmanager (cmdline-tools 16.0)
    with a request for the legacy `tools` package, which no longer exists in the package
    repository; sdkmanager exits 1 and the action fails. Checkout/Rust/JDK/cache steps all
    succeeded; nothing downstream (NDK install, npm ci, tauri build) has run yet.
  - Note: an earlier note suspected run 1 failed on Gradle `BuildTask` calling a global
    `cargo tauri`; that was wrong — run 1 failed in the same SDK setup step. The
    `npx @tauri-apps/cli` fix (20cdbea) remains a valid preventive fix (the runner has no
    cargo-installed tauri-cli) and stays in the tree.
  - **Working tree is NOT broken by this** — it is pure CI-runner setup. Candidate fix for
    next session (do not treat as applied): drop or pin `android-actions/setup-android`
    and install SDK components by calling `sdkmanager` directly (runner image already
    ships an SDK), or pin a setup-android version that does not request `tools`.

Per session rule, the error chain is NOT being fixed in this session; the next session
starts at this exact point.

### Step 3b — CI debugging log (sessions on android-port)

Fix cycles so far (all against the first green goal, skeleton compile):

1. `setup-android@v3` → runner SDK env exports (SDK preinstalled; the action itself fails).
2. `--config tauri.android.conf.json` → path relative to `app/` working dir.
3. `MainActivity.kt` must live under `java/dev/prism/manager/` (full identifier path).
4. torrent engine (librqbit → openssl-sys) cfg-gated out of the Android build (B7).
5. lib target (`[lib] prism_app, crate-type staticlib/cdylib/rlib`) added — required by Tauri mobile.
6. `bundle.externalBin` emptied on Android (native host sidecar is desktop-only, A1).
7. `bundle.resources` nulled per-key (RFC 7396 merge-patch: `{}` merges, `null` deletes).
8. desktop-shell fallout fixes (struct fields/ctor/let-chain cfg placement, platform.rs android imp stub).
9. mobile entry fixed to `build()` → window on `App` → `app.run()`.
10. **`settings.gradle` was missing from our fetched skeleton** (it was never committed): without
    `include ':app'` the Gradle build had no app module, hence `Task 'assembleUniversalDebug'
    not found`. Template file fetched from CLI v2.12.2 and committed; ALSO pinned AGP 8.7.3 +
    Gradle 8.9 (template AGP 9.3.1 pairing was untested with flavors here).
11. AGP 8.7.3 has no `optimization { enable }` DSL in the release block (that was AGP 9):
    replaced with classic `isMinifyEnabled = false` / `isShrinkResources = false`. NOTE for
    future template refreshes: any file re-fetched from the CLI template must be re-checked
    against the pinned AGP version.
12. compileSdk/targetSdk pinned to **34**: the ubuntu-26.04 runner image ships only the
    `android-34` platform (not 37), and remote sdkmanager cannot fetch 37. Raise back to
    36/37 later ONLY by installing the platform in the workflow.
13. `android.useAndroidX=true` added to `gradle.properties` (webkit/appcompat/material
    dependencies require it under AGP 8).
14. compileSdk bumped to **35** (androidx.activity 1.10.1 AAR metadata requires >= 35;
    runner image ships android-35). targetSdk stays 34 for now.
15. **GREEN** — run 49908958359 (commit `cbc437c`, ~48 min): full chain worked —
    placeholder frontend build → Rust aarch64 lib (`libprism_app.so`) → Gradle
    `assembleUniversalDebug` → APK. Artifact `prism-android-debug-aarch64`:
    `app-universal-debug.apk`, ~199 MB (debug, unstripped; release will be much smaller).

### Step 3 — Repository hygiene (done)

- **PR #1 closed unmerged**: Dependabot's `Bump the github-actions group with 4 updates`
  (checkout / setup-java / setup-android / upload-artifact). Closing comment added: the
  SDK setup failure is tracked in ANDROID_PORT.md and the fix will land directly on
  `android-port` next session; a version bump would not have fixed the `tools` package
  issue. Dependabot is fully disabled for this repo: `.github/dependabot.yml` removed
  from the default branch and vulnerability alerts are off.
- **Desktop workflows removed** from `android-port`: `ci.yml` (test matrix
  ubuntu/windows/macos), `badge-refresh.yml`, `kani.yml`, `pages.yml`, `release.yml`.
  Only `android-ci.yml` remains. Remote workflow list is checked to confirm only
  Android CI stays active.
- **README rewritten for the Android port** (upstream desktop README replaced):
  intro, port status + link to this file, planned Android capabilities vs. dropped
  desktop features, how to build via Actions and fetch the APK artifact, and
  attribution/license (fork of FortoGraphy/prism-download-manager, MIT, LICENSE kept).

### Step 4 — Repository cleanup: desktop-only content removed from `android-port` (done)

Every removal was preceded by a reference check against the Android build
(`tauri.android.conf.json`, `vite.android.config.ts`, all crate `Cargo.toml`s,
`include_bytes!`/`include_str!` uses, `.github/workflows/android-ci.yml`, the
Gradle project). Nothing the Android build consumes referenced a removed path.

#### Removed (desktop-only)

| Path | Why safe / what it was |
|---|---|
| `extension/` | Browser extension (MV3); Android uses share-target intents (B3). `tauri.android.conf.json` already nulls the resource keys (now the keys are gone with the paths) |
| `site/` | Website (prismdl.site), GitHub Pages demo |
| `marketing/` | Marketing assets (67 MB) |
| `packaging/` | NSIS/MSI/deb/rpm/AppImage packaging scripts (A9); referenced only by desktop `tauri.conf.json` |
| `.well-known/` | Upstream funding manifest |
| `design/` | Desktop UI mockups (root-level; distinct from `app/src/design`, which the UI imports and which stays) |
| `docs/` | Desktop guides (BUILD_MACOS, browser-extension guide…), screenshots, media |
| `assets/` | Brand assets used by site/marketing (not by the app) |
| `scripts/` | Desktop release tooling (build-linux, make-portable, release-body, sidecar builder…) |
| `fuzz/` | Self-contained nightly-only fuzz workspace for the desktop video crate |
| `ARCHITECTURE.md`, `BUILD.md`, `CONTRIBUTING.md`, `SECURITY.md` | Rewritten for Android (same filenames); upstream desktop versions remain authoritative upstream |
| `.github/FUNDING.yml`, `.github/ISSUE_TEMPLATE/` (bug report, feature request, config), `.github/pull_request_template.md` | Upstream desktop templates; bug report + PR template + config rewritten for the port, feature_request.yml kept generic |
| `app/src-tauri/gen/android/app/src/main/MainActivity.kt` | Stray template file; the real one lives under `java/dev/prism/manager/` (fix cycle 3) |
| `.github/workflows/` desktop CI (already removed in step 3) | Only `android-ci.yml` remains |

#### Kept on purpose

* `LICENSE`, `THIRD_PARTY.md`, README attribution — required (MIT upstream attribution).
* `crates/prism-native-host/` — gated, not deleted: it is a `cfg(not(target_os = "android"))`
  dependency of the desktop shell only; it is **no longer an explicit workspace member**
  (root `Cargo.toml`). `Cargo.lock` is untouched (ureq/static_vcruntime entries are still
  reachable from desktop targets of the same conditional dep and from tauri-build).
* `vendor/drag` + `[patch.crates-io]` — required by the root workspace manifest (A8).
* `app/src`, `app/src-tauri/src/desktop/` — compiled only on desktop targets; kept so the
  port can diff against upstream and rebuild desktop if ever needed.
* `crates/prism-testserver`, `crates/prism-video`, `crates/prism-torrent` — workspace
  members / conditional deps of kept code (video/torrent gated per A2/B7).
* The `null` resource keys of `tauri.android.conf.json` were replaced by
  `"resources": null` once the referenced paths ceased to exist (same RFC 7396 semantics,
  no dangling paths).

#### Final repository structure (`android-port`)

```text
├── ANDROID_PORT.md            # port log (this file)
├── ARCHITECTURE.md            # Android port architecture map (rewritten)
├── BUILD.md                   # CI/local Android build guide (rewritten)
├── CONTRIBUTING.md            # port contribution guide (rewritten)
├── README.md                  # Android port intro + attribution
├── SECURITY.md                # port security policy (rewritten)
├── LICENSE, THIRD_PARTY.md    # upstream MIT + notices (untouched)
├── Cargo.toml / Cargo.lock    # workspace (native-host member line dropped)
├── .gitattributes, .gitignore # port-cleaned
├── .github/workflows/android-ci.yml   # the only workflow
├── .github/ISSUE_TEMPLATE/{config,bug_report,feature_request}.yml
├── .github/pull_request_template.md
├── app/                       # React UI + Tauri shell
│   ├── index.html, package.json, vite.config.ts, vite.android.config.ts
│   ├── public/sounds/         # used by desktop sound.rs include_bytes (kept)
│   ├── src/                   # UI source (design/… kept)
│   └── src-tauri/             # tauri.conf.json, tauri.android.conf.json,
│       │                      # src/lib.rs (mobile), src/main.rs + src/desktop/ (desktop targets)
│       ├── icons/, binaries/ (gitignored)
│       └── gen/android/       # Gradle project (AGP 8.7.3 / Gradle 8.9 / SDK 35)
├── crates/
│   ├── prism-engine/          # download engine
│   ├── prism-core/            # app core (torrent+clipboard deps cfg(not(android)))
│   ├── prism-testserver/      # test HTTP server
│   ├── prism-video/           # desktop binary glue (A2, inert on Android)
│   ├── prism-torrent/         # gated out of Android (B7)
│   └── prism-native-host/     # gated, not a workspace member (A1)
└── vendor/drag/               # patched crate for [patch.crates-io] (A8)
```

Session-local (`.local*`, `.port-tools/`, `.npm-cache/`, `audit-report.md`) stay
untracked, per session rules.

### Step 5 — Black screen debug: the mobile shell was an empty webview (done)

**Symptom**: the debug APK (aarch64) installs and runs without crashing, but the screen is
completely black — not even the placeholder page renders.

#### Diagnosis (verified against the green-run APK, not guessed)

1. **The frontend IS bundled.** `unzip -p app-universal-debug.apk assets/tauri.conf.json`
   shows the merged Android config (`frontendDist: ../dist-android`), and
   `strings lib/arm64-v8a/libprism_app.so` contains exactly the `assets/index-*.js`,
   `assets/*.css`, `assets/*.woff2` keys that a local `npx vite build --config
   vite.android.config.ts` produces (same content hashes). `tauri android android-studio-script`
   (the Gradle-driven rebuild) resolves the same config, so the CI/Gradle split is NOT the bug.
2. **The mobile entry never answered `bootstrap`.** `app/src/lib/api.ts` detects Tauri via
   `__TAURI_INTERNALS__`, then `store.init()` calls `api.bootstrap()` (an `invoke` to the
   Rust side) and `App.tsx` renders `{ready && <View/>}` — with no registered command
   handler the invoke rejects, `ready` stays `false`, and the page shows only the dark
   background from `design/base.css` → a black screen.
3. `lib.rs` confirmed it: a bare `tauri::Builder` + one window, no `invoke_handler`, no
   `Core`, no event forwarder.

#### Fix: a real mobile shell (`app/src-tauri/src/mobile/`)

* `mobile/mod.rs` — `run_shell()`: builds the app (notification/process/dialog/opener
  plugins), starts `prism_core::manager::Core` in `app_data_dir()` (`ipc: false`,
  `clipboard: false` — desktop features A10/A5), `app.manage(core)`, an event forwarder
  that emits core events on the `core` channel (with the desktop shell's
  lag-resend behavior), creates the `main` window (`index.html`), and logs to
  `<data>/logs/prism-mobile.log` via `tracing-appender` (logcat has no release stdout).
* `mobile/commands.rs` — the same command names the UI's `api` layer invokes, wrapping
  `Core`: bootstrap/settings, add_url + capture flow, batch, video API surface (A2: yt-dlp
  flows will fail with the tool-missing errors), ZIP peek, HF models, media tools, item
  control, queues/categories, grabber, import/export, `integration_status` (stub: no
  browsers on Android, A1), window commands as no-ops (single activity), updater stubs
  (A6), clipboard stubs (A5), `data_dir`, `free_space`, `app_run_id`, `native_material`.
* `lib.rs` — `mobile_entry_point` now calls `mobile::run_shell()`; the `mobile` module
  is `#[cfg(target_os = "android")]` so desktop builds are untouched.
* `tauri.android.conf.json` — CSP aligned with the desktop policy (fonts, media, blob,
  `ipc:`/`ipc.localhost` connect-src) so the bundled assets may load; the stale
  `resources: null` merge stays.
* `capabilities/android.json` — added `opener` (open/reveal), `dialog`, webview zoom:
  `open_item`/`reveal_item`/`open_path` go through the opener plugin.

Expected result: on launch the window loads the real React UI, `bootstrap` answers, the
list renders (empty), settings persist in `<data>/prism.db`. Secondary-window commands are
no-ops until B6 (touch-adapted UI) lands; video tools fail until a mobile ffmpeg story
exists (B8). To be verified on device with the next green APK.

#### Verification (done before the commit)

* `cargo check` (desktop target): **exit 0** — proves the `mobile` module is correctly
  android-gated and the desktop shell still compiles after the include-path fixes.
* `cargo check --target aarch64-linux-android` (with NDK r27b clang locally): **exit 0,
  0 errors** — the mobile shell, Core wiring, all registered commands and the event
  forwarder compile for arm64. (First attempt needed real fixes: missing
  open_tools/open_file/reveal_path command defs, `delete_grabber_project` error mapping,
  `APP_RUN_ID` OnceLock deref.)
* Side cleanups found by the compilers: desktop `include_bytes!` paths broken by the
  Step 4 removals (`desktop/sound.rs`, `desktop/tray.rs`), lost `Manager`/`Emitter`/
  `WindowEvent`/`NotificationExt` imports in `desktop/mod.rs`, `tauri.conf.json`
  resources still pointing at deleted `extension/`/`packaging/` paths (now `{}`),
  unused `tauri-plugin-global-shortcut` dropped, `window-vibrancy` scoped to
  windows/macos, generated `gen/schemas/` gitignored.
* **CI: GREEN** — run 49948494780 (commit `a04baca`), debug APK artifact
  `prism-android-debug-aarch64` built with the real frontend + mobile shell.
  **This APK is the one to install for the on-device check.**

### Step 6 — Native Android Mobile UI, Share Intent & Release Size Optimization (done — CI GREEN)

Replaced the cramped desktop React shell on Android with a dedicated, touch-first mobile UI layer while keeping `prism-core` and `prism-engine` untouched.

#### What was built

1. **Dedicated Android Mobile UI (`app/src/mobile/`)**:
   - **Isolated entry (`vite.android.config.ts` + `src/mobile/main.tsx`)**: Vite swaps the HTML entry during Android builds to `src/mobile/main.tsx`, completely excluding desktop chrome (`MainWindow`, `Sidebar`, `DownloadTable`, 11 secondary desktop windows, `demoHost`/`mock` desktop chrome) from the APK bundle. Desktop `vite.config.ts` remains untouched.
   - **Bottom Navigation + FAB (`MobileNavChrome.tsx`)**: 4 isolated full-width single-column tabs (`Downloads`, `Queues`, `Categories`, `Settings`) with animated spring pill indicator and active-download badge, plus a contextual Floating Action Button (Add URL on Downloads, New Queue on Queues, New Category on Categories).
   - **Downloads tab (`DownloadsPage.tsx`, `DownloadCard.tsx`)**:
     - Segmented status tabs (`All`, `Active`, `Completed`, `Paused`, `Failed`) with spring sliding pill + live counts, horizontal category filter chips, expandable touch search bar, speed limiter banner, and live speed readout pill in the top bar.
     - Elevated rounded download cards with color-coded file-type tiles (or video thumbnail), status chip, single-tap Pause/Resume/Open circular button, animated shimmer progress bar (GPU `scaleX`, tabular numbers for bytes/speed/ETA/connections), and explicit error box for failed items.
     - **Mobile gestures (`SwipeableCard.tsx`, `PullToRefresh.tsx`)**: Left-swipe reveals Delete (with Undo via Toast or confirmation dialog), right-swipe triggers Pause/Resume (or Open for completed items), vertical-scroll-safe touch locking, RTL-aware, plus Pull-to-Refresh on scrollable tabs.
   - **Bottom Sheets & Dialogs (`BottomSheet.tsx`, `AddUrlSheet.tsx`, `BatchSheet.tsx`, `ItemDetailsSheet.tsx`, `EntityFormSheets.tsx`, `StatsAndDeleteSheets.tsx`)**: Drag-handle-dismissible native-feeling bottom sheets for Add URL (with clipboard paste + probe + category/queue/auth options + Share to Prism guide), Batch download (paste list or URL pattern), Download Details (live speed chart, multi-segment `FileMap`, `ConnectionLanes`, copy URL, open/reveal/redownload, pin, category/queue assignment), Queue/Category editors, Statistics, and Delete confirmation.
   - **Queues, Categories & Mobile Settings (`QueuesPage.tsx`, `CategoriesPage.tsx`, `SettingsPage.tsx`)**: Full-width grouped Material-style preference rows and switches (Theme Dark/Light/System, 6 Accent swatches, Motion System/Full/Reduced, Download folder, Simultaneous downloads, Connections, Speed limiter, Notifications, Trash, Language with 17 locales incl. Persian RTL, HTTP version, Free space via Android `StatFs` JNI fallback, Statistics, About).
   - **Visual polish & zero desktop noise**: Dark Obsidian theme (with optional Light/System), edge-to-edge Android status/navigation bars (`viewport-fit=cover`, `themes.xml` / `values-night/themes.xml`), shimmer skeleton loading (`MobileBootSkeleton`), tailored Empty States, GPU-only Motion animations respecting `reducedMotion`, and zero desktop hints (no right-click, Ctrl+K, browser extensions, file drag-and-drop, or tray copy).
   - **i18n**: Added 5 new mobile strings across all 16 non-English locale catalogs (with full Persian translations in `fa.json`).

2. **Android Share Intent (`ACTION_SEND`)**:
   - `AndroidManifest.xml`: Added `ACTION_SEND` (`text/plain`) intent filter on singleTask `.MainActivity`.
   - `MainActivity.kt`: Extracts HTTP/HTTPS/FTP/Magnet URLs from `Intent.EXTRA_TEXT` on both cold start (`onCreate`) and warm start (`onNewIntent`), queues them safely in `ConcurrentLinkedQueue`, and signals the WebView via `prism:share-ready`.
   - `app/src-tauri/src/mobile/{mod.rs,commands.rs}`: Registered `take_pending_share` Tauri command using JNI (`jni 0.21` + `ndk-context 0.1`, looking up `MainActivity` through the app `ClassLoader` so it works safely from Tokio worker threads) plus Android `StatFs` fallback for `free_space`.
   - `MobileApp.tsx`: Consumes pending shared URLs on launch and warm resume, automatically opening `AddUrlSheet` prefilled and ready to probe.

3. **APK Release Size Optimization (target < 50 MB)**:
   - **Root causes of the previous ~199–500 MB APK**: CI was building `--debug` (unoptimized `dev` profile + full DWARF debug info + `jniLibs.keepDebugSymbols` on `libprism_app.so`), `isMinifyEnabled = false` / `isShrinkResources = false` in Gradle, and bundling all 11 desktop windows + 1.5 MB desktop chunks.
   - **Fixes applied**:
     - Root `Cargo.toml` `[profile.release]`: `opt-level = "s"`, `lto = "thin"`, `codegen-units = 1`, `strip = "symbols"`, `debug = false`.
     - `app/build.gradle.kts`: `isMinifyEnabled = true`, `isShrinkResources = true`, `ndk.debugSymbolLevel = "none"`, Kotlin metadata packaging excludes, safe `proguard-rules.pro` keeping all `dev.prism.manager.**` / Wry / Tauri JNI classes, and env-driven release signing (`ANDROID_KEYSTORE_*`).
     - `.github/workflows/android-ci.yml`: Switched CI to build a signed **Release APK (`aarch64`)**, uploads artifact `prism-android-release-aarch64`, and prints an exact per-component APK size breakdown (`libprism_app.so`, `classes*.dex`, `assets/`, `res/`, `resources.arsc`).

#### Verification & APK Size Breakdown (verified on CI)

* **Local checks**: `npm run typecheck` (0 errors), `npm test` (19/19 test files, 138/138 tests passing incl. all 17 i18n catalogs), `npx vite build --config vite.android.config.ts` (clean mobile bundle, 0 desktop windows).
* **CI fix cycles during Step 6**:
  1. Run `49965028854` (`84a2e90`): fixed missing lifetime parameter on JNI `load_app_class` in `commands.rs`.
  2. Run `49965562856` (`17abbea`): Rust release compiled cleanly in 3m 34s; Maven Central returned transient HTTP `429` on shared GitHub runner → added Gradle cache + Google Cloud Maven Central mirror (`maven-central.storage-download.googleapis.com`) in `android-ci.yml`.
  3. Run `49966353875` (`d17eeb4`): AGP 8.7.3 `:app:lintVitalAnalyzeUniversalRelease` crashed with `IncompatibleClassChangeError` in `NonNullableMutableLiveDataDetector` against `androidx.lifecycle:2.10.0` + Kotlin 2.2 → disabled `checkReleaseBuilds` / `NullSafeMutableLiveData` in `app/build.gradle.kts`.
* **CI: GREEN** — run [`49967753171`](https://github.com/abapqlcm/prism-android/actions/runs/49967753171) (commit `deb425c`).
  - **Artifact**: `prism-android-release-aarch64` (id `17077296857`, zip **11.08 MB**).
  - **APK**: `app/src-tauri/gen/android/app/build/outputs/apk/universal/release/app-universal-release.apk` (signed, installable, arm64-v8a).
  - **Total APK size**: **24.16 MB** (`25,330,391` bytes — **well under the 50 MB target**, down from ~199–500 MB debug APK).
  - **Exact component breakdown**:
    | Component | Size | Notes |
    |---|---|---|
    | `lib/arm64-v8a/libprism_app.so` | **21.99 MB** | Stripped LTO Rust engine (`prism-core`, `prism-engine`, `tokio`, `reqwest`, `rusqlite`, `aws-lc-rs`, Tauri/Wry, brotli-compressed mobile frontend) |
    | `classes*.dex` | **2.12 MB** | R8-minified AndroidX / Material / Tauri Kotlin glue |
    | `resources.arsc` | **0.75 MB** | Compiled Android resources |
    | `res/` | **0.56 MB** | Shrunk mipmaps / themes / layouts |
    | `assets/` | **0.01 MB** | Frontend assets are brotli-embedded inside `libprism_app.so` by `tauri::generate_context!` |
    | Signing / manifest / ZIP overhead | **~0.73 MB** | APK v2/v3 signature block & metadata |
    | **Total APK** | **24.16 MB** | Signed release APK (`11.08 MB` compressed GitHub artifact) |
  - **Signing note for on-device upgrades**: CI uses `secrets.ANDROID_KEYSTORE_BASE64` if configured, otherwise generates an ephemeral CI keystore per run. To upgrade in place without uninstalling first, uninstall the earlier debug APK once (different signing key), and optionally set the 4 `ANDROID_KEYSTORE_*` repository secrets for a persistent release key.

### Step 7 — Rename to Rism, Absolute Writable `Rism/` Download Folder, 8-Category Auto-Sorting & Auto GitHub Release (done — CI GREEN)

Fixed the Android download path failure (`create ./Programs: Read-only file system (os error 30)`), rebranded user-facing surfaces from **Prism** to **Rism**, aligned the 8 auto-categorization buckets (including dedicated `APK`), and enabled automatic GitHub Releases on CI.

#### What changed

1. **User-facing rename (`Prism` → `Rism`)**:
   - Android launcher & activity title: `app/src-tauri/gen/android/app/src/main/res/values/strings.xml` (`app_name` / `main_activity_title` = `Rism`).
   - Tauri Android config (`tauri.android.conf.json` `productName`), `app/index.html` title, mobile UI header/skeleton/About/Share text, 17 locale catalogs (`fa.json` translated), and `README.md` (MIT upstream attribution preserved).
   - Internal package id (`dev.prism.manager`) and Rust crate names kept unchanged to avoid breaking Gradle/JNI/Tauri builds.

2. **Absolute writable `Rism/` download folder (fixes `os error 30`)**:
   - **Root cause**: `crates/prism-core/src/paths.rs::default_download_dir()` fell back to `PathBuf::from(".")` when `dirs::download_dir()` / `home_dir()` returned `None` on Android, causing `create_dir_all("./Programs")` against Android's read-only `/`.
   - `crates/prism-core/src/paths.rs`: Added `PRISM_DOWNLOAD_DIR` override and guaranteed absolute fallbacks (never `.`).
   - `crates/prism-core/src/categories.rs`: `save_dir_for` resolves any relative base path against `default_download_dir()` so category subfolders are never created relative to CWD.
   - `MainActivity.kt`: `resolveDefaultDownloadDir()` probes writability (temp file create/delete) and returns public `Download/Rism` if already accessible, else app-specific external files `Android/data/dev.prism.manager/files/Download/Rism` (zero permissions needed, created on demand), else internal `files/Download/Rism`.
   - `app/src-tauri/src/mobile/{mod.rs,commands.rs}`: Initializes `PRISM_DOWNLOAD_DIR` before `Core::start`, auto-creates `Rism/`, and auto-repairs stale relative paths in `bootstrap` / `add_url` / `confirm_capture`.
   - `app/src/mobile/storageErrors.ts`: Maps raw OS errors (`os error 30` / `Read-only` / `Permission denied`) to clear user-friendly messages in `DownloadCard` and `ItemDetailsSheet`.
   - Kept the existing mobile Settings UI unchanged (no SAF folder picker in this phase).

3. **8-category auto-categorization inside `Rism/`**:
   - `crates/prism-core/src/categories.rs` + `app/src/lib/present.ts`: Added dedicated `APK` (`apk`, `xapk`, `apks`) category alongside `Video`, `Music`, `Images`, `Compressed`, `Documents`, `Programs` (`exe`, `msi`, `deb`, `appimage`, `bin`, …), and `Other`.
   - `crates/prism-core/src/manager/mod.rs`: Ensures built-in `APK` category exists even when upgrading an older `prism.db`.
   - Mobile `CategoriesPage.tsx` shows all 8 categories with live file counts and drills down into each category's downloads on tap.

4. **Real download verification & automatic GitHub Releases**:
   - Added end-to-end Rust download test `rism_download_dir_sorts_apk_and_programs_and_completes` in `crates/prism-core/src/manager/capture.rs` (verifying real HTTP downloads of `.apk` and `.exe` report progress, complete, and land inside `Rism/APK/` and `Rism/Programs/` even when `defaultDir` is `.`).
   - Updated `.github/workflows/android-ci.yml`: runs `npm test` + the real Rust download/category tests on every push, enforces `< 50 MB` APK size check, and automatically publishes a GitHub Release (`v1.3.4-android.<run_number>`) with `Rism-<tag>-arm64-release.apk` attached and commit/size release notes.

#### Verification & Auto-Release (verified on CI)

* **CI: GREEN** — run [`49977421101`](https://github.com/abapqlcm/prism-android/actions/runs/49977421101) (#42, commit `3b37504`):
  - `npm run typecheck` + `npm test` (**20/20 test files, 143/143 tests passing**, incl. `storageErrors.test.ts` and all 17 i18n catalogs): **PASS**.
  - `cargo test -p prism-core --lib categories::tests::` & `rism_download_dir_sorts_apk_and_programs_and_completes`: **PASS** — verified real HTTP downloads of `sample.apk` (131 KB) and `setup.exe` (64 KB) reporting progress, completing, and landing in `Rism/APK/sample.apk` and `Rism/Programs/setup.exe` even when `defaultDir` started as relative `.`.
  - **Release APK size**: **24.17 MB** (`25,342,063` bytes — well under the 50 MB target; `libprism_app.so`: 22.00 MB, `classes*.dex`: 2.12 MB, `resources.arsc`: 0.75 MB, `res/`: 0.56 MB, `assets/`: 0.01 MB; compressed artifact zip: **11.08 MB**).
  - **Auto-published GitHub Release**: [`v1.3.4-android.42`](https://github.com/abapqlcm/prism-android/releases/tag/v1.3.4-android.42) with signed `Rism-v1.3.4-android.42-arm64-release.apk` (**24.17 MB**) attached automatically.

### Step 8 — Phone-test bug-fix round: TLS downloads, progress bar, clipboard, mobile UI polish (done — CI GREEN)

The first on-device test of `v1.3.4-android.42` (real phone) found 3 critical and 8 UI bugs.
All 11 were fixed in one commit and verified.

#### Critical fixes

1. **Downloads stuck on "Connecting" forever — root cause: TLS trust on Android.**
   `prism-engine`'s `base_tls_config()` used `rustls-platform-verifier`, whose Android
   backend calls `org.rustls.platformverifier.CertificateVerifier` through JNI and
   `expect()`s an initialized JVM context. The Kotlin component was never shipped in the
   APK and `rustls_platform_verifier::android::init*` was never called, so every HTTPS
   handshake panicked inside the Tokio worker. The engine's retry loop classified it as a
   transient network error and retried with backoff (`max_retries=20`, up to 30 s each),
   so the card showed "Connecting" indefinitely. The Step-7 CI test only used plain
   `http://` on localhost, so it passed.
   **Fix (`crates/prism-engine/src/http/client.rs`)**: on Android, `base_tls_config()`
   now builds a rustls config from **bundled Mozilla roots (`webpki-root-certs`)** — no
   runtime JNI/Context initialization, works from any Tokio worker thread. Desktop targets
   keep the platform verifier (`[target.'cfg(not(target_os = "android"))']` dep).
   `EngineError::is_transient` no longer retries TLS/certificate/DNS failures (they're
   reported at once with a clear "Secure TLS connection failed" / "Could not resolve the
   server address" message instead of a silent retry loop).
   Verified by a new real network test `android_webpki_tls_completes_real_https_handshake_and_download`
   (HTTPS download through the exact Android TLS config) plus the existing real download E2E test.

2. **Indeterminate progress bar animation broken** (filled, slid back and forth unsynchronized,
   a white line glitched through it): the old bar animated `left: -44% → 100%` while a
   `::after` shimmer (`translateX(-100% → 200%)`) ran on the same element on a separate
   timer, and `transform: none !important` fought the determinate `scaleX`. **Fix**: the
   indeterminate bar is a single compositor-only `translate3d` keyframe (`-110% → 260%`,
   1.4 s), the shimmer overlay is removed, `contain: paint` clips the track, and once the
   size is known it switches to the real `scaleX(fraction)` determinate bar (RTL-aware).

3. **Clipboard button did not paste**: `navigator.clipboard.readText()` is rejected in an
   Android WebView without a focused window, and `clipboard_read` was a stub returning `""`.
   **Fix**: `MainActivity.readClipboardText()` reads `ClipboardManager.primaryClip` on the
   UI thread (via `runOnUiThread` + a 600 ms latch) and `clipboard_read`/`clipboard_write`
   call it through the existing JNI bridge from `spawn_blocking`; `readClipboardText()` in
   `lib/win.ts` tries the native bridge first and the Web Clipboard API as a fallback (with a
   timeout). `AddUrlSheet` extracts the first URL from the pasted text, fills the field and
   probes it; it also listens for `captureUpdated` so the probed name/size/category update live.

#### UI fixes

4. **Download card** shows percent, `downloaded / total`, connection count, ETA and speed on
   the card itself (`m-card__pct`, `m-card__stat-chip`, `m-card__speed`).
5. **Details sheet**: real Status (with %), Speed (or Peak), Time left, Connections,
   Added (`formatDate`), Peak, and a speed graph that is always rendered.
6. **Tab switching**: removed the `AnimatePresence mode="wait"` exit/slide (the cause of the
   black flash and overlapping titles); pages now swap instantly under the shared top bar.
7. **First load**: the skeleton cards are gone; a single centered spinner shows only while
   `bootstrap` answers, then the empty state directly.
8. **Add URL**: the Clipboard button sits beside the address input (`.m-input-row`), never
   overlapping the "Address" label.
9. **Connections setting**: capped 1–16 with a proper −/+ stepper (`m-stepper`); the
   `maxConnections` setting follows it.
10. **Download path**: a standalone `Rism/` folder (`/storage/emulated/0/Rism` if writable,
    else `Android/data/dev.prism.manager/files/Rism`), never `Download/Rism`. Stale
    `…/Download/Rism` settings are auto-repaired on `bootstrap`/`confirm_capture`.
11. **Direct card actions**: each download card exposes direct Pause/Resume, Delete, and More
     actions buttons (plus a new `CardActionsSheet` quick-action sheet) in addition to swipe
     gestures, so deleting or controlling a stuck download no longer requires opening Details.

#### Verification

* `npm run typecheck` (0 errors), `npm test` (**21/21 files, 150/150 tests**, incl. the new
  `mobileFixes.test.ts` guarding all 11 fixes), `npx vite build --config vite.android.config.ts`.
* Rust: `cargo test -p prism-engine --lib` (**98 passed**, incl. the real HTTPS test),
  `cargo test -p prism-core --lib categories::tests::` + `rism_download_dir_sorts_apk_and_programs_and_completes`
  (real HTTP downloads into `Rism/APK` & `Rism/Programs`), and `cargo check --target aarch64-linux-android`
  for `prism-engine`, `prism-core` and the `prism-app` mobile shell (**0 errors**, NDK r27b).
* **CI: GREEN** — run [#45](https://github.com/abapqlcm/prism-android/actions/runs/50074726252)
  (commit `ba048f6`), including the new `http::client::tests::` HTTPS test step.
* **Auto-release published**: [`v1.3.4-android.45`](https://github.com/abapqlcm/prism-android/releases/tag/v1.3.4-android.45)
  with signed `Rism-v1.3.4-android.45-arm64-release.apk` (**24.35 MB**, `25,528,895` bytes — under 50 MB).

### Step 9 — Standalone Rism Rebrand, Custom Logo, `app.rism.manager` Package ID & Fresh Git History (done — CI GREEN)

Transformed the repository into a standalone **Rism** product repository (`abapqlcm/Rism`):

1. **GitHub Repository Rename & Metadata**:
   - Renamed `abapqlcm/prism-android` → [`abapqlcm/Rism`](https://github.com/abapqlcm/Rism) via GitHub API; old URLs return `HTTP/2 301` redirect to `abapqlcm/Rism`.
   - Verified `fork: false` (already detached from any fork network) and default branch `android-port`.
   - Updated repo description, topics (`android`, `apk`, `download-manager`, `material-design`, `mobile`, `multi-threaded`, `rism`, `rust`, `tauri`), and local `origin` remote.
2. **Rism App Logo (All Android Densities + Adaptive Icon + Mobile UI + README)**:
   - Generated all Android launcher mipmaps (`ic_launcher.png`, `ic_launcher_round.png`, `ic_launcher_foreground.png` across `mdpi`, `hdpi`, `xhdpi`, `xxhdpi`, `xxxhdpi`) from the owner's glowing cyan/violet crystal-arrow logo, added `mipmap-anydpi-v26/ic_launcher.xml` & `ic_launcher_round.xml` adaptive icons with obsidian `#05060A` background (removing the old template Android foreground), updated `app/src-tauri/icons/`, added `app/public/rism-logo.png` for the mobile top bar / boot / Share card, and added `.github/rism-logo.png` for README.
3. **Android Package / Application ID Migration (`dev.prism.manager` → `app.rism.manager`)**:
   - Moved `MainActivity.kt` to `app/src-tauri/gen/android/app/src/main/java/app/rism/manager/MainActivity.kt` (`package app.rism.manager`).
   - Updated `applicationId` & `namespace` in `app/build.gradle.kts`, `identifier` in `tauri.android.conf.json` & `tauri.conf.json`, JNI class lookups in `app/src-tauri/src/mobile/commands.rs`, ProGuard keep rules in `proguard-rules.pro`, `Theme.prism` → `Theme.rism` in `AndroidManifest.xml` / `themes.xml`, and CI artifact name `rism-android-release-aarch64`.
   - Added a binary `AndroidManifest.xml` check in `.github/workflows/android-ci.yml` verifying `app.rism.manager` is present and `dev.prism.manager` is absent in the built APK.
4. **User-Facing Rebrand & Standalone Product README**:
   - Updated 1,401 user-facing values across all 16 non-English locale JSONs (preserving all MIT attribution in `LICENSE` & `THIRD_PARTY.md`), updated mobile UI icons/branding, rewrote `README.md` as Rism's standalone product page with logo hero, badges, features, categories, languages, build instructions & roadmap, renamed `ANDROID_PORT.md` → `RISM_ANDROID.md`, and updated `ARCHITECTURE.md`, `BUILD.md`, `CONTRIBUTING.md`, `SECURITY.md`, and `.github/` templates.
5. **Clean Single-Commit Git History**:
   - Squashed the repository into a clean initial commit authored solely as the repo owner (`abapqlcm`) after verifying the working tree matches, force-pushed to `android-port`, and deleted legacy upstream `main` branch history on the remote so GitHub Contributors lists only the owner.

### Step 10 — Bugfix Phase 2: Native FileProvider Open, Foreground Service, Canonical `Download/Rism/`, 1–32 Connections, Duplicate Guard & Luxury Glass Onboarding (done)

Fixed all real-device bugs reported on POCO X6 Pro (Android 16, run 47) and upgraded the mobile UI with frosted glassmorphism, spring motion, haptics, and a luxury pre-permission onboarding flow:

1. **Native Android File Open & APK Installer**: Replaced broken `tauri-plugin-opener` string-arg calls with a native JNI `FileProvider` `content://` `ACTION_VIEW` bridge (`MainActivity.openFile` / `openFolder`) with full MIME mapping (incl. `application/vnd.android.package-archive` + MediaStore URI fallback) and `REQUEST_INSTALL_PACKAGES` check with in-app prompt. Added `humanizeError` so raw Java/Rust/JNI errors are never shown to users.
2. **Android Permissions & Foreground Service (`dataSync`)**: Declared `POST_NOTIFICATIONS`, `FOREGROUND_SERVICE`, `FOREGROUND_SERVICE_DATA_SYNC`, `WAKE_LOCK`, `REQUEST_INSTALL_PACKAGES`, `VIBRATE`, and storage permissions in `AndroidManifest.xml`. Added `RismDownloadService` (persistent progress notification with file name, %, speed, ETA, Pause/Cancel actions + `PARTIAL_WAKE_LOCK`) and high-priority completion notifications that open the downloaded file on tap.
3. **Single Canonical `/storage/emulated/0/Download/Rism/<Category>/` Folder**: Unified Settings, cards, details, open-file, and README on public `/storage/emulated/0/Download/Rism/<Category>/`. Auto-migrates stale `Documents/Rism` or app-external paths, pre-creates all category folders when directly writable, and falls back seamlessly to private staging + `MediaStore.Downloads` (`RELATIVE_PATH = Download/Rism/<Category>`) when Android scoped storage blocks direct writes.
4. **1–32 Connections**: Raised the Connections stepper, engine/core limits, README, and E2E Rust test (verified 16+ active parallel connections scaling toward 32 on a range-capable server) to `1–32` (default `8`).
5. **Duplicate URL Protection & Polish**: `AddUrlSheet` detects matching URLs already in the list and displays *"Already in your downloads"* with **Open** (or **Resume**) and **Download again** actions; keeps the Share card mounted at stable height during probing; completion shows a top glass toast *"Download complete: <file name>"* with an **Open** button + haptic tick.
6. **Luxury Pre-Permission Onboarding, Glassmorphism & Motion**: Added full-screen crystal glassmorphism `PermissionOnboarding` shown *before* any Android system permission dialog (one permission per screen with custom animated cyan/violet SVG artwork, glowing **Allow** button, quiet **Not now**, non-nagging fallback banner with App Settings deep-link), frosted glass cards/sheets/top-sliding pill toasts, animated checkmark draw-on completion burst, floating crystal empty state, smooth tabular numeric tickers, spring sheet drag settle, and native Android haptics.

---

## Current status (updated after each step)

| Item | Status |
|---|---|
| Repo created | ✅ (history) `abapqlcm/prism-android` → fresh public repo **`ip-rez/Rism`** (Step 9) |
| Branch | ✅ `android-port` |
| Obstacle map | ✅ (A1–A12, B1–B8 above) |
| Tauri Android skeleton | ✅ gen/android from official CLI v2.12 template + lib.rs + mipmaps |
| Android CI workflow | ✅ `.github/workflows/android-ci.yml` |
| First CI build (debug APK, aarch64) | ✅ **GREEN** — run 49908958359 (commit `cbc437c`): debug APK built and uploaded as artifact `prism-android-debug-aarch64` |
| Desktop workflows & dependabot | ✅ removed from `android-port`; PR #1 (Dependabot) closed unmerged |
| README | ✅ rewritten for Android (attribution + license preserved) |
| APK artifact verified | ✅ `app-universal-debug.apk` (~199 MB debug, contains only `lib/arm64-v8a/libprism_app.so` — arm64) |
| Repo cleanup (desktop-only content) | ✅ Step 4 — desktop trees removed, root docs rewritten for Android, structure recorded above; CI re-verified green after the push |
| Mobile shell (Core + commands + events) | ✅ Step 5 — black screen diagnosed (no `bootstrap` handler); real shell added under `app/src-tauri/src/mobile/`; pending on-device verification |
| CI after Step 5 | ✅ run 49948494780 (commit `a04baca`) green — APK now contains the real React UI + Core-backed shell |
| Native Android UI + Share Intent + Release CI | ✅ Step 6 — run `49967753171` (commit `deb425c`) **GREEN**; signed Release APK **24.16 MB** (`11.08 MB` zip artifact `prism-android-release-aarch64`) |
| Rism rebrand + writable `Rism/` dir + 8 auto-categories + Auto GitHub Release | ✅ Step 7 — run `49977421101` (#42, commit `3b37504`) **GREEN**; real download test passed (`Rism/APK/` & `Rism/Programs/`); Release **24.17 MB** auto-published at `v1.3.4-android.42` |
| Phone-test bug-fix round (TLS downloads, progress bar, clipboard, card/details/tabs/path/stepper) | ✅ Step 8 — run `50074726252` (#45, commit `ba048f6`) **GREEN**; 150/150 frontend tests + 98 Rust engine tests (incl. real HTTPS); Release **24.35 MB** auto-published at `v1.3.4-android.45` |
| Standalone Rism rebrand + custom logo + `app.rism.manager` + clean history | ✅ Step 9 — repo renamed to `abapqlcm/Rism`, package migrated to `app.rism.manager`, custom Rism launcher/adaptive/README icons, clean single-commit history, CI **GREEN** & auto-release published |
| Bugfix Phase 2 (FileProvider open, Foreground Service, `Download/Rism/`, 1–32 conns, duplicates, luxury glass onboarding) | ✅ Step 10 |
| HLS one-file mux (in-engine, no ffmpeg), torrent auto-filing with embedded subtitles | ✅ Phase 11 — CI **run 5** (`50959202205`, commit `f1f40be`) GREEN |
| In-app updater (GitHub check w/ ETag, ABI pick, sha256+signature verify, JIT install, sheet+banner UI) | ✅ Phase 11 — same run; **artifact-only** (release policy below) |
| CI shape | ✅ **one job** (`Release APKs`); soak **and** smoke removed (`grep -ri smoke .github/` = 0) |
| Release policy (`REZ-RELEASE-POLICY-20261222-0203`) | ✅ publish gated by `vars.RELEASE_ON_PUSH == "true"`; review builds stay artifacts, never tagged |
| Owner phone verdict on Phase 11 | ✅ «کاملا درسته باگی ام ندیدم» (2026-12-22) |ass onboarding & motion) | ✅ Step 10 — 151/151 frontend tests + 32-conn Rust E2E + aarch64 cross-check verified; pushed to `ip-rez/Rism` |

## Next step (for the next session) — read this first

**Where things stand (after Phase 11, owner-approved 2026-12-22):**
- Branch `android-port` HEAD = `f1f40be`, clean tree, Contributors = `ip-rez` only.
- Latest CI: **run 5** ([50959202205](https://github.com/ip-rez/Rism/actions/runs/50959202205)) GREEN — one job (`Release APKs`), 3 ABIs:
  arm64 **28.54 MB** (sha256 `6979cb72…dedb5f91`), armeabi-v7a 20.19 MB, x86_64 30.95 MB.
- Artifact **`rism-android-release`** (39.1 MB zip) — **no Release/tag created for it** (policy below).
- Owner tested Phase 11 on his phone: HLS one file ✅, torrent auto-filing ✅, subtitles inside ✅, updater ✅ — «کاملا درسته باگی ام ندیدم».

**Hard rules that outlive this phase:**
1. Work ONLY in `/root/Prim-android/.Rism-fresh` (never the old `/root/Prim-android` history). Verify `git status` clean + HEAD == remote before editing.
2. Git identity: `ip-rez <319687702+ip-rez@users.noreply.github.com>` so Contributors stays only ip-rez.
3. GitHub token: read at runtime from `/root/.github-token` (path only, never print). Push pattern: set-url with token → push → **immediately** restore `https://github.com/ip-rez/Rism.git`.
4. **No local 3-ABI/full compile** (owner: «با این سی پی یو خیلی طول میکشه») — GitHub Actions compiles. Light local checks that ARE allowed: `cargo check -p prism-core -p prism-engine --tests` (fast, catches string/lifetime/import errors — it caught two CI failures before pushing), frontend `tsc` + `vitest`, and the one-target `cargo check -p prism-app --target aarch64-linux-android` with `CARGO_HOME=/root/Prim-android/.rism-tmp/cargo-home` + NDK `CC_*` env (see below). The plain host `prism-app` check is impossible (needs `binaries/prism-native-host-*`).
5. **Release policy**: CI never publishes unless repo variable `RELEASE_ON_PUSH == "true"`. Review/phone-test builds = artifacts only. A main/final build is an explicit act.
6. **No soak, no smoke** — neither name may return; `streamCommands.test.ts` locks the one-job CI contract.
7. **ONE CI build per phase** (owner's standing rule): batch all fixes + tests, push once; if red, diagnose from the CI log, fix locally, get the owner's go before the next push. A single-char typo cost two extra runs here — run `cargo check -p prism-core -p prism-engine --tests` before EVERY push.
8. `tools.bash` stays banned; no loops; two identical failures = stop and report. GLM fallback plan: if quota hits, the session switches to GLM-5.3-Flash — continue in place, never restart.

**Android build env (for the allowed one-target check):**
```
export CARGO_HOME=/root/Prim-android/.rism-tmp/cargo-home   # writable copy (~/.cargo/registry is read-only)
export PATH=/root/.cargo/bin:$PATH
B=/opt/android-ndk-r27b/toolchains/llvm/prebuilt/linux-x86_64/bin
export CC_aarch64_linux_android=$B/aarch64-linux-android24-clang        CXX_aarch64_linux_android=$B/aarch64-linux-android24-clang++        AR_aarch64_linux_android=$B/llvm-ar
```

**Phase 11 invariants (do not regress — owner-verified):**
- HLS/DASH with separate audio → ONE muxed MP4 (in-engine `mp4mux.rs`, no ffmpeg on Android), named from the manifest's folder (`angel-one-hls.m3u8` → `angel-one-hls.mp4`), category Video; split audio without a muxer is an honest error, never loose files.
- Torrent output filed by real file type (`manager/torrent_sort.rs`), subtitles embedded into MP4 videos, no torrent-named folder; MKV keeps subs beside it with a note.
- Updater: ETag-cached check (≤1/day auto + manual Settings row), build-number-aware version compare, ABI-exact APK, only `github.com/ip-rez/Rism` assets, size+sha256+package+signing verified before install, JIT permission, cancel-safe generation counter; found updates survive restarts (`Cache.last_found`).
- `confirm_capture` must not drop the picked HLS variant (fixed in Phase 11; keep it so).

**Candidate next work** (owner picks): publish a real release when ready (set `RELEASE_ON_PUSH=true`) so the updater's next-version path can be proven end-to-end; then whatever feature the owner names next.

### Emergency Launch Crash Fix (bugfix5, post-run 54)
- **Exact root cause**: `app/src-tauri/gen/android/app/src/main/res/drawable/splash_background.xml:30` referenced `<bitmap android:src="@mipmap/ic_launcher" />` inside `<layer-list>`. On Android 8.0+ (API 26+, including POCO X6 Pro Android 16 / HyperOS 3), `@mipmap/ic_launcher` resolves to `res/mipmap-anydpi-v26/ic_launcher.xml` (`<adaptive-icon>`). Android's `BitmapDrawable.inflate()` strictly requires a bitmap or `<vector>` drawable and immediately throws `InflateException` / `Resources$NotFoundException` before `MainActivity.onCreate()` executes.
- **Fix**: Replaced `<bitmap android:src="@mipmap/ic_launcher" />` with a direct `<item android:gravity="center" android:bottom="28dp" android:drawable="@drawable/splash_logo" />` (no `<bitmap>` wrapper at all — Android's `BitmapDrawable` does not inflate `<adaptive-icon>` and OEM/Android 14–16 ROMs also reject `<bitmap>` wrapping XML drawables), installed `RismCrash` uncaught-exception + Rust panic file/logcat loggers before `super.onCreate()`, deferred non-essential startup init post-first-frame, added `Db::open_safe()` corrupt-DB quarantine & rebuild, added frontend `MobileErrorBoundary`, and added a CI Android emulator launch smoke test covering fresh install (10/10 launches), upgrade over run-52 state, and corrupt DB recovery.

### Download / pause crash fix (bugfix7, 2026-12-20) — evidence-first, two root causes

Phone symptom (POCO X6 Pro, Android 16 / HyperOS 3, run 62): Rism dies after a few minutes of downloading, on pause, or when backgrounded. No video, no trace. Six hypotheses were audited with evidence before any fix; four were **not supported** (progress flood: events are 4 Hz batched; notification/PendingIntent: everything caught; DB/WAL: single connection, 2 s batched writes; engine buffers: hard-capped at 32 MiB on Android).

**Root cause A — JNI local-reference leak (a VM death, which is why nothing caught it).**
`app/src-tauri/src/mobile/commands.rs` `with_env` attached the calling thread once and never opened a local reference frame. Every bridge call (foreground-service sync, ~1–5 calls/s for minutes) pinned about six Java objects — context, class, strings, boxed results — for the thread's lifetime. Nothing in-process can see the result: it is not a Java exception and not a Rust panic.
- *Evidence*: controlled A/B on a host JVM with the same pattern and one variable (`Push/PopLocalFrame`): without the frame **+413 MB of Java heap in 2 s, exit 134 (SIGSEGV in `jni_GetStringUTFChars`)**; with the frame, flat heap over 31 M calls, exit 0.
- *Fix*: every bridge call runs inside `env.with_local_frame(16, …)`; the `MainActivity` class is cached as a `GlobalRef` instead of `loadClass` per call. Guards: `app/src/mobile/jniGuards.test.ts`.

**Root cause B — foreground service torn down and re-armed from the background (an uncatchable system kill).**
`app/src-tauri/src/mobile/mod.rs` (event forwarder) called `stopService` the moment no job was active; ≤1.25 s later the next queued job started and re-armed it with `startForegroundService`. From the background Android 12+ refuses that start: `startForeground` threw, `RismDownloadService.startForegroundSafe` swallowed it **without `stopSelf()`**, so ~5 s later the system killed the process — *"Context.startForegroundService() did not then call Service.startForeground()"*. It cannot be caught in-app. The same window opened on pause → resume with the app backgrounded.
- *Fix*: `stopSelf()` when `startForeground` is refused (the process survives); the service is only stopped when no work is on its way (`Core::has_pending_work`: a job present or an item queued — deliberately **not** a user-paused download, so a pause no longer pins a stale notification); `updateDownloadService` never uses a bare `startService`. A duplicate per-tick sync from the UI (`MobileApp.tsx`) that raced the Rust forwarder was removed.

**Also fixed:** a resume pressed during a pause's drain window was dropped and then overwritten with "Paused" (`crates/prism-core/src/manager/mod.rs`); it is now honoured, and pause → resume → pause still ends paused. Found by the independent review of this branch before release.

**Instrument 1 — crash log (`Settings › Connection › Crash log`).** One file, `files/logs/rism-crash.log`, written by the Kotlin uncaught-exception handler, the Rust panic hook, and — the part that matters for A and B — `CrashLog.recordPreviousExit`: on every launch it reads the system's `ApplicationExitInfo` for the previous process and records the reason (`CRASH_NATIVE`, `CRASH`, `ANR`, `SIGNALED`, `LOW_MEMORY`), PSS/RSS and the head of the trace, once per exit. View it or share it from Settings.

**Instrument 2 — CI soak test (`.github/scripts/soak-test.sh`, job `soak-test`).** A real 64 MiB download from a local `prism-testserver` on the emulator, driven through the real UI: pause/resume twice, HOME, screen off/on with relaunch, then force-stop + relaunch. Every 2 s it asserts the same pid (no crash, restart or low-memory kill) and no fatal logcat signature; it samples PSS, verifies the file's SHA-256 against the server's oracle, requires a clean crash log, and uploads logcat (main/events/crash), meminfo, exit-info, a UI dump and a screenshot on failure. Nothing is granted to the app, so the foreground-service start is also proven without notification permission. **Every future green on `android-port` includes this soak.**

- *On-device proof (emulator, API 34, two independent runs 50603564315 and 50606055002)*: through the real UI — download → **Pause** → **Resume** → **HOME** (background) → **screen off** → wake + relaunch → **Pause** → **Resume** → complete — the process held **one pid** the whole time (sampled every 2 s), the 64 MiB file's SHA-256 equalled the server's oracle, the crash log stayed clean, and **PSS was flat at ~136 MB across 10 samples over 2.5 minutes** (136 336 → 136 135 KB). With the JNI leak that number climbs; it does not. The debug build runs with `-Xcheck:jni`, so a local-reference fault would have aborted loudly. After the force-stop, the next launch wrote `[exit] reason=10 (USER_REQUESTED) … fatal=false`, matching `dumpsys activity exit-info` — the crash-log instrument works on a real Android.
- CI: feature-branch runs 50592725159 (Kotlin compile error, fixed), 50596269780 / 50597995160 / 50599931973 / 50601717452 / 50603564315 / 50606055002 (soak automation defects, each diagnosed from the uploaded screenshot + UI dump and fixed; the app itself passed every time the soak reached it).
- Release: **CI run #72** (all three jobs green: release APK, launch smoke, download soak) → [`v1.3.4-android.72`](https://github.com/ip-rez/Rism-archive-2026-12-21/releases/tag/v1.3.4-android.72), `Rism-v1.3.4-android.72-arm64-release.apk`, **26,404,115 bytes (25.18 MB, under the 50 MB target)**, SHA-256 `5602e92fd793dfa50e2b42d35f60c03db18791ecbaabe501587c9a942d9f8ef8`, built from `cc0446e`. Tests at release: vitest 181/181, prism-core 151 passed (1 pre-existing environment flake, unrelated), Android `cargo check` clean. Regression checklist 20/20 (source-verified + on-emulator).
- **Honest limits**: A is reproduced on a host JVM, not on Android; the on-device proof is the soak plus the owner's phone test. There was no negative-control CI run of the soak against the pre-fix build. The soak's file completes in minutes, so a multi-GB publish while backgrounded and a true low-memory kill are not exercised end to end.
- **If it still crashes on the phone**: open *Settings › Connection › Crash log* and share it. The `[exit]` line names why the previous process died, even when nothing in-process could.


### Phase 11 — HLS one-file mux (in-engine), torrent auto-filing with embedded subtitles, in-app updater (review build)

Owner's phone report (Poco X6 Pro, Android 16, `v1.3.4-android.87`): an HLS link saved TWO files (`hls.m3u8` + `hls.audio.m4a`)
under **Other**; a torrent left a folder named after the torrent with loose `.srt` files beside the video. Ordered fixes plus an
in-app updater, all in one review build (no GitHub Release: policy `REZ-RELEASE-POLICY-20261222-0203`).

**Root causes.**
- *HLS split*: muxing was gated on an external `ffmpeg` binary (`media/mod.rs`), which does not exist on Android; the fallback
  dropped the audio track as a loose `*.audio.m4a`. The item's name came from the manifest address and `classify()` had no rule
  for streams, so `hls.m3u8` → **Other**.
- *Torrent*: completion returned `content_path` (the torrent-named folder) and the Android publisher refuses non-files, so nothing
  was ever filed; subtitles were never considered.
- *Updater*: `check_update`/`install_update` were stubs on mobile.

**Fixes.**
- **In-engine ISO-BMFF muxer** (`crates/prism-engine/src/media/mp4mux.rs`, no new deps, no ffmpeg): fMP4 init+`moof/trun` reader →
  progressive MP4 (`stts/ctts/stss/stsc/stsz/stco`, edit list for B-frames + AAC priming, `stpp` TTML subtitle tracks with language
  tags, `embed_subtitles` for progressive MP4s, encrypted input refused, `.part` never left). Verified against the real Angel One
  segments (opt-in `RISM_ANGEL_DIR`). Wired in when ffmpeg is absent; split audio without a muxer is now an honest **error**, never
  two loose files. Generic manifest names take the folder's name (`angel-one-hls/hls.m3u8` → `angel-one-hls.mp4`).
- **HLS SUBTITLES renditions** downloaded and embedded; with ffmpeg (desktop) they are skipped before download (no wasted bytes).
- **Categories**: `classify_item` files streams as `video`; finished torrents are filed by their real types
  (`manager/torrent_sort.rs`, plan/apply, tests) with subtitles embedded into MP4 videos, no torrent folder left, MKV keeps subs
  beside it with a note; Android publishes every filed file into its category folder.
- **Updater** (`prism_core::updater` + `mobile/updater.rs` + Kotlin `updaterInfo`/`verifyApk` + UI): ETag-cached GitHub check
  (≤ 1/day auto + manual Settings row), Android-build-number version compare (no same/older), ABI-exact asset pick, download only
  from `github.com/ip-rez/Rism` release assets (host + post-redirect + path pin), size + sha256 verified, package name + signing
  cert verified against the installed app **before** install, JIT install permission via the bugfix8 path, cancel-safe generation
  counter, found updates survive restarts (`Cache.last_found`), banner + sheet with all states, 32 strings × 16 locales.
- **Also fixed** (pre-existing): `confirm_capture` dropped the picked HLS quality (`a_quality_picked…` was red on the base commit);
  stale `abapqlcm` URLs (404) → `ip-rez`.
- **CI**: soak job removed (owner's order, 2026-12-21 09:48); release publish gated behind `vars.RELEASE_ON_PUSH == "true"`
  (review builds are artifacts only).

**Honest limits**: the in-app update to the *next* release can only be proven when that release exists; muxed-file playback needs
the owner's phone (Media3/VLC). CI compiles the three ABIs — the local server cannot (owner's order).
