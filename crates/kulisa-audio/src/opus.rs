//! Ogg Opus files (RFC 7845), decoded in pure Rust: the format Ren'Py games ship, which
//! kira's decoder (symphonia) does not decode. Pages are read here; packets go to
//! `opus-rs`. Output is always 48 kHz.

use std::io;
use std::sync::Arc;

use kira::Frame;
use kira::sound::FromFileError;
use kira::sound::static_sound::{StaticSoundData, StaticSoundSettings};
use opus_rs::OpusDecoder;

const RATE: u32 = 48_000;
/// The longest Opus packet: 120 ms at 48 kHz, per channel.
const MAX_FRAMES: usize = 5760;

/// Whether `bytes` look like an Ogg Opus file.
pub fn is_ogg_opus(bytes: &[u8]) -> bool {
    bytes.starts_with(b"OggS")
        && Packets::new(bytes.into()).next().is_some_and(|p| p.starts_with(b"OpusHead"))
}

fn new_decoder(channels: usize) -> Result<Box<OpusDecoder>, FromFileError> {
    OpusDecoder::new(RATE as i32, channels).map(Box::new).map_err(bad)
}

/// How many samples (per channel, at 48 kHz) a packet holds, from its TOC byte (RFC 6716
/// section 3.1). Packets of one byte carry no audio and are concealed for that long.
fn samples(packet: &[u8]) -> usize {
    let Some(&toc) = packet.first() else { return 960 };
    let config = toc >> 3;
    // In tenths of a millisecond: SILK, hybrid, then CELT configurations.
    let tenths = match config {
        0..=11 => [100, 200, 400, 600][(config % 4) as usize],
        12..=15 => [100, 200][(config % 2) as usize],
        _ => [25, 50, 100, 200][(config % 4) as usize],
    };
    let frames = match toc & 3 {
        0 => 1,
        1 | 2 => 2,
        _ => packet.get(1).map_or(1, |b| (b & 0x3f) as usize),
    };
    (frames * tenths * 48 / 10).min(MAX_FRAMES)
}

fn bad(what: &str) -> FromFileError {
    FromFileError::IoError(io::Error::new(io::ErrorKind::InvalidData, format!("Ogg Opus: {what}")))
}

/// The packets of the first logical stream in an Ogg file.
#[derive(Clone)]
struct Packets {
    bytes: Arc<[u8]>,
    pos: usize,
    serial: Option<u32>,
    /// Segments of the current page left to read, and where its data continues.
    segments: Vec<u8>,
    data: usize,
    partial: Vec<u8>,
}

/// One page header: (granule position, serial, segment table, where its data starts).
fn page(bytes: &[u8], pos: usize) -> Option<(i64, u32, &[u8], usize)> {
    let h = bytes.get(pos..pos + 27)?;
    if &h[..4] != b"OggS" {
        return None;
    }
    let granule = i64::from_le_bytes(h[6..14].try_into().ok()?);
    let serial = u32::from_le_bytes(h[14..18].try_into().ok()?);
    let count = h[26] as usize;
    let table = bytes.get(pos + 27..pos + 27 + count)?;
    Some((granule, serial, table, pos + 27 + count))
}

impl Packets {
    fn new(bytes: Arc<[u8]>) -> Self {
        Self { bytes, pos: 0, serial: None, segments: Vec::new(), data: 0, partial: Vec::new() }
    }

    /// The last granule position of the stream: its length in samples, pre-skip included.
    fn last_granule(&self) -> Option<i64> {
        let (mut pos, mut last, mut serial) = (0, None, None);
        while let Some((granule, s, table, data)) = page(&self.bytes, pos) {
            let serial = *serial.get_or_insert(s);
            if s == serial && granule >= 0 {
                last = Some(granule);
            }
            pos = data + table.iter().map(|&l| l as usize).sum::<usize>();
        }
        last
    }
}

impl Iterator for Packets {
    type Item = Vec<u8>;

