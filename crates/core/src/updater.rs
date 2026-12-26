//! The in-app updater's decisions, pure and testable: which release is newer, which APK is
//! this device's, and which addresses may be downloaded from. The network, the package
//! check and the installer live in the app shell; this is the part that must be right.

use std::cmp::Ordering;

/// The repository releases are read from. Never another one.
pub const RELEASES_API: &str = "https://api.github.com/repos/ip-rez/Rism/releases/latest";
/// The only hosts an update may be downloaded from.
pub const ALLOWED_HOSTS: &[&str] = &["github.com", "objects.githubusercontent.com", "release-assets.githubusercontent.com"];

/// A release as the GitHub API describes it (the fields the updater reads).
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
pub struct Release {
    pub tag_name: String,
    pub name: Option<String>,
    pub body: Option<String>,
    pub published_at: Option<String>,
    pub draft: Option<bool>,
    pub prerelease: Option<bool>,
    pub assets: Vec<Asset>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
pub struct Asset {
    pub name: String,
    pub size: u64,
    pub browser_download_url: String,
    pub digest: Option<String>,
}

/// Which build a device runs, as Android names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Abi {
    Arm64,
    ArmV7,
    X86_64,
}

impl Abi {
    /// `Build.SUPPORTED_ABIS[0]`, as the shell reports it.
    pub fn from_android(s: &str) -> Option<Self> {
        match s {
            "arm64-v8a" => Some(Abi::Arm64),
            "armeabi-v7a" | "armeabi" => Some(Abi::ArmV7),
            "x86_64" | "x86" => Some(Abi::X86_64),
            _ => None,
        }
    }

    /// The ABI as the release's asset names carry it. The workflow names this beta line's
    /// files `Rism-0.5-beta-arm64-v8a.apk`, so the full Android token is the matcher; the
    /// legacy line's `-arm64-` shape still matches through [`Abi::android_token`]'s arm64-v8a
    /// alternative in `is_allowed_asset`.
    pub fn asset_token(self) -> &'static str {
        match self {
            Abi::Arm64 => "arm64-v8a",
            Abi::ArmV7 => "armeabi-v7a",
            Abi::X86_64 => "x86_64",
        }
    }

    /// The ABI as Android names it (`Build.SUPPORTED_ABIS`).
    pub fn android_token(self) -> &'static str {
        match self {
            Abi::Arm64 => "arm64-v8a",
            Abi::ArmV7 => "armeabi-v7a",
            Abi::X86_64 => "x86_64",
        }
    }
}

/// A version. Two shapes exist in this product's history:
///
/// * the legacy line `1.3.4-android.87` → core `[1, 3, 4]`, channel `android`, build `[87]`;
/// * the beta line `0.1.0-beta.1` / display `0.1-beta` / `0.1-beta.2` → core `[0, 1, 0]`,
///   channel `beta`, build `[1]` / `[]` / `[2]`.
///
/// The channels are ranked so an upgrade never walks backwards across lines: a beta is
/// newer than anything of the legacy `android` line (which ended at `1.3.4-android.87`),
/// a final (no channel) release outranks a beta of the same core numbers. Within a channel
/// the core numbers decide (zero-padded, so `0.1.10` > `0.1.9`), then the build numbers
/// (`android.100` > `android.99`; `0.1-beta.2` > `0.1-beta`). Unparseable input parses as
/// nothing, and `None` never compares as an update.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    pub numbers: Vec<u64>,
    pub channel: Channel,
    pub build: Vec<u64>,
}

/// The release line a version belongs to, ranked by recency of the product's history.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Channel {
    /// The old `x.y.z-android.N` line: ranked lowest so beta.1 outranks it and no legacy
    /// release can ever be offered as an "update" to a beta install.
    LegacyAndroid,
    /// The `0.1.0-beta.N` line (`0.1-beta` for the first one, whose counter is implicit).
    Beta,
    /// A final release (no pre-release segment): outranks a beta of the same core numbers.
    Final,
}

impl Version {
    pub fn parse(s: &str) -> Option<Self> {
        let s = s.trim().trim_start_matches('v');
        if s.is_empty() {
            return None;
        }
        // Split the core numbers off the rest: `1.3.4-android.87`, `0.1.0-beta.1`, `0.1-beta`.
        let (core, rest) = s.split_once('-').unwrap_or((s, ""));
        let mut numbers: Vec<u64> = core
            .split('.')
            .map(|p| p.parse::<u64>().ok())
            .collect::<Option<_>>()?;
        if numbers.is_empty() {
            return None;
        }
        // The rest is `-<channel>.<build...>` when a channel is named.
        let (channel, mut build) = match rest.split_once('.') {
            Some((name, builds)) => {
                let channel = match name {
                    "android" => Channel::LegacyAndroid,
                    "beta" => Channel::Beta,
                    _ => return None,
                };
                let build: Vec<u64> = builds
                    .split('.')
                    .map(|p| p.parse::<u64>().ok())
                    .collect::<Option<Vec<u64>>>()?;
                (channel, build)
            }
            // `1.3.4-android` (no build number) or a bare final version (`1.0`).
            None => match rest {
                "android" => (Channel::LegacyAndroid, Vec::new()),
                "beta" => (Channel::Beta, Vec::new()),
                "" => (Channel::Final, Vec::new()),
                _ => return None,
            },
        };
        // Normalize so one release's display and SemVer forms are the same version:
        // a missing patch number is 0 (`0.1-beta` = `0.1.0-beta`), and the first beta's
        // implicit counter is 1 (`0.1-beta` = `0.1.0-beta.1`).
        if numbers.len() < 3 {
            numbers.resize(3, 0);
        }
        if channel == Channel::Beta && build.is_empty() {
            build.push(1);
        }
        Some(Version { numbers, channel, build })
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        // The release line decides first: beta outranks the ended legacy line, a final
        // release outranks a beta. Everything else is numbers.
        if self.channel != other.channel {
            return self.channel.cmp(&other.channel);
        }
        let n = self.numbers.len().max(other.numbers.len());
        for i in 0..n {
            // A version that stops early is the lower: 1.3 < 1.3.1.
            let a = self.numbers.get(i).copied();
            let b = other.numbers.get(i).copied();
            match (a, b) {
                (Some(x), Some(y)) if x != y => return x.cmp(&y),
                (Some(_), None) => return Ordering::Greater,
                (None, Some(_)) => return Ordering::Less,
                _ => {}
            }
        }
        // Same core numbers: the build number decides (a later build of the same release is
        // newer). One without a build number is the release itself, i.e. older.
        let m = self.build.len().max(other.build.len());
        for i in 0..m {
            let a = self.build.get(i).copied();
            let b = other.build.get(i).copied();
            match (a, b) {
                (Some(x), Some(y)) if x != y => return x.cmp(&y),
                (Some(_), None) => return Ordering::Greater,
                (None, Some(_)) => return Ordering::Less,
                _ => {}
            }
        }
        Ordering::Equal
    }
}

/// The asset this device should install from `release`, if it carries one: an APK whose name
/// names this ABI, not a draft or a prerelease. `None` when there is nothing for this device.
pub fn pick_asset(release: &Release, abi: Abi) -> Option<&Asset> {
    if release.draft.unwrap_or(false) || release.prerelease.unwrap_or(false) {
        return None;
    }
    release
        .assets
        .iter()
        .find(|a| is_allowed_asset(a, abi))
}

fn is_allowed_asset(a: &Asset, abi: Abi) -> bool {
    let name = a.name.to_ascii_lowercase();
    // The tokens release assets have carried: the beta line names files with the full
    // Android token (`-arm64-v8a-`), the legacy line with the short one (`-arm64-`).
    // `arm64` never matches `armeabi-v7a`, and the other way round.
    // The token is either wrapped in dashes or ends the name before ".apk".
    let stem = name.strip_suffix(".apk").unwrap_or(&name);
    let mut tokens = vec![format!("-{}-", abi.asset_token()), format!("-{}-", abi.android_token())];
    if abi == Abi::Arm64 {
        tokens.push("-arm64-".to_string());
    }
    let names_abi = tokens.iter().any(|t| name.contains(t.as_str()))
        || [abi.asset_token(), abi.android_token()].iter().any(|t| stem.ends_with(&format!("-{t}")));
    names_abi && name.ends_with(".apk") && allowed_url(&a.browser_download_url)
}

