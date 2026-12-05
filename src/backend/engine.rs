//! Owns capture, recording and the replay buffer on a dedicated thread, so
//! hotkeys keep working while the window is minimized or hidden.

<<<<<<< HEAD
use super::config::Settings;
=======
use super::config::{self, Settings};
use super::history::{History, Kind};
>>>>>>> dbbd3e0 (More Features & Android support!)
use super::mixer::{self, ReplayBuffer, RATE};
use super::opus::{self, Encoder};
use super::{audio, platform, Action};
use std::path::PathBuf;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

pub const REPLAY_SECONDS: u32 = 30;
/// The mix runs this far behind real time to absorb capture jitter.
const DELAY: Duration = Duration::from_millis(150);
const TICK: Duration = Duration::from_millis(20);

#[derive(Default, Clone)]
pub struct Status {
    pub recording_since: Option<Instant>,
    pub replay_on: bool,
    pub replay_seconds: f32,
    pub message: String,
    pub warning: String,
}

pub enum Message {
    Do(Action),
    Shutdown,
}

pub struct Engine {
    pub tx: Sender<Message>,
    pub status: Arc<Mutex<Status>>,
    pub settings: Arc<Mutex<Settings>>,
<<<<<<< HEAD
=======
    /// Every recording, clip and export, newest last.
    pub history: Arc<Mutex<History>>,
>>>>>>> dbbd3e0 (More Features & Android support!)
    thread: Option<JoinHandle<()>>,
}

impl Engine {
    pub fn spawn(settings: Settings, out_dir: PathBuf) -> Engine {
        let (tx, rx) = mpsc::channel();
        let status = Arc::new(Mutex::new(Status::default()));
        let settings = Arc::new(Mutex::new(settings));
<<<<<<< HEAD
        let (st, se) = (status.clone(), settings.clone());
=======
        let history = Arc::new(Mutex::new(History::load(&config::history_path())));
        let (st, se, hi) = (status.clone(), settings.clone(), history.clone());
>>>>>>> dbbd3e0 (More Features & Android support!)
        let thread = thread::spawn(move || {
            let mut worker = Worker {
                settings: se,
                status: st,
<<<<<<< HEAD
=======
                history: hi,
>>>>>>> dbbd3e0 (More Features & Android support!)
                out_dir,
                session: None,
                recording: None,
                replay: None,
                clips: Vec::new(),
            };
            loop {
                match rx.recv_timeout(TICK) {
                    Ok(Message::Do(action)) => worker.handle(action),
                    Ok(Message::Shutdown) | Err(RecvTimeoutError::Disconnected) => break,
                    Err(RecvTimeoutError::Timeout) => {}
                }
                worker.pump(DELAY);
            }
            worker.shutdown();
        });
        Engine {
            tx,
            status,
            settings,
<<<<<<< HEAD
=======
            history,
>>>>>>> dbbd3e0 (More Features & Android support!)
            thread: Some(thread),
        }
    }

    /// Finish any open files before the program exits.
    pub fn shutdown(&mut self) {
        let _ = self.tx.send(Message::Shutdown);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.shutdown();
    }
}

struct Session {
    capture: audio::Capture,
    started: Instant,
    mixed_frames: u64,
}

struct Worker {
    settings: Arc<Mutex<Settings>>,
    status: Arc<Mutex<Status>>,
<<<<<<< HEAD
=======
    history: Arc<Mutex<History>>,
>>>>>>> dbbd3e0 (More Features & Android support!)
    out_dir: PathBuf,
    session: Option<Session>,
    recording: Option<Encoder>,
    replay: Option<ReplayBuffer>,
    clips: Vec<JoinHandle<()>>,
}

fn set_message(status: &Mutex<Status>, text: impl Into<String>) {
    if let Ok(mut s) = status.lock() {
        s.message = text.into();
    }
}

