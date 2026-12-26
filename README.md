<div align="center">

<img src="docs/assets/banner-v3.webp" alt="Rism Android download manager and download accelerator with up to 32 connections, torrent and magnet support, YouTube and Instagram downloads, and audio conversion" width="100%" />

# Rism — Android Download Manager & Download Accelerator

**Download files faster on Android.** Rism is a free, open-source, ad-free download manager with a Rust engine, up to **32 connections per file**, pause and resume that survive a reboot, **torrent and magnet** support, **HLS/DASH** streams, **YouTube and Instagram** link downloads, and built-in **MP3, FLAC, Opus and M4A** audio conversion.

<p>
  <a href="https://github.com/ip-rez/Rism/releases/latest"><img alt="Latest Rism release" src="https://img.shields.io/github/v/release/ip-rez/Rism?display_name=tag&sort=semver&style=flat-square&labelColor=151822&color=7c6cff" /></a>
  <a href="https://github.com/ip-rez/Rism/releases/latest"><img alt="Download Rism APK for Android" src="https://img.shields.io/badge/Download-APK-2fcbe6?style=flat-square&logo=android&logoColor=white&labelColor=151822" /></a>
  <img alt="Android 7.0 and newer" src="https://img.shields.io/badge/Android-7.0%2B-5cc8f0?style=flat-square&labelColor=151822" />
  <img alt="17 languages including Persian and Arabic RTL" src="https://img.shields.io/badge/17%20languages-incl.%20RTL-a78bfa?style=flat-square&labelColor=151822" />
  <a href="LICENSE"><img alt="License: Rism License" src="https://img.shields.io/badge/license-Rism%20License-7c6cff?style=flat-square&labelColor=151822" /></a>
</p>

<p>
  <a href="https://github.com/ip-rez/Rism/releases/latest"><img alt="Download Rism for Android" src="docs/assets/button-download.webp" width="300" /></a>
</p>

