//! Sample buffering, mixing, resampling and the replay ring buffer.
//! All internal audio is interleaved stereo f32 at 48 kHz.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

pub const RATE: u32 = 48_000;
pub const CHANNELS: usize = 2;

/// Frames a source must hold before it is (re)started after running dry.
const PREFILL: usize = RATE as usize * 60 / 1000;
/// A short burst smaller than PREFILL is played anyway after waiting this long.
const MAX_WAIT: usize = RATE as usize * 100 / 1000;
/// Upper bound on buffered audio per source, so clock drift cannot grow forever.
const MAX_BUFFER: usize = RATE as usize / 2;

#[derive(Default)]
pub struct SourceBuffer {
    samples: VecDeque<f32>,
    primed: bool,
    waited: usize,
}

pub type SharedSource = Arc<Mutex<SourceBuffer>>;

impl SourceBuffer {
    pub fn shared() -> SharedSource {
        Arc::new(Mutex::new(SourceBuffer::default()))
    }

    /// Append interleaved stereo samples (whole frames only).
    pub fn push(&mut self, data: &[f32]) {
        let whole = data.len() - data.len() % CHANNELS;
        self.samples.extend(&data[..whole]);
        let max = MAX_BUFFER * CHANNELS;
        if self.samples.len() > max {
            self.samples.drain(..self.samples.len() - max);
        }
    }

    /// Add up to `out.len()` samples into `out`. Missing audio stays silent.
    fn mix_into(&mut self, out: &mut [f32]) {
        if !self.primed {
            let have = self.samples.len() / CHANNELS;
            if have == 0 {
                return;
            }
            if have < PREFILL && self.waited < MAX_WAIT {
                self.waited += out.len() / CHANNELS;
                return;
            }
            self.primed = true;
            self.waited = 0;
        }
        let n = out.len().min(self.samples.len());
        for (o, s) in out.iter_mut().zip(self.samples.drain(..n)) {
            *o += s;
        }
        if n < out.len() {
            self.primed = false;
        }
    }
}

/// Produce `frames` frames of the sum of all sources.
pub fn mix(sources: &[SharedSource], frames: usize) -> Vec<f32> {
    let mut out = vec![0.0f32; frames * CHANNELS];
    for source in sources {
        if let Ok(mut s) = source.lock() {
            s.mix_into(&mut out);
        }
    }
    for v in &mut out {
        *v = v.clamp(-1.0, 1.0);
    }
    out
}

/// Keeps the most recent N seconds of audio.
pub struct ReplayBuffer {
    samples: VecDeque<f32>,
    capacity: usize,
}

impl ReplayBuffer {
    pub fn new(seconds: u32) -> Self {
        let capacity = (seconds * RATE) as usize * CHANNELS;
        ReplayBuffer {
            samples: VecDeque::with_capacity(capacity),
            capacity,
        }
    }

    pub fn push(&mut self, data: &[f32]) {
        let data = &data[data.len().saturating_sub(self.capacity)..];
        let overflow = (self.samples.len() + data.len()).saturating_sub(self.capacity);
        self.samples.drain(..overflow);
        self.samples.extend(data);
    }

    pub fn snapshot(&self) -> Vec<f32> {
        self.samples.iter().copied().collect()
    }

    pub fn seconds(&self) -> f32 {
        (self.samples.len() / CHANNELS) as f32 / RATE as f32
    }
}

/// Converts any channel count and sample rate to 48 kHz stereo.
/// Used by the Windows backend (the Linux sound server converts for us).
#[cfg_attr(not(windows), allow(dead_code))]
pub struct Converter {
    channels: usize,
    /// Input frames advanced per output frame.
    step: f64,
    /// Position between `last` (0.0) and the next input frame (1.0).
    pos: f64,
    last: Option<[f32; 2]>,
}

#[cfg_attr(not(windows), allow(dead_code))]
impl Converter {
    pub fn new(rate: u32, channels: u16) -> Self {
        Converter {
            channels: channels.max(1) as usize,
            step: rate as f64 / RATE as f64,
            pos: 0.0,
            last: None,
        }
    }