/// Whether an update may be downloaded from `url`: HTTPS, and a host of the project's own
/// release storage. Anything else (another repository, another owner, plain HTTP) is refused,
/// whatever the API said.
pub fn allowed_url(url: &str) -> bool {
    let Ok(u) = url::Url::parse(url) else {
        return false;
    };
    if u.scheme() != "https" {
        return false;
    }
    let Some(host) = u.host_str() else {
        return false;
    };
    let host = host.to_ascii_lowercase();
    if host == "github.com" {
        // Only this repository's releases.
        return u.path().starts_with("/ip-rez/Rism/releases/download/");
    }
    ALLOWED_HOSTS.contains(&host.as_str())
}

/// A newer release, with the APK for this device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Update {
    pub version: String,
    pub notes: String,
    pub published_at: Option<String>,
    pub asset: Asset,
}

pub fn find_update(release: &Release, current: &str, abi: Abi) -> Option<Update> {
    let latest = Version::parse(&release.tag_name)?;
    let mine = Version::parse(current)?;
    if latest <= mine {
        return None;
    }
    let asset = pick_asset(release, abi)?;
    Some(Update {
        version: release.tag_name.trim_start_matches('v').to_string(),
        notes: whats_new(release.body.as_deref()),
        published_at: release.published_at.clone(),
        asset: asset.clone(),
    })
}

/// 0.8 (bug 8): the part of a release note the UPDATE SHEET shows — `## What's new` up to
/// the next heading, and nothing else. The release body also carries the build facts (the
/// commit, the package id, per-ABI sizes, the workflow run): 0.7 showed all of it in the
/// sheet under "What's new". A body with no such heading is shown whole (a release written
/// before this rule, as 0.7's, whose note opens with the user's part).
pub fn whats_new(body: Option<&str>) -> String {
    let body = body.unwrap_or("").trim();
    if body.is_empty() {
        return String::new();
    }
    let all: Vec<&str> = body.lines().collect();
    let start = match all.iter().position(|l| l.trim().eq_ignore_ascii_case("## what's new")) {
        Some(i) => i,
        None => return body.to_string(),
    };
    let rest = &all[start + 1..];
    let end = rest
        .iter()
        .position(|l| l.trim_start().starts_with('#'))
        .unwrap_or(rest.len());
    std::iter::once(all[start])
        .chain(rest[..end].iter().copied())
        .map(|l| format!("{l}\n"))
        .collect::<String>()
        .trim()
        .to_string()
}

/// The bytes a size claim says: GitHub gives `digest: "sha256:<hex>"` on newer assets.
pub fn expected_sha256(asset: &Asset) -> Option<String> {
    asset
        .digest
        .as_deref()
        .and_then(|d| d.strip_prefix("sha256:"))
        .map(str::to_ascii_lowercase)
        .filter(|h| h.len() == 64 && h.chars().all(|c| c.is_ascii_hexdigit()))
}

// ---- checking and downloading -----------------------------------------------------------------

/// What a check found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Check {
    /// The device has the newest version.
    UpToDate,
    /// A newer release, with an APK for this device.
    Update(Box<Update>),
    /// The check could not be made (offline, filtered, rate-limited). Quiet for an automatic
    /// check; shown, with a way forward, for one the user asked for.
    Unavailable(String),
}

/// The last check's answer, kept between launches: the `ETag` makes GitHub answer `304` for an
/// unchanged release without spending a request of the rate limit.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Cache {
    pub etag: Option<String>,
    pub checked_at_ms: Option<u64>,
    /// The update the last check found, if it did: one the app died before the user acted on
    /// is offered again at the next start (a `304` re-emits it, too).
    #[serde(default)]
    pub last_found: Option<StoredUpdate>,
}

/// An update the cache remembers between starts: enough to offer it again (and to download
/// it again) without another API request. The release notes and the date are part of that:
/// a `304` re-offers the update from here, and the sheet shows "What's new" from it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct StoredUpdate {
    pub version: String,
    pub name: String,
    pub size: u64,
    pub url: String,
    pub digest: Option<String>,
    /// The release body. `#[serde(default)]` so a cache written before this field loads.
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub published_at: Option<String>,
}

impl StoredUpdate {
    pub fn of(update: &Update) -> Self {
        Self {
            version: update.version.clone(),
            name: update.asset.name.clone(),
            size: update.asset.size,
            url: update.asset.browser_download_url.clone(),
            digest: update.asset.digest.clone(),
            notes: update.notes.clone(),
            published_at: update.published_at.clone(),
        }
    }

    /// Whether this remembered update is still newer than `current`.
    pub fn still_newer_than(&self, current: &str) -> bool {
        match (Version::parse(&self.version), Version::parse(current)) {
            (Some(a), Some(b)) => a > b,
            _ => false,
        }
    }

    /// The update again, as a check found it: with its notes and its date, which the sheet
    /// shows on "What's new". (They used to be dropped here, so every check after the first
    /// — GitHub answers `304` from the ETag — said "No notes for this release".)
    pub fn to_update(&self) -> Update {
        Update {
            version: self.version.clone(),
            notes: self.notes.clone(),
            published_at: self.published_at.clone(),
            asset: Asset {
                name: self.name.clone(),
                size: self.size,
                browser_download_url: self.url.clone(),
                digest: self.digest.clone(),
            },
        }
    }
}

/// How long an automatic check's answer stands: at most one check a day.
pub const AUTO_CHECK_EVERY_MS: u64 = 24 * 60 * 60 * 1000;

/// Whether an automatic check is due (`now` in ms since the epoch).
pub fn auto_check_due(cache: &Cache, now_ms: u64) -> bool {
    match cache.checked_at_ms {
        Some(at) => now_ms.saturating_sub(at) >= AUTO_CHECK_EVERY_MS,
        None => true,
    }
}

/// Asks GitHub for the latest release. `client` is the app's own (its TLS, its proxy).
pub async fn check(
    client: &reqwest::Client,
    cache: &Cache,
    current: &str,
    abi: Abi,
) -> (Check, Cache) {
    let mut req = client
        .get(RELEASES_API)
        .header(reqwest::header::ACCEPT, "application/vnd.github+json")
        .header(reqwest::header::USER_AGENT, "Rism-Android-Updater");
    if let Some(etag) = &cache.etag {
        req = req.header(reqwest::header::IF_NONE_MATCH, etag);
    }
    let mut fresh = Cache::default();
    let resp = match req.send().await {
        Ok(r) => r,
        Err(e) => return (Check::Unavailable(describe(&e)), cache.clone()),
    };
    let etag = resp
        .headers()
        .get(reqwest::header::ETAG)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    if resp.status() == reqwest::StatusCode::NOT_MODIFIED {
        // The release is the one seen before, and it was no update then (or the user would
        // have it): nothing new.
        fresh = Cache {
            etag: etag.or_else(|| cache.etag.clone()),
            checked_at_ms: Some(now_ms()),
            last_found: cache.last_found.clone(),
        };
        // An update found before (the app died first, or the user put it off) stands.
        return match cache.last_found.as_ref() {
            Some(found) if found.still_newer_than(current) => {
                (Check::Update(Box::new(found.to_update())), fresh)
            }
            _ => (Check::UpToDate, fresh),
        };
    }
    if resp.status() == reqwest::StatusCode::FORBIDDEN || resp.status() == reqwest::StatusCode::TOO_MANY_REQUESTS {
        // GitHub's rate limit for anonymous callers: an hour, then it lifts. Say nothing
        // about updates until then rather than "up to date".
        return (Check::Unavailable("rate limited".into()), cache.clone());
    }
    if !resp.status().is_success() {
        return (Check::Unavailable(format!("HTTP {}", resp.status())), cache.clone());
    }
    let release: Release = match resp.json().await {
        Ok(r) => r,
        Err(e) => return (Check::Unavailable(describe(&e)), cache.clone()),
    };
    fresh = Cache { etag, checked_at_ms: Some(now_ms()), last_found: None };
    match find_update(&release, current, abi) {
        Some(u) => {
            fresh.last_found = Some(StoredUpdate::of(&u));
            (Check::Update(Box::new(u)), fresh)
        }
        None => (Check::UpToDate, fresh),
    }
}

