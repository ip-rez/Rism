# Building Rism for Android

Every build runs on **GitHub Actions**
([`.github/workflows/android-ci.yml`](.github/workflows/android-ci.yml)); the repository
has no local Android toolchain requirement.

## CI build (the supported build)

1. Push to `android-port` (or run **Android CI → Run workflow** manually).
2. The workflow: checkout → Rust stable + the three Android Rust targets → JDK 21
   (temurin) → Android SDK environment (the runner image ships the SDK, NDK 27.3 and
   pre-accepted licenses) → `npm ci` → frontend typecheck + tests + Android vite build →
   `npx tauri android build --target aarch64 armv7 x86_64 --split-per-abi --apk
   --config src-tauri/tauri.android.conf.json` → per-APK verification (native lib, package
   id, 50 MB cap) → artifact upload.
3. Signed APKs land in the run's `rism-android-release` artifact and, when a release is
   published, on the [**Releases**](https://github.com/ip-rez/Rism/releases) page —
   `Rism-<version>-<abi>.apk` per ABI.

## Local build (optional)

| Tool | Version |
|---|---|
| Rust | stable ≥ 1.88, `rustup target add aarch64-linux-android` |
| Node.js | 24 LTS |
| Android SDK/NDK | platform 35, NDK 27, JDK 21 (Android Studio default bundle) |

```bash
cd app
npm ci
npx vite build --config vite.android.config.ts
npx tauri android build --target aarch64 --debug --config src-tauri/tauri.android.conf.json
# APK: src-tauri/gen/android/app/build/outputs/apk/universal/debug/app-universal-debug.apk
```

Rust calls are driven by the npm-local Tauri CLI (`@tauri-apps/cli`, pinned in
`app/package.json`); a globally installed `cargo tauri` is not used. compileSdk is
pinned to 35 and targetSdk to 34; AGP 8.7.3 + Gradle 8.9 are pinned in the Gradle
project (a file re-fetched from the CLI template must be re-checked against these pins).

Release builds are signed with the repository's persistent keystore
(`ANDROID_KEYSTORE_*` secrets); the same signature across builds is what lets the
in-app updater install over an existing app.

## Checks without the Android toolchain

```bash
cargo test --workspace --exclude rism-app     # engine, core, video tests
npm test --prefix app && npm run typecheck --prefix app
```
