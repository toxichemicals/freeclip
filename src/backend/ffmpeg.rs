//! Opus encoding by piping raw samples into ffmpeg.

use super::mixer::{CHANNELS, RATE};
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};

/// A copy of ffmpeg next to our executable wins over the one on PATH.
fn program() -> PathBuf {
    let name = if cfg!(windows) {
        "ffmpeg.exe"
    } else {
        "ffmpeg"
    };
    std::env::current_exe()
        .ok()
        .and_then(|exe| Some(exe.parent()?.join(name)))
        .filter(|p| p.is_file())
        .unwrap_or_else(|| name.into())
}

fn command() -> Command {
    #[allow(unused_mut)]
    let mut cmd = Command::new(program());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    cmd
}

pub fn check() -> Result<(), String> {
    let out = command()
        .args(["-hide_banner", "-encoders"])
        .output()
        .map_err(|e| format!("ffmpeg was not found ({e}). Install it, then restart."))?;
    if String::from_utf8_lossy(&out.stdout).contains("libopus") {
        Ok(())
    } else {
        Err("This ffmpeg build has no libopus encoder.".into())
    }
}

/// Create an empty file with a name nobody else is using.
pub fn reserve(dir: &Path, stem: &str) -> Result<PathBuf, String> {
    fs::create_dir_all(dir).map_err(|e| format!("Cannot create {}: {e}", dir.display()))?;
    for n in 1..1000 {
        let name = if n == 1 {
            format!("{stem}.opus")
        } else {
            format!("{stem}-{n}.opus")
        };
        let path = dir.join(name);
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(_) => return Ok(path),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("Cannot write {}: {e}", path.display())),
        }
    }
    Err("Too many files with the same name".into())
}

pub struct Encoder {
    child: Child,
    stdin: Option<ChildStdin>,
    pub path: PathBuf,
}

impl Encoder {
    pub fn start(path: PathBuf) -> Result<Encoder, String> {
        let mut cmd = command();
        cmd.args(["-hide_banner", "-loglevel", "error", "-y", "-f", "f32le"])
            .args([
                "-ar",
                &RATE.to_string(),
                "-ac",
                &CHANNELS.to_string(),
                "-i",
                "pipe:0",
            ])
            .args(["-c:a", "libopus", "-b:a", "128k", "-f", "opus"])
            .arg(&path)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        // Keep a terminal Ctrl+C from killing ffmpeg before it finishes the file.
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
        let mut child = cmd.spawn().map_err(|e| {
            let _ = fs::remove_file(&path);
            format!("Could not start ffmpeg: {e}")
        })?;
        let stdin = child.stdin.take();
        Ok(Encoder { child, stdin, path })
    }

    pub fn write(&mut self, samples: &[f32]) -> Result<(), String> {
        let bytes: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
        self.stdin
            .as_mut()
            .ok_or("encoder already closed")?
            .write_all(&bytes)
            .map_err(|e| format!("Writing to ffmpeg failed: {e}"))
    }

    /// Close the input and wait for ffmpeg to finalize the file.
    pub fn finish(mut self) -> Result<PathBuf, String> {
        drop(self.stdin.take());
        let mut errors = String::new();
        if let Some(mut e) = self.child.stderr.take() {
            let _ = e.read_to_string(&mut errors);
        }
        let status = self.child.wait().map_err(|e| e.to_string())?;
        if status.success() {
            Ok(self.path)
        } else {
            Err(format!("ffmpeg failed ({status}): {}", errors.trim()))
        }
    }
}
