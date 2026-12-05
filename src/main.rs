#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

<<<<<<< HEAD
mod backend;
mod gui;

use backend::config::{self, Settings};
use backend::engine::Engine;
use backend::platform;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(unix)]
    let socket = backend::ipc::socket_path()?;

    #[cfg(unix)]
    if let Some(arg) = std::env::args().nth(1) {
        let Some(action) = backend::Action::from_name(&arg) else {
            return Err("usage: audiorec [record|stop|clip|replay]".into());
        };
        backend::ipc::send(&socket, action)
            .map_err(|e| format!("audiorec is not running ({e})"))?;
        return Ok(());
    }

    let mut engine = Engine::spawn(Settings::load(&config::path()), platform::downloads_dir());

    #[cfg(unix)]
    backend::ipc::listen(&socket, engine.tx.clone())
        .map_err(|e| format!("Could not start (is audiorec already running?): {e}"))?;

    let result = gui::run(&engine);

    engine.shutdown(); // finalizes a recording that is still running
    #[cfg(unix)]
    let _ = std::fs::remove_file(&socket);
    Ok(result?)
}
=======
#[cfg(not(target_os = "android"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    freeclip::desktop_main()
}

// On Android the entry point is `android_main` in lib.rs. This empty `main`
// only keeps a plain `cargo build` for an Android target compiling.
#[cfg(target_os = "android")]
fn main() {}
>>>>>>> dbbd3e0 (More Features & Android support!)
