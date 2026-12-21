//! Rism mobile shell (Tauri 2 on Android).
//!
//! The desktop shell lives in main.rs + desktop/ and is only compiled for desktop
//! targets; this lib target is the mobile entry point that starts
//! [`crate::mobile::run_shell`](mobile#run_shell) — the Core-backed Android shell
//! (see ANDROID_PORT.md at the repository root).

#[cfg(target_os = "android")]
pub mod mobile;

#[cfg(target_os = "android")]
#[tauri::mobile_entry_point]
pub fn run() {
  // Process-lifetime run id for the UI (`app_run_id` command).
  mobile::init_run_id();
  mobile::run_shell();
}

#[cfg(not(target_os = "android"))]
pub fn run() {
  // Desktop keeps its own entry point in main.rs; the lib target is inert there.
}
