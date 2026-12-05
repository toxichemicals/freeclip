//! Settings, stored as simple key=value lines.

use super::Action;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq)]
pub enum Desktop {
    Off,
    /// Linux: every output sink. Windows: the default output device.
<<<<<<< HEAD
=======
    /// Android: the audio other apps play.
>>>>>>> dbbd3e0 (More Features & Android support!)
    All,
    /// Linux only: one sink, identified by its monitor source name.
    Sink(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    /// None = do not record a microphone. Some("default") = system default.
    pub mic: Option<String>,
<<<<<<< HEAD
    pub desktop: Desktop,
    /// Hotkey strings, in the order of `Action::ALL`.
=======
    /// On Android, anything but Off records other apps' audio (Android 10+).
    pub desktop: Desktop,
    /// Hotkey strings, in the order of `Action::ALL`. Unused on Android.
>>>>>>> dbbd3e0 (More Features & Android support!)
    pub hotkeys: [String; 4],
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            mic: Some("default".into()),
<<<<<<< HEAD
            desktop: Desktop::All,
=======
            desktop: if cfg!(target_os = "android") {
                Desktop::Off
            } else {
                Desktop::All
            },
>>>>>>> dbbd3e0 (More Features & Android support!)
            hotkeys: ["alt+g", "alt+h", "alt+j", "alt+k"].map(String::from),
        }
    }
}

impl Settings {
    pub fn parse(text: &str) -> Settings {
        let mut s = Settings::default();
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let value = value.trim();
            match key.trim() {
                "mic" => s.mic = (!value.is_empty()).then(|| value.to_string()),
                "desktop" => {
                    s.desktop = match value {
                        "off" => Desktop::Off,
                        "all" => Desktop::All,
                        v => match v.strip_prefix("sink:") {
                            Some(name) => Desktop::Sink(name.to_string()),
                            None => Desktop::All,
                        },
                    }
                }
                k => {
                    let action = k.strip_prefix("hotkey.").and_then(Action::from_name);
                    if let (Some(a), false) = (action, value.is_empty()) {
                        s.hotkeys[a as usize] = value.to_string();
                    }
                }
            }
        }
        s
    }

    pub fn serialize(&self) -> String {
        let desktop = match &self.desktop {
            Desktop::Off => "off".to_string(),
            Desktop::All => "all".to_string(),
            Desktop::Sink(n) => format!("sink:{n}"),
        };
        let mut out = format!(
            "mic={}\ndesktop={desktop}\n",
            self.mic.as_deref().unwrap_or("")
        );
        for a in Action::ALL {
            out += &format!("hotkey.{}={}\n", a.name(), self.hotkeys[a as usize]);
        }
        out
    }

    pub fn load(path: &Path) -> Settings {
        fs::read_to_string(path)
            .map(|t| Settings::parse(&t))
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        fs::write(path, self.serialize())
    }
}

pub fn path() -> PathBuf {
<<<<<<< HEAD
=======
    // Android has no $HOME or $XDG_CONFIG_HOME; use the app's private folder.
    #[cfg(target_os = "android")]
    let base = Some(super::android::files_dir());
    #[cfg(not(target_os = "android"))]
>>>>>>> dbbd3e0 (More Features & Android support!)
    let base = if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from)
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
    };
    base.unwrap_or_else(|| PathBuf::from("."))
<<<<<<< HEAD
        .join("audiorec")
        .join("config.txt")
}

=======
        .join("freeclip")
        .join("config.txt")
}

/// The log of everything written, next to the settings.
pub fn history_path() -> PathBuf {
    path().with_file_name("history.txt")
}

>>>>>>> dbbd3e0 (More Features & Android support!)
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips() {
        let mut s = Settings::default();
        s.mic = None;
        s.desktop = Desktop::Sink("alsa_output.pci.analog-stereo.monitor".into());
        s.hotkeys[2] = "ctrl+shift+c".into();
        assert_eq!(Settings::parse(&s.serialize()), s);
    }

    #[test]
    fn defaults_match_the_requested_keys() {
        assert_eq!(
            Settings::parse("").hotkeys,
            ["alt+g", "alt+h", "alt+j", "alt+k"]
        );
    }
}
