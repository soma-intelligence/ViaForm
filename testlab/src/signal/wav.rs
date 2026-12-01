//! WAV (RIFF WAVE) reading and writing.
//!
//! Reads integer PCM (8, 16, 24 and 32 bits), IEEE float (32 and 64 bits) and
//! `WAVE_FORMAT_EXTENSIBLE` wrapping either. Samples come out as `f64` in `[-1, 1]` (integer
//! codes divided by `2^(bits-1)`), one vector per channel.

use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SampleFormat {
    Pcm,
    Float,
}

/// A decoded WAV file.
#[derive(Debug, Clone, PartialEq)]
pub struct Wav {
    pub rate_hz: u32,
    pub bits: u16,
    pub format: SampleFormat,
    /// One vector per channel, normalised to `[-1, 1]`.
    pub channels: Vec<Vec<f64>>,
}

impl Wav {
    /// Samples per channel.
    pub fn len(&self) -> usize {
        self.channels.first().map_or(0, Vec::len)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn duration_s(&self) -> f64 {
        self.len() as f64 / self.rate_hz as f64
    }

    /// Largest magnitude a sample can take before it clips: `(2^(b-1) - 1) / 2^(b-1)` for
    /// integer PCM (the negative code reaches -1), 1 for float.
    pub fn full_scale(&self) -> f64 {
        match self.format {
            SampleFormat::Pcm if self.bits == 8 => 127.0 / 128.0,
            SampleFormat::Pcm => {
                let m = (1u64 << (self.bits - 1)) as f64;
                (m - 1.0) / m
            }
            SampleFormat::Float => 1.0,
        }
    }

    /// One channel, or the mean of all channels when `channel` is `None`.
    pub fn channel(&self, channel: Option<usize>) -> Result<Vec<f64>, WavError> {
        match channel {
            Some(c) => self
                .channels
                .get(c)
                .cloned()
                .ok_or(WavError::NoSuchChannel(c, self.channels.len())),
            None if self.channels.len() == 1 => Ok(self.channels[0].clone()),
            None => {
                let n = self.channels.len() as f64;
                Ok((0..self.len())
                    .map(|i| self.channels.iter().map(|c| c[i]).sum::<f64>() / n)
                    .collect())
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum WavError {
    NotRiff,
    NotWave,
    Truncated(&'static str),
    MissingChunk(&'static str),
    Unsupported(String),
    NoSuchChannel(usize, usize),
}

impl fmt::Display for WavError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WavError::NotRiff => f.write_str("not a RIFF file"),
            WavError::NotWave => f.write_str("RIFF file is not WAVE"),
            WavError::Truncated(what) => write!(f, "WAV file truncated in {what}"),
            WavError::MissingChunk(c) => write!(f, "WAV file has no `{c}` chunk"),
            WavError::Unsupported(s) => write!(f, "unsupported WAV: {s}"),
            WavError::NoSuchChannel(c, n) => {
                write!(f, "channel {c} does not exist (the file has {n})")
            }
        }
    }
}

impl std::error::Error for WavError {}

fn u16_at(b: &[u8], i: usize) -> u16 {
    u16::from_le_bytes([b[i], b[i + 1]])
}

fn u32_at(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]])
}

/// Decode a WAV file held in memory.
pub fn read(bytes: &[u8]) -> Result<Wav, WavError> {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" {
        return Err(WavError::NotRiff);
    }
    if &bytes[8..12] != b"WAVE" {
        return Err(WavError::NotWave);
    }
    let mut pos = 12;
    let mut fmt: Option<(u16, u16, u32, u16, u16)> = None; // tag, channels, rate, block, bits
    let mut data: Option<&[u8]> = None;
    while pos + 8 <= bytes.len() {
        let id = &bytes[pos..pos + 4];
        let size = u32_at(bytes, pos + 4) as usize;
        let body_start = pos + 8;
        // A streamed file may carry a data size larger than the file: read what is there.
        let body_end = (body_start + size).min(bytes.len());
        let body = &bytes[body_start..body_end];
        match id {
            b"fmt " => {
                if body.len() < 16 {
                    return Err(WavError::Truncated("fmt chunk"));
                }
                let mut tag = u16_at(body, 0);
                let channels = u16_at(body, 2);
                let rate = u32_at(body, 4);
                let block = u16_at(body, 12);
                let bits = u16_at(body, 14);
                if tag == 0xFFFE {
                    if body.len() < 26 {
                        return Err(WavError::Truncated("extensible fmt chunk"));
                    }
                    tag = u16_at(body, 24);
                }
                fmt = Some((tag, channels, rate, block, bits));
            }
            b"data" => data = Some(body),
            _ => {}
        }
        pos = body_start + size + (size & 1);
    }
    let (tag, channels, rate, block, bits) = fmt.ok_or(WavError::MissingChunk("fmt "))?;
    let data = data.ok_or(WavError::MissingChunk("data"))?;
    if channels == 0 {
        return Err(WavError::Unsupported("zero channels".into()));
    }
    if rate == 0 {
        return Err(WavError::Unsupported("zero sample rate".into()));
    }
    let format = match (tag, bits) {
        (1, 8 | 16 | 24 | 32) => SampleFormat::Pcm,
        (3, 32 | 64) => SampleFormat::Float,
        (1, b) => return Err(WavError::Unsupported(format!("{b}-bit integer PCM"))),
        (3, b) => return Err(WavError::Unsupported(format!("{b}-bit float"))),
        (t, _) => return Err(WavError::Unsupported(format!("format tag {t:#06x}"))),
    };
    let bps = (bits / 8) as usize;
    let nch = channels as usize;
    let frame = (block as usize).max(bps * nch);
    if frame < bps * nch {
        return Err(WavError::Unsupported(
            "block align smaller than a frame".into(),
        ));
    }
    let frames = data.len() / frame;
    let mut out = vec![Vec::with_capacity(frames); nch];
    for f in 0..frames {
        for (c, ch) in out.iter_mut().enumerate() {
            let i = f * frame + c * bps;
            let s = &data[i..i + bps];
            let v = match (format, bits) {
                (SampleFormat::Pcm, 8) => (s[0] as f64 - 128.0) / 128.0,
                (SampleFormat::Pcm, 16) => i16::from_le_bytes([s[0], s[1]]) as f64 / 32768.0,
                (SampleFormat::Pcm, 24) => {
                    let v = i32::from_le_bytes([0, s[0], s[1], s[2]]) >> 8;
                    v as f64 / 8_388_608.0
                }
                (SampleFormat::Pcm, _) => {
                    i32::from_le_bytes([s[0], s[1], s[2], s[3]]) as f64 / 2_147_483_648.0
                }
                (SampleFormat::Float, 32) => f32::from_le_bytes([s[0], s[1], s[2], s[3]]) as f64,
                (SampleFormat::Float, _) => {
                    f64::from_le_bytes([s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7]])
                }
            };
            ch.push(v);
        }
    }
    Ok(Wav {
        rate_hz: rate,
        bits,
        format,
        channels: out,
    })
}

