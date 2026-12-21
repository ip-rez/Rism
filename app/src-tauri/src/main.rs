//! Prism desktop shell (Tauri 2).
//!
//! The whole desktop shell lives in desktop/ and is only compiled for desktop
//! targets; the Android build uses the minimal mobile entry point in lib.rs
//! (see ANDROID_PORT.md at the repository root, obstacles A1-A12).

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(not(target_os = "android"))]
mod desktop;

#[cfg(not(target_os = "android"))]
fn main() {
  desktop::main();
}

#[cfg(target_os = "android")]
fn main() {
  // The Android app runs from the cdylib entry point (lib.rs); this bin target
  // exists only so cargo can resolve the workspace on every platform.
  println!("Prism Android runs via the mobile entry point (lib.rs)");
}
