//! Authenticated commands written to `control` (`PROTOCOL.md`, section 8).
//!
//! Layout, shared with mode B of `docs/specs/robot-protocol.md`:
//!
//! ```text
//! MAGIC 'VF' | VER u8 | TYPE u8 | SEQ u16 | LEN u16 | PAYLOAD (LEN) | MAC (16) | CRC16
//! MAC = HMAC-SHA256(key, nonce_le32 || bytes[0 .. 8 + LEN]) truncated to 16 bytes
//! ```
//!
//! `nonce` is the hub's session nonce (read from `hub_info`, renewed on every connection), so a
//! command recorded on one link cannot be replayed on the next. Within a link the hub refuses a
//! `SEQ` that is not above the last one accepted.

use std::fmt;

use hmac::{Hmac, Mac};
use sha2::Sha256;

use crate::frame::{FrameError, Reader, Writer, check};

pub const TYPE_START: u8 = 0x60;
pub const TYPE_STOP: u8 = 0x61;
pub const TYPE_ACK: u8 = 0x62;
pub const TYPE_RESUME: u8 = 0x63;
pub const TYPE_TARE: u8 = 0x64;
pub const TYPE_LED: u8 = 0x65;
pub const TYPE_WRITE_DESCRIPTOR: u8 = 0x66;
pub const TYPE_KEY_SETUP: u8 = 0x67;

pub const MAC_LEN: usize = 16;
/// Largest payload: one command fits a 244-byte write.
pub const MAX_PAYLOAD: usize = 244 - 8 - MAC_LEN - 2;
/// Largest descriptor chunk in one `WRITE_DESCRIPTOR` (payload minus port, offset, total).
pub const MAX_DESCRIPTOR_CHUNK: usize = MAX_PAYLOAD - 5;

/// One channel to sample.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChannelRate {
    pub port: u8,
    pub voie: u8,
    /// Samples per second; 0 turns the channel off. The hub accepts divisors of its 160 Hz tick
    /// within the probe's `max_rate_hz`.
    pub rate_hz: u16,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Start(Vec<ChannelRate>),
    Stop,
    /// Every frame up to this sequence number arrived (contiguously).
    Ack(u16),
    /// Replay from the frame after this one.
    Resume(u16),
    /// Marks a tare in the stream (the offset itself is applied on the host).
    Tare {
        port: u8,
        voie: u8,
    },
    /// Set the LED; with `flash_ms > 0`, flash it and report the exact time as a flash event.
    Led {
        rgb: [u8; 3],
        flash_ms: u16,
    },
    /// One chunk of a probe descriptor; the hub writes the EEPROM when the last chunk arrives.
    WriteDescriptor {
        port: u8,
        offset: u16,
        total: u16,
        chunk: Vec<u8>,
    },
    /// Install the 32-byte command key. Accepted only on an encrypted link, when the hub has no
    /// key or its setup window is open (button held at power-up). The frame is signed with the
    /// new key itself.
    KeySetup([u8; 32]),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommandError {
    Frame(FrameError),
    BadMac,
    BadPayload(&'static str),
}

impl fmt::Display for CommandError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CommandError::Frame(e) => e.fmt(f),
            CommandError::BadMac => f.write_str("command MAC does not match (wrong key or nonce)"),
            CommandError::BadPayload(why) => write!(f, "bad command payload: {why}"),
        }
    }
}

impl std::error::Error for CommandError {}

impl From<FrameError> for CommandError {
    fn from(e: FrameError) -> Self {
        CommandError::Frame(e)
    }
}

fn mac(key: &[u8], nonce: u32, signed: &[u8]) -> [u8; MAC_LEN] {
    let mut m = <Hmac<Sha256> as Mac>::new_from_slice(key).expect("HMAC takes any key length");
    m.update(&nonce.to_le_bytes());
    m.update(signed);
    let full = m.finalize().into_bytes();
    let mut out = [0u8; MAC_LEN];
    out.copy_from_slice(&full[..MAC_LEN]);
    out
}

impl Command {
    pub fn type_byte(&self) -> u8 {
        match self {
            Command::Start(_) => TYPE_START,
            Command::Stop => TYPE_STOP,
            Command::Ack(_) => TYPE_ACK,
            Command::Resume(_) => TYPE_RESUME,
            Command::Tare { .. } => TYPE_TARE,
            Command::Led { .. } => TYPE_LED,
            Command::WriteDescriptor { .. } => TYPE_WRITE_DESCRIPTOR,
            Command::KeySetup(_) => TYPE_KEY_SETUP,
        }
    }