    fn next(&mut self) -> Option<Vec<u8>> {
        loop {
            while !self.segments.is_empty() {
                let len = self.segments.remove(0) as usize;
                let piece = self.bytes.get(self.data..self.data + len)?;
                self.partial.extend_from_slice(piece);
                self.data += len;
                if len < 255 {
                    return Some(std::mem::take(&mut self.partial));
                }
            }
            let (_, serial, table, data) = page(&self.bytes, self.pos)?;
            let size: usize = table.iter().map(|&l| l as usize).sum();
            let ours = *self.serial.get_or_insert(serial) == serial;
            let table = table.to_vec();
            self.pos = data + size;
            if ours {
                self.segments = table;
                self.data = data;
            }
        }
    }
}

/// A streaming Ogg Opus decoder for kira.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))] // seeking state, used only when streaming
pub struct OggOpus {
    start: Packets,
    packets: Packets,
    decoder: Box<OpusDecoder>,
    channels: usize,
    pre_skip: usize,
    gain: f32,
    /// Frames after the pre-skip, and how many are left to drop before the next is heard.
    frames: usize,
    skip: usize,
    position: usize,
    /// Frames decoded past a seek target, heard next.
    leftover: Vec<Frame>,
    pcm: Vec<f32>,
}

impl OggOpus {
    pub fn new(bytes: Arc<[u8]>) -> Result<Self, FromFileError> {
        let mut packets = Packets::new(bytes);
        let head = packets.next().ok_or_else(|| bad("no header"))?;
        if !head.starts_with(b"OpusHead") || head.len() < 19 {
            return Err(bad("no OpusHead"));
        }
        let channels = head[9] as usize;
        let pre_skip = u16::from_le_bytes([head[10], head[11]]) as usize;
        let gain_db = f32::from(i16::from_le_bytes([head[16], head[17]])) / 256.0;
        if head[18] != 0 || !(1..=2).contains(&channels) {
            return Err(FromFileError::UnsupportedChannelConfiguration);
        }
        // OpusTags.
        packets.next().ok_or_else(|| bad("no comment header"))?;
        let total = packets.last_granule().ok_or_else(|| bad("no audio"))?;
        let decoder = new_decoder(channels)?;
        Ok(Self {
            start: packets.clone(),
            packets,
            decoder,
            channels,
            pre_skip,
            gain: 10f32.powf(gain_db / 20.0),
            frames: (total as usize).saturating_sub(pre_skip),
            skip: pre_skip,
            position: 0,
            leftover: Vec::new(),
            pcm: vec![0.0; MAX_FRAMES * channels],
        })
    }

    /// Decodes the whole file (short sounds).
    pub fn decode_all(bytes: Arc<[u8]>) -> Result<StaticSoundData, FromFileError> {
        let mut d = Self::new(bytes)?;
        let mut frames = Vec::with_capacity(d.frames);
        loop {
            let chunk = d.next_frames()?;
            if chunk.is_empty() {
                break;
            }
            frames.extend(chunk);
        }
        Ok(StaticSoundData {
            sample_rate: RATE,
            frames: frames.into(),
            settings: StaticSoundSettings::default(),
            slice: None,
        })
    }

    fn next_frames(&mut self) -> Result<Vec<Frame>, FromFileError> {
        loop {
            let Some(packet) = self.packets.next() else { return Ok(Vec::new()) };
            if self.position >= self.frames {
                return Ok(Vec::new());
            }
            let n = self.decoder.decode(&packet, samples(&packet), &mut self.pcm).map_err(bad)?;
            let drop = self.skip.min(n);
            self.skip -= drop;
            let keep = (n - drop).min(self.frames - self.position);
            if keep == 0 {
                continue;
            }
            let (c, g) = (self.channels, self.gain);
            let out: Vec<Frame> = (drop..drop + keep)
                .map(|i| {
                    if c == 2 {
                        Frame::new(self.pcm[i * 2] * g, self.pcm[i * 2 + 1] * g)
                    } else {
                        Frame::from_mono(self.pcm[i] * g)
                    }
                })
                .collect();
            self.position += keep;
            return Ok(out);
        }
    }
}

// kira streams only off the web; there `Sound::stream` decodes up front with `decode_all`.
#[cfg(not(target_arch = "wasm32"))]
impl kira::sound::streaming::Decoder for OggOpus {
    type Error = FromFileError;

    fn sample_rate(&self) -> u32 {
        RATE
    }

    fn num_frames(&self) -> usize {
        self.frames
    }