/// [`download`] for the tests: with the host the local stand-in server runs on.
pub async fn download_for_test(
    client: &reqwest::Client,
    update: &Update,
    dest: &std::path::Path,
    on_progress: Progress,
) -> Result<std::path::PathBuf, String> {
    let host = reqwest::Url::parse(&update.asset.browser_download_url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_string))
        .unwrap_or_default();
    let extra: Vec<&str> = vec![host.as_str()];
    download_allowed_from(client, update, dest, on_progress, &extra).await
}

/// A network failure in words a person can act on.
fn describe(e: &reqwest::Error) -> String {
    if e.is_timeout() {
        "timed out".into()
    } else if e.is_connect() {
        "no connection".into()
    } else {
        e.to_string()
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Downloads the update's APK to `dest` (a `.part` beside it, renamed when whole), reporting
/// progress through `on_progress(downloaded, total)`. Verifies the size, and the sha256 when
/// the release gives one, before the file is left in place: a tampered or truncated download
/// is refused, never installed.
pub type Progress = Box<dyn FnMut(u64, u64) + Send>;

pub async fn download(
    client: &reqwest::Client,
    update: &Update,
    dest: &std::path::Path,
    on_progress: Progress,
) -> Result<std::path::PathBuf, String> {
    download_allowed_from(client, update, dest, on_progress, &[]).await
}

/// [`download`] with extra hosts the caller may take the APK from: none but the project's
/// release storage, except in tests that stand in for it with a local server.
pub async fn download_allowed_from(
    client: &reqwest::Client,
    update: &Update,
    dest: &std::path::Path,
    mut on_progress: Progress,
    extra_hosts: &[&str],
) -> Result<std::path::PathBuf, String> {
    let trust = |url: &str| allowed_url(url) || extra_hosts.iter().any(|h| url.contains(&format!("://{h}/")) || url.contains(&format!("://{h}:")));
    if !trust(&update.asset.browser_download_url) {
        return Err("the update's address is not one Rism downloads from".into());
    }
    use tokio::io::AsyncWriteExt;
    let part = part_path(dest);
    // What a previous, interrupted attempt left: its bytes are resumed from, never repeated.
    let already = tokio::fs::metadata(&part).await.map(|m| m.len()).unwrap_or(0);
    let mut req = client
        .get(&update.asset.browser_download_url)
        .header(reqwest::header::USER_AGENT, "Rism-Android-Updater");
    if already > 0 {
        req = req.header(reqwest::header::RANGE, format!("bytes={already}-"));
    }
    let mut resp = req
        .send()
        .await
        .map_err(|e| format!("could not reach the update: {}", describe(&e)))?;
    // A redirect leaves github.com for its release storage: follow only to the allowed hosts.
    if !trust(resp.url().as_str()) {
        return Err(format!("the update came from an unexpected address: {}", resp.url()));
    }
    // 206: the server kept our place and sends the rest. 200: it ignored the Range and sends
    // everything, so the saved bytes are of no use and the file starts over — the one case
    // where "from the beginning" is honest.
    if !resp.status().is_success() && resp.status() != reqwest::StatusCode::PARTIAL_CONTENT {
        return Err(format!("the update could not be downloaded (HTTP {})", resp.status()));
    }
    let resumed = resp.status() == reqwest::StatusCode::PARTIAL_CONTENT && already > 0;
    let mut downloaded: u64 = if resumed { already } else { 0 };
    let mut hasher = Sha256::new();
    if resumed {
        // The checksum is over the whole file: hash what was saved before adding to it.
        use tokio::io::AsyncReadExt;
        let mut saved = tokio::fs::File::open(&part)
            .await
            .map_err(|e| format!("could not read the saved download: {e}"))?;
        let mut buf = vec![0u8; 256 * 1024];
        loop {
            let n = saved
                .read(&mut buf)
                .await
                .map_err(|e| format!("could not read the saved download: {e}"))?;
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
        }
    }
    // What the download must add up to: the size the release declares (the API's), and else
    // what the server says. A declared size wins: a server that answers with less, and says
    // so, still gave less than the release.
    let total = (update.asset.size > 0)
        .then_some(update.asset.size)
        .or_else(|| resp.content_length().map(|c| c + downloaded));
    let mut file = open_part(&part, resumed).await?;
    loop {
        let bytes = match reqwest::Response::chunk(&mut resp).await {
            Ok(Some(b)) => b,
            Ok(None) => break,
            Err(e) => {
                drop(file);
                // The part stays: the next call resumes from it.
                return Err(format!("the download stopped: {}", describe(&e)));
            }
        };
        hasher.update(&bytes);
        file.write_all(&bytes)
            .await
            .map_err(|e| format!("could not write the update: {}", disk_words(&e)))?;
        downloaded += bytes.len() as u64;
        on_progress(downloaded, total.unwrap_or(0));
    }
    file.flush().await.map_err(|e| format!("could not write the update: {e}"))?;
    drop(file);
    if let Some(t) = total
        && downloaded != t
    {
        // Short of the whole file: the part may still be resumed (a cut-off connection), so
        // it stays — unless it is MORE than the file (a server that misreports): then it is
        // not the file at all and goes.
        if downloaded > t {
            let _ = tokio::fs::remove_file(&part).await;
        }
        return Err(format!("the download is incomplete: {} of {} bytes", downloaded, t));
    }
    if let Some(want) = expected_sha256(&update.asset) {
        let got = hex::encode(hasher.finalize());
        if got != want {
            let _ = tokio::fs::remove_file(&part).await;
            return Err("the update's checksum does not match: it was not installed".into());
        }
    }
    tokio::fs::rename(&part, dest).await.map_err(|e| format!("could not keep the update: {e}"))?;
    Ok(dest.to_path_buf())
}

/// A download that was paused, as far as the disk knows it (1.2). The UI's memory of a
/// paused update does not outlive the page, and this process's memory of it does not outlive
/// the process; its `.part` and the release it belongs to do. Read from the disk, never
/// remembered: a part that was deleted is not a paused download. Pure over its inputs.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PausedOnDisk {
    pub version: String,
    pub received: u64,
    pub total: u64,
}

pub fn paused_on_disk(update: Option<&Update>, dir: &std::path::Path) -> Option<PausedOnDisk> {
    let update = update?;
    let dest = dir.join(format!("rism-{}.apk", update.version));
    let received = std::fs::metadata(part_path(&dest)).ok()?.len();
    // Nothing on disk is not a paused download: the sheet would show "Resume" at 0 %.
    (received > 0 && update.asset.size > 0).then_some(PausedOnDisk {
        version: update.version.clone(),
        received: received.min(update.asset.size),
        total: update.asset.size,
    })
}

/// The updater's Pause, as one switch the shell sets and reads (1.0.0, the phone's
/// Pause/Resume bug). It is a `watch` channel: a download in flight waits on it and ends the
/// moment it is set, keeping its part for the resume.
///
/// The rule that was wrong on the phone: `watch::Sender::send` writes NOTHING while no
/// receiver is left, and a download that ended (paused) takes its receiver with it. So "clear
/// the pause before the next download" was a silent no-op, the pause stayed set for good, and
/// every Resume came back "paused" at once — Cancel too, until the app's data was cleared and
/// the process with it. [`PauseSwitch::clear_before_download`] writes the value whether
/// anyone is listening or not.
#[derive(Debug, Clone)]
pub struct PauseSwitch(tokio::sync::watch::Sender<bool>);

impl PauseSwitch {
    /// A switch that is not paused.
    pub fn new() -> Self {
        Self(tokio::sync::watch::channel(false).0)
    }

    /// The user pressed Pause: the download in flight, if any, ends and keeps its part. A
    /// press with nothing in flight is not remembered (it must not pause the NEXT download).
    pub fn press(&self) {
        let _ = self.0.send(true);
    }

    /// Clears a pause left over from an earlier download (so it cannot stop this one), and
    /// gives what the download waits on: resolved as soon as the user pauses.
    pub fn clear_before_download(&self) -> tokio::sync::watch::Receiver<bool> {
        self.0.send_replace(false);
        self.0.subscribe()
    }
}

/// How often the download's progress crosses the bridge to the UI (1.2, performance).
pub const PROGRESS_EVERY_MS: u64 = 100;

/// Lets a progress report through at most once every `every_ms`, and always the one that
/// completes the file. The core reports after EVERY chunk it reads (500–4000 for one APK on a
/// fast line); each one used to cross the bridge and re-render the sheet. Pure over the clock
/// it is handed — the tests drive it.
#[derive(Debug)]
pub struct ProgressGate {
    every_ms: u64,
    last_ms: Option<u64>,
}

impl ProgressGate {
    pub fn new(every_ms: u64) -> Self {
        Self { every_ms, last_ms: None }
    }

    /// `now` is milliseconds since the epoch.
    pub fn lets_pass(&mut self, received: u64, total: u64, now: u64) -> bool {
        let complete = total > 0 && received >= total;
        if !complete && let Some(last) = self.last_ms && now.saturating_sub(last) < self.every_ms {
            return false;
        }
        self.last_ms = Some(now);
        true
    }
}

/// Removes every finished update APK directly under `dir` — nothing else (1.2). The update
/// file must not outlive its install ("the app gets heavier and heavier"). Called once at
/// startup, so the first run of a new version clears what the old process could not (it was
/// replaced while installing). A `.part` is NOT touched: it is a paused download's bytes,
/// which the next start finds again with [`paused_on_disk`] and resumes. Pure over its
/// folder. Returns how many files went.
pub fn sweep_updates_dir(dir: &std::path::Path) -> usize {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    entries
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().to_ascii_lowercase().ends_with(".apk"))
        .filter(|e| e.path().is_file() && std::fs::remove_file(e.path()).is_ok())
        .count()
}

