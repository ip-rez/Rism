<div align="center">

<img src="docs/assets/banner-v3.webp" alt="Rism — a fast download manager and download accelerator for Android: up to 32 connections per file, pause and resume that survive a reboot, torrent and magnet links, no ads" width="100%" />

<p>
  An <strong>Android download manager</strong> and download accelerator with a Rust engine: up to <strong>32 connections</strong> per file, pause and resume that survive a reboot, <strong>torrent and magnet</strong> support, and <strong>HLS/DASH</strong> streams. No ads.
</p>

<p>
  <a href="https://github.com/ip-rez/Rism/releases/latest">
    <img alt="Latest release" src="https://img.shields.io/github/v/release/ip-rez/Rism?display_name=tag&sort=semver&style=flat-square&labelColor=151822&color=7c6cff" />
  </a>
  <a href="LICENSE">
    <img alt="License: proprietary, all rights reserved" src="https://img.shields.io/badge/license-All%20rights%20reserved-f87171?style=flat-square&labelColor=151822" />
  </a>
  <img alt="Android 7.0 and up, three ABIs" src="https://img.shields.io/badge/Android-7.0%2B%20%C2%B7%203%20ABIs-2fcbe6?style=flat-square&logo=android&logoColor=white&labelColor=151822" />
  <img alt="APK size 20 to 31 MB depending on ABI" src="https://img.shields.io/badge/APK-20%E2%80%9331%20MB-5cc8f0?style=flat-square&labelColor=151822" />
  <img alt="17 languages, including right-to-left" src="https://img.shields.io/badge/17%20languages-incl.%20RTL-a78bfa?style=flat-square&labelColor=151822" />
</p>

<p>
  <a href="https://github.com/ip-rez/Rism/releases/latest">
    <img alt="Download Rism for Android (APK)" src="docs/assets/button-download.webp" width="300" />
  </a>
</p>

<p>
  <a href="#download-and-install">Install</a> &middot;
  <a href="#screenshots">Screenshots</a> &middot;
  <a href="#features">Features</a> &middot;
  <a href="#how-it-works">How it works</a> &middot;
  <a href="#comparison">Compare</a> &middot;
  <a href="#faq">FAQ</a> &middot;
  <a href="#roadmap">Roadmap</a>
</p>

</div>

---

## Screenshots

Real screens from the Android build with a sample download list. File names and speeds are sample data. On a phone, swipe the tables sideways.

<table>
<tr>
<td align="center">
  <a href="docs/assets/shot-downloads.webp"><img src="docs/assets/shot-downloads.webp" alt="Rism Downloads screen in dark theme: status filters, category chips, and download cards with progress, speed, and time remaining" width="300" /></a><br/>
  <sub><strong>Downloads</strong> — filters, categories, live speeds</sub>
</td>
<td align="center">
  <a href="docs/assets/shot-speed.webp"><img src="docs/assets/shot-speed.webp" alt="Download details in dark theme: status, speed, time remaining, a live speed graph, and the number of connections" width="300" /></a><br/>
  <sub><strong>Speed graph</strong> — per-connection detail</sub>
</td>
<td align="center">
  <a href="docs/assets/shot-categories.webp"><img src="docs/assets/shot-categories.webp" alt="Categories screen in dark theme showing the 8 built-in categories, APK first" width="300" /></a><br/>
  <sub><strong>Categories</strong> — 8 built-in folders</sub>
</td>
</tr>
<tr>
<td align="center">
  <a href="docs/assets/shot-addurl.webp"><img src="docs/assets/shot-addurl.webp" alt="Add URL sheet in dark theme with an address field, a clipboard button, and a Download button" width="300" /></a><br/>
  <sub><strong>Add URL</strong> — paste a link or share to Rism</sub>
