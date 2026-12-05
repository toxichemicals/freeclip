//! Linux capture through `pactl` and `parec`, which work with both PulseAudio
//! and PipeWire (pipewire-pulse).

use super::config::{Desktop, Settings};
use super::mixer::{SharedSource, SourceBuffer, CHANNELS, RATE};
use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

#[derive(Clone, Debug, PartialEq)]
pub struct Device {
    pub id: String,
    pub label: String,
}

#[derive(Default, Clone, Debug)]
pub struct Devices {
    pub mics: Vec<Device>,
    /// Output sinks; `id` is the sink's monitor source.
    pub sinks: Vec<Device>,
}

fn pactl(args: &[&str]) -> Result<String, String> {
    let out = Command::new("pactl")
        .args(args)
        .env("LC_ALL", "C")
        .output()
        .map_err(|e| format!("Could not run pactl ({e}). Install pulseaudio-utils."))?;
    if !out.status.success() {
        return Err(format!(
            "pactl failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Parse `pactl list sinks|sources`, taking `id_key` as the device id.
fn parse(text: &str, id_key: &str) -> Vec<Device> {
    let mut found = Vec::new();
    let (mut id, mut label) = (None::<String>, None::<String>);
    // The trailing "#" line flushes the last block.
    for line in text.lines().chain(["Sink #end"]) {
        if line.starts_with("Sink #") || line.starts_with("Source #") {
            if let Some(id) = id.take() {
                let label = label.take().unwrap_or_else(|| id.clone());
                found.push(Device { id, label });
            }
            label = None;
            continue;
        }
        let line = line.trim();
        if let Some(v) = line.strip_prefix(id_key).and_then(|r| r.strip_prefix(':')) {
            id.get_or_insert_with(|| v.trim().to_string());
        } else if let Some(v) = line.strip_prefix("Description:") {
            label.get_or_insert_with(|| v.trim().to_string());
        }
    }
    found
}

pub fn list_devices() -> Result<Devices, String> {
    let mut mics = parse(&pactl(&["list", "sources"])?, "Name");
    mics.retain(|d| !d.id.ends_with(".monitor"));
    let sinks = parse(&pactl(&["list", "sinks"])?, "Monitor Source");
    Ok(Devices { mics, sinks })
}

pub struct Capture {
    pub buffers: Vec<SharedSource>,
    children: Vec<Child>,
    stopping: Arc<AtomicBool>,
    error: Arc<Mutex<Option<String>>>,
}

impl Capture {
    pub fn error(&self) -> Option<String> {
        self.error.lock().ok()?.clone()
    }

    fn add(&mut self, device: &str) -> Result<(), String> {
        let mut cmd = Command::new("parec");
        cmd.arg(format!("--device={device}"))
            .args(["--raw", "--format=float32le", "--latency-msec=20"])
            .arg(format!("--rate={RATE}"))
            .arg(format!("--channels={CHANNELS}"))
<<<<<<< HEAD
            .arg("--client-name=audiorec")
=======
            .arg("--client-name=freeclip")
>>>>>>> dbbd3e0 (More Features & Android support!)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
        let mut child = cmd
            .spawn()
            .map_err(|e| format!("Could not run parec ({e}). Install pulseaudio-utils."))?;
        let mut stdout = child.stdout.take().ok_or("parec has no output")?;
        self.children.push(child);

        let buffer = SourceBuffer::shared();
        self.buffers.push(buffer.clone());
        let (stopping, error, device) = (
            self.stopping.clone(),
            self.error.clone(),
            device.to_string(),
        );
        thread::spawn(move || {
            const FRAME: usize = CHANNELS * 4;
            let mut chunk = [0u8; 4096];
            let mut held = 0; // bytes of a frame split across reads
            loop {
                let n = match stdout.read(&mut chunk[held..]) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => held + n,
                };
                let whole = n - n % FRAME;
                let samples: Vec<f32> = chunk[..whole]
                    .chunks_exact(4)
                    .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
                    .collect();
                if let Ok(mut b) = buffer.lock() {
                    b.push(&samples);
                }
                chunk.copy_within(whole..n, 0);
                held = n - whole;
            }
            if !stopping.load(Ordering::SeqCst) {
                if let Ok(mut e) = error.lock() {
                    *e = Some(format!("Capture of '{device}' stopped. Check the device."));
                }
            }
        });
        Ok(())
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.stopping.store(true, Ordering::SeqCst);
        for child in &mut self.children {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

pub fn start(settings: &Settings) -> Result<Capture, String> {
    let devices = list_devices()?;
    let mut wanted = Vec::new();

    if let Some(mic) = &settings.mic {
        let id = if mic == "default" {
            pactl(&["get-default-source"])?.trim().to_string()
        } else {
            mic.clone()
        };
        if !devices.mics.iter().any(|d| d.id == id) {
            return Err(format!("Microphone '{id}' is not available. Pick another."));
        }
        wanted.push(id);
    }

    match &settings.desktop {
        Desktop::Off => {}
        Desktop::All => {
            if devices.sinks.is_empty() {
                return Err("No output sinks found".into());
            }
            wanted.extend(devices.sinks.iter().map(|d| d.id.clone()));
        }
        // parec silently falls back to another device for unknown names, so check.
        Desktop::Sink(id) => {
            if !devices.sinks.iter().any(|d| &d.id == id) {
                return Err("The selected sink is not available. Pick another.".into());
            }
            wanted.push(id.clone());
        }
    }

    if wanted.is_empty() {
        return Err("Nothing to record: choose a microphone, desktop audio, or both.".into());
    }

    let mut capture = Capture {
        buffers: Vec::new(),
        children: Vec::new(),
        stopping: Arc::default(),
        error: Arc::default(),
    };
    for device in &wanted {
        capture.add(device)?;
    }
    // Catch a parec that exits immediately.
    thread::sleep(Duration::from_millis(100));
    match capture.error() {
        Some(e) => Err(e),
        None => Ok(capture),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_pactl_listing() {
        let text = "Sink #47\n\tState: IDLE\n\tName: alsa_output.analog\n\
            \tDescription: Built-in Audio Analog Stereo\n\
            \tMonitor Source: alsa_output.analog.monitor\n\tPorts:\n\
            \t\tanalog-output: Speakers (priority: 100)\n\
            Sink #52\n\tName: bt\n\tDescription: Headset\n\tMonitor Source: bt.monitor\n";
        let d = parse(text, "Monitor Source");
        assert_eq!(d.len(), 2);
        assert_eq!(d[0].id, "alsa_output.analog.monitor");
        assert_eq!(d[0].label, "Built-in Audio Analog Stereo");
        assert_eq!(d[1].label, "Headset");
    }
}