<<<<<<< HEAD
=======
/// Add a finished file to the history. A failure to log is not worth
/// interrupting anything for.
fn log(history: &Mutex<History>, kind: Kind, path: PathBuf, frames: u64) {
    if let Ok(mut h) = history.lock() {
        let _ = h.add(kind, path, frames);
    }
}

>>>>>>> dbbd3e0 (More Features & Android support!)
impl Worker {
    fn handle(&mut self, action: Action) {
        // Bring the buffers up to date so the action applies to "now".
        self.pump(DELAY);
        let result = match action {
            Action::Record => self.start_recording(),
            Action::Stop => self.stop_recording(),
            Action::Replay => self.toggle_replay(),
            Action::Clip => self.clip(),
        };
        match result {
            Ok(text) if text.is_empty() => {} // already reported
            Ok(text) => set_message(&self.status, text),
            Err(text) => set_message(&self.status, format!("Error: {text}")),
        }
        self.release_if_idle();
        self.publish();
    }

    fn ensure_capture(&mut self) -> Result<(), String> {
        if self.session.is_none() {
            let settings = self.settings.lock().map_err(|e| e.to_string())?.clone();
            let capture = audio::start(&settings)?;
            self.session = Some(Session {
                capture,
                started: Instant::now(),
                mixed_frames: 0,
            });
        }
        Ok(())
    }

    fn release_if_idle(&mut self) {
        if self.recording.is_none() && self.replay.is_none() {
            self.session = None;
            if let Ok(mut s) = self.status.lock() {
                s.warning.clear();
            }
        }
    }

    /// Mix everything that is due, `delay` behind real time.
    fn pump(&mut self, delay: Duration) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        let elapsed = session.started.elapsed().saturating_sub(delay);
        let due = (elapsed.as_micros() * RATE as u128 / 1_000_000) as u64;
        // Work in small blocks so a stall does not skip over buffered audio.
        while session.mixed_frames < due {
            let frames = (due - session.mixed_frames).min(RATE as u64 / 50) as usize;
            let block = mixer::mix(&session.capture.buffers, frames);
            session.mixed_frames += frames as u64;
            if let Some(replay) = self.replay.as_mut() {
                replay.push(&block);
            }
            if let Some(encoder) = self.recording.as_mut() {
                if let Err(e) = encoder.write(&block) {
<<<<<<< HEAD
                    let detail = match self.recording.take().map(Encoder::finish) {
                        Some(Err(d)) => d,
                        _ => e,
=======
                    let frames = encoder.frames();
                    let detail = match self.recording.take().map(Encoder::finish) {
                        Some(Err(d)) => d,
                        Some(Ok(path)) => {
                            log(&self.history, Kind::Recording, path, frames);
                            e
                        }
                        None => e,
>>>>>>> dbbd3e0 (More Features & Android support!)
                    };
                    set_message(&self.status, format!("Recording stopped: {detail}"));
                }
            }
        }
        if let Some(warning) = session.capture.error() {
            if let Ok(mut s) = self.status.lock() {
                s.warning = warning;
            }
        }
        self.publish();
    }

    fn publish(&mut self) {
        if let Ok(mut s) = self.status.lock() {
            if self.recording.is_none() {
                s.recording_since = None;
            }
            s.replay_on = self.replay.is_some();
            s.replay_seconds = self.replay.as_ref().map_or(0.0, ReplayBuffer::seconds);
        }
    }

<<<<<<< HEAD
=======
    /// The folder for the next file. On Android this may need a permission.
    fn target_dir(&self) -> Result<PathBuf, String> {
        #[cfg(target_os = "android")]
        return super::android::output_dir();
        #[cfg(not(target_os = "android"))]
        Ok(self.out_dir.clone())
    }

>>>>>>> dbbd3e0 (More Features & Android support!)
    fn start_recording(&mut self) -> Result<String, String> {
        if self.recording.is_some() {
            return Ok("Already recording".into());
        }
        self.ensure_capture()?;
<<<<<<< HEAD
        let path = opus::reserve(
            &self.out_dir,
            &format!("recording_{}", platform::timestamp()),
        )?;
=======
        let dir = self.target_dir()?;
        let path = opus::reserve(&dir, &format!("recording_{}", platform::timestamp()))?;
>>>>>>> dbbd3e0 (More Features & Android support!)
        let encoder = Encoder::start(path)?;
        let name = encoder.path.display().to_string();
        self.recording = Some(encoder);
        if let Ok(mut s) = self.status.lock() {
            s.recording_since = Some(Instant::now());
        }
        Ok(format!("Recording to {name}"))
    }