</td>
<td align="center">
  <a href="docs/assets/shot-settings.webp"><img src="docs/assets/shot-settings.webp" alt="Settings screen in dark theme: theme and accent choices, download folder, and a 1 to 32 connections slider" width="300" /></a><br/>
  <sub><strong>Settings</strong> — themes, 1–32 connections</sub>
</td>
<td align="center">
  <a href="https://github.com/ip-rez/Rism/releases/latest">
    <img src="docs/assets/icon-connections.webp" alt="" width="56" /><br/>
    <img alt="Download the signed Rism APK from GitHub Releases" src="docs/assets/button-download.webp" width="220" />
  </a><br/>
  <sub><strong>Free APK</strong> — Android 7.0+, 20–31 MB</sub>
</td>
</tr>
</table>

---

## Features

<table>
<tr>
<td width="50%">
  <img src="docs/assets/icon-connections.webp" alt="" width="34" />&nbsp;&nbsp;<strong>Up to 32 connections per file</strong><br/>
  Rism splits a file into byte ranges and downloads them in parallel, rebalancing when a segment slows down.
</td>
<td width="50%">
  <img src="docs/assets/icon-resume.webp" alt="" width="34" />&nbsp;&nbsp;<strong>Pause &amp; resume that survive a reboot</strong><br/>
  Progress is checkpointed to disk, so a dropped connection or a phone restart picks up where it left off.
</td>
</tr>
<tr>
<td>
  <img src="docs/assets/icon-torrent.webp" alt="" width="34" />&nbsp;&nbsp;<strong>Torrent &amp; magnet links</strong><br/>
  A built-in BitTorrent engine (librqbit) downloads torrents and magnets, with opt-in seeding.
</td>
<td>
  <img src="docs/assets/icon-stream.webp" alt="" width="34" />&nbsp;&nbsp;<strong>HLS &amp; DASH streams</strong><br/>
  Pick a quality in the Add sheet; the stream lands in <code>Video/</code> as one playable file with its subtitles inside. Live streams are not supported.
</td>
</tr>
<tr>
<td>
  <img src="docs/assets/icon-folders.webp" alt="" width="34" />&nbsp;&nbsp;<strong>8 automatic categories</strong><br/>
  APKs, video, music, images, archives, documents, and programs land in their own folders under <code>Download/Rism/</code>.
</td>
<td>
  <img src="docs/assets/icon-background.webp" alt="" width="34" />&nbsp;&nbsp;<strong>Runs with the screen off</strong><br/>
  A foreground service with an ongoing notification shows progress, speed, and time remaining.
</td>
</tr>
<tr>
<td>
  <img src="docs/assets/icon-share.webp" alt="" width="34" />&nbsp;&nbsp;<strong>Share-to-download &amp; clipboard</strong><br/>
  Tap Share in Chrome, Firefox, or Telegram and pick Rism, or paste a copied link.
</td>
<td>
  <img src="docs/assets/icon-opensource.webp" alt="" width="34" />&nbsp;&nbsp;<strong>Small, private, 17 languages</strong><br/>
  A Rust engine in a 20–31 MB APK. No ads, no trackers, no account, full right-to-left layout.
</td>
</tr>
</table>

**In detail**

- **Queues and a speed limit.** Group downloads into queues with their own concurrency and speed caps, and set a global bandwidth limit from the speed pill in the top bar.
- **HTTP/1.1 or HTTP/2.** Pick one socket per segment, or let Rism use HTTP/2 when the server offers it.
- **Install APKs from the list.** Tap a finished `.apk` to open it in the system installer; tap a folder to open it in your file manager.
- **Dark, light, and system themes.** Six accent colours, swipe to pause or delete, pull to refresh, and a reduced-motion option.

---

## Download and install

