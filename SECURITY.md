# Security policy

## Scope of Rism

In scope: the Android shell (Tauri 2 mobile entry, `app/src-tauri/src/lib.rs`), the
download engine and core (`crates/engine`, `crates/core`), the mobile UI
(`app/src/mobile/`), the Gradle project under `app/src-tauri/gen/android/`, the CI
workflow and the published APKs.

Out of scope: the inherited desktop-only code (not built or shipped), and bugs in
third-party tools (`yt-dlp`, `ffmpeg`, `deno`).

## Reporting a vulnerability

Please report vulnerabilities privately:
[**Report a vulnerability**](https://github.com/ip-rez/Rism/security/advisories/new).

For Android-port issues, open a private security advisory on this repository
(Security → Advisories → New draft security advisory) rather than a public issue. Include:

* the APK (artifact name and build commit) affected;
* the component: Android shell, Gradle/CI build, or a ported capability;
* steps or a proof of concept to reproduce;
* the impact and the conditions to trigger it.

## Release builds

Every published APK is a signed release build (stripped, non-debuggable) whose signature
is verified by the in-app updater before it is offered for install.

## Verify a build

Every APK comes from the `Android CI` workflow of this repository on the recorded
commit: compare the recorded commit with the workflow run that produced the artifact.
