//! Reading Ogg Opus files back into 48 kHz stereo samples, for the editor.
//! Handles what freeclip writes and ordinary mono or stereo Ogg Opus files.
//! Chained streams and surround layouts are not supported.

use super::mixer::{CHANNELS, RATE};
use std::ffi::{c_int, c_void};
use std::path::Path;

extern "C" {
    fn opus_decoder_create(rate: i32, channels: c_int, error: *mut c_int) -> *mut c_void;
    fn opus_decode_float(
        decoder: *mut c_void,
        data: *const u8,
        len: i32,
        pcm: *mut f32,
        frame_size: c_int,
        decode_fec: c_int,
    ) -> c_int;
    fn opus_decoder_destroy(decoder: *mut c_void);
}

/// Longest packet libopus can produce: 120 ms.
const MAX_FRAME: usize = RATE as usize * 120 / 1000;
/// One waveform bucket covers this many frames.
pub const PEAK_FRAMES: usize = 512;

/// Decoded audio, shared by every clip on the timeline that came from it.
pub struct Audio {
    pub name: String,
    /// Interleaved stereo.
    pub samples: Vec<f32>,
    /// Largest absolute sample in each `PEAK_FRAMES` block, for drawing.
    pub peaks: Vec<f32>,
}

impl Audio {
    pub fn new(name: impl Into<String>, samples: Vec<f32>) -> Audio {
        let peaks = samples
            .chunks(PEAK_FRAMES * CHANNELS)
            .map(|c| c.iter().fold(0.0f32, |m, v| m.max(v.abs())))
            .collect();
        Audio {
            name: name.into(),
            samples,
            peaks,
        }
    }

    pub fn frames(&self) -> usize {
        self.samples.len() / CHANNELS
    }
}

struct Decoder(*mut c_void);

impl Decoder {
    fn new(channels: usize) -> Result<Decoder, String> {
        let mut error = 0;
        // SAFETY: valid arguments; `error` outlives the call.
        let ptr = unsafe { opus_decoder_create(RATE as i32, channels as c_int, &mut error) };
        if ptr.is_null() || error != 0 {
            return Err(format!("libopus could not create a decoder (error {error})"));
        }
        Ok(Decoder(ptr))
    }

    /// Decode one packet, appending interleaved samples (`channels` per frame).
    fn decode(&mut self, packet: &[u8], out: &mut Vec<f32>, channels: usize) -> Result<(), String> {
        let start = out.len();
        out.resize(start + MAX_FRAME * channels, 0.0);
        // SAFETY: `out` has room for MAX_FRAME frames after `start`.
        let n = unsafe {
            opus_decode_float(
                self.0,
                packet.as_ptr(),
                packet.len() as i32,
                out[start..].as_mut_ptr(),
                MAX_FRAME as c_int,
                0,
            )
        };
        if n < 0 {
            out.truncate(start);
            return Err(format!("libopus decode error {n}"));
        }
        out.truncate(start + n as usize * channels);
        Ok(())
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        // SAFETY: created by opus_decoder_create and destroyed only here.
        unsafe { opus_decoder_destroy(self.0) }
    }
}

struct Stream {
    packets: Vec<Vec<u8>>,
    /// Granule position of the last page (end of the audio, plus pre-skip).
    last_granule: Option<u64>,
}

/// Split an Ogg file into the packets of its first logical stream.
fn packets(data: &[u8]) -> Result<Stream, String> {
    let mut pos = 0;
    let mut serial = None;
    let mut packets = Vec::new();
    let mut open: Vec<u8> = Vec::new();
    let mut last_granule = None;
    while pos + 27 <= data.len() {
        if &data[pos..pos + 4] != b"OggS" || data[pos + 4] != 0 {
            return Err("Not an Ogg file (or it is damaged)".into());
        }
        let flags = data[pos + 5];
        let granule = u64::from_le_bytes(data[pos + 6..pos + 14].try_into().unwrap());
        let page_serial = u32::from_le_bytes(data[pos + 14..pos + 18].try_into().unwrap());
        let segments = data[pos + 26] as usize;
        let table = pos + 27;
        let body = table + segments;
        if body > data.len() {
            break; // truncated file: use what we have
        }
        let size: usize = data[table..body].iter().map(|&b| b as usize).sum();
        let end = (body + size).min(data.len());
        let truncated = body + size > data.len();
        pos = body + size;

        if *serial.get_or_insert(page_serial) != page_serial {
            if flags & 1 == 0 && last_granule.is_some() {
                break; // a second stream is chained on; ignore it
            }
            continue;
        }
        let mut at = body;
        for &lace in &data[table..body] {
            let lace = lace as usize;
            let stop = (at + lace).min(end);
            open.extend_from_slice(&data[at.min(stop)..stop]);
            at += lace;
            if lace < 255 {
                packets.push(std::mem::take(&mut open));
            }
        }
        if granule != u64::MAX {
            last_granule = Some(granule);
        }
        if flags & 4 != 0 || truncated {
            break;
        }
    }
    if packets.len() < 2 {
        return Err("No audio found in this file".into());
    }
    Ok(Stream {
        packets,
        last_granule,
    })
}

