//! Opus encoding with libopus, written into an Ogg container (RFC 7845).

use super::mixer::{CHANNELS, RATE};
use std::ffi::{c_int, c_void};
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};

// Builds and statically links libopus. The standalone tests pass
// `--cfg standalone` and link the system's libopus instead.
#[cfg(not(standalone))]
use opusic_sys as _;

// The parts of libopus's stable C API that we use (see opus.h).
extern "C" {
    fn opus_encoder_create(
        rate: i32,
        channels: c_int,
        application: c_int,
        error: *mut c_int,
    ) -> *mut c_void;
    fn opus_encode_float(
        encoder: *mut c_void,
        pcm: *const f32,
        frame_size: c_int,
        data: *mut u8,
        max_bytes: i32,
    ) -> i32;
    fn opus_encoder_ctl(encoder: *mut c_void, request: c_int, ...) -> c_int;
    fn opus_encoder_destroy(encoder: *mut c_void);
}

const APPLICATION_AUDIO: c_int = 2049;
const SET_BITRATE: c_int = 4002;
const GET_LOOKAHEAD: c_int = 4027;
const BITRATE: i32 = 128_000;

/// 20 ms, in frames. Also the Ogg granule step, which is always at 48 kHz.
const FRAME: usize = RATE as usize / 50;
/// Largest packet libopus recommends allowing for.
const MAX_PACKET: usize = 4000;
/// Packets per Ogg page (1 s), so an interrupted recording loses little.
const PAGE_PACKETS: usize = 50;

struct Codec(*mut c_void);

// The encoder state is owned by one `Codec` and only used through `&mut`.
unsafe impl Send for Codec {}

impl Codec {
    /// Returns the encoder and its delay in samples.
    fn new() -> Result<(Codec, u16), String> {
        let mut error = 0;
        // SAFETY: valid arguments; `error` outlives the call.
        let ptr = unsafe {
            opus_encoder_create(
                RATE as i32,
                CHANNELS as c_int,
                APPLICATION_AUDIO,
                &mut error,
            )
        };
        if ptr.is_null() || error != 0 {
            return Err(format!(
                "libopus could not create an encoder (error {error})"
            ));
        }
        let codec = Codec(ptr);
        let mut lookahead: i32 = 0;
        // SAFETY: each request is given the argument type opus.h specifies.
        let status = unsafe {
            match opus_encoder_ctl(codec.0, SET_BITRATE, BITRATE) {
                0 => opus_encoder_ctl(codec.0, GET_LOOKAHEAD, &mut lookahead as *mut i32),
                e => e,
            }
        };
        if status != 0 {
            return Err(format!("libopus rejected its settings (error {status})"));
        }
        Ok((codec, lookahead as u16))
    }

    /// `pcm` must be exactly one frame.
    fn encode(&mut self, pcm: &[f32]) -> io::Result<Vec<u8>> {
        assert_eq!(pcm.len(), FRAME * CHANNELS);
        let mut packet = vec![0u8; MAX_PACKET];
        // SAFETY: `pcm` holds FRAME frames and `packet` holds MAX_PACKET bytes.
        let n = unsafe {
            opus_encode_float(
                self.0,
                pcm.as_ptr(),
                FRAME as c_int,
                packet.as_mut_ptr(),
                MAX_PACKET as i32,
            )
        };
        if n < 0 {
            return Err(io::Error::other(format!("libopus encode error {n}")));
        }
        packet.truncate(n as usize);
        Ok(packet)
    }
}

impl Drop for Codec {
    fn drop(&mut self) {
        // SAFETY: created by opus_encoder_create and destroyed only here.
        unsafe { opus_encoder_destroy(self.0) }
    }
}

/// Ogg's CRC-32: polynomial 0x04c11db7, not reflected, starting at zero.
fn crc(data: &[u8]) -> u32 {
    data.iter().fold(0u32, |mut c, &byte| {
        c ^= u32::from(byte) << 24;
        for _ in 0..8 {
            c = (c << 1) ^ if c & 0x8000_0000 != 0 { 0x04c1_1db7 } else { 0 };
        }
        c
    })
}

const BEGIN: u8 = 2;
const END: u8 = 4;

struct Ogg<W: Write> {
    out: W,
    serial: u32,
    sequence: u32,
}

impl<W: Write> Ogg<W> {
    /// Write whole packets as one page. Our pages always fit the 255 segment
    /// limit: at most 50 packets of under 1275 bytes (6 segments) each.
    fn page(&mut self, packets: &[Vec<u8>], granule: u64, flags: u8) -> io::Result<()> {
        let mut lacing = Vec::new();
        for p in packets {
            lacing.extend(std::iter::repeat(255u8).take(p.len() / 255));
            lacing.push((p.len() % 255) as u8);
        }
        let count = u8::try_from(lacing.len()).map_err(|_| io::Error::other("Ogg page too big"))?;
        let mut page = b"OggS\0".to_vec();
        page.push(flags);
        page.extend(granule.to_le_bytes());
        page.extend(self.serial.to_le_bytes());
        page.extend(self.sequence.to_le_bytes());
        page.extend([0; 4]); // checksum, filled in below
        page.push(count);
        page.extend(lacing);
        for p in packets {
            page.extend(p);
        }
        let sum = crc(&page);
        page[22..26].copy_from_slice(&sum.to_le_bytes());
        self.sequence += 1;
        self.out.write_all(&page)?;
        self.out.flush()
    }
}

/// Create an empty file with a name nobody else is using.
pub fn reserve(dir: &Path, stem: &str) -> Result<PathBuf, String> {
    fs::create_dir_all(dir).map_err(|e| format!("Cannot create {}: {e}", dir.display()))?;
    for n in 1..1000 {
        let name = if n == 1 {
            format!("{stem}.opus")
        } else {
            format!("{stem}-{n}.opus")
        };
        let path = dir.join(name);
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(_) => return Ok(path),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("Cannot write {}: {e}", path.display())),
        }
    }
    Err("Too many files with the same name".into())
}

