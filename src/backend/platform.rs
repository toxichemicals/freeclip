//! Downloads folder and local timestamps.

use std::path::PathBuf;

#[cfg(not(windows))]
fn run(cmd: &str, args: &[&str]) -> Option<String> {
    let out = std::process::Command::new(cmd).args(args).output().ok()?;
    let text = String::from_utf8(out.stdout).ok()?.trim().to_string();
    (out.status.success() && !text.is_empty()).then_some(text)
}

#[cfg(not(windows))]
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

#[cfg(not(windows))]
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

#[cfg(windows)]
pub fn timestamp() -> String {
    chrono::Local::now().format("%Y-%m-%d_%H-%M-%S").to_string()
}
