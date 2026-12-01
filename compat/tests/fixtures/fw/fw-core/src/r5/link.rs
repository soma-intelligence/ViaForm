//! Host <-> HK-HUB link, protocol version 5 (SPEC R5). Same frame as R3
//! (`MAGIC(0x56 0x46) VER TYPE SEQ(u16) LEN(u16) PAYLOAD CRC16`, see `crate::host`) with
//! VER = 5 and the message set below. Full description: `docs/handkit/firmware/protocol.md`.
//!
//! Host -> hub: HELLO (0x01, empty), ARM (0x02, u8 0/1), UNITS (0x04, 12 x 14-byte unit
//! records as on the RS-485 bus: direct setpoints for `Track` and for the wrist units),
//! CATCH (0x05, 8 bytes: mode u8, aperture u8 /255, ttc u16 ms, close_to u8 /255, hold u8 N,
//! give u8 ms, reserved u8), ESTOP (0x20), CLEAR (0x21).
//! Hub -> host: HELLO (0x81: fw u16, units u8, bus baud u32), STATE (0x12, 1 kHz: t_ms u32,
//! phase u8, flags u8 (bit0 armed, bit1 estop, bit2 host timeout), supply_a u8 (0.25 A), then 12 x
//! 10 bytes: x u16 um, v i16 mm/s, f i16 0.01 N, iq i16 0.01 A, t_winding u8, state<<4|flags-low
//! u8), FAULT (0x30: code u8, unit u8).

use super::N_UNITS;
use super::bus::{UNIT_LEN, UnitCmd};
use super::catch::{CatchCmd, CatchMode};
use super::driver::Status;
use crate::host::{CRC_LEN, HEADER_LEN, MAGIC, crc16};

pub const VERSION: u8 = 5;
/// Largest payload. UNITS carries `N_UNITS` x 14 bytes: 168 with twelve units (2026-11-27), over
/// the old 160, so the limit is 192.
pub const MAX_PAYLOAD: usize = 192;
const _: () = assert!(N_UNITS * UNIT_LEN <= MAX_PAYLOAD && STATE_LEN <= MAX_PAYLOAD);
pub const MAX_FRAME: usize = HEADER_LEN + MAX_PAYLOAD + CRC_LEN;

pub mod ty {
    pub const HELLO: u8 = 0x01;
    pub const ARM: u8 = 0x02;
    pub const UNITS: u8 = 0x04;
    pub const CATCH: u8 = 0x05;
    pub const STATE: u8 = 0x12;
    pub const ESTOP: u8 = 0x20;
    pub const CLEAR: u8 = 0x21;
    pub const FAULT: u8 = 0x30;
    pub const HELLO_REPLY: u8 = 0x81;
}

pub const STATE_LEN: usize = 4 + 1 + 1 + 1 + N_UNITS * 10;

/// Writes a frame; returns its length.
pub fn frame(ty: u8, seq: u16, payload: &[u8], out: &mut [u8]) -> usize {
    let n = HEADER_LEN + payload.len() + CRC_LEN;
    out[0] = MAGIC[0];
    out[1] = MAGIC[1];
    out[2] = VERSION;
    out[3] = ty;
    out[4..6].copy_from_slice(&seq.to_le_bytes());
    out[6..8].copy_from_slice(&(payload.len() as u16).to_le_bytes());
    out[HEADER_LEN..HEADER_LEN + payload.len()].copy_from_slice(payload);
    let c = crc16(&out[..HEADER_LEN + payload.len()]);
    out[n - 2..n].copy_from_slice(&c.to_le_bytes());
    n
}

/// Byte-at-a-time parser, resynchronises on MAGIC after any error.
pub struct Deframer {
    buf: [u8; MAX_FRAME],
    len: usize,
    pub ok: u32,
    pub dropped: u32,
}

impl Default for Deframer {
    fn default() -> Self {
        Self::new()
    }
}

impl Deframer {
    pub const fn new() -> Self {
        Self { buf: [0; MAX_FRAME], len: 0, ok: 0, dropped: 0 }
    }