    fn downmix(f: &[f32]) -> [f32; 2] {
        match f.len() {
            1 => [f[0], f[0]],
            // 5.1 / 7.1 in WASAPI order: FL FR FC LFE then surround pairs.
            n if n >= 6 => {
                const K: f32 = std::f32::consts::FRAC_1_SQRT_2;
                let mut l = f[0] + K * f[2];
                let mut r = f[1] + K * f[2];
                for pair in f[4..].chunks_exact(2) {
                    l += K * pair[0];
                    r += K * pair[1];
                }
                [l, r]
            }
            _ => [f[0], f[1]],
        }
    }

    pub fn convert(&mut self, input: &[f32]) -> Vec<f32> {
        let mut out = Vec::new();
        for frame in input.chunks_exact(self.channels) {
            let next = Self::downmix(frame);
            let Some(prev) = self.last else {
                self.last = Some(next);
                continue;
            };
            while self.pos < 1.0 {
                let t = self.pos as f32;
                out.push(prev[0] + (next[0] - prev[0]) * t);
                out.push(prev[1] + (next[1] - prev[1]) * t);
                self.pos += self.step;
            }
            self.pos -= 1.0;
            self.last = Some(next);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(frames: usize, v: f32) -> Vec<f32> {
        vec![v; frames * CHANNELS]
    }

    #[test]
    fn mixes_and_clamps() {
        let (a, b) = (SourceBuffer::shared(), SourceBuffer::shared());
        a.lock().unwrap().push(&tone(PREFILL, 0.75));
        b.lock().unwrap().push(&tone(PREFILL, 0.5));
        assert!(mix(&[a, b], PREFILL).iter().all(|&v| v == 1.0));
    }

    #[test]
    fn silent_source_yields_silence_of_requested_length() {
        let out = mix(&[SourceBuffer::shared()], 100);
        assert_eq!(out.len(), 200);
        assert!(out.iter().all(|&v| v == 0.0));
    }

    #[test]
    fn short_burst_is_not_stuck_in_the_prefill() {
        let a = SourceBuffer::shared();
        a.lock().unwrap().push(&tone(480, 0.5));
        let heard = (0..20).any(|_| mix(&[a.clone()], 960).iter().any(|&v| v != 0.0));
        assert!(heard);
    }

    #[test]
    fn source_buffer_is_bounded() {
        let a = SourceBuffer::shared();
        a.lock().unwrap().push(&tone(MAX_BUFFER * 3, 0.1));
        assert_eq!(a.lock().unwrap().samples.len(), MAX_BUFFER * CHANNELS);
    }

    #[test]
    fn replay_keeps_only_the_newest() {
        let mut r = ReplayBuffer::new(1);
        r.push(&tone(RATE as usize, 0.1));
        r.push(&tone(100, 0.9));
        let s = r.snapshot();
        assert_eq!(s.len(), RATE as usize * CHANNELS);
        assert_eq!(s[s.len() - 1], 0.9);
        assert_eq!(s[0], 0.1);
        r.push(&tone(RATE as usize * 2, 0.3));
        assert!(r.snapshot().iter().all(|&v| v == 0.3));
        assert_eq!(r.seconds(), 1.0);
    }

    #[test]
    fn converter_resamples_to_48k_stereo() {
        let mut c = Converter::new(44_100, 1);
        let mut frames = 0;
        for chunk in vec![0.5f32; 44_100].chunks(441) {
            let out = c.convert(chunk);
            assert!(out.iter().all(|&v| (v - 0.5).abs() < 1e-6));
            frames += out.len() / 2;
        }
        assert!((frames as i64 - 48_000).abs() <= 2, "{frames}");
    }

    #[test]
    fn converter_keeps_centre_channel_of_surround() {
        let mut c = Converter::new(48_000, 6);
        let frame = [0.0, 0.0, 1.0, 0.0, 0.0, 0.0];
        let out = c.convert(&[frame, frame].concat());
        assert!(out[0] > 0.7 && out[1] > 0.7);
    }
}
