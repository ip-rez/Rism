# Rism — architecture map

Rism is a standalone Android download manager: a Rust engine and core, a Tauri 2 mobile
shell, and a dedicated touch-first React UI. This document is the public architecture map
and describes the app as it ships today; development process notes live outside the
repository. The user-facing feature list is in [README.md](README.md) — the two documents
describe the same app.

## What ships on Android

Everything in the README runs on the phone:

* **Direct downloads** — parallel byte ranges over 1–32 connections (default 8) with
  segment rebalancing, disk checkpoints, and pause/resume that survive app closure and
  phone restart. Speed still depends on the server, the route and the connection: a
  server that limits each connection benefits most, and a server without range-request
  support falls back safely to fewer connections.
* **Torrent & magnet** — a built-in BitTorrent engine (`crates/torrent`, librqbit with
  rust-tls, so no OpenSSL) compiled into the Android build unconditionally, with DHT,
  trackers, peer exchange and opt-in seeding.
* **HLS/DASH streams** — quality choice, saved as one playable file with subtitles
  embedded. Live streams are not recorded.
* **YouTube & Instagram links** — read only through the project's resolver service: the
  app sends just the link, the service answers with the available formats, and the app
  downloads the chosen one. Site cookies live only on that service — never in the APK —
  and there is no account login inside the app. YouTube bytes stream through the service
  because the CDN's own links are bound to the address that asked for them; Instagram's
  direct link is used when it works, with the same streaming path as fallback.
* **Audio conversion** — Original, or Convert on the phone to MP3, FLAC, Opus or M4A
  with a small embedded ffmpeg built for exactly that job.
* **Background downloads** — a foreground service (`dataSync`) with a live notification
  keeps downloads running with the screen off; finished files are filed automatically
  under `Download/Rism/` by category.
* **Updates** — built in under Settings → App updates, from GitHub Releases, installing
  over the existing app without deleting downloads or settings.

## Layers

| Layer | Path | On Android |
|---|---|---|
| Download engine | `crates/engine` (`rism-engine`) | Pure Rust segmented downloader: byte ranges, rebalancing, checkpoints |
| App core | `crates/core` (`rism-core`) | Manager, SQLite (rusqlite bundled), queues, scheduler, categories, site grabber, updater |
| Torrent | `crates/torrent` (`rism-torrent`) | librqbit with rust-tls; unconditional dependency of the core, Android included |
| Video & audio | `crates/video` (`rism-video`) | Resolver client for YouTube/Instagram, embedded yt-dlp runtime shipped in the APK for other video pages, embedded ffmpeg for merging and MP3/FLAC/Opus/M4A conversion |
| Tauri shell | `app/src-tauri` | Mobile entry in `src/lib.rs` (`#[tauri::mobile_entry_point]`) plus `src/mobile/`; the inherited desktop shell in `src/main.rs` + `src/desktop/` compiles on desktop targets only |
| Android project | `app/src-tauri/gen/android/` | Tauri CLI v2 template, compileSdk 35 / targetSdk 34 / minSdk 24 (Android 7.0+) |
| React UI | `app/src` | Built with `vite.android.config.ts` into `app/dist-android` (`frontendDist` of `tauri.android.conf.json`) |

Links arrive by paste, clipboard or the Android share intent. Builds run in GitHub
Actions (`.github/workflows/android-ci.yml`), which produces the arm64-v8a,
armeabi-v7a and x86_64 APKs published on GitHub Releases.

## Desktop-only remnants

The inherited desktop shell is **compiled only on desktop targets** and is not built,
shipped or tested in this repository's CI; it remains in the tree so the engine can
still be diffed and rebuilt against desktop if ever needed. Rism itself ships Android
only. Gated out of the Android build:

* `crates/native-host` (browser integration bridge) — stays in the tree but is not a
  workspace member; Android receives links through the share intent instead
* Clipboard monitoring (arboard), tray, popup windows, autostart, single-instance,
  window-state, global shortcuts, vibrancy
* Desktop packaging (MSIX/deb/rpm/NSIS/AppImage) and the Windows antivirus/zone helpers

`docs/` holds only the README's images (`docs/assets/` — banner, screenshots, buttons).
LICENSE and THIRD_PARTY.md document the Rism License and third-party components.
