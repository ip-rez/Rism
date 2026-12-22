# Rism — architecture map

Rism is a standalone Android download manager: a Rust engine and core, a Tauri 2 mobile
shell, and a dedicated touch-first React UI. This document is the public architecture map;
development process notes live outside the repository.

## Desktop shell (legacy)

The inherited desktop shell is **compiled only on desktop targets** and is not built,
shipped or tested in this repository's CI; it remains in the tree so the engine can still
be diffed and rebuilt against desktop if ever needed. Rism itself ships Android only.

## Layers (kept)

| Layer | Path | On Android |
|---|---|---|
| Download engine | `crates/rism-engine` | Kept: pure Rust, no desktop deps |
| App core | `crates/rism-core` | Kept: manager, SQLite (rusqlite bundled), queues, scheduler, grabber; torrent + clipboard deps are `cfg(not(android))` |
| Video tooling | `crates/rism-video` | Kept as code; drives external `yt-dlp`/`ffmpeg`/`deno` binaries that do not exist on Android — flows behind it are inert (obstacle A2) |
| Tauri shell | `app/src-tauri` | Split: `src/lib.rs` mobile entry (`#[tauri::mobile_entry_point]`) vs desktop shell in `src/main.rs` + `src/desktop/` (compiled on desktop targets only) |
| Android project | `app/src-tauri/gen/android/` | Generated from the official Tauri CLI v2.12 template, pinned AGP 8.7.3 / Gradle 8.9 / compileSdk 35 / targetSdk 34 |
| React UI | `app/src` | Built with `vite.android.config.ts` into `app/dist-android` (`frontendDist` of `tauri.android.conf.json`) |

## Gated out of the Android build

* `crates/torrent` (librqbit → openssl-sys on Android) — torrent session is gated
  (`cfg(not(target_os = "android"))`) and re-enabled per capability
* `crates/native-host` (browser integration bridge) — the crate stays in the tree but
  is not a workspace member; Android receives links through the share intent instead
* Tray, popup windows, autostart, single-instance, window-state, global shortcuts,
  signed updater, vibrancy, clipboard (arboard) — obstacles A3–A7, A11
* MSIX/deb/rpm/NSIS/AppImage packaging and the antivirus/zone Windows helpers — A9

## Removed from the repository (desktop-only)

`extension/`, `site/`, `marketing/`, `packaging/`, `design/` (desktop UI mockups —
the app UI lives in `app/src/design`), `docs/` (desktop guides/media), `assets/`
(brand assets of site/marketing), `scripts/` (desktop release tooling), `fuzz/`
(nightly-only targets for the desktop video crate), desktop GitHub templates, and the
desktop CI/release workflows. LICENSE and THIRD_PARTY.md are kept.
