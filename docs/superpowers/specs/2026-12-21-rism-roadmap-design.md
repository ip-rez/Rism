# Rism roadmap: multi-ABI, HLS/DASH, BitTorrent on Android — design

**Spec for:** the three roadmap items Rez approved on 2026-12-21 («خب بزاریم»).
**Binding orders (verbatim intent):** all relevant skills; bug-free; smoothest possible; no input lag;
no app freeze; no Play Store distribution (torrent allowed); do not overcomplicate; one CI build per
phase; APK under 50 MB per ABI; MIT attribution stays.

## What exists today (verified in the code, not assumed)

| Area | State on `android-port` @ `eca99a9` |
|---|---|
| ABIs | Release job builds `aarch64` only (`android-ci.yml:116`). Smoke job builds `x86_64` debug. `tauri android build --target aarch64 armv7 x86_64 --split-per-abi --apk` is supported by the pinned CLI 2.12.2. |
| HLS/DASH engine | **Already complete and shared**: `prism-engine/src/media/{mod,hls,dash}.rs` parse master/media playlists and MPDs, pick variants (`VariantSelection::{Best,MaxHeight,Index}`), download segments with pause/resume/checkpoints. Not gated off on Android. |
| HLS/DASH gaps on Android | (a) no `list_variants` command in the mobile shell → no quality picker; (b) `ffmpeg` does not exist on Android → falls back to raw tracks with a warning; (c) the mobile Add sheet has no stream badge or picker. |
| Live streams | The engine already refuses them: `"live HLS streams (no EXT-X-ENDLIST)"`, `"live DASH streams"`. |
| BitTorrent engine | `crates/prism-torrent` (librqbit 9.1.0, Apache-2.0) and all of `prism-core`'s torrent job machinery exist, gated `cfg(not(target_os = "android"))`. |
| Why torrent was gated (B7) | `librqbit` feature `default-tls` → `librqbit-sha1-wrapper/sha1-crypto-hash` → `crypto-hash 0.3.4` → `openssl` (needs a cross-compiled native lib). Verified in `Cargo.lock` and the registry sources. |
| Frontend | `lib/api.ts` already exposes `inspectTorrent`, `addTorrent`, `torrentFiles`, `setTorrentFiles`, `addStream`; types include `ItemKind` `hls|dash|torrent` and `TorrentDetails`. Only the desktop windows use them. |

## Goals

1. Release APKs for `arm64-v8a`, `armeabi-v7a` and `x86_64`, clearly named, native libs verified per ABI.
2. Paste an `.m3u8`/`.mpd` link (or any URL whose content-type is a playlist) → it downloads as a
   stream, the user can pick a quality, progress/pause/resume/checkpoint work like any download.
3. Paste a magnet, open a `.torrent` or a magnet link from another app → pick files → download with
   DHT + trackers + piece verification; see peers/seeds/ratio; seeding is opt-in and off by default.

## Non-goals

- Recording live streams ("record until stop"): a different product with unbounded disk growth.
- Video-site extraction (YouTube etc.) on Android (obstacle A2).
- F-Droid packaging (README lists it with multi-ABI; out of scope here, stated honestly).
- A bundled ffmpeg or any new native media dependency.

## Anti-goals (a failure even if it technically works)

- Any >100 ms main-thread block on the UI path.
- Unbounded memory (torrent piece cache, HLS segment buffers, peer lists in the WebView).
- A third CI build in a phase, or a push without a passing local check.
- A file labelled `.mp4` that is not a playable MP4.

## Approaches considered

### Phase 1 — multi-ABI
- **A. Matrix of three release jobs.** Three Rust caches, three Gradle setups; three times the
  cold-build cost. Rejected: the runner already has all three targets' worth of work in one job.
- **B. One release job, `--target aarch64 armv7 x86_64 --split-per-abi --apk` (chosen).**
  One toolchain install, one frontend build, one Gradle invocation; Tauri splits per ABI natively.
  The Rust compile of three targets runs inside one job. Trade-off: the job gets longer; acceptable
  because it is one job and the smoke/soak jobs are unchanged.
- **C. Universal APK.** Rejected: one APK carries three native libs; ~3× the lib size, near the 50 MB
  cap, and Rez asked for per-ABI APKs.

