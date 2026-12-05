//! Everything except the GUI and hotkeys. On Linux this uses only the standard
//! library, so it can be tested on its own:
//!     rustc --edition 2021 --test src/backend/mod.rs -o /tmp/t && /tmp/t

pub mod config;
pub mod engine;
pub mod ffmpeg;
pub mod mixer;
pub mod platform;

#[cfg(target_os = "linux")]
#[path = "linux.rs"]
pub mod audio;

#[cfg(windows)]
#[path = "windows.rs"]
pub mod audio;

#[cfg(unix)]
pub mod ipc;

/// A command from a button, a global hotkey, or the command line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Record,
    Stop,
    Clip,
    Replay,
}

impl Action {
    pub const ALL: [Action; 4] = [Action::Record, Action::Stop, Action::Clip, Action::Replay];

    pub fn name(self) -> &'static str {
        match self {
            Action::Record => "record",
            Action::Stop => "stop",
            Action::Clip => "clip",
            Action::Replay => "replay",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Action::Record => "Start recording",
            Action::Stop => "Stop recording",
            Action::Clip => "Clip last 30 s",
            Action::Replay => "Replay buffer on/off",
        }
    }

    pub fn from_name(s: &str) -> Option<Action> {
        Action::ALL.into_iter().find(|a| a.name() == s)
    }
}
