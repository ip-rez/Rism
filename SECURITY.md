# Security policy

## Scope of Rism

In scope: the Android shell (Tauri 2 mobile entry, `app/src-tauri/src/lib.rs`), the
download engine and core (`crates/prism-engine`, `crates/prism-core`), the mobile UI
(`app/src/mobile/`), the Gradle project under `app/src-tauri/gen/android/`, the CI
workflow and the published APKs.

Out of scope: the inherited desktop-only code (not built or shipped), and bugs in
third-party tools (`yt-dlp`, `ffmpeg`, `deno`).

## Reporting a vulnerability

Please report vulnerabilities privately:
[**Report a vulnerability**](https://github.com/abapqlcm/Rism/security/advisories/new).

For Android-port issues, open a private security advisory on this repository
(Security → Advisories → New draft security advisory) rather than a public issue. Include:

* the APK (debug artifact name and build commit) affected;
* the component: Android shell, Gradle/CI build, or a ported capability;
* steps or a proof of concept to reproduce;
* the impact and the conditions to trigger it.

## Debug builds

The CI artifact is a **debug** APK (debuggable flag, unstripped Rust symbols). It is for
testing only — do not use it as a daily driver, and do not sign in or store secrets on a
device running only debug builds. Signed release builds will replace them in a later
port step.

## Verify a build

Every APK comes from the `Android CI` workflow of this repository on the recorded
commit. Until release provenance is added, compare the build commit in ANDROID_PORT.md
with the workflow run that produced the artifact.