    /// Feeds one byte; on a complete valid frame calls `f(type, seq, payload)`.
    pub fn push(&mut self, b: u8, f: &mut impl FnMut(u8, u16, &[u8])) {
        if self.len == MAX_FRAME {
            self.drop_one();
        }
        self.buf[self.len] = b;
        self.len += 1;
        loop {
            let s = &self.buf[..self.len];
            let bad = (!s.is_empty() && s[0] != MAGIC[0]) || (s.len() > 1 && s[1] != MAGIC[1]) || (s.len() > 2 && s[2] != VERSION);
            if bad {
                self.drop_one();
                continue;
            }
            if s.len() < HEADER_LEN {
                return;
            }
            let n = u16::from_le_bytes([s[6], s[7]]) as usize;
            if n > MAX_PAYLOAD {
                self.drop_one();
                continue;
            }
            let total = HEADER_LEN + n + CRC_LEN;
            if s.len() < total {
                return;
            }
            let crc = u16::from_le_bytes([s[total - 2], s[total - 1]]);
            if crc16(&s[..total - 2]) != crc {
                self.drop_one();
                continue;
            }
            self.ok += 1;
            f(s[3], u16::from_le_bytes([s[4], s[5]]), &s[HEADER_LEN..HEADER_LEN + n]);
            self.buf.copy_within(total..self.len, 0);
            self.len -= total;
            if self.len == 0 {
                return;
            }
        }
    }

    fn drop_one(&mut self) {
        self.dropped += 1;
        self.buf.copy_within(1..self.len, 0);
        self.len -= 1;
    }
}

pub fn encode_catch(c: &CatchCmd) -> [u8; 8] {
    let ttc = (c.ttc * 1000.0).clamp(0.0, 65535.0) as u16;
    [
        c.mode as u8,
        (c.aperture.clamp(0.0, 1.0) * 255.0 + 0.5) as u8,
        ttc as u8,
        (ttc >> 8) as u8,
        (c.close_to.clamp(0.0, 1.0) * 255.0 + 0.5) as u8,
        c.hold_n.clamp(0.0, 255.0) as u8,
        (c.give_s * 1000.0).clamp(0.0, 255.0) as u8,
        0,
    ]
}

pub fn decode_catch(p: &[u8]) -> Option<CatchCmd> {
    if p.len() != 8 {
        return None;
    }
    Some(CatchCmd {
        mode: CatchMode::from_u8(p[0]),
        aperture: p[1] as f32 / 255.0,
        ttc: u16::from_le_bytes([p[2], p[3]]) as f32 * 1e-3,
        close_to: p[4] as f32 / 255.0,
        hold_n: p[5] as f32,
        give_s: p[6] as f32 * 1e-3,
    })
}

/// UNITS payload: the same 14-byte records as the bus (no seq, no CRC).
pub fn encode_units(cmds: &[UnitCmd; N_UNITS], out: &mut [u8; N_UNITS * UNIT_LEN]) {
    let mut f = [0u8; super::bus::SETPOINTS_LEN];
    super::bus::encode_setpoints(0, cmds, &mut f);
    out.copy_from_slice(&f[4..4 + N_UNITS * UNIT_LEN]);
}

pub fn decode_units(p: &[u8]) -> Option<[UnitCmd; N_UNITS]> {
    if p.len() != N_UNITS * UNIT_LEN {
        return None;
    }
    // Rebuild a bus frame so there is one decoder.
    let mut f = [0u8; super::bus::SETPOINTS_LEN];
    f[0..2].copy_from_slice(&super::bus::SYNC);
    f[2] = super::bus::T_SETPOINTS;
    f[4..4 + p.len()].copy_from_slice(p);
    let n = f.len();
    let c = crc16(&f[2..n - 2]);
    f[n - 2..].copy_from_slice(&c.to_le_bytes());
    let mut out = [UnitCmd::default(); N_UNITS];
    for (i, o) in out.iter_mut().enumerate() {
        *o = super::bus::decode_setpoint(&f, i as u8 + 1)?.1;
    }
    Some(out)
}

