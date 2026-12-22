# Contributing

Rism is a standalone Android download manager developed by Rez (ip-rez). The
source is published for transparency; this is not an open-contribution project —
the license reserves modification and redistribution. See [LICENSE](LICENSE).

## Questions, bugs, security

* Bugs and feature ideas: open an [issue](https://github.com/ip-rez/Rism/issues).
* Security reports: privately, per [SECURITY.md](SECURITY.md).

## How the project is built

* One capability per step, on the `android-port` branch; CI must be green before a
  step counts as done ([BUILD.md](BUILD.md)).
* Desktop-only code is not deleted blindly: it stays `cfg`-gated where the Android
  build compiles the file, and a path is removed only after checking that nothing in
  the Android build references it.

## Where things live

| Path | What lives there |
|---|---|
| `crates/engine` | Download engine: segmented HTTP/FTP, HLS/DASH, resume, speed limiter |
| `crates/core` | App logic: download manager, SQLite, queues, scheduler, grabber, updater decisions |
| `crates/video` | yt-dlp / ffmpeg / deno management (desktop-only; gated out on Android) |
| `crates/torrent` | BitTorrent / magnet support (session gated per capability) |
| `crates/testserver` | Configurable local HTTP server for tests and benchmarks |
| `crates/native-host` | Native messaging host (desktop-only, not a workspace member) |
| `app/` | React UI (`src/`) and the Tauri shell (`src-tauri/`, incl. `gen/android/`) |
| `scripts/` | Manual emulator test instruments (not part of CI) |