/// Encode samples (one vector per channel, `[-1, 1]`) as a WAV file. Integer formats clip and
/// round to the nearest code.
pub fn write(rate_hz: u32, bits: u16, format: SampleFormat, channels: &[Vec<f64>]) -> Vec<u8> {
    let nch = channels.len().max(1) as u16;
    let frames = channels.first().map_or(0, Vec::len);
    let bps = (bits / 8) as usize;
    let data_len = frames * bps * nch as usize;
    let tag: u16 = match format {
        SampleFormat::Pcm => 1,
        SampleFormat::Float => 3,
    };
    let mut b = Vec::with_capacity(44 + data_len);
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&((36 + data_len) as u32).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&tag.to_le_bytes());
    b.extend_from_slice(&nch.to_le_bytes());
    b.extend_from_slice(&rate_hz.to_le_bytes());
    b.extend_from_slice(&(rate_hz * (bps as u32) * nch as u32).to_le_bytes());
    b.extend_from_slice(&((bps as u16) * nch).to_le_bytes());
    b.extend_from_slice(&bits.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&(data_len as u32).to_le_bytes());
    for f in 0..frames {
        for ch in channels {
            let v = ch[f];
            match (format, bits) {
                (SampleFormat::Pcm, 8) => {
                    b.push(((v * 128.0).round().clamp(-128.0, 127.0) + 128.0) as u8)
                }
                (SampleFormat::Pcm, 16) => b.extend_from_slice(
                    &((v * 32768.0).round().clamp(-32768.0, 32767.0) as i16).to_le_bytes(),
                ),
                (SampleFormat::Pcm, 24) => {
                    let c = (v * 8_388_608.0).round().clamp(-8_388_608.0, 8_388_607.0) as i32;
                    b.extend_from_slice(&c.to_le_bytes()[..3]);
                }
                (SampleFormat::Pcm, _) => b.extend_from_slice(
                    &((v * 2_147_483_648.0)
                        .round()
                        .clamp(-2_147_483_648.0, 2_147_483_647.0) as i32)
                        .to_le_bytes(),
                ),
                (SampleFormat::Float, 32) => b.extend_from_slice(&(v as f32).to_le_bytes()),
                (SampleFormat::Float, _) => b.extend_from_slice(&v.to_le_bytes()),
            }
        }
    }
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_every_format() {
        let ch: Vec<f64> = (0..200).map(|i| (i as f64 * 0.1).sin() * 0.8).collect();
        for (fmt, bits, tol) in [
            (SampleFormat::Pcm, 8, 1.0 / 127.0),
            (SampleFormat::Pcm, 16, 1.0 / 32767.0),
            (SampleFormat::Pcm, 24, 1.0 / 8_388_607.0),
            (SampleFormat::Pcm, 32, 1e-9),
            (SampleFormat::Float, 32, 1e-7),
            (SampleFormat::Float, 64, 0.0),
        ] {
            let bytes = write(
                48_000,
                bits,
                fmt,
                &[ch.clone(), ch.iter().map(|v| -v).collect()],
            );
            let w = read(&bytes).unwrap();
            assert_eq!(
                (w.rate_hz, w.bits, w.format, w.channels.len()),
                (48_000, bits, fmt, 2)
            );
            assert_eq!(w.len(), 200);
            for (i, v) in ch.iter().enumerate() {
                assert!((w.channels[0][i] - v).abs() <= tol, "{fmt:?} {bits}");
                assert!((w.channels[1][i] + v).abs() <= tol);
            }
            let mono = w.channel(None).unwrap();
            assert!(mono.iter().all(|v| v.abs() <= tol));
        }
    }

    #[test]
    fn extensible_and_odd_chunks() {
        let ch: Vec<f64> = (0..10).map(|i| i as f64 / 20.0).collect();
        let plain = write(44_100, 24, SampleFormat::Pcm, std::slice::from_ref(&ch));
        // Rebuild with an extensible fmt chunk and an odd-sized LIST chunk before data.
        let mut b = Vec::new();
        b.extend_from_slice(b"RIFF\0\0\0\0WAVE");
        b.extend_from_slice(b"fmt ");
        b.extend_from_slice(&40u32.to_le_bytes());
        b.extend_from_slice(&0xFFFEu16.to_le_bytes());
        b.extend_from_slice(&plain[22..36]);
        b.extend_from_slice(&22u16.to_le_bytes());
        b.extend_from_slice(&24u16.to_le_bytes());
        b.extend_from_slice(&4u32.to_le_bytes());
        b.extend_from_slice(&1u16.to_le_bytes());
        b.extend_from_slice(&[0; 14]);
        b.extend_from_slice(b"LIST");
        b.extend_from_slice(&3u32.to_le_bytes());
        b.extend_from_slice(b"abc\0");
        b.extend_from_slice(&plain[36..]);
        let w = read(&b).unwrap();
        assert_eq!(w.bits, 24);
        assert!((w.channels[0][9] - 0.45).abs() < 1e-6);
    }

    #[test]
    fn errors() {
        assert_eq!(read(b"nope"), Err(WavError::NotRiff));
        let mut b = write(8000, 16, SampleFormat::Pcm, &[vec![0.0; 4]]);
        b[20] = 2; // ADPCM
        assert!(matches!(read(&b), Err(WavError::Unsupported(_))));
    }
}
