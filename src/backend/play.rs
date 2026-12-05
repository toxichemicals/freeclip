//! Previewing the editor's mix through the speakers. Linux pipes raw audio to
//! `pacat` (the playback twin of the `parec` used for capture); Windows and
//! Android play through cpal. The player works on its own copy of the project,
//! so the editor has to restart it after a change.

use super::editor::Project;
use super::mixer::{CHANNELS, RATE};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;

#[derive(Default)]
struct Shared {
    /// Timeline frame being heard, roughly.
    position: AtomicUsize,
    done: AtomicBool,
    stop: AtomicBool,
}

pub struct Player {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl Player {
    /// Frame (48 kHz) currently playing.
    pub fn position(&self) -> usize {
        self.shared.position.load(Ordering::Relaxed)
    }

    /// True once the end of the project has been played.
    pub fn finished(&self) -> bool {
        self.shared.done.load(Ordering::Relaxed)
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Plays a project through a device with its own rate and channel count.
/// Only the cpal backends use it; the tests run it everywhere.
#[allow(dead_code)] // only the cpal backends use it
struct Feeder {
    project: Project,
    /// Position in project frames (fractional, because of resampling).
    pos: f64,
    step: f64,
    channels: usize,
    end: usize,
    block: Vec<f32>,
    base: usize,
}

#[allow(dead_code)] // only the cpal backends use it
impl Feeder {
    const BLOCK: usize = 4096;

    fn new(project: Project, from: usize, rate: u32, channels: u16) -> Feeder {
        let end = project.duration();
        Feeder {
            project,
            pos: from as f64,
            step: RATE as f64 / rate.max(1) as f64,
            channels: channels.max(1) as usize,
            end,
            block: Vec::new(),
            base: usize::MAX,
        }
    }

    fn frame(&mut self, index: usize) -> [f32; 2] {
        let have = self.block.len() / CHANNELS;
        if self.base == usize::MAX || index < self.base || index >= self.base + have {
            self.block.resize(Self::BLOCK * CHANNELS, 0.0);
            self.project.render_into(index, &mut self.block);
            self.base = index;
        }
        let i = (index - self.base) * CHANNELS;
        [self.block[i], self.block[i + 1]]
    }

    pub fn position(&self) -> usize {
        (self.pos as usize).min(self.end)
    }

    pub fn finished(&self) -> bool {
        self.pos >= self.end as f64
    }

    /// Fill `out` (interleaved, device channel count) and say how many frames
    /// were real audio; the rest is silence.
    fn fill(&mut self, out: &mut [f32]) -> usize {
        let mut real = 0;
        for frame in out.chunks_mut(self.channels) {
            frame.fill(0.0);
            if self.finished() {
                continue;
            }
            let i = self.pos as usize;
            let t = (self.pos - i as f64) as f32;
            let a = self.frame(i);
            let b = self.frame(i + 1);
            let l = a[0] + (b[0] - a[0]) * t;
            let r = a[1] + (b[1] - a[1]) * t;
            if self.channels == 1 {
                frame[0] = (l + r) * 0.5;
            } else {
                frame[0] = l;
                frame[1] = r;
            }
            self.pos += self.step;
            real += 1;
        }
        real
    }
}

// ---------------------------------------------------------------- Linux

#[cfg(target_os = "linux")]
mod imp {
    use super::*;
    use std::io::Write;
    use std::process::{Command, Stdio};
    use std::thread;

    /// Audio is written in blocks of this many frames (20 ms).
    const CHUNK: usize = RATE as usize / 50;
    /// What PulseAudio is asked to buffer; the reported position lags by this.
    const LATENCY_MS: usize = 100;

    pub fn start(project: Project, from: usize) -> Result<Player, String> {
        let mut child = Command::new("pacat")
            .args([
                "--playback",
                "--raw",
                "--format=float32le",
                "--rate=48000",
                "--channels=2",
                "--client-name=freeclip",
                "--stream-name=editor preview",
            ])
            .arg(format!("--latency-msec={LATENCY_MS}"))
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("Could not run pacat ({e}). Install pulseaudio-utils."))?;
        let mut stdin = child.stdin.take().ok_or("pacat has no input")?;
        let shared = Arc::new(Shared::default());
        shared.position.store(from, Ordering::Relaxed);
        let s = shared.clone();
        let thread = thread::spawn(move || {
            let end = project.duration();
            let lag = RATE as usize * LATENCY_MS / 1000;
            let mut pos = from;
            let mut samples = vec![0.0f32; CHUNK * CHANNELS];
            let mut bytes = Vec::with_capacity(CHUNK * CHANNELS * 4);
            while pos < end && !s.stop.load(Ordering::Relaxed) {
                let n = CHUNK.min(end - pos);
                project.render_into(pos, &mut samples[..n * CHANNELS]);
                bytes.clear();
                for v in &samples[..n * CHANNELS] {
                    bytes.extend(v.to_le_bytes());
                }
                if stdin.write_all(&bytes).is_err() {
                    break; // pacat went away
                }
                pos += n;
                s.position.store(pos.saturating_sub(lag).max(from), Ordering::Relaxed);
            }
            drop(stdin); // end of input: pacat plays what is buffered and exits
            if s.stop.load(Ordering::Relaxed) {
                let _ = child.kill();
            }
            let _ = child.wait();
            if !s.stop.load(Ordering::Relaxed) {
                s.position.store(end, Ordering::Relaxed);
            }
            s.done.store(true, Ordering::Relaxed);
        });
        Ok(Player {
            shared,
            thread: Some(thread),
        })
    }
}

// ------------------------------------------------- Windows and Android

#[cfg(any(windows, target_os = "android"))]
mod imp {
    use super::*;
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    use cpal::{FromSample, SampleFormat, SizedSample};
    use std::sync::mpsc;
    use std::sync::Mutex;
    use std::thread;
    use std::time::Duration;

