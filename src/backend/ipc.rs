<<<<<<< HEAD
//! `audiorec record|stop|clip|replay` controls the running program. This is how
=======
//! `freeclip record|stop|clip|replay` controls the running program. This is how
>>>>>>> dbbd3e0 (More Features & Android support!)
//! to get global shortcuts on Wayland: bind these commands in the desktop's
//! keyboard settings.

use super::engine::Message;
use super::Action;
use std::io::{self, Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::thread;
use std::time::Duration;

/// A socket inside a directory only the current user can access.
pub fn socket_path() -> io::Result<PathBuf> {
    if let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR") {
<<<<<<< HEAD
        return Ok(PathBuf::from(dir).join("audiorec.sock"));
    }
    let uid = std::fs::metadata("/proc/self")?.uid();
    let dir = PathBuf::from(format!("/tmp/audiorec-{uid}"));
=======
        return Ok(PathBuf::from(dir).join("freeclip.sock"));
    }
    let uid = std::fs::metadata("/proc/self")?.uid();
    let dir = PathBuf::from(format!("/tmp/freeclip-{uid}"));
>>>>>>> dbbd3e0 (More Features & Android support!)
    match std::fs::DirBuilder::new().mode(0o700).create(&dir) {
        Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
        _ => {}
    }
    let meta = std::fs::symlink_metadata(&dir)?;
    if !meta.is_dir() || meta.uid() != uid || meta.mode() & 0o077 != 0 {
        return Err(io::Error::other("unsafe runtime directory in /tmp"));
    }
<<<<<<< HEAD
    Ok(dir.join("audiorec.sock"))
=======
    Ok(dir.join("freeclip.sock"))
>>>>>>> dbbd3e0 (More Features & Android support!)
}

pub fn send(path: &Path, action: Action) -> io::Result<()> {
    UnixStream::connect(path)?.write_all(action.name().as_bytes())
}

/// Fails with `AddrInUse` if another instance is already listening.
pub fn listen(path: &Path, tx: Sender<Message>) -> io::Result<()> {
    if UnixStream::connect(path).is_ok() {
        return Err(io::ErrorKind::AddrInUse.into());
    }
    let _ = std::fs::remove_file(path); // left over from a crash
    let listener = UnixListener::bind(path)?;
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
            let mut text = String::new();
            if stream.take(32).read_to_string(&mut text).is_ok() {
                if let Some(action) = Action::from_name(text.trim()) {
                    if tx.send(Message::Do(action)).is_err() {
                        break;
                    }
                }
            }
        }
    });
    Ok(())
}