/// Where the bytes land before they are whole.
pub fn part_path(dest: &std::path::Path) -> std::path::PathBuf {
    let mut part = dest.as_os_str().to_os_string();
    part.push(".part");
    std::path::PathBuf::from(part)
}

/// Opens the part for writing: appended to when resuming, created fresh otherwise.
async fn open_part(part: &std::path::Path, append: bool) -> Result<tokio::fs::File, String> {
    let mut opts = tokio::fs::OpenOptions::new();
    opts.write(true).create(true);
    if append {
        opts.append(true);
    } else {
        opts.truncate(true);
    }
    opts.open(part)
        .await
        .map_err(|e| format!("could not write the update: {}", disk_words(&e)))
}

/// A disk error in words the user can act on. `28` is Linux's/Android's ENOSPC: no space
/// left on the device (the one disk failure that is the user's to fix).
fn disk_words(e: &std::io::Error) -> String {
    if e.raw_os_error() == Some(28) {
        "no space left on the device".to_string()
    } else {
        e.to_string()
    }
}

use sha2::{Digest, Sha256};

#[cfg(test)]
mod tests {
    use super::*;

    fn release(tag: &str, assets: Vec<Asset>) -> Release {
        Release {
            tag_name: tag.into(),
            name: None,
            body: Some("## What's new\n- HLS fix".into()),
            published_at: Some("2026-12-21T16:00:00Z".into()),
            draft: Some(false),
            prerelease: Some(false),
            assets,
        }
    }

    fn asset(name: &str, url: &str) -> Asset {
        Asset { name: name.into(), size: 29_000_000, browser_download_url: url.into(), digest: None }
    }

    const URL: &str = "https://github.com/ip-rez/Rism/releases/download/v1.3.4-android.88/Rism-v1.3.4-android.88-arm64-release.apk";

    #[test]
    fn versions_compare_by_number_not_text() {
        let v = |s: &str| Version::parse(s).unwrap();
        assert!(v("1.3.10") > v("1.3.9"), "10 > 9 as numbers");
        assert!(v("1.3.4-android.100") > v("1.3.4-android.99"));
        assert!(v("1.3.4-android.87") > v("1.3.4-android.86"), "a later build is newer");
        assert!(v("1.4.0") > v("1.3.9-android.200"), "the version outranks the build");
        assert!(v("1.3") < v("1.3.1"));
        assert_eq!(v("v1.3.4-android.87"), v("1.3.4-android.87"), "a leading v is nothing");
        assert!(Version::parse("").is_none() && Version::parse("x.y").is_none());
    }

    #[test]
    fn the_beta_line_outranks_the_ended_legacy_line() {
        let v = |s: &str| Version::parse(s).unwrap();
        // The phase's core guarantee: the first beta is newer than the last legacy release.
        assert!(v("0.1.0-beta.1") > v("1.3.4-android.87"));
        assert!(v("0.1-beta") > v("1.3.4-android.87"), "the display form parses the same");
        assert_eq!(v("0.1-beta"), v("0.1.0-beta.1"), "display and SemVer of one release are equal");
        // Betas grow along their own line, counter implicit on the first.
        assert!(v("0.1-beta.2") > v("0.1-beta"));
        assert!(v("0.1.0-beta.2") > v("0.1.0-beta.1"));
        assert!(v("0.1-beta.10") > v("0.1-beta.9"), "10 > 9 as numbers, not text");
        // The same beta is never an update; a legacy release is never a downgrade offer.
        assert_eq!(v("0.1-beta"), v("0.1-beta"));
        assert!(v("1.3.4-android.88") < v("0.1-beta"), "no legacy release can follow a beta");
        // A final release outranks a beta of the same core numbers.
        assert!(v("0.1.0") > v("0.1.0-beta.9"));
        // A named channel must be one we ship; anything else is unparseable.
        assert!(Version::parse("0.1-nightly.1").is_none());
        assert!(Version::parse("0.1-beta.x").is_none());
    }

    #[test]
    fn the_devices_own_apk_is_picked() {
        let r = release(
            "v1.3.4-android.88",
            vec![
                asset("Rism-v1.3.4-android.88-arm64-release.apk", URL),
                asset(
                    "Rism-v1.3.4-android.88-armeabi-v7a-release.apk",
                    "https://github.com/ip-rez/Rism/releases/download/v1.3.4-android.88/Rism-v1.3.4-android.88-armeabi-v7a-release.apk",
                ),
                asset(
                    "Rism-v1.3.4-android.88-x86_64-release.apk",
                    "https://github.com/ip-rez/Rism/releases/download/v1.3.4-android.88/Rism-v1.3.4-android.88-x86_64-release.apk",
                ),
                asset("Source code.zip", "https://github.com/ip-rez/Rism/archive/refs/tags/v1.3.4-android.88.zip"),
            ],
        );
        assert!(pick_asset(&r, Abi::Arm64).unwrap().name.contains("-arm64-"));
        assert!(pick_asset(&r, Abi::ArmV7).unwrap().name.contains("-armeabi-v7a-"));
        assert!(pick_asset(&r, Abi::X86_64).unwrap().name.contains("-x86_64-"));
    }

    #[test]
    fn an_arm64_device_never_gets_the_armeabi_apk() {
        // "armeabi" is a substring of nothing here, but "arm64" must not match "armeabi".
        let r = release(
            "v1.3.4-android.88",
            vec![asset(
                "Rism-v1.3.4-android.88-armeabi-v7a-release.apk",
                "https://github.com/ip-rez/Rism/releases/download/v/x-armeabi-v7a-release.apk",
            )],
        );
        assert!(pick_asset(&r, Abi::Arm64).is_none(), "no arm64 APK in this release");
    }

