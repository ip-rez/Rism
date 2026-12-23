//! Rism application core.
//!
//! Everything the app does that is not UI: persistence, the download manager,
//! queues and scheduling, categories, browser IPC, the site grabber, clipboard
//! monitoring, antivirus scanning and OS integration. The Tauri shell is a thin
//! layer over this crate, which keeps all business logic testable headlessly.

pub mod antivirus;
pub mod categories;
// The pre-beta persisted keys and their new names: the one place that reads old, writes new.
pub mod legacy;
pub mod updater;
// The SemVer ↔ display version mapping (the one documented place).
pub mod version;
// Clipboard monitoring needs a desktop clipboard backend (arboard): the Android
// build compiles without this module (desktop clipboard backend).
#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
pub mod clipboard;
pub mod db;
pub mod events;
pub mod grabber;
pub mod huggingface;
pub mod ipc;
pub mod manager;
pub mod media;
pub mod model;
pub mod paths;
pub mod platform;
mod rt;
pub mod scheduler;
pub mod settings;
pub mod stats;
pub mod unzip;
mod zipdir;

/// User agent used when neither the browser nor the user supplied one.
pub const DEFAULT_USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/141.0.0.0 Safari/537.36";

/// The crate's SemVer, straight from Cargo: `0.5.0-beta.1`. Machine-read forms (IPC,
/// extension version compare) use this; the UI shows [`app_version()`].
pub const SEMVER: &str = env!("CARGO_PKG_VERSION");

/// The version as the UI shows it (Settings row, What's new): the display form of
/// [`SEMVER`], mapped by [`version::display`] — the one documented rule.
pub fn app_version() -> String {
    version::display(SEMVER)
}