    fn payload(&self) -> Vec<u8> {
        let mut p = Vec::new();
        match self {
            Command::Start(chs) => {
                p.push(chs.len() as u8);
                for c in chs {
                    p.push(c.port);
                    p.push(c.voie);
                    p.extend_from_slice(&c.rate_hz.to_le_bytes());
                }
            }
            Command::Stop => {}
            Command::Ack(s) | Command::Resume(s) => p.extend_from_slice(&s.to_le_bytes()),
            Command::Tare { port, voie } => p.extend_from_slice(&[*port, *voie]),
            Command::Led { rgb, flash_ms } => {
                p.extend_from_slice(rgb);
                p.extend_from_slice(&flash_ms.to_le_bytes());
            }
            Command::WriteDescriptor {
                port,
                offset,
                total,
                chunk,
            } => {
                p.push(*port);
                p.extend_from_slice(&offset.to_le_bytes());
                p.extend_from_slice(&total.to_le_bytes());
                p.extend_from_slice(chunk);
            }
            Command::KeySetup(k) => p.extend_from_slice(k),
        }
        p
    }

    /// Signed frame. For [`Command::KeySetup`] the key argument is ignored: the frame is signed
    /// with the key it carries.
    pub fn encode(&self, seq: u16, key: &[u8], nonce: u32) -> Vec<u8> {
        let payload = self.payload();
        assert!(
            payload.len() <= MAX_PAYLOAD,
            "command payload {} > {MAX_PAYLOAD}",
            payload.len()
        );
        let mut w = Writer::header(self.type_byte(), 8 + payload.len() + MAC_LEN + 2);
        w.u16(seq);
        w.u16(payload.len() as u16);
        w.bytes(&payload);
        let signing_key: &[u8] = match self {
            Command::KeySetup(k) => k,
            _ => key,
        };
        let tag = mac(signing_key, nonce, &w.0);
        w.bytes(&tag);
        w.finish()
    }

    /// Verify and decode (what the hub does; used by the simulated hub and the tests).
    /// Returns the command and its sequence number.
    pub fn decode(bytes: &[u8], key: &[u8], nonce: u32) -> Result<(Command, u16), CommandError> {
        if bytes.len() < 8 + MAC_LEN + 2 {
            return Err(FrameError::TooShort {
                need: 8 + MAC_LEN + 2,
                got: bytes.len(),
            }
            .into());
        }
        if bytes[..2] != crate::frame::MAGIC {
            return Err(FrameError::BadMagic.into());
        }
        if bytes[2] != crate::frame::VERSION {
            return Err(FrameError::UnsupportedVersion(bytes[2]).into());
        }
        let len = u16::from_le_bytes([bytes[6], bytes[7]]) as usize;
        let total = 8 + len + MAC_LEN + 2;
        check(bytes, total)?;
        if bytes.len() != total {
            return Err(FrameError::BadField("length").into());
        }
        let ty = bytes[3];
        let payload = &bytes[8..8 + len];
        let signing_key: &[u8] = if ty == TYPE_KEY_SETUP {
            if len != 32 {
                return Err(CommandError::BadPayload("key setup carries 32 bytes"));
            }
            payload
        } else {
            key
        };
        let tag = mac(signing_key, nonce, &bytes[..8 + len]);
        // Constant-time comparison.
        let diff = tag
            .iter()
            .zip(&bytes[8 + len..8 + len + MAC_LEN])
            .fold(0u8, |acc, (a, b)| acc | (a ^ b));
        if diff != 0 {
            return Err(CommandError::BadMac);
        }
        let seq = u16::from_le_bytes([bytes[4], bytes[5]]);
        let mut r = Reader::new(payload, 0);
        let need = |n: usize| {
            if len == n {
                Ok(())
            } else {
                Err(CommandError::BadPayload("wrong payload length"))
            }
        };
        let cmd = match ty {
            TYPE_START => {
                if len == 0 {
                    return Err(CommandError::BadPayload("start needs a channel count"));
                }
                let n = r.u8() as usize;
                need(1 + 4 * n)?;
                Command::Start(
                    (0..n)
                        .map(|_| ChannelRate {
                            port: r.u8(),
                            voie: r.u8(),
                            rate_hz: r.u16(),
                        })
                        .collect(),
                )
            }
            TYPE_STOP => {
                need(0)?;
                Command::Stop
            }
            TYPE_ACK => {
                need(2)?;
                Command::Ack(r.u16())
            }
            TYPE_RESUME => {
                need(2)?;
                Command::Resume(r.u16())
            }
            TYPE_TARE => {
                need(2)?;
                Command::Tare {
                    port: r.u8(),
                    voie: r.u8(),
                }
            }
            TYPE_LED => {
                need(5)?;
                Command::Led {
                    rgb: [r.u8(), r.u8(), r.u8()],
                    flash_ms: r.u16(),
                }
            }
            TYPE_WRITE_DESCRIPTOR => {
                if len < 5 {
                    return Err(CommandError::BadPayload("descriptor chunk header"));
                }
                let port = r.u8();
                let offset = r.u16();
                let total = r.u16();
                let chunk = r.rest().to_vec();
                if usize::from(offset) + chunk.len() > usize::from(total) {
                    return Err(CommandError::BadPayload("chunk runs past the total"));
                }
                Command::WriteDescriptor {
                    port,
                    offset,
                    total,
                    chunk,
                }
            }
            TYPE_KEY_SETUP => {
                let mut k = [0u8; 32];
                k.copy_from_slice(payload);
                Command::KeySetup(k)
            }
            t => return Err(FrameError::UnknownType(t).into()),
        };
        Ok((cmd, seq))
    }
}