    #[test]
    fn every_device_gets_its_own_apk_from_the_beta_release_names() {
        // The names the workflow publishes: the ABI ends the name, before ".apk".
        let dl = |f: &str| format!("https://github.com/ip-rez/Rism/releases/download/v0.1.0-beta.1/{f}");
        let r = release(
            "v0.1.0-beta.1",
            vec![
                asset("Rism-0.1-beta-arm64-v8a.apk", &dl("Rism-0.1-beta-arm64-v8a.apk")),
                asset("Rism-0.1-beta-armeabi-v7a.apk", &dl("Rism-0.1-beta-armeabi-v7a.apk")),
                asset("Rism-0.1-beta-x86_64.apk", &dl("Rism-0.1-beta-x86_64.apk")),
            ],
        );
        assert_eq!(pick_asset(&r, Abi::Arm64).unwrap().name, "Rism-0.1-beta-arm64-v8a.apk");
        assert_eq!(pick_asset(&r, Abi::ArmV7).unwrap().name, "Rism-0.1-beta-armeabi-v7a.apk");
        assert_eq!(pick_asset(&r, Abi::X86_64).unwrap().name, "Rism-0.1-beta-x86_64.apk");
        // An arm64 device must never be handed the 32-bit build, whatever the naming.
        let only_v7 = release(
            "v0.1.0-beta.1",
            vec![asset("Rism-0.1-beta-armeabi-v7a.apk", &dl("Rism-0.1-beta-armeabi-v7a.apk"))],
        );
        assert!(pick_asset(&only_v7, Abi::Arm64).is_none());
    }

    #[test]
    fn no_update_for_the_same_or_an_older_version_no_downgrade() {
        let r = release("v1.3.4-android.87", vec![asset("Rism-v1.3.4-android.87-arm64-release.apk", URL)]);
        assert!(find_update(&r, "1.3.4-android.87", Abi::Arm64).is_none(), "the same version is no update");
        assert!(find_update(&r, "1.3.4-android.88", Abi::Arm64).is_none(), "never a downgrade");
        let newer = release("v1.3.4-android.88", vec![asset("Rism-v1.3.4-android.88-arm64-release.apk", URL)]);
        let u = find_update(&newer, "1.3.4-android.87", Abi::Arm64).expect("an update");
        assert_eq!(u.version, "1.3.4-android.88");
        assert!(u.notes.contains("HLS fix"));
        assert_eq!(u.published_at.as_deref(), Some("2026-12-21T16:00:00Z"));
    }

    #[test]
    fn the_sheet_shows_the_whats_new_section_and_never_the_build_facts() {
        // 0.8 (bug 8, Rez's 0.7 test): the release body carried the commit, the package id
        // and the per-ABI sizes under "What's new". The sheet now gets the user's part alone.
        let body = "## What's new\n\n- **No more zooming.** Pinching cannot enlarge the app.\n- **A steadier update.**\n\nUpdating from 0.7-beta: update from inside the app.\n\n## Technical details\n\n- **Commit**: fix(ci): a1b2c3d\n- **Package ID**: `app.rism.manager`\n- **APKs** (stripped Thin LTO + R8 minified): 28.1 MB\n";
        let shown = whats_new(Some(body));
        assert!(shown.starts_with("## What's new"));
        assert!(shown.contains("No more zooming"));
        assert!(shown.contains("Updating from 0.7-beta"));
        assert!(!shown.contains("Commit"), "no commit talk: {shown}");
        assert!(!shown.contains("Package ID"), "no package talk: {shown}");
        assert!(!shown.contains("R8"), "no build talk: {shown}");
        assert!(!shown.contains("Technical details"));
        // A body written before this rule (0.7's: the user's part, no such heading) is shown whole.
        let old = "- **Sound, in two rows.**\n- HLS fix\n";
        assert_eq!(whats_new(Some(old)), old.trim());
        // …and no body is no notes.
        assert_eq!(whats_new(None), "");
        assert_eq!(whats_new(Some("   ")), "");
        // The section runs to the NEXT heading of any level.
        let till_h3 = "## What's new\n- a\n### Notes\nmore";
        assert_eq!(whats_new(Some(till_h3)), "## What's new\n- a");
    }

    #[test]
    fn the_beta_release_is_the_update_for_a_legacy_install_and_never_the_other_way() {
        let beta = release(
            "v0.1.0-beta.1",
            vec![
                asset("Rism-0.1-beta-arm64-v8a.apk", "https://github.com/ip-rez/Rism/releases/download/v0.1.0-beta.1/Rism-0.1-beta-arm64-v8a.apk"),
                asset("Rism-0.1-beta-armeabi-v7a.apk", "https://github.com/ip-rez/Rism/releases/download/v0.1.0-beta.1/Rism-0.1-beta-armeabi-v7a.apk"),
                asset("Rism-0.1-beta-x86_64.apk", "https://github.com/ip-rez/Rism/releases/download/v0.1.0-beta.1/Rism-0.1-beta-x86_64.apk"),
            ],
        );
        // A legacy install (the release still on phones today) is offered the beta.
        let u = find_update(&beta, "1.3.4-android.87", Abi::Arm64).expect("beta offered to the legacy build");
        assert_eq!(u.version, "0.1.0-beta.1");
        assert!(u.asset.name.ends_with("-arm64-v8a.apk"));
        assert_eq!(u.asset.size, 29_000_000);
        // A beta install is up to date on it, and every later legacy release (none planned,
        // but the rule must hold) is never offered as a downgrade.
        assert!(find_update(&beta, "0.1-beta", Abi::Arm64).is_none(), "the same beta is no update");
        assert!(find_update(&beta, "0.1.0-beta.1", Abi::Arm64).is_none());
        let legacy_later = release("v1.3.4-android.99", vec![asset(
            "Rism-v1.3.4-android.99-arm64-release.apk",
            "https://github.com/ip-rez/Rism/releases/download/v1.3.4-android.99/Rism-v1.3.4-android.99-arm64-release.apk",
        )]);
        assert!(find_update(&legacy_later, "0.1-beta", Abi::Arm64).is_none(), "legacy line is never a downgrade offer");
        // The next beta is offered to this beta, and only in the same direction.
        let beta2 = release("v0.1.0-beta.2", vec![asset(
            "Rism-0.1-beta.2-arm64-v8a.apk",
            "https://github.com/ip-rez/Rism/releases/download/v0.1.0-beta.2/Rism-0.1-beta.2-arm64-v8a.apk",
        )]);
        assert!(find_update(&beta2, "0.1-beta", Abi::Arm64).is_some(), "beta.2 offered to beta.1");
        assert!(find_update(&beta, "0.1-beta.2", Abi::Arm64).is_none(), "never beta.1 to a beta.2 install");
    }

    #[test]
    fn the_next_core_beta_is_the_update_for_the_previous_one_and_never_downgrades() {
        // 0.2-beta is offered to a 0.1-beta install: the release names its ABI exactly as the
        // workflow publishes it.
        let dl = |f: &str| format!("https://github.com/ip-rez/Rism/releases/download/v0.2.0-beta.1/{f}");
        let beta_02 = release(
            "v0.2.0-beta.1",
            vec![
                asset("Rism-0.2-beta-arm64-v8a.apk", &dl("Rism-0.2-beta-arm64-v8a.apk")),
                asset("Rism-0.2-beta-armeabi-v7a.apk", &dl("Rism-0.2-beta-armeabi-v7a.apk")),
                asset("Rism-0.2-beta-x86_64.apk", &dl("Rism-0.2-beta-x86_64.apk")),
            ],
        );
        for (abi, name) in [
            (Abi::Arm64, "Rism-0.2-beta-arm64-v8a.apk"),
            (Abi::ArmV7, "Rism-0.2-beta-armeabi-v7a.apk"),
            (Abi::X86_64, "Rism-0.2-beta-x86_64.apk"),
        ] {
            let u = find_update(&beta_02, "0.1-beta", abi).expect("0.2-beta offered to a 0.1-beta install");
            assert_eq!(u.version, "0.2.0-beta.1");
            assert_eq!(u.asset.name, name);
        }
        // Up to date on itself (both forms), and never a downgrade.
        assert!(find_update(&beta_02, "0.2-beta", Abi::Arm64).is_none(), "the same beta is no update");
        assert!(find_update(&beta_02, "0.2.0-beta.1", Abi::Arm64).is_none());
        let beta_01 = release(
            "v0.1.0-beta.1",
            vec![asset(
                "Rism-0.1-beta-arm64-v8a.apk",
                "https://github.com/ip-rez/Rism/releases/download/v0.1.0-beta.1/Rism-0.1-beta-arm64-v8a.apk",
            )],
        );
        assert!(find_update(&beta_01, "0.2-beta", Abi::Arm64).is_none(), "never 0.1-beta to a 0.2-beta install");
        assert!(find_update(&beta_01, "0.2.0-beta.1", Abi::Arm64).is_none());
    }