    fn decode(&mut self) -> Result<Vec<Frame>, FromFileError> {
        if !self.leftover.is_empty() {
            return Ok(std::mem::take(&mut self.leftover));
        }
        self.next_frames()
    }

    /// Goes back to the start and decodes up to `index` (Opus needs the packets before a
    /// point to decode it right; songs loop from the start, where this costs nothing).
    fn seek(&mut self, index: usize) -> Result<usize, FromFileError> {
        self.packets = self.start.clone();
        self.decoder = new_decoder(self.channels)?;
        self.skip = self.pre_skip;
        self.position = 0;
        self.leftover.clear();
        let target = index.min(self.frames);
        while self.position < target {
            let chunk = self.next_frames()?;
            if chunk.is_empty() {
                break;
            }
            // The rest of the packet that holds the target is heard next.
            if self.position > target {
                let extra = self.position - target;
                self.leftover = chunk[chunk.len() - extra..].to_vec();
                self.position = target;
            }
        }
        Ok(self.position)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An Ogg page holding `packets` (each under 255 bytes).
    fn ogg_page(serial: u32, seq: u32, granule: i64, packets: &[&[u8]]) -> Vec<u8> {
        let mut p = b"OggS".to_vec();
        p.push(0);
        p.push(if seq == 0 { 2 } else { 0 });
        p.extend(granule.to_le_bytes());
        p.extend(serial.to_le_bytes());
        p.extend(seq.to_le_bytes());
        p.extend([0; 4]); // the checksum, which this reader does not check
        p.push(packets.len() as u8);
        p.extend(packets.iter().map(|k| k.len() as u8));
        for k in packets {
            p.extend_from_slice(k);
        }
        p
    }

    fn head(channels: u8, pre_skip: u16) -> Vec<u8> {
        let mut h = b"OpusHead".to_vec();
        h.extend([1, channels]);
        h.extend(pre_skip.to_le_bytes());
        h.extend(48_000u32.to_le_bytes());
        h.extend([0, 0, 0]);
        h
    }

    /// Opus packets of 20 ms of silence: TOC 0xF8 (CELT fullband, 20 ms, mono, one frame)
    /// with no payload, which decoders read as a silent frame.
    fn file(packets: usize, pre_skip: u16) -> Vec<u8> {
        let silence: &[u8] = &[0xF8];
        let mut f = ogg_page(7, 0, 0, &[&head(1, pre_skip)]);
        f.extend(ogg_page(7, 1, 0, &[b"OpusTags\0\0\0\0\0\0\0\0"]));
        let body: Vec<&[u8]> = vec![silence; packets];
        f.extend(ogg_page(7, 2, (packets * 960) as i64, &body));
        f
    }

    #[test]
    fn decodes_ogg_opus_with_pre_skip_and_length() {
        let bytes: Arc<[u8]> = file(5, 312).into();
        assert!(is_ogg_opus(&bytes));
        assert!(!is_ogg_opus(b"OggS but not really"));
        let data = OggOpus::decode_all(bytes.clone()).unwrap();
        assert_eq!(data.sample_rate, 48_000);
        assert_eq!(data.frames.len(), 5 * 960 - 312, "the pre-skip is dropped");
        assert!(data.frames.iter().all(|f| f.left.abs() < 1e-3));

        let mut d = OggOpus::new(bytes).unwrap();
        use kira::sound::streaming::Decoder;
        assert_eq!(d.num_frames(), 5 * 960 - 312);
        let first = d.decode().unwrap().len();
        assert_eq!(first, 960 - 312);
        assert_eq!(d.seek(2000).unwrap(), 2000, "seeks to the frame");
        assert_eq!(d.decode().unwrap().len(), 2 * 960 - 312 + 960 - 2000, "the rest of that packet");
        assert_eq!(d.seek(0).unwrap(), 0);
        assert_eq!(d.decode().unwrap().len(), first);
    }

    #[test]
    fn refuses_what_it_cannot_play() {
        let mut surround = file(1, 0);
        surround[28 + 9] = 6; // channels in OpusHead (after the 27-byte header and a 1-byte table)
        assert!(OggOpus::new(surround.into()).is_err());
        assert!(OggOpus::new(b"OggS".to_vec().into()).is_err());
    }
}