pub struct Encoder {
    codec: Codec,
    ogg: Ogg<BufWriter<File>>,
    /// Samples not yet making up a whole frame.
    pending: Vec<f32>,
    /// Encoded packets waiting for their page.
    packets: Vec<Vec<u8>>,
    pre_skip: u16,
    frames_in: u64,
    frames_encoded: u64,
    pub path: PathBuf,
}

impl Encoder {
    pub fn start(path: PathBuf) -> Result<Encoder, String> {
        Self::open(&path).inspect_err(|_| {
            let _ = fs::remove_file(&path);
        })
    }

    fn open(path: &Path) -> Result<Encoder, String> {
        let (codec, pre_skip) = Codec::new()?;
        let fail = |e: io::Error| format!("Cannot write {}: {e}", path.display());
        let file = File::create(path).map_err(fail)?;
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos());
        let mut ogg = Ogg {
            out: BufWriter::new(file),
            serial: nanos,
            sequence: 0,
        };

        let mut head = b"OpusHead".to_vec();
        head.extend([1, CHANNELS as u8]);
        head.extend(pre_skip.to_le_bytes());
        head.extend(RATE.to_le_bytes());
        head.extend([0, 0, 0]); // output gain, channel mapping family
        ogg.page(&[head], 0, BEGIN).map_err(fail)?;

<<<<<<< HEAD
        let vendor = b"audiorec";
=======
        let vendor = b"freeclip";
>>>>>>> dbbd3e0 (More Features & Android support!)
        let mut tags = b"OpusTags".to_vec();
        tags.extend((vendor.len() as u32).to_le_bytes());
        tags.extend(vendor);
        tags.extend(0u32.to_le_bytes()); // no comments
        ogg.page(&[tags], 0, 0).map_err(fail)?;

        Ok(Encoder {
            codec,
            ogg,
            pending: Vec::new(),
            packets: Vec::new(),
            pre_skip,
            frames_in: 0,
            frames_encoded: 0,
            path: path.to_path_buf(),
        })
    }

<<<<<<< HEAD
=======
    /// Frames written so far (the length of the audio, at 48 kHz).
    pub fn frames(&self) -> u64 {
        self.frames_in
    }

>>>>>>> dbbd3e0 (More Features & Android support!)
    /// Add interleaved stereo samples.
    pub fn write(&mut self, samples: &[f32]) -> Result<(), String> {
        self.frames_in += (samples.len() / CHANNELS) as u64;
        self.pending.extend_from_slice(samples);
        self.drain()
            .map_err(|e| format!("Writing {} failed: {e}", self.path.display()))
    }

    fn drain(&mut self) -> io::Result<()> {
        const LEN: usize = FRAME * CHANNELS;
        let mut used = 0;
        while self.pending.len() - used >= LEN {
            // Keep one page back, so `finish` has packets for the last page.
            if self.packets.len() == PAGE_PACKETS {
                self.ogg.page(&self.packets, self.frames_encoded, 0)?;
                self.packets.clear();
            }
            let packet = self.codec.encode(&self.pending[used..used + LEN])?;
            self.packets.push(packet);
            self.frames_encoded += FRAME as u64;
            used += LEN;
        }
        self.pending.drain(..used);
        Ok(())
    }

    /// Flush the codec's delay and mark the end of the stream.
    pub fn finish(mut self) -> Result<PathBuf, String> {
        let end = self.frames_in + u64::from(self.pre_skip);
        let result = (|| {
            // Pad with silence until every input sample has come out.
            while self.frames_encoded < end {
                let missing = FRAME * CHANNELS - self.pending.len();
                self.pending.extend(std::iter::repeat(0.0).take(missing));
                self.drain()?;
            }
            // The final granule position trims the padding off again.
            self.ogg.page(&self.packets, end, END)?;
            self.ogg.out.get_ref().sync_all()
        })();
        match result {
            Ok(()) => Ok(self.path),
            Err(e) => Err(format!("Finishing {} failed: {e}", self.path.display())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc_matches_the_ogg_polynomial() {
        // Check value of CRC-32 with poly 04c11db7, init 0, no reflection, no xorout.
        assert_eq!(crc(b"123456789"), 0x89a1_897f);
    }

    #[test]
    fn writes_files_of_awkward_lengths() {
<<<<<<< HEAD
        let dir = std::env::temp_dir().join(format!("audiorec-opus-{}", std::process::id()));
=======
        let dir = std::env::temp_dir().join(format!("freeclip-opus-{}", std::process::id()));
>>>>>>> dbbd3e0 (More Features & Android support!)
        for frames in [0, 1, FRAME, FRAME * PAGE_PACKETS, FRAME * 120 + 7] {
            let mut e = Encoder::start(reserve(&dir, "t").unwrap()).unwrap();
            for chunk in vec![0.1f32; frames * CHANNELS].chunks(1234 * CHANNELS) {
                e.write(chunk).unwrap();
            }
            let pre_skip = u64::from(e.pre_skip);
            let data = fs::read(e.finish().unwrap()).unwrap();
            let last = data.windows(4).rposition(|w| w == b"OggS").unwrap();
            assert_eq!(data[last + 5], END);
            let granule = u64::from_le_bytes(data[last + 6..last + 14].try_into().unwrap());
            assert_eq!(granule, frames as u64 + pre_skip);
        }
        fs::remove_dir_all(dir).unwrap();
    }
<<<<<<< HEAD
}
=======
}
>>>>>>> dbbd3e0 (More Features & Android support!)