    #[test]
    fn the_0_5_beta_is_offered_to_a_0_4_beta_install_and_never_the_other_way() {
        // This phase's core guarantee: 0.5-beta is newer than 0.4-beta, in display and SemVer
        // forms, on every ABI; the same version is never an update; never a downgrade.
        let dl = |f: &str| format!("https://github.com/ip-rez/Rism/releases/download/v0.5.0-beta.1/{f}");
        let beta_05 = release(
            "v0.5.0-beta.1",
            vec![
                asset("Rism-0.5-beta-arm64-v8a.apk", &dl("Rism-0.5-beta-arm64-v8a.apk")),
                asset("Rism-0.5-beta-armeabi-v7a.apk", &dl("Rism-0.5-beta-armeabi-v7a.apk")),
                asset("Rism-0.5-beta-x86_64.apk", &dl("Rism-0.5-beta-x86_64.apk")),
            ],
        );
        for (abi, name) in [
            (Abi::Arm64, "Rism-0.5-beta-arm64-v8a.apk"),
            (Abi::ArmV7, "Rism-0.5-beta-armeabi-v7a.apk"),
            (Abi::X86_64, "Rism-0.5-beta-x86_64.apk"),
        ] {
            for current in ["0.4-beta", "0.4.0-beta.1", "0.3-beta", "0.2-beta", "0.1-beta", "1.3.4-android.87"] {
                let u = find_update(&beta_05, current, abi)
                    .unwrap_or_else(|| panic!("0.5-beta offered to a {current} install on {name}"));
                assert_eq!(u.version, "0.5.0-beta.1");
                assert_eq!(u.asset.name, name, "each device gets its own APK");
            }
        }
        // Up to date on itself, both forms, and never a downgrade.
        for same in ["0.5-beta", "0.5.0-beta.1"] {
            assert!(find_update(&beta_05, same, Abi::Arm64).is_none(), "the same beta is no update");
        }
        let beta_04 = release(
            "v0.4.0-beta.1",
            vec![asset("Rism-0.4-beta-arm64-v8a.apk", "https://github.com/ip-rez/Rism/releases/download/v0.4.0-beta.1/Rism-0.4-beta-arm64-v8a.apk")],
        );
        for current in ["0.5-beta", "0.5.0-beta.1", "0.5-beta.2"] {
            assert!(find_update(&beta_04, current, Abi::Arm64).is_none(), "never 0.4-beta to a {current} install");
        }
        assert!(Version::parse("0.5-beta").unwrap() > Version::parse("0.4-beta").unwrap());
        assert_eq!(Version::parse("0.5-beta"), Version::parse("0.5.0-beta.1"), "display and SemVer of one release are equal");
    }

    #[test]
    fn the_0_6_beta_is_offered_to_a_0_5_beta_install_and_never_the_other_way() {
        // This phase's core guarantee: the updater INSIDE 0.5-beta sees 0.6-beta as the next
        // release — in display and SemVer forms, on every ABI — and 0.6-beta never goes back.
        let dl = |f: &str| format!("https://github.com/ip-rez/Rism/releases/download/v0.6.0-beta.1/{f}");
        let beta_06 = release(
            "v0.6.0-beta.1",
            vec![
                asset("Rism-0.6-beta-arm64-v8a.apk", &dl("Rism-0.6-beta-arm64-v8a.apk")),
                asset("Rism-0.6-beta-armeabi-v7a.apk", &dl("Rism-0.6-beta-armeabi-v7a.apk")),
                asset("Rism-0.6-beta-x86_64.apk", &dl("Rism-0.6-beta-x86_64.apk")),
            ],
        );
        for (abi, name) in [
            (Abi::Arm64, "Rism-0.6-beta-arm64-v8a.apk"),
            (Abi::ArmV7, "Rism-0.6-beta-armeabi-v7a.apk"),
            (Abi::X86_64, "Rism-0.6-beta-x86_64.apk"),
        ] {
            for current in ["0.5-beta", "0.5.0-beta.1", "0.5-beta.2", "0.4-beta", "0.3-beta"] {
                let u = find_update(&beta_06, current, abi)
                    .unwrap_or_else(|| panic!("0.6-beta offered to a {current} install on {name}"));
                assert_eq!(u.version, "0.6.0-beta.1");
                assert_eq!(u.asset.name, name, "each device gets its own APK");
            }
        }
        for same in ["0.6-beta", "0.6.0-beta.1"] {
            assert!(find_update(&beta_06, same, Abi::Arm64).is_none(), "the same beta is no update");
        }
        let beta_05 = release(
            "v0.5.0-beta.1",
            vec![asset("Rism-0.5-beta-arm64-v8a.apk", "https://github.com/ip-rez/Rism/releases/download/v0.5.0-beta.1/Rism-0.5-beta-arm64-v8a.apk")],
        );
        for current in ["0.6-beta", "0.6.0-beta.1", "0.6-beta.2"] {
            assert!(find_update(&beta_05, current, Abi::Arm64).is_none(), "never 0.5-beta to a {current} install");
        }
        assert!(Version::parse("0.6-beta").unwrap() > Version::parse("0.5-beta").unwrap());
        assert_eq!(Version::parse("0.6-beta"), Version::parse("0.6.0-beta.1"));
    }

    #[test]
    fn the_final_1_0_0_is_offered_to_every_beta_and_never_the_other_way() {
        // 1.0.0 stable: the release named `Rism-1.0.0-<abi>.apk`, a normal (not pre-)release.
        let dl = |f: &str| format!("https://github.com/ip-rez/Rism/releases/download/v1.0.0/{f}");
        let stable = release(
            "v1.0.0",
            vec![
                asset("Rism-1.0.0-arm64-v8a.apk", &dl("Rism-1.0.0-arm64-v8a.apk")),
                asset("Rism-1.0.0-armeabi-v7a.apk", &dl("Rism-1.0.0-armeabi-v7a.apk")),
                asset("Rism-1.0.0-x86_64.apk", &dl("Rism-1.0.0-x86_64.apk")),
            ],
        );
        // A final outranks a beta whatever the core numbers say: a `1.4-beta` install (whose
        // version reads as the HIGHER number) is offered `1.0.0`, on every ABI, and so is
        // every earlier beta and the legacy line.
        assert!(Version::parse("1.0.0").unwrap() > Version::parse("1.4-beta").unwrap());
        for (abi, name) in [
            (Abi::Arm64, "Rism-1.0.0-arm64-v8a.apk"),
            (Abi::ArmV7, "Rism-1.0.0-armeabi-v7a.apk"),
            (Abi::X86_64, "Rism-1.0.0-x86_64.apk"),
        ] {
            for current in ["1.4-beta", "1.4.0-beta.1", "1.3-beta", "1.2-beta", "1.0-beta", "0.9-beta", "0.1-beta", "1.3.4-android.87"] {
                let u = find_update(&stable, current, abi)
                    .unwrap_or_else(|| panic!("1.0.0 offered to a {current} install on {name}"));
                assert_eq!(u.version, "1.0.0");
                assert_eq!(u.asset.name, name, "each device gets its own APK");
            }
        }
        // Up to date on itself, both forms — and no beta is ever offered back to it.
        for same in ["1.0.0", "1.0"] {
            assert!(find_update(&stable, same, Abi::Arm64).is_none(), "the same version is no update");
        }
        let beta_14 = release(
            "v1.4.0-beta.1",
            vec![asset("Rism-1.4-beta-arm64-v8a.apk", "https://github.com/ip-rez/Rism/releases/download/v1.4.0-beta.1/Rism-1.4-beta-arm64-v8a.apk")],
        );
        for current in ["1.0.0", "1.0"] {
            assert!(find_update(&beta_14, current, Abi::Arm64).is_none(), "never a beta to a {current} install");
        }
    }