/// Split a descriptor into `WRITE_DESCRIPTOR` commands.
pub fn descriptor_chunks(port: u8, bytes: &[u8]) -> Vec<Command> {
    let total = bytes.len() as u16;
    bytes
        .chunks(MAX_DESCRIPTOR_CHUNK)
        .enumerate()
        .map(|(i, c)| Command::WriteDescriptor {
            port,
            offset: (i * MAX_DESCRIPTOR_CHUNK) as u16,
            total,
            chunk: c.to_vec(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: [u8; 32] = [7u8; 32];

    #[test]
    fn every_command_round_trips() {
        let cmds = [
            Command::Start(vec![
                ChannelRate {
                    port: 1,
                    voie: 0,
                    rate_hz: 80,
                },
                ChannelRate {
                    port: 3,
                    voie: 1,
                    rate_hz: 80,
                },
            ]),
            Command::Stop,
            Command::Ack(65535),
            Command::Resume(12),
            Command::Tare { port: 1, voie: 0 },
            Command::Led {
                rgb: [255, 0, 10],
                flash_ms: 50,
            },
            Command::WriteDescriptor {
                port: 2,
                offset: 0,
                total: 3,
                chunk: vec![1, 2, 3],
            },
        ];
        for (i, c) in cmds.iter().enumerate() {
            let b = c.encode(i as u16, &KEY, 0xDEAD_BEEF);
            assert_eq!(
                Command::decode(&b, &KEY, 0xDEAD_BEEF).unwrap(),
                (c.clone(), i as u16)
            );
        }
    }

    #[test]
    fn wrong_key_or_nonce_is_refused() {
        let b = Command::Stop.encode(1, &KEY, 1);
        assert_eq!(Command::decode(&b, &[8u8; 32], 1), Err(CommandError::BadMac));
        assert_eq!(Command::decode(&b, &KEY, 2), Err(CommandError::BadMac));
    }

    #[test]
    fn key_setup_signs_with_the_new_key() {
        let new = [9u8; 32];
        let b = Command::KeySetup(new).encode(0, &[], 5);
        let (c, _) = Command::decode(&b, &[], 5).unwrap();
        assert_eq!(c, Command::KeySetup(new));
    }

    #[test]
    fn descriptor_is_chunked_to_fit() {
        let bytes: Vec<u8> = (0..500u16).map(|i| i as u8).collect();
        let cmds = descriptor_chunks(1, &bytes);
        assert_eq!(cmds.len(), 3);
        let mut back = vec![0u8; 500];
        for c in &cmds {
            let b = c.encode(0, &KEY, 0);
            assert!(b.len() <= 244);
            if let (
                Command::WriteDescriptor {
                    offset, chunk, total, ..
                },
                _,
            ) = Command::decode(&b, &KEY, 0).unwrap()
            {
                assert_eq!(total, 500);
                back[offset as usize..offset as usize + chunk.len()].copy_from_slice(&chunk);
            }
        }
        assert_eq!(back, bytes);
    }
}