pub fn encode_state(t_ms: u32, phase: u8, flags: u8, supply_a: f32, st: &[Status; N_UNITS], out: &mut [u8; STATE_LEN]) {
    out[0..4].copy_from_slice(&t_ms.to_le_bytes());
    out[4] = phase;
    out[5] = flags;
    out[6] = (supply_a * 4.0).clamp(0.0, 255.0) as u8;
    for (i, s) in st.iter().enumerate() {
        let b = &mut out[7 + i * 10..7 + (i + 1) * 10];
        b[0..2].copy_from_slice(&((s.x * 1e6).clamp(0.0, 65535.0) as u16).to_le_bytes());
        b[2..4].copy_from_slice(&((s.v * 1e3).clamp(-32768.0, 32767.0) as i16).to_le_bytes());
        b[4..6].copy_from_slice(&((s.f * 100.0).clamp(-32768.0, 32767.0) as i16).to_le_bytes());
        b[6..8].copy_from_slice(&((s.iq * 100.0).clamp(-32768.0, 32767.0) as i16).to_le_bytes());
        b[8] = s.t_winding.clamp(0.0, 255.0) as u8;
        b[9] = (s.state << 4) | (s.flags & 0x0f);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_survive_noise_and_split_writes() {
        let c = CatchCmd { mode: CatchMode::Anticipate, aperture: 0.8, ttc: 0.183, close_to: 0.6, hold_n: 18.0, give_s: 0.05 };
        let mut buf = [0u8; 64];
        let n = frame(ty::CATCH, 77, &encode_catch(&c), &mut buf);
        let mut d = Deframer::new();
        let mut got = None;
        for b in [0x00u8, 0x56, 0x13, 0xff].iter().chain(buf[..n].iter()) {
            d.push(*b, &mut |t, s, p| got = Some((t, s, decode_catch(p).unwrap())));
        }
        let (t, s, cc) = got.unwrap();
        assert_eq!((t, s), (ty::CATCH, 77));
        assert_eq!(cc.mode, CatchMode::Anticipate);
        assert!((cc.ttc - 0.183).abs() < 1e-6 && (cc.close_to - 0.6).abs() < 0.003 && cc.hold_n == 18.0);
        assert!(STATE_LEN <= MAX_PAYLOAD);
    }

    #[test]
    fn units_payload_roundtrip() {
        let mut cmds = [UnitCmd::default(); N_UNITS];
        cmds[8].sp.mode = super::super::muscle::Mode::Impedance;
        cmds[8].sp.x = 0.006;
        cmds[8].sp.k = 3000.0;
        let mut p = [0u8; N_UNITS * UNIT_LEN];
        encode_units(&cmds, &mut p);
        let back = decode_units(&p).unwrap();
        assert_eq!(back[8].sp.mode, super::super::muscle::Mode::Impedance);
        assert!((back[8].sp.x - 0.006).abs() < 1e-6 && back[8].sp.k == 3000.0);
    }

    #[test]
    fn units_frame_passes_the_deframer() {
        // Twelve records are 168 bytes: the whole frame must reach the handler.
        let mut cmds = [UnitCmd::default(); N_UNITS];
        cmds[N_UNITS - 1].sp.mode = super::super::muscle::Mode::Impedance;
        cmds[N_UNITS - 1].sp.k = 1500.0;
        let mut p = [0u8; N_UNITS * UNIT_LEN];
        encode_units(&cmds, &mut p);
        let mut buf = [0u8; MAX_FRAME];
        let n = frame(ty::UNITS, 9, &p, &mut buf);
        let mut d = Deframer::new();
        let mut got = None;
        for b in &buf[..n] {
            d.push(*b, &mut |t, s, pl| got = Some((t, s, decode_units(pl).unwrap())));
        }
        let (t, s, u) = got.expect("UNITS frame dropped");
        assert_eq!((t, s), (ty::UNITS, 9));
        assert_eq!(u[N_UNITS - 1].sp.mode, super::super::muscle::Mode::Impedance);
        assert_eq!(u[N_UNITS - 1].sp.k, 1500.0);
    }
}