    #[test]
    fn drafts_prereleases_and_releases_without_this_abi_are_no_update() {
        let mut r = release("v1.3.5-android.90", vec![asset("Rism-v1.3.5-android.90-arm64-release.apk", URL)]);
        r.draft = Some(true);
        assert!(find_update(&r, "1.3.4", Abi::Arm64).is_none());
        r.draft = Some(false);
        r.prerelease = Some(true);
        assert!(find_update(&r, "1.3.4", Abi::Arm64).is_none());
        r.prerelease = Some(false);
        assert!(find_update(&r, "1.3.4", Abi::X86_64).is_none(), "no x86_64 build in it");
    }

    #[test]
    fn only_the_projects_own_release_files_may_be_downloaded() {
        assert!(allowed_url(URL));
        assert!(allowed_url("https://objects.githubusercontent.com/anything/Rism.apk?token=x"));
        assert!(allowed_url("https://release-assets.githubusercontent.com/x"));
        // Another repository, another owner, a look-alike host, plain HTTP, a non-release path.
        assert!(!allowed_url("https://github.com/evil/Rism/releases/download/v/x.apk"));
        assert!(!allowed_url("https://github.com/ip-rez/Rism/blob/android-port/README.md"));
        assert!(!allowed_url("http://github.com/ip-rez/Rism/releases/download/v/x.apk"));
        assert!(!allowed_url("https://github.com.evil.net/ip-rez/Rism/releases/download/v/x.apk"));
        assert!(!allowed_url("https://evil.net/x.apk"));
        assert!(!allowed_url("not a url"));
        // An asset that points elsewhere is never picked, whatever its name.
        let r = release("v2.0.0", vec![asset("Rism-v2.0.0-arm64-release.apk", "https://evil.example/Rism.apk")]);
        assert!(pick_asset(&r, Abi::Arm64).is_none());
    }

    #[test]
    fn a_digest_is_read_when_it_is_a_sha256() {
        let mut a = asset("x.apk", URL);
        assert_eq!(expected_sha256(&a), None);
        a.digest = Some(format!("sha256:{}", "ABCD".repeat(16)));
        assert_eq!(expected_sha256(&a), Some("abcd".repeat(16)));
        a.digest = Some("md5:abcd".into());
        assert_eq!(expected_sha256(&a), None, "only sha256 counts");
    }

    #[test]
    fn android_abi_names_map() {
        assert_eq!(Abi::from_android("arm64-v8a"), Some(Abi::Arm64));
        assert_eq!(Abi::from_android("armeabi-v7a"), Some(Abi::ArmV7));
        assert_eq!(Abi::from_android("x86_64"), Some(Abi::X86_64));
        assert_eq!(Abi::from_android("mips"), None);
    }

    #[test]
    fn the_github_release_json_parses() {
        let url = "https://github.com/ip-rez/Rism/releases/download/v1.3.4-android.87/Rism-v1.3.4-android.87-arm64-release.apk";
        let json = serde_json::json!({
            "tag_name": "v1.3.4-android.87",
            "name": "Rism v1.3.4-android.87",
            "body": "## Rism for Android (v1.3.4-android.87)\n- **arm64-v8a**: **28.1 MB**",
            "published_at": "2026-12-21T10:00:00Z",
            "draft": false,
            "prerelease": false,
            "assets": [{
                "name": "Rism-v1.3.4-android.87-arm64-release.apk",
                "size": 29_400_000,
                "browser_download_url": url,
                "digest": null
            }]
        });
        let r: Release = serde_json::from_value(json).unwrap();
        let u = find_update(&r, "1.3.4-android.86", Abi::Arm64).expect("an update");
        assert_eq!(u.asset.browser_download_url, url);
        assert_eq!(u.asset.size, 29_400_000);
        assert!(u.notes.contains("28.1 MB"));
    }

    #[test]
    fn an_automatic_check_runs_at_most_once_a_day() {
        let cache = Cache::default();
        assert!(auto_check_due(&cache, 1_000), "never checked: due");
        let cache = Cache { etag: Some("W/\"abc\"".into()), checked_at_ms: Some(1_000_000), last_found: None };
        assert!(!auto_check_due(&cache, 1_000_000 + 60_000), "a minute later: not due");
        assert!(!auto_check_due(&cache, 1_000_000 + AUTO_CHECK_EVERY_MS - 1));
        assert!(auto_check_due(&cache, 1_000_000 + AUTO_CHECK_EVERY_MS), "a day later: due");
    }

    #[test]
    fn a_remembered_update_keeps_its_notes_and_date() {
        // The phone bug (0.1-beta → 0.2-beta): the first check carried the notes; every later
        // check answered 304 and re-offered the update from the cache, which had dropped them.
        let r = release(
            "v0.2.0-beta.1",
            vec![asset("Rism-0.2-beta-arm64-v8a.apk", "https://github.com/ip-rez/Rism/releases/download/v0.2.0-beta.1/Rism-0.2-beta-arm64-v8a.apk")],
        );
        let u = find_update(&r, "0.1-beta", Abi::Arm64).expect("an update");
        let stored = StoredUpdate::of(&u);
        let again = stored.to_update();
        assert_eq!(again.notes, u.notes, "the notes survive the cache");
        assert!(again.notes.contains("HLS fix"));
        assert_eq!(again.published_at.as_deref(), Some("2026-12-21T16:00:00Z"), "so does the date");
        assert_eq!(again.asset, u.asset);
        assert!(stored.still_newer_than("0.1-beta"));
        // The cache file round-trips the notes and the date.
        let cache = Cache { etag: Some("W/\"x\"".into()), checked_at_ms: Some(5), last_found: Some(stored) };
        let loaded: Cache = serde_json::from_str(&serde_json::to_string(&cache).unwrap()).unwrap();
        assert_eq!(loaded, cache);
        assert!(loaded.last_found.unwrap().to_update().notes.contains("HLS fix"));
        // A cache written before the fields existed still loads: no notes, no date, no error.
        let old: StoredUpdate = serde_json::from_str(
            r#"{"version":"0.2.0-beta.1","name":"Rism-0.2-beta-arm64-v8a.apk","size":1,"url":"https://github.com/ip-rez/Rism/releases/download/v/x.apk","digest":null}"#,
        )
        .unwrap();
        assert_eq!((old.notes.as_str(), old.published_at.clone()), ("", None));
    }
}

#[cfg(test)]
mod disk_state_tests {
    use super::*;

    fn update(version: &str, size: u64) -> Update {
        Update {
            version: version.into(),
            notes: String::new(),
            published_at: None,
            asset: Asset {
                name: format!("Rism-{version}-arm64-v8a.apk"),
                size,
                browser_download_url: String::new(),
                digest: None,
            },
        }
    }

    fn write(path: &std::path::Path, len: usize) {
        std::fs::write(path, vec![0u8; len]).unwrap();
    }

    #[test]
    fn a_paused_download_is_read_from_the_disk() {
        // 1.2 (bug 2): the 1.1 phone paused at 94 % of 29.4 MB.
        let dir = tempfile::tempdir().unwrap();
        let u = update("1.2.0-beta.1", 29_400_000);
        assert_eq!(paused_on_disk(Some(&u), dir.path()), None, "nothing on disk yet");
        write(&dir.path().join("rism-1.2.0-beta.1.apk.part"), 27_636_000);
        assert_eq!(
            paused_on_disk(Some(&u), dir.path()),
            Some(PausedOnDisk { version: "1.2.0-beta.1".into(), received: 27_636_000, total: 29_400_000 })
        );
        assert_eq!(paused_on_disk(None, dir.path()), None, "no release remembered: not a paused download");
        // A part of ANOTHER release is not this one's paused download.
        let other = update("1.3.0-beta.1", 29_400_000);
        assert_eq!(paused_on_disk(Some(&other), dir.path()), None);
    }