**[Install](#download-and-install) · [Screenshots](#screenshots) · [Features](#features) · [YouTube & Instagram](#youtube-and-instagram-downloads) · [Compare](#comparison) · [FAQ](#faq) · [فارسی](#ریسم-دانلود-منیجر-اندروید)**

<sub>Free · Open source · No ads · No account · No trackers · Android 7.0+ · 17 languages</sub>

</div>

---

<table>
<tr>
<td align="center" width="50%"><strong>32 connections</strong><br/><sub>Parallel byte ranges with segment rebalancing</sub></td>
<td align="center" width="50%"><strong>Pause & resume</strong><br/><sub>Survives app closure and phone restart</sub></td>
</tr>
<tr>
<td align="center" width="50%"><strong>Every link type</strong><br/><sub>Files, torrent, magnet, HLS/DASH, YouTube, Instagram</sub></td>
<td align="center" width="50%"><strong>Audio conversion</strong><br/><sub>MP3, FLAC, Opus and M4A on the phone</sub></td>
</tr>
</table>

## Why Rism? The Android download manager built for speed

Most Android browsers download a file over one connection. When a server limits that connection, the whole file waits. Rism splits supported downloads into byte ranges, fetches them in parallel, and rebalances slow segments. Your progress is checkpointed on disk, so pause, resume and recovery keep working after the app closes or the phone restarts.

Rism is built for people who want an **IDM-style download accelerator on Android** without ads, accounts or a heavy interface.

## Screenshots

Real screens from the Android app. File names and speeds are sample data.

<table>
<tr>
<td align="center"><a href="docs/assets/shot-downloads.webp"><img src="docs/assets/shot-downloads.webp" alt="Rism Android download manager showing download cards, progress, speed and categories" width="300" /></a><br/><sub><strong>Downloads</strong> — live speed and progress</sub></td>
<td align="center"><a href="docs/assets/shot-speed.webp"><img src="docs/assets/shot-speed.webp" alt="Rism download details with live speed graph, connections and time remaining" width="300" /></a><br/><sub><strong>Speed graph</strong> — connection detail</sub></td>
<td align="center"><a href="docs/assets/shot-categories.webp"><img src="docs/assets/shot-categories.webp" alt="Rism automatic download categories for APK, video, music and documents" width="300" /></a><br/><sub><strong>Categories</strong> — files sorted automatically</sub></td>
</tr>
<tr>
<td align="center"><a href="docs/assets/shot-addurl.webp"><img src="docs/assets/shot-addurl.webp" alt="Add a download link to Rism by paste, clipboard or Android Share" width="300" /></a><br/><sub><strong>Add link</strong> — paste or Share</sub></td>
<td align="center"><a href="docs/assets/shot-settings.webp"><img src="docs/assets/shot-settings.webp" alt="Rism settings with themes, download folder and 1 to 32 connections" width="300" /></a><br/><sub><strong>Settings</strong> — themes and connections</sub></td>
<td align="center"><a href="https://github.com/ip-rez/Rism/releases/latest"><img src="docs/assets/button-download.webp" alt="Download the signed Rism APK from GitHub Releases" width="220" /></a><br/><sub><strong>Free APK</strong> — Android 7.0+</sub></td>
</tr>
</table>

## Features

| | |
|---|---|
| **Up to 32 connections** | Parallel byte-range downloads with segment rebalancing. Choose 1–32 connections; the default is 8. |
| **Reliable pause & resume** | Disk checkpoints survive connection loss, app closure and phone restart. |
| **Torrent & magnet links** | Built-in BitTorrent engine with DHT, trackers, peer exchange and opt-in seeding. |
| **HLS & DASH streams** | Choose a quality and save one playable file with subtitles embedded. Live streams are not recorded. |
| **YouTube & Instagram links** | Paste or share a link, choose video or audio, and let Rism handle the rest. No account login inside the app. |
| **Audio conversion** | Keep the original audio or convert on the phone to MP3, FLAC, Opus or M4A. |
| **Automatic categories** | APK, Video, Music, Images, Compressed, Documents, Programs and Other under `Download/Rism/`. |
| **Background downloads** | Foreground service, live notification, speed, progress and time remaining with the screen off. |
| **Queues & speed limits** | Control simultaneous downloads and bandwidth per queue or globally. |
| **Private by design** | No ads, no trackers and no Rism account. |
| **17 languages** | Including full Persian and Arabic right-to-left layouts. |

## Download and install

1. Open **[GitHub Releases](https://github.com/ip-rez/Rism/releases/latest)** and download the APK for your device:
   - **arm64-v8a** — most modern Android phones
   - **armeabi-v7a** — older 32-bit devices
   - **x86_64** — emulators and Chromebooks
2. Install it on **Android 7.0 or newer**. Allow **Install unknown apps** when Android asks.
3. Copy a link, or tap **Share** in another app and choose **Rism**.

GitHub Releases is the only official download source. Rism is not currently distributed through Google Play. Updates are built in under **Settings → App updates** and install over the existing app without deleting downloads or settings.

## YouTube and Instagram downloads

Paste or share a supported YouTube or Instagram link. Rism shows the available video and audio choices, downloads the selected format, and files it by its real type: video goes to `Download/Rism/Video/`, audio goes to `Download/Rism/Music/`.

For audio, choose **Original** to keep the source format, or **Convert** to create MP3, FLAC, Opus or M4A on the phone. Rism remembers your preferred conversion format and shows approximate output sizes before you start.

You do not sign in to YouTube or Instagram inside Rism, and no account cookie is stored in the APK.

> Only download content you own or have permission to download. Availability can vary by site, region and content type.

## How multi-connection downloading works

For a direct file link, Rism asks the server for separate byte ranges and downloads those ranges at the same time. If one segment slows down, unfinished work can move to a faster connection. This helps most when a server limits each connection or a mobile route is unstable.

Multi-connection acceleration cannot exceed your internet connection, the server's total limit, or a server that does not support range requests. On those servers, Rism falls back safely instead of failing the download.

## Comparison

| | **Rism** | ADM | 1DM | Gopeed |
|---|:---:|:---:|:---:|:---:|
| Ads | **None** | Yes | Yes | None |
| Connections per file | **1–32** | Up to 16 | Up to 16 | Multi-connection |
| Torrent / magnet | Yes | Yes | Yes | Yes |
| HLS / DASH | Yes | Yes | Yes | Yes |
| YouTube / Instagram link flow | **Yes** | No | Yes | Extension-based |
| Audio conversion | **MP3 · FLAC · Opus · M4A** | No | Limited | Extension-based |
| Automatic categories | **8 + custom** | Yes | Yes | Yes |
| Built-in browser | No | Yes | Yes | Browser integration |
| Languages | **17, incl. RTL** | Many | Many | 20+ |
| License | Open source (Rism License) | Proprietary | Proprietary | GPL-3.0 |

Comparison based on each product's public documentation and store listing. Features can change between releases.

## Categories

| Category | Destination |
|---|---|
| APK | `Download/Rism/APK/` |
| Video | `Download/Rism/Video/` |
| Music | `Download/Rism/Music/` |
| Images | `Download/Rism/Images/` |
| Compressed | `Download/Rism/Compressed/` |
| Documents | `Download/Rism/Documents/` |
| Programs | `Download/Rism/Programs/` |
| Other | `Download/Rism/` |

Change the root folder in **Settings → Downloads → Downloads folder**.

## Languages

English · فارسی · العربية · 简体中文 · 日本語 · Deutsch · Español · Français · Italiano · Português (Brasil) · Русский · Türkçe · Čeština · Ελληνικά · Bahasa Indonesia · Tiếng Việt · বাংলা

## FAQ

<details>
<summary><strong>Is Rism free?</strong></summary>
<br/>
Yes. Rism is free to download and use from GitHub Releases. There is no paid tier and no advertising.
</details>

<details>
<summary><strong>Is Rism open source?</strong></summary>
<br/>
Yes. Rism is open source, released by Rez (ip-rez) under the <a href="LICENSE">Rism License</a> — its own license, written for this project. You may use, copy, modify and redistribute the source code under that license, keeping the copyright and license notice. It is not MIT-licensed.
</details>

<details>
<summary><strong>Is Rism an IDM alternative for Android?</strong></summary>
<br/>
For direct links, torrents, streams and supported video-site links, yes: Rism provides multi-connection acceleration, pause and resume, queues, speed limits, categories and background downloads in a touch-first Android interface. It does not include a built-in browser.
</details>

<details>
<summary><strong>Will 32 connections always make downloads faster?</strong></summary>
<br/>
No. The gain depends on the server, route and your connection. Eight connections is a sensible default; increase it when a server limits each connection, and lower it if the server rejects parallel ranges.
</details>

<details>
<summary><strong>Can Rism download YouTube and Instagram videos or music?</strong></summary>
<br/>
Yes, for supported public links. Paste or share the link, choose video or audio, and optionally convert audio to MP3, FLAC, Opus or M4A. Availability can vary by content, region and site changes.
</details>

<details>
<summary><strong>Does pause and resume survive a reboot?</strong></summary>
<br/>
Yes. Download checkpoints are stored on disk, so Rism can continue unfinished segments after the app closes or the phone restarts.
</details>

<details>
<summary><strong>Which APK should I download?</strong></summary>
<br/>
Choose <strong>arm64-v8a</strong> for most modern phones, <strong>armeabi-v7a</strong> for older 32-bit devices, and <strong>x86_64</strong> for emulators or Chromebooks.
</details>

<details>
<summary><strong>What permissions does Rism need?</strong></summary>
<br/>
Notifications on Android 13+, and install permission only when you choose to open an APK from Rism. On Android 10+, downloads use the system Downloads collection; a custom folder uses Android's folder picker instead of all-files access.
</details>

<details>
<summary><strong>What is the best free download manager for Android?</strong></summary>
<br/>
If you want multi-connection acceleration without ads, Rism combines up to 32 connections, torrent and magnet downloads, HLS/DASH streams, YouTube and Instagram link downloads, audio conversion and automatic categories in one free Android app.
</details>

<details>
<summary><strong>Can Rism replace ADM or 1DM?</strong></summary>
<br/>
Rism covers the core download-manager workflow of ADM and 1DM, adds more connections per file and built-in MP3, FLAC, Opus and M4A conversion, and shows no ads. It does not include a built-in browser; share or paste links instead.
</details>

<details>
<summary><strong>Does Rism work in the background with the screen off?</strong></summary>
<br/>
Yes. A foreground service with a live notification keeps downloads running with speed, progress and time remaining while the screen is off.
</details>

<div dir="rtl" align="right">

## ریسم؛ دانلود منیجر اندروید

**ریسم یک دانلود منیجر و شتاب‌دهنده دانلود رایگان، متن‌باز و بدون تبلیغ برای اندروید است** که با لایسنس اختصاصی خودش (Rism License) و به نام Rez منتشر می‌شود. فایل‌ها را با حداکثر **۳۲ اتصال هم‌زمان** دانلود می‌کند، توقف و ادامه دانلود حتی بعد از بستن برنامه یا ری‌استارت گوشی حفظ می‌شود و از لینک مستقیم، تورنت و مگنت، استریم HLS و DASH و لینک‌های یوتیوب و اینستاگرام پشتیبانی می‌کند.

- دانلود سریع‌تر با اتصال‌های موازی و جابه‌جایی بخش‌های کند
- تبدیل صدا روی گوشی به MP3، FLAC، Opus و M4A
- دسته‌بندی خودکار فایل‌ها در پوشه‌های APK، ویدیو، موسیقی و اسناد
- دانلود در پس‌زمینه با صفحه خاموش و اعلان زنده
- رابط فارسی و راست‌چین کامل، بدون تبلیغ، بدون حساب کاربری و بدون ردیاب

برای نصب، آخرین نسخه را از بخش Releases گیت‌هاب دانلود کنید؛ برای بیشتر گوشی‌های امروزی نسخه **arm64-v8a** مناسب است.

</div>

## Roadmap

- More granular stream output options
- Continued download-engine, conversion and interface performance work
- More translations and accessibility refinements

## Star Rism

If Rism saves you time, a GitHub star helps other Android users discover it.

<p align="center">
  <a href="https://github.com/ip-rez/Rism/stargazers"><img alt="Star Rism on GitHub" src="https://img.shields.io/github/stars/ip-rez/Rism?style=flat-square&logo=github&logoColor=white&label=Stars&labelColor=151822&color=7c6cff" /></a>
</p>

Found a bug or want to improve a translation? Read [CONTRIBUTING.md](CONTRIBUTING.md) and open an issue. Security reports go through [SECURITY.md](SECURITY.md), not a public issue.

<p align="center">
  <a href="https://github.com/ip-rez/Rism/releases/latest"><img alt="Download the latest Rism APK for Android" src="docs/assets/button-download.webp" width="300" /></a>
  <br/>
  <sub><strong>Rism</strong> — the free, ad-free Android download manager and accelerator.</sub>
</p>

## License

Rism is open source, © 2026 Rez (ip-rez), released under the [Rism License](LICENSE) — the project's own license, not MIT. You may use, copy, modify and redistribute the source code under that license, as long as the copyright and license notice stay with it. Third-party components keep their own licenses, documented in [THIRD_PARTY.md](THIRD_PARTY.md).
