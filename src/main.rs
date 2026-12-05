#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[cfg(not(target_os = "android"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    freeclip::desktop_main()
}

// On Android the entry point is `android_main` in lib.rs. This empty `main`
// only keeps a plain `cargo build` for an Android target compiling.
#[cfg(target_os = "android")]
fn main() {}
