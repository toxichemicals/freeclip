<<<<<<< HEAD
//! Downloads folder and local timestamps.

use std::path::PathBuf;

#[cfg(not(windows))]
=======
//! Output folder and local timestamps.

use std::path::PathBuf;

#[cfg(not(any(windows, target_os = "android")))]
>>>>>>> dbbd3e0 (More Features & Android support!)
fn run(cmd: &str, args: &[&str]) -> Option<String> {
    let out = std::process::Command::new(cmd).args(args).output().ok()?;
    let text = String::from_utf8(out.stdout).ok()?.trim().to_string();
    (out.status.success() && !text.is_empty()).then_some(text)
}

<<<<<<< HEAD
#[cfg(not(windows))]
=======
#[cfg(not(any(windows, target_os = "android")))]
>>>>>>> dbbd3e0 (More Features & Android support!)
pub fn downloads_dir() -> PathBuf {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| ".".into());
    // xdg-user-dir answers $HOME itself when no Downloads folder is configured.
    match run("xdg-user-dir", &["DOWNLOAD"]).map(PathBuf::from) {
        Some(dir) if dir != home => dir,
        _ => home.join("Downloads"),
    }
}

<<<<<<< HEAD
#[cfg(not(windows))]
=======
#[cfg(not(any(windows, target_os = "android")))]
>>>>>>> dbbd3e0 (More Features & Android support!)
pub fn timestamp() -> String {
    run("date", &["+%Y-%m-%d_%H-%M-%S"]).unwrap_or_else(|| {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
        now.map(|d| d.as_secs()).unwrap_or(0).to_string()
    })
}

#[cfg(windows)]
pub fn downloads_dir() -> PathBuf {
    dirs::download_dir().unwrap_or_else(|| ".".into())
}

<<<<<<< HEAD
#[cfg(windows)]
pub fn timestamp() -> String {
    chrono::Local::now().format("%Y-%m-%d_%H-%M-%S").to_string()
}
=======
/// Shown in the window. The engine picks the real folder per recording with
/// `android::output_dir`, which falls back to the app's folder without access.
#[cfg(target_os = "android")]
pub fn downloads_dir() -> PathBuf {
    PathBuf::from(super::android::PUBLIC_DOWNLOADS)
}

#[cfg(any(windows, target_os = "android"))]
pub fn timestamp() -> String {
    chrono::Local::now().format("%Y-%m-%d_%H-%M-%S").to_string()
}

/// The folder new files are written to. On Android this may ask for storage
/// access (and fail the first time), exactly like starting a recording.
pub fn output_dir() -> Result<PathBuf, String> {
    #[cfg(target_os = "android")]
    return super::android::output_dir();
    #[cfg(not(target_os = "android"))]
    Ok(downloads_dir())
}
>>>>>>> dbbd3e0 (More Features & Android support!)
