//! Capture through cpal. On Windows that is WASAPI, and desktop audio is a
//! loopback stream on the default output device. On Android it is Oboe for the
//! microphone, and the optional "other apps" audio comes from a Java service.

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
    /// Always empty here: Windows records the default output, Android has none.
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
    /// Android: other apps' audio is part of this capture.
    #[cfg(target_os = "android")]
    app_audio: bool,
}

impl Capture {
    pub fn error(&self) -> Option<String> {
        #[cfg(target_os = "android")]
        {
            if self.app_audio && !super::android::app_audio_running() {
                return Some("Capture of other apps' audio stopped.".into());
            }
        }
        self.error.lock().ok()?.clone()
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        drop(self.stop.take());
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        #[cfg(target_os = "android")]
        {
            if self.app_audio {
                super::android::detach_app_audio();
            }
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
    // Loopback capture is a WASAPI feature; the desktop setting is ignored on Android.
    #[cfg(windows)]
    {
        if settings.desktop != Desktop::Off {
            let device = host
                .default_output_device()
                .ok_or("No output device found")?;
            let buffer = SourceBuffer::shared();
            streams.push(open(&device, true, buffer.clone(), error.clone())?);
            buffers.push(buffer);
        }
    }
    #[cfg(target_os = "android")]
    {
        if settings.desktop != Desktop::Off {
            let buffer = SourceBuffer::shared();
            super::android::attach_app_audio(buffer.clone());
            buffers.push(buffer);
        }
    }
    if streams.is_empty() && buffers.is_empty() {
        return Err(if cfg!(target_os = "android") {
            "Nothing to record: choose a microphone or other apps' audio."
        } else {
            "Nothing to record: choose a microphone, desktop audio, or both."
        }
        .into());
    }
    Ok((streams, buffers))
}

/// cpal streams cannot move between threads, so one thread owns them all.
pub fn start(settings: &Settings) -> Result<Capture, String> {
    // Without the permission Android hands out silence or fails to open the
    // stream. Ask, and let the person press record again once they have agreed.
    #[cfg(target_os = "android")]
    let app_audio = {
        use super::android;
        let app_audio = settings.desktop != Desktop::Off;
        // Capturing other apps' audio needs the microphone permission too.
        if (settings.mic.is_some() || app_audio) && !android::mic_permission_granted() {
            android::request_mic_permission();
            return Err("Microphone permission needed. Allow it, then try again.".into());
        }
        if app_audio {
            if android::sdk_int() < 29 {
                return Err("Recording other apps' audio needs Android 10 or newer.".into());
            }
            if !android::app_audio_running() {
                android::request_app_audio();
                return Err("Allow screen capture (it is how Android shares other apps' \
                            audio), then try again."
                    .into());
            }
        }
        app_audio
    };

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
        #[cfg(target_os = "android")]
        app_audio,
    })
}