1. Get the APK from [**GitHub Releases**](https://github.com/ip-rez/Rism/releases/latest). The current release is **Rism 0.6-beta** (`v0.6.0-beta.1`): one APK per ABI, named `Rism-0.6-beta-<abi>.apk` — **arm64-v8a** for modern phones (26.0 MB), **armeabi-v7a** for older 32-bit devices (23.8 MB), **x86_64** for emulators and Chromebooks (26.6 MB).
2. Open it on a phone or tablet running **Android 7.0 or newer** and allow **Install unknown apps** when Android asks.
3. Copy a link in any app, or use **Share** and pick **Rism**, then tap **Start download**.
4. Updating is built in: **Settings &rarr; App updates** downloads the next release and installs it over the running app — your downloads, categories, and settings stay. A cut download continues from where it stopped, and every failure says what went wrong and what to do.

Rism is not on Google Play or any other store. GitHub Releases is the only official source. It asks for notifications on Android 13+ and for install permission the first time you open an APK from the list, and never for photos, media, or all-files access: on Android 10+ it saves through the system Downloads collection.

---

## How it works

A browser usually fetches a file over one connection. If the server limits each connection, or one link in a mobile network gets lossy, the whole file waits. Rism opens up to 32 connections to the same file, asks each for a different byte range, and rebalances when a segment slows down, so a slow segment never holds up the rest. You set the number in **Settings &rarr; Downloads** (default 8; presets 4, 8, 16, 32), and every card shows how many connections are actually active, because Rism respects the server's own limit.

Rism downloads direct `http(s)` and `ftp(s)` links to files, BitTorrent torrents and magnet links (DHT, tracker, and peer exchange; seeding is opt-in), and HLS/DASH streams. A stream is saved as one playable file with its subtitles embedded, filed under `Video/`; live streams error out instead of recording. Rism does not extract video from video-sharing websites; see the [roadmap](#roadmap).

---

## Comparison

Rism is a multi-connection file downloader that also handles torrents, not a video-extraction tool, so the table sticks to the download job. Figures come from each app's own store page or repository, and "not published" means the app states no number. On a phone, swipe the table sideways to see every column.

| | **Rism** | ADM | 1DM | Gopeed |
|---|:---:|:---:|:---:|:---:|
| **License** | Proprietary | Proprietary | Proprietary | GPL-3.0 |
| **Source published** | Yes, for inspection | No | No | Yes |
| **Ads** | None | Yes | Yes | None |
| **Parts per download** | 1&ndash;32 | 16 | Not published | Not published |
| **Engine** | Rust | Java | Java | Go |
| **Auto-sorted folders** | 8 + custom | Not published | Not published | Yes |
| **Built-in browser** | No | Yes | Yes | No |
| **Video-site extraction** | No | No | Yes | No |
| **Torrent / magnet** | Yes | Yes | Yes | Yes |

ADM and 1DM are long-standing download managers on Google Play with 100M+ and 50M+ installs, and both ship a browser and a torrent downloader; 1DM adds video-site extraction. Rism has no built-in browser and no video-site extraction yet. Pick Rism for a small, ad-free downloader for direct links and torrents, or one of the others if you need those extras today. Sources: [ADM on Google Play](https://play.google.com/store/apps/details?id=com.dv.adm), [1DM on Google Play](https://play.google.com/store/apps/details?id=idm.internet.download.manager), [Gopeed on GitHub](https://github.com/GopeedLab/gopeed).

---

## Categories

Finished files are sorted into one tree, `Download/Rism/`, so an APK downloader, a media saver, and an archive manager all work out of the box.

| Category | Files and destination |
|---|---|
| **APK** | `.apk` `.xapk` `.apks`<br/>`Download/Rism/APK/` |
| **Video** | `.mp4` `.mkv` `.webm` `.mov` `.avi` `.ts`<br/>`Download/Rism/Video/` |
| **Music** | `.mp3` `.flac` `.m4a` `.ogg` `.opus` `.wav`<br/>`Download/Rism/Music/` |
| **Images** | `.jpg` `.png` `.webp` `.gif` `.avif` `.heic`<br/>`Download/Rism/Images/` |
| **Compressed** | `.zip` `.rar` `.7z` `.tar` `.gz` `.xz` `.zst`<br/>`Download/Rism/Compressed/` |
| **Documents** | `.pdf` `.docx` `.epub` `.xlsx` `.pptx` `.txt`<br/>`Download/Rism/Documents/` |
| **Programs** | `.exe` `.msi` `.deb` `.appimage` `.bin` `.jar`<br/>`Download/Rism/Programs/` |
| **Other** | any other file type<br/>`Download/Rism/` |

Change the root in **Settings &rarr; Downloads &rarr; Downloads folder**. Every folder is visible in any Android file manager.

---

## Video and music downloads

Paste a link to a video page — YouTube, Instagram, Vimeo, Twitch, Reddit, TikTok and the other sites listed on the video panel — and Rism reads the page, offers the qualities, and files the finished file by what it really is: a video goes to **Video**, a song or sound-only download goes to **Music**. The same link asked for sound only lands in Music, asked for video it lands in Video.

On Android the engine is bundled inside the APK: CPython and QuickJS-ng (both permissively licensed, credited in THIRD_PARTY.md) run yt-dlp, which updates itself from inside the app — **Settings &rarr; Video engine**. Private or members-only posts need the site's cookies; Rism asks for them only when a site requires them and keeps them on the device. Some qualities need merging tracks or converting audio, which the Android build does not do: those rows say so instead of failing later.

---

## Languages

English &middot; فارسی &middot; العربية &middot; 简体中文 &middot; 日本語 &middot; Deutsch &middot; Español &middot; Français &middot; Italiano &middot; Português (Brasil) &middot; Русский &middot; Türkçe &middot; Čeština &middot; Ελληνικά &middot; Bahasa Indonesia &middot; Tiếng Việt &middot; বাংলা

Rism follows your system language. Switch any time in **Settings &rarr; General &rarr; Language**. Persian and Arabic get a full right-to-left layout. Translations are welcome: see [CONTRIBUTING.md](CONTRIBUTING.md).

---

## FAQ

<details>
<summary><strong>Is Rism free, and is it really open source?</strong></summary>
<br/>
Rism is free to install and use from this repository's Releases, and the source is published here for inspection. It is not open-source in the license sense: copying, modifying, or redistributing the code or the APKs is reserved (see [LICENSE](LICENSE)). There is no paid tier, no pro version, and no advertising.
</details>

<details>
<summary><strong>Will 32 connections make every download faster?</strong></summary>
<br/>
No. Multi-connection download acceleration helps when a server limits each connection or when the route is lossy. On an already-saturated link, or on a server that rejects range requests, the gain is small, and Rism falls back to a single connection on those servers. Set the number that works for you; 8 is a sensible default.
</details>

<details>
<summary><strong>Can Rism download torrents and magnet links?</strong></summary>
<br/>
Yes. Rism ships a built-in BitTorrent engine (librqbit ported to Android, no OpenSSL) that handles `.torrent` files and magnet links over DHT, trackers, and peer exchange. Seeding is opt-in. As with any torrent client, only download content you have the right to download.
</details>

<details>
<summary><strong>Can Rism download HLS or DASH streams?</strong></summary>
<br/>
Yes, with limits. Pick a quality in the Add URL sheet and Rism fetches the stream segments in parallel. The result is a single playable file with the subtitles embedded, sorted into `Video/`; live streams error out rather than record. Rism still does not extract videos from video-sharing websites; that is on the [roadmap](#roadmap).
</details>

<details>
<summary><strong>Does Rism work as an IDM alternative on Android?</strong></summary>
<br/>
For direct file links and torrents, yes: multi-connection acceleration, pause and resume, speed limits, queues, and automatic categories are all there. IDM's browser-integration and video-grabbing features are not. Rism takes links by share or paste instead of by catching them in a browser.
</details>

<details>
<summary><strong>Where do files go?</strong></summary>
<br/>
Into the public `Download/Rism/` tree, sorted into `APK/`, `Video/`, `Music/`, `Images/`, `Compressed/`, `Documents/`, and `Programs/`. Files that match no category go straight into `Download/Rism/`. On Android 10 and newer Rism writes through the system Downloads collection, so it needs no storage permission.
</details>

<details>
<summary><strong>Does pause and resume survive a dropped connection or a reboot?</strong></summary>
<br/>
Yes. Running downloads checkpoint their byte ranges to disk and flush them, so resuming never re-downloads a finished segment. That includes after the app is killed or the phone restarts.
</details>

<details>
<summary><strong>Does it keep downloading when the screen is off?</strong></summary>
<br/>
Yes, while downloads run Rism holds a partial wake lock and shows an ongoing notification. Some OEM battery savers still kill background apps; if that happens, exempt Rism in your battery settings.
</details>

<details>
<summary><strong>How do I send a link from Chrome, Telegram, or another app?</strong></summary>
<br/>
Tap **Share** on the link and choose **Rism**, or copy it and tap the **Clipboard** button in Rism's Add URL sheet.
</details>

<details>
<summary><strong>Why is the APK 20–31 MB when other managers are much larger?</strong></summary>
<br/>
The engine is Rust compiled for size (`opt-level = "s"`, Thin LTO, stripped), the UI is a single touch-first front-end shrunk by R8, and nothing else is bundled. Each of the three ABIs ships as its own APK: `armeabi-v7a` 20.2 MB, `arm64-v8a` 28.5 MB, `x86_64` 31.0 MB.
</details>

<details>
<summary><strong>Which permissions does Rism ask for?</strong></summary>
<br/>
Notifications on Android 13+, the install-packages permission the first time you open an APK from the list, and nothing for storage on Android 10+, because it saves through the system Downloads collection. A custom folder uses the system folder picker instead of all-files access.
</details>

---

## Roadmap

Shipped:

- [x] Touch-first Android UI: bottom navigation, swipeable cards, bottom sheets
- [x] Multi-connection Rust engine (1&ndash;32 connections) with bundled Mozilla WebPKI HTTPS
- [x] Pause, resume, disk checkpoints, live speed graph and segment map
- [x] Android **Share**-to-download and one-tap clipboard paste
- [x] 8 automatic categories under `Download/Rism/`
- [x] 17 languages, including full Persian and Arabic RTL
- [x] Foreground service with live notification and a partial wake lock
- [x] Saving to public `Download/Rism/` through MediaStore on Android 10+, plus a folder picker
- [x] BitTorrent / magnet support (librqbit, DHT, opt-in seeding)
- [x] HLS / DASH stream downloading with a quality picker (one playable file, subtitles inside, no live recording)
- [x] Multi-ABI builds: `arm64-v8a`, `armeabi-v7a`, `x86_64`

Planned, not in the app yet:

- [ ] Video-site extraction
- [ ] More granular stream output options

---

## Star Rism

If Rism saves you time, a star helps other people find it. It takes one click and tells GitHub's search and topic pages that the project is worth a look.

<p align="center">
  <a href="https://github.com/ip-rez/Rism/stargazers"><img alt="Star Rism on GitHub" src="https://img.shields.io/github/stars/ip-rez/Rism?style=flat-square&logo=github&logoColor=white&label=Stars&labelColor=151822&color=7c6cff" /></a>
</p>

Found a bug or want a translation? Read [CONTRIBUTING.md](CONTRIBUTING.md) and open an issue. Security reports go to [SECURITY.md](SECURITY.md); please don't open them publicly.

---

## License

Rism is © 2026 Rez (ip-rez). It is free to download and use; copying, modifying, or redistributing the code or the APKs needs prior written permission — see [LICENSE](LICENSE). The third-party components Rism builds on keep their own licenses, documented in [THIRD_PARTY.md](THIRD_PARTY.md).