pub fn decode_ogg_opus(data: &[u8], name: &str) -> Result<Audio, String> {
    let stream = packets(data)?;
    let head = &stream.packets[0];
    if head.len() < 19 || &head[..8] != b"OpusHead" {
        return Err("This is an Ogg file, but not Opus audio".into());
    }
    let channels = head[9] as usize;
    let pre_skip = u16::from_le_bytes([head[10], head[11]]) as usize;
    let gain_q8 = i16::from_le_bytes([head[16], head[17]]);
    if head[18] != 0 || !(1..=2).contains(&channels) {
        return Err("Only mono and stereo Opus files are supported".into());
    }
    let gain = 10f32.powf(f32::from(gain_q8) / (256.0 * 20.0));

    let mut decoder = Decoder::new(channels)?;
    let mut raw: Vec<f32> = Vec::new();
    // Packet 1 is OpusTags.
    for packet in &stream.packets[2..] {
        // A damaged packet becomes silence rather than losing the whole file.
        if decoder.decode(packet, &mut raw, channels).is_err() {
            raw.extend(std::iter::repeat(0.0).take(FRAME_20MS * channels));
        }
    }
    let mut frames = raw.len() / channels;
    let skip = pre_skip.min(frames);
    let mut end = frames;
    if let Some(g) = stream.last_granule {
        // The last granule position says where the real audio ends.
        end = end.min((g as usize).max(skip));
    }
    frames = end - skip;

    let mut samples = Vec::with_capacity(frames * CHANNELS);
    for f in raw[skip * channels..end * channels].chunks_exact(channels) {
        let (l, r) = if channels == 1 { (f[0], f[0]) } else { (f[0], f[1]) };
        samples.push(l * gain);
        samples.push(r * gain);
    }
    Ok(Audio::new(name, samples))
}

const FRAME_20MS: usize = RATE as usize / 50;

pub fn decode_file(path: &Path) -> Result<Audio, String> {
    let data = std::fs::read(path).map_err(|e| format!("Cannot read {}: {e}", path.display()))?;
    let name = path
        .file_name()
        .map_or_else(|| "clip".into(), |n| n.to_string_lossy().into_owned());
    decode_ogg_opus(&data, &name).map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::opus::{reserve, Encoder};

    fn sine(frames: usize) -> Vec<f32> {
        (0..frames)
            .flat_map(|i| {
                let v = (i as f32 * 440.0 * std::f32::consts::TAU / RATE as f32).sin() * 0.5;
                [v, -v]
            })
            .collect()
    }

    #[test]
    fn decodes_what_the_encoder_wrote() {
        let dir = std::env::temp_dir().join(format!("freeclip-dec-{}", std::process::id()));
        for frames in [1, 1000, RATE as usize * 2 + 77] {
            let mut e = Encoder::start(reserve(&dir, "d").unwrap()).unwrap();
            e.write(&sine(frames)).unwrap();
            let path = e.finish().unwrap();
            let audio = decode_file(&path).unwrap();
            assert_eq!(audio.frames(), frames, "length must match exactly");
            if frames > 5000 {
                // Opus is lossy, but a tone should come back at about its level.
                let mid = &audio.samples[4000 * 2..8000 * 2];
                let peak = mid.iter().fold(0.0f32, |m, v| m.max(v.abs()));
                assert!((0.4..0.6).contains(&peak), "peak {peak}");
                assert!(audio.peaks.iter().any(|&p| p > 0.4));
            }
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn reads_mono_files_made_by_other_encoders() {
        let dir = std::env::temp_dir().join(format!("freeclip-dec3-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("mono.opus");
        let made = std::process::Command::new("ffmpeg")
            .args(["-v", "error", "-f", "lavfi", "-i", "sine=frequency=440:duration=2:sample_rate=44100"])
            .args(["-ac", "1", "-c:a", "libopus"])
            .arg(&file)
            .status();
        if !made.is_ok_and(|s| s.success()) {
            eprintln!("skipped: ffmpeg with libopus not available");
            return;
        }
        let audio = decode_file(&file).unwrap();
        let seconds = audio.frames() as f32 / RATE as f32;
        assert!((seconds - 2.0).abs() < 0.05, "{seconds} s");
        assert!(audio.samples.chunks(2).all(|f| f[0] == f[1]), "mono becomes dual mono");
        assert!(audio.peaks.iter().any(|&p| p > 0.05));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn rejects_garbage_and_truncation_gracefully() {
        assert!(decode_ogg_opus(b"hello world, not ogg at all......", "x").is_err());
        let dir = std::env::temp_dir().join(format!("freeclip-dec2-{}", std::process::id()));
        let mut e = Encoder::start(reserve(&dir, "t").unwrap()).unwrap();
        e.write(&sine(RATE as usize * 3)).unwrap();
        let data = std::fs::read(e.finish().unwrap()).unwrap();
        let cut = &data[..data.len() * 2 / 3];
        let audio = decode_ogg_opus(cut, "cut").unwrap();
        assert!(audio.frames() > RATE as usize / 2 && audio.frames() < RATE as usize * 3);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