### Phase 2 — HLS/DASH
- **A. Pure-Rust MP4 muxer (new crate) to remux TS→MP4.** Rejected: a new dependency, and TS→MP4 is a
  real remux (PAT/PMT parsing, timestamp handling), not a wrap. Exactly the "huge deps" to avoid.
- **B. Wrap fMP4 tracks in a minimal MP4 box writer (no dependency).** Rejected for v1: a stream with
  key rotation or discontinuities carries several `moov` init sections; a naive single-`moov` wrap
  yields a corrupt file (an anti-goal). Correct handling is real muxer work.
- **C. Save what the stream is, honestly (chosen).** fMP4/DASH tracks concatenate into a valid
  fragmented `.mp4`/`.m4a` (already named so by the engine). TS-HLS concatenates into a `.ts`, which
  Android players (VLC, mx Player, ExoPlayer-based apps) play. No ffmpeg, no new dependency, no
  corrupt output. The Add sheet states the output type before the user starts. The existing engine
  path is reused untouched except for the variant-listing command.

### Phase 3 — BitTorrent
- **A. New engine (crq/rust-qbittorrent/torrent-rs).** Rejected: `prism-core`'s job loop, stall
  watch, persistence and UI types are written against librqbit; a new engine means rewriting all of it.
- **B. librqbit with `rust-tls` (chosen).** The feature switches SHA-1 from `crypto-hash`/OpenSSL to
  `aws-lc-rs` — which this project **already compiles for Android** through rustls. Zero new native
  dependency, MIT-compatible (Apache-2.0), and the existing desktop code is reused. Must disable
  librqbit's default features, otherwise feature unification brings `sha1-crypto-hash` back.
- **C. Bundle OpenSSL.** Rejected: a cross-compiled native lib, build complexity, APK size.

## Decisions (my calls — Rez can veto any)

| # | Decision | Why | Cost if wrong |
|---|---|---|---|
| D1 | Live streams: clear error, no recording. | Already implemented; recording means unbounded disk. | Users wanting recording wait for a later item. |
| D2 | HLS-TS saved as `.ts`, not remuxed. | No ffmpeg on Android; honest output beats a corrupt MP4. | `.ts` needs a third-party player on some phones. |
| D3 | Quality picker default = best variant at or below a height cap (1080p). | Matches `VariantSelection::MaxHeight`; saves data on mobile. | A user wanting 4K picks it manually once. |
| D4 | librqbit `default-features = false, features = ["rust-tls"]`. | Removes OpenSSL; reuses aws-lc-rs already in the APK. | If a librqbit submodule still needs OpenSSL, Phase 3 stops and reports. |
| D5 | Seeding after completion: setting, default OFF. | Rez's order; battery and data. | Seeders toggle it once. |
| D6 | Public default trackers only; no bundled tracker/content lists. | Rez's legal constraint. | Slower first peer discovery on trackerless magnets (DHT covers it). |
| D7 | Work in place on `android-port` in `/root/Prim-android`. | Rez named the worktree and branch; CI builds that branch on push. | None; the branch is the deliverable. |
| D8 | Environment-only toolchain setup. `~/.cargo` and `~/.rustup` are read-only under the sandbox; NDK compilers are passed via `CC_*`/`CARGO_TARGET_*_LINKER` env (saved in `.port-tools/roadmap/env.sh`, git-ignored). | No change to files outside the workspace. | None in CI, which sets its own env. |

## Constraints

- Performance contract: all network/disk/torrent/stream work off the main thread; progress events to
  the WebView at most ~4/s; lists virtualized/capped; JNI refs framed and released.
- Regression list (must not break): pause/resume/background downloads, APK open/install, foreground
  service + notification, 8 categories, connections 1–32, compact cards, swipe, just-in-time
  permissions, 17 languages incl. Persian, crash log in Settings.
- Local machine: 2 CPUs, ~1 GB RAM, read-only cargo home → local verification is `tsc`, vitest,
  per-crate `cargo check` for the three Android targets, YAML validation; the full link + emulator
  tests run in the one CI build per phase.

## What is left to the builder

Exact copy for the new strings in 17 locales (English source of truth; Persian carefully, the rest
faithfully translated), the layout of the two new sheets inside the existing `m-*` classes, and the
precise placement of the torrent stats in the item details sheet.
