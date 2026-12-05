//! The whole program as a library, so one code base backs both the desktop
//! binary (`main.rs` calls `desktop_main`) and the Android shared library
//! (`android_main`, which the NativeActivity glue looks up by name).

pub mod backend;
mod gui;

#[cfg(not(target_os = "android"))]
pub fn desktop_main() -> Result<(), Box<dyn std::error::Error>> {
    use backend::config::{self, Settings};
    use backend::engine::Engine;
    use backend::platform;

    #[cfg(unix)]
    let socket = backend::ipc::socket_path()?;

    #[cfg(unix)]
    if let Some(arg) = std::env::args().nth(1) {
        let Some(action) = backend::Action::from_name(&arg) else {
            return Err("usage: freeclip [record|stop|clip|replay]".into());
        };
        backend::ipc::send(&socket, action)
            .map_err(|e| format!("freeclip is not running ({e})"))?;
        return Ok(());
    }

    let mut engine = Engine::spawn(Settings::load(&config::path()), platform::downloads_dir());

    #[cfg(unix)]
    backend::ipc::listen(&socket, engine.tx.clone())
        .map_err(|e| format!("Could not start (is freeclip already running?): {e}"))?;

    let result = gui::run(&engine, gui::desktop_options());

    engine.shutdown(); // finalizes a recording that is still running
    #[cfg(unix)]
    let _ = std::fs::remove_file(&socket);
    Ok(result?)
}

#[cfg(target_os = "android")]
#[no_mangle]
fn android_main(app: android_activity::AndroidApp) {
    use backend::config::{self, Settings};
    use backend::engine::Engine;
    use backend::platform;

    android_logger::init_once(
        android_logger::Config::default().with_max_level(log::LevelFilter::Info),
    );
    // Storage folders and the microphone permission both need the app handle.
    backend::android::init(app.clone());

    let mut engine = Engine::spawn(Settings::load(&config::path()), platform::downloads_dir());
    let options = eframe::NativeOptions {
            event_loop_builder: Some(Box::new(move |builder| {
                    use winit::platform::android::EventLoopBuilderExtAndroid;
                                builder.with_android_app(app);
                                    })),
                                        ..Default::default()
    };
    if let Err(e) = gui::run(&engine, options) {
        log::error!("GUI stopped: {e}");
    }
    engine.shutdown();
}