    #[test]
    fn a_part_that_is_empty_is_no_paused_download_and_one_too_long_is_capped() {
        let dir = tempfile::tempdir().unwrap();
        let u = update("1.2.0-beta.1", 1_000);
        write(&dir.path().join("rism-1.2.0-beta.1.apk.part"), 0);
        assert_eq!(paused_on_disk(Some(&u), dir.path()), None, "an empty part is nothing to resume");
        write(&dir.path().join("rism-1.2.0-beta.1.apk.part"), 5_000);
        // Longer than the file: a corrupt part. Capped to the size (the core refuses it on resume).
        assert_eq!(paused_on_disk(Some(&u), dir.path()).map(|p| p.received), Some(1_000));
    }

    #[test]
    fn an_unfinished_burst_crosses_the_gate_once_and_shows_its_first_sample() {
        // 1.2 (performance): 900 chunks read within the same 100 ms must not become 900
        // bridge events. The gate is driven by a clock it is handed, so this is exact. The
        // burst stays INCOMPLETE on purpose (its last chunk is short of the file): a report
        // that completes the file has its own rule, pinned by the test below. (The first
        // version of this test let the burst end exactly on the last byte and counted 2 —
        // the gate was right, the test was not: CI run 56.)
        let mut g = ProgressGate::new(100);
        let clock = 1_000u64;
        // 900 chunks of 30 KB in one window = 27 MB of a 29.4 MB APK (the 1.1 phone's).
        let (total, chunk) = (29_400_000u64, 30_000u64);
        let mut passed = 0;
        let mut last_shown = 0;
        for i in 1..=900u64 {
            let received = i * chunk;
            assert!(received < total, "the burst never completes the file");
            if g.lets_pass(received, total, clock) {
                passed += 1;
                last_shown = received;
            }
        }
        assert_eq!(passed, 1, "one event for the burst");
        assert_eq!(last_shown, chunk, "…the first sample; the sheet coalesces the rest");
        // The window passes: the next one goes through.
        assert!(g.lets_pass(60_000, total, clock + 100));
        // Inside the window again: held back.
        assert!(!g.lets_pass(90_000, total, clock + 110));
        // An unknown size never reads as complete (received >= 0 would always be true).
        assert!(!g.lets_pass(123, 0, clock + 112), "no size: not complete, held by the window");
        // A clock that goes backwards (a clock adjustment) never panics and holds.
        assert!(!g.lets_pass(200, 1_000, clock - 5));
    }

    #[test]
    fn the_byte_that_completes_the_file_always_crosses_even_inside_the_window() {
        let mut g = ProgressGate::new(100);
        let clock = 1_000u64;
        assert!(g.lets_pass(1_000, 30_000_000, clock), "the first report");
        assert!(!g.lets_pass(2_000, 30_000_000, clock + 10), "held inside the window");
        assert!(
            g.lets_pass(30_000_000, 30_000_000, clock + 11),
            "the last byte is never held — the sheet must not stop short of 100 %"
        );
        assert!(g.lets_pass(30_000_000, 30_000_000, clock + 12), "…and a repeated last byte neither");
    }

    #[test]
    fn the_sweep_removes_a_finished_update_apk_and_nothing_else() {
        // 1.2: the update APK must not stay after the install — "the app gets heavier and
        // heavier". Only a finished APK under the updates folder goes.
        let root = tempfile::tempdir().unwrap();
        let updates = root.path().join("updates");
        std::fs::create_dir_all(&updates).unwrap();
        let apk = updates.join("rism-1.1.0-beta.1.apk");
        write(&apk, 30_000_000);
        let music = root.path().join("Download").join("Rism").join("Music");
        std::fs::create_dir_all(&music).unwrap();
        let song = music.join("song.mp3");
        write(&song, 500_000);
        let unrelated = updates.join("notes.txt");
        write(&unrelated, 10);
        let kept_apk = music.join("Rism-1.2.0-beta.1-arm64-v8a.apk");
        write(&kept_apk, 30_000_000);
        // A nested folder's APK is not the updater's either (the sweep is not recursive).
        let nested = updates.join("old");
        std::fs::create_dir_all(&nested).unwrap();
        let nested_apk = nested.join("rism-0.9.0-beta.1.apk");
        write(&nested_apk, 30_000_000);
        assert_eq!(sweep_updates_dir(&updates), 1, "the one finished APK directly under updates/");
        assert!(!apk.exists());
        assert!(song.exists(), "a download is never touched");
        assert!(kept_apk.exists(), "an APK the USER downloaded is not the updater's to remove");
        assert!(nested_apk.exists(), "not recursive");
        assert!(unrelated.exists(), "only APKs go");
    }

    #[test]
    fn the_sweep_keeps_a_paused_download_part() {
        // A paused download's bytes outlive the page (bug 2): the sweep at startup must not
        // take away what the next Resume continues from.
        let root = tempfile::tempdir().unwrap();
        let part = root.path().join("rism-1.2.0-beta.1.apk.part");
        write(&part, 27_636_000);
        assert_eq!(sweep_updates_dir(root.path()), 0);
        assert_eq!(std::fs::metadata(&part).unwrap().len(), 27_636_000, "the part stays, whole");
    }

    #[test]
    fn the_sweep_of_a_missing_folder_is_quiet() {
        let root = tempfile::tempdir().unwrap();
        assert_eq!(sweep_updates_dir(&root.path().join("nope")), 0);
    }
}

#[cfg(test)]
mod pause_switch_tests {
    use super::PauseSwitch;

    /// `true` once the download would be ended as paused; `false` while it goes on.
    async fn paused_on_next_poll(switch: &PauseSwitch) -> bool {
        let mut rx = switch.clear_before_download();
        // One poll of the `select!` the shell runs: the download itself is not due yet
        // (it is not polled here at all), so this is the pause branch alone.
        tokio::select! {
            p = rx.wait_for(|p| *p) => p.is_ok(),
            _ = tokio::task::yield_now() => false,
        }
    }

    #[tokio::test]
    async fn a_pause_ends_the_download_in_flight_and_is_cleared_before_the_next_one() {
        // The phone (1.0.0): Pause, then Resume — which came back "paused" at once.
        let switch = PauseSwitch::new();
        assert!(!paused_on_next_poll(&switch).await, "a fresh switch is not paused");
        // A download is in flight (it holds a receiver); the user presses Pause.
        let mut in_flight = switch.clear_before_download();
        switch.press();
        assert!(in_flight.wait_for(|p| *p).await.is_ok(), "the download in flight ends as paused");
        // It ends — and its receiver goes with it. The next download clears the pause first.
        drop(in_flight);
        assert!(
            !paused_on_next_poll(&switch).await,
            "a Resume after a Pause really downloads: the pause left by the last download is cleared, with nobody listening"
        );
    }

    #[tokio::test]
    async fn a_pause_pressed_with_nothing_in_flight_does_not_pause_the_next_download() {
        // The rule the switch had from the start (a watch, not a notify).
        let switch = PauseSwitch::new();
        switch.press();
        assert!(!paused_on_next_poll(&switch).await);
    }

    #[tokio::test]
    async fn a_paused_download_ends_however_many_times_it_is_resumed() {
        // Pause → Resume → Pause → Resume → …, each Resume on the same switch.
        let switch = PauseSwitch::new();
        for round in 1..=4 {
            let mut in_flight = switch.clear_before_download();
            switch.press();
            assert!(in_flight.wait_for(|p| *p).await.is_ok(), "round {round}: paused");
            drop(in_flight);
            assert!(!paused_on_next_poll(&switch).await, "round {round}: the Resume downloads");
        }
    }
}