    fn typed<T>(
        device: &cpal::Device,
        config: &cpal::StreamConfig,
        feeder: Arc<Mutex<Feeder>>,
        shared: Arc<Shared>,
    ) -> Result<cpal::Stream, String>
    where
        T: SizedSample + FromSample<f32> + 'static,
    {
        let mut scratch: Vec<f32> = Vec::new();
        let failed = shared.clone();
        device
            .build_output_stream(
                config,
                move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
                    scratch.resize(data.len(), 0.0);
                    if let Ok(mut f) = feeder.lock() {
                        f.fill(&mut scratch);
                        shared.position.store(f.position(), Ordering::Relaxed);
                        if f.finished() {
                            shared.done.store(true, Ordering::Relaxed);
                        }
                    }
                    for (d, &s) in data.iter_mut().zip(&scratch) {
                        *d = T::from_sample(s);
                    }
                },
                move |_e: cpal::StreamError| failed.done.store(true, Ordering::Relaxed),
                None,
            )
            .map_err(|e| e.to_string())
    }

    pub fn start(project: Project, from: usize) -> Result<Player, String> {
        let shared = Arc::new(Shared::default());
        shared.position.store(from, Ordering::Relaxed);
        let s = shared.clone();
        let (ready_tx, ready_rx) = mpsc::channel();
        // cpal streams cannot move between threads, so one thread owns it.
        let thread = thread::spawn(move || {
            let build = || -> Result<cpal::Stream, String> {
                let device = cpal::default_host()
                    .default_output_device()
                    .ok_or("No output device found")?;
                let supported = device.default_output_config().map_err(|e| e.to_string())?;
                let format = supported.sample_format();
                let config: cpal::StreamConfig = supported.into();
                let feeder = Arc::new(Mutex::new(Feeder::new(
                    project,
                    from,
                    config.sample_rate.0,
                    config.channels,
                )));
                let (f, sh) = (feeder, s.clone());
                let stream = match format {
                    SampleFormat::F32 => typed::<f32>(&device, &config, f, sh),
                    SampleFormat::I16 => typed::<i16>(&device, &config, f, sh),
                    SampleFormat::U16 => typed::<u16>(&device, &config, f, sh),
                    SampleFormat::I32 => typed::<i32>(&device, &config, f, sh),
                    other => Err(format!("Unsupported sample format {other:?}")),
                }?;
                stream.play().map_err(|e| e.to_string())?;
                Ok(stream)
            };
            match build() {
                Ok(stream) => {
                    let _ = ready_tx.send(Ok(()));
                    while !s.stop.load(Ordering::Relaxed) && !s.done.load(Ordering::Relaxed) {
                        thread::sleep(Duration::from_millis(20));
                    }
                    // Let the last buffer play out before closing.
                    if !s.stop.load(Ordering::Relaxed) {
                        thread::sleep(Duration::from_millis(250));
                    }
                    drop(stream);
                    s.done.store(true, Ordering::Relaxed);
                }
                Err(e) => {
                    let _ = ready_tx.send(Err(e));
                }
            }
        });
        ready_rx.recv().map_err(|e| e.to_string())??;
        Ok(Player {
            shared,
            thread: Some(thread),
        })
    }
}

#[cfg(not(any(target_os = "linux", windows, target_os = "android")))]
mod imp {
    use super::*;

    pub fn start(_: Project, _: usize) -> Result<Player, String> {
        Err("Playback is not supported on this system".into())
    }
}

impl Player {
    /// Start playing `project` from timeline frame `from`.
    pub fn start(project: Project, from: usize) -> Result<Player, String> {
        if from >= project.duration() {
            return Err("Nothing to play after the playhead".into());
        }
        imp::start(project, from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::decode::Audio;

    fn project(frames: usize, v: f32) -> Project {
        Project::from_audio(Arc::new(Audio::new("t", vec![v; frames * CHANNELS])))
    }

    #[test]
    fn feeder_resamples_to_the_device_rate() {
        let mut f = Feeder::new(project(RATE as usize, 0.5), 0, 44_100, 2);
        let mut out = vec![0.0; 441 * 2];
        let mut real = 0;
        while !f.finished() {
            real += f.fill(&mut out);
        }
        assert!((real as i64 - 44_100).abs() <= 2, "{real}");
    }

    #[test]
    fn feeder_downmixes_for_mono_and_pads_with_silence() {
        let mut f = Feeder::new(project(100, 0.5), 50, RATE, 1);
        let mut out = vec![1.0; 100];
        assert_eq!(f.fill(&mut out), 50);
        assert!(out[..50].iter().all(|&v| (v - 0.5).abs() < 1e-6));
        assert!(out[50..].iter().all(|&v| v == 0.0));
        assert!(f.finished());
    }

    #[test]
    fn refuses_to_play_nothing() {
        assert!(Player::start(Project::default(), 0).is_err());
        assert!(Player::start(project(100, 0.1), 100).is_err());
    }
}