    fn stop_recording(&mut self) -> Result<String, String> {
        if self.recording.is_none() {
            return Ok("Not recording".into());
        }
        // Include the last DELAY of audio, which has not been mixed yet.
        self.pump(Duration::ZERO);
        match self.recording.take() {
<<<<<<< HEAD
            Some(encoder) => Ok(format!("Saved {}", encoder.finish()?.display())),
=======
            Some(encoder) => {
                let frames = encoder.frames();
                let path = encoder.finish()?;
                log(&self.history, Kind::Recording, path.clone(), frames);
                Ok(format!("Saved {}", path.display()))
            }
>>>>>>> dbbd3e0 (More Features & Android support!)
            None => Err("Recording ended unexpectedly".into()),
        }
    }

    fn toggle_replay(&mut self) -> Result<String, String> {
        if self.replay.take().is_some() {
            return Ok("Replay buffer off".into());
        }
        self.ensure_capture()?;
        self.replay = Some(ReplayBuffer::new(REPLAY_SECONDS));
        Ok(format!(
            "Replay buffer on (keeps the last {REPLAY_SECONDS} s)"
        ))
    }

    fn clip(&mut self) -> Result<String, String> {
        let Some(replay) = self.replay.as_ref() else {
            return Err("The replay buffer is off. Turn it on first.".into());
        };
        let samples = replay.snapshot();
        if samples.is_empty() {
            return Err("Nothing buffered yet".into());
        }
        let seconds = replay.seconds();
<<<<<<< HEAD
        let path = opus::reserve(&self.out_dir, &format!("clip_{}", platform::timestamp()))?;
=======
        let frames = (samples.len() / mixer::CHANNELS) as u64;
        let history = self.history.clone();
        let dir = self.target_dir()?;
        let path = opus::reserve(&dir, &format!("clip_{}", platform::timestamp()))?;
>>>>>>> dbbd3e0 (More Features & Android support!)
        let mut encoder = Encoder::start(path)?;
        let status = self.status.clone();
        // Set before spawning, so it cannot overwrite the result.
        set_message(&status, "Saving clip...");
        // Encode off-thread so capture is not stalled.
        self.clips.retain(|t| !t.is_finished());
        self.clips.push(thread::spawn(move || {
            let written = encoder.write(&samples);
            match encoder.finish().and_then(|p| written.map(|_| p)) {
<<<<<<< HEAD
                Ok(p) => set_message(
                    &status,
                    format!("Clipped {seconds:.1} s to {}", p.display()),
                ),
=======
                Ok(p) => {
                    log(&history, Kind::Clip, p.clone(), frames);
                    set_message(&status, format!("Clipped {seconds:.1} s to {}", p.display()));
                }
>>>>>>> dbbd3e0 (More Features & Android support!)
                Err(e) => set_message(&status, format!("Error: {e}")),
            }
        }));
        Ok(String::new())
    }

    fn shutdown(mut self) {
        if self.recording.is_some() {
            if let Err(e) = self.stop_recording() {
                eprintln!("{e}");
            }
        }
        for t in self.clips.drain(..) {
            let _ = t.join();
        }
    }
<<<<<<< HEAD
}
=======
}
>>>>>>> dbbd3e0 (More Features & Android support!)
