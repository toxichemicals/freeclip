//! Windows capture through WASAPI (via cpal). Desktop audio is a loopback
//! stream on the default output device.

use super::config::{Desktop, Settings};
use super::mixer::{Converter, SharedSource, SourceBuffer};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, Sample, SampleFormat, SizedSample};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

#[derive(Clone, Debug, PartialEq)]
pub struct Device {
    pub id: String,
    pub label: String,
}

#[derive(Default, Clone, Debug)]
pub struct Devices {
    pub mics: Vec<Device>,
    /// Always empty on Windows: the default output is recorded.
    pub sinks: Vec<Device>,
}

pub fn list_devices() -> Result<Devices, String> {
    let host = cpal::default_host();
    let mics = host
        .input_devices()
        .map_err(|e| e.to_string())?
        .filter_map(|d| d.name().ok())
        .map(|n| Device {
            id: n.clone(),
            label: n,
        })
        .collect();
    Ok(Devices {
        mics,
        sinks: Vec::new(),
    })
}

type ErrorSlot = Arc<Mutex<Option<String>>>;

pub struct Capture {
    pub buffers: Vec<SharedSource>,
    error: ErrorSlot,
    stop: Option<Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Capture {
    pub fn error(&self) -> Option<String> {
        self.error.lock().ok()?.clone()
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        drop(self.stop.take());
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn typed<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    buffer: SharedSource,
    error: ErrorSlot,
) -> Result<cpal::Stream, String>
where
    T: SizedSample + 'static,
    f32: FromSample<T>,
{
    let mut converter = Converter::new(config.sample_rate.0, config.channels);
    device
        .build_input_stream(
            config,
            move |data: &[T], _: &cpal::InputCallbackInfo| {
                let floats: Vec<f32> = data.iter().map(|&s| f32::from_sample(s)).collect();
                let converted = converter.convert(&floats);
                if let Ok(mut b) = buffer.lock() {
                    b.push(&converted);
                }
            },
            move |e: cpal::StreamError| {
                if let Ok(mut slot) = error.lock() {
                    *slot = Some(format!("Audio device error: {e}"));
                }
            },
            None,
        )
        .map_err(|e| e.to_string())
}

fn open(
    device: &cpal::Device,
    loopback: bool,
    buffer: SharedSource,
    error: ErrorSlot,
) -> Result<cpal::Stream, String> {
    let supported = if loopback {
        device.default_output_config()
    } else {
        device.default_input_config()
    }
    .map_err(|e| e.to_string())?;
    let format = supported.sample_format();
    let config: cpal::StreamConfig = supported.into();
    let stream = match format {
        SampleFormat::F32 => typed::<f32>(device, &config, buffer, error),
        SampleFormat::I16 => typed::<i16>(device, &config, buffer, error),
        SampleFormat::U16 => typed::<u16>(device, &config, buffer, error),
        SampleFormat::I32 => typed::<i32>(device, &config, buffer, error),
        other => Err(format!("Unsupported sample format {other:?}")),
    }?;
    stream.play().map_err(|e| e.to_string())?;
    Ok(stream)
}

fn open_all(
    settings: &Settings,
    error: &ErrorSlot,
) -> Result<(Vec<cpal::Stream>, Vec<SharedSource>), String> {
    let host = cpal::default_host();
    let (mut streams, mut buffers) = (Vec::new(), Vec::new());
    if let Some(mic) = &settings.mic {
        let device = if mic == "default" {
            host.default_input_device()
        } else {
            host.input_devices()
                .map_err(|e| e.to_string())?
                .find(|d| d.name().is_ok_and(|n| &n == mic))
        }
        .ok_or("The selected microphone is not available")?;
        let buffer = SourceBuffer::shared();
        streams.push(open(&device, false, buffer.clone(), error.clone())?);
        buffers.push(buffer);
    }
    if settings.desktop != Desktop::Off {
        let device = host
            .default_output_device()
            .ok_or("No output device found")?;
        let buffer = SourceBuffer::shared();
        streams.push(open(&device, true, buffer.clone(), error.clone())?);
        buffers.push(buffer);
    }
    if streams.is_empty() {
        return Err("Nothing to record: choose a microphone, desktop audio, or both.".into());
    }
    Ok((streams, buffers))
}

/// cpal streams cannot move between threads, so one thread owns them all.
pub fn start(settings: &Settings) -> Result<Capture, String> {
    let settings = settings.clone();
    let error: ErrorSlot = Arc::default();
    let thread_error = error.clone();
    let (ready_tx, ready_rx) = mpsc::channel();
    let (stop_tx, stop_rx) = mpsc::channel::<()>();
    let thread = thread::spawn(move || match open_all(&settings, &thread_error) {
        Ok((streams, buffers)) => {
            let _ = ready_tx.send(Ok(buffers));
            let _ = stop_rx.recv(); // returns when the Capture is dropped
            drop(streams);
        }
        Err(e) => {
            let _ = ready_tx.send(Err(e));
        }
    });
    let buffers = ready_rx.recv().map_err(|e| e.to_string())??;
    Ok(Capture {
        buffers,
        error,
        stop: Some(stop_tx),
        thread: Some(thread),
    })
}
