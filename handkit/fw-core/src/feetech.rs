//! Feetech serial bus servo packet codec (SCS and STS series).
//!
//! Packet layout (instruction and status share it):
//! `0xFF 0xFF ID LEN CODE PARAM... CHECKSUM`, `LEN = params + 2`,
//! `CHECKSUM = !(ID + LEN + CODE + sum(PARAM)) & 0xFF`.
//! CODE is the instruction (host to servo) or the error byte (servo to host).
//!
//! Byte order of 16-bit registers: SCS series (SCS0009, "End = 1") is big-endian (high byte at
//! the lower address), STS series (STS3215, "End = 0") is little-endian. Sources are listed in
//! `docs/handkit/firmware/README.md`.

/// Servo series, decides the byte order and the register map.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Series {
    /// SCS0009 class (Waveshare SC09): big-endian 16-bit words, 1024 counts over 300 deg.
    Scs,
    /// STS3215 class (Waveshare ST3215): little-endian 16-bit words, 4096 counts over 360 deg.
    Sts,
}

/// Broadcast id: every servo executes, none replies.
pub const BROADCAST: u8 = 0xFE;
/// Packet header byte (sent twice).
pub const HEADER: u8 = 0xFF;
/// Bytes of a packet that are not parameters: 2 header, id, len, code, checksum.
pub const OVERHEAD: usize = 6;

/// Instruction codes (FTServo SDK `INST.h`).
pub mod instr {
    pub const PING: u8 = 0x01;
    pub const READ: u8 = 0x02;
    pub const WRITE: u8 = 0x03;
    pub const REG_WRITE: u8 = 0x04;
    pub const ACTION: u8 = 0x05;
    pub const SYNC_READ: u8 = 0x82;
    pub const SYNC_WRITE: u8 = 0x83;
}

/// SCS series register addresses (FTServo SDK `SCSCL.h`, Waveshare SC memory table).
pub mod scs {
    pub const FW_MAJOR: u8 = 0;
    pub const END: u8 = 2;
    pub const ID: u8 = 5;
    pub const BAUD_RATE: u8 = 6;
    pub const RESPONSE_LEVEL: u8 = 8;
    pub const MIN_ANGLE_LIMIT: u8 = 9;
    pub const MAX_ANGLE_LIMIT: u8 = 11;
    pub const MAX_TEMPERATURE: u8 = 13;
    /// EEPROM "max torque", 0..1000 in 0.1 %. The SCS map has no RAM torque-limit register
    /// (address 48 is the lock flag on SCS), so the firmware caps torque by writing this
    /// register with the lock flag left at 1 (the write is not persisted). Unverified on
    /// hardware, see GAPS.md.
    pub const MAX_TORQUE: u8 = 16;
    /// Register the firmware writes to cap torque on this series.
    pub const TORQUE_LIMIT: u8 = MAX_TORQUE;
    pub const CW_DEAD: u8 = 26;
    pub const CCW_DEAD: u8 = 27;
    pub const TORQUE_ENABLE: u8 = 40;
    pub const GOAL_POSITION: u8 = 42;
    pub const GOAL_TIME: u8 = 44;
    pub const GOAL_SPEED: u8 = 46;
    pub const LOCK: u8 = 48;
    pub const PRESENT_POSITION: u8 = 56;
    pub const PRESENT_SPEED: u8 = 58;
    pub const PRESENT_LOAD: u8 = 60;
    pub const PRESENT_VOLTAGE: u8 = 62;
    pub const PRESENT_TEMPERATURE: u8 = 63;
    pub const STATUS: u8 = 65;
    pub const MOVING: u8 = 66;
    /// Listed in the SDK header, absent from the SC memory table; not used by the firmware.
    pub const PRESENT_CURRENT: u8 = 69;
    /// Direction bit of present speed (SDK `SCSCL::ReadSpeed`).
    pub const SPEED_SIGN_BIT: u8 = 15;
    /// Direction bit of present load (SDK `SCSCL::ReadLoad`, memory table "BIT10").
    pub const LOAD_SIGN_BIT: u8 = 10;
}

/// STS series register addresses (FTServo SDK `SMS_STS.h`, Waveshare ST memory table).
pub mod sts {
    pub const FW_MAJOR: u8 = 0;
    pub const END: u8 = 2;
    pub const ID: u8 = 5;
    pub const BAUD_RATE: u8 = 6;
    pub const RESPONSE_LEVEL: u8 = 8;
    pub const MIN_ANGLE_LIMIT: u8 = 9;
    pub const MAX_ANGLE_LIMIT: u8 = 11;
    pub const MAX_TEMPERATURE: u8 = 13;
    /// EEPROM max torque, copied into TORQUE_LIMIT at power-on.
    pub const MAX_TORQUE: u8 = 16;
    pub const CW_DEAD: u8 = 26;
    pub const CCW_DEAD: u8 = 27;
    pub const OFFSET: u8 = 31;
    pub const MODE: u8 = 33;
    pub const TORQUE_ENABLE: u8 = 40;
    pub const ACCELERATION: u8 = 41;
    pub const GOAL_POSITION: u8 = 42;
    pub const GOAL_TIME: u8 = 44;
    pub const GOAL_SPEED: u8 = 46;
    /// RAM torque limit, 0..1000 in 0.1 %.
    pub const TORQUE_LIMIT: u8 = 48;
    pub const LOCK: u8 = 55;
    pub const PRESENT_POSITION: u8 = 56;
    pub const PRESENT_SPEED: u8 = 58;
    pub const PRESENT_LOAD: u8 = 60;
    pub const PRESENT_VOLTAGE: u8 = 62;
    pub const PRESENT_TEMPERATURE: u8 = 63;
    pub const STATUS: u8 = 65;
    pub const MOVING: u8 = 66;
    pub const PRESENT_CURRENT: u8 = 69;
    pub const POSITION_SIGN_BIT: u8 = 15;
    pub const SPEED_SIGN_BIT: u8 = 15;
    pub const LOAD_SIGN_BIT: u8 = 10;
}

/// Torque-limit register address for a series.
pub fn torque_limit_addr(series: Series) -> u8 {
    match series {
        Series::Scs => scs::TORQUE_LIMIT,
        Series::Sts => sts::TORQUE_LIMIT,
    }
}

/// Status error byte bits (servo status register layout).
pub mod error {
    pub const VOLTAGE: u8 = 1 << 0;
    pub const ANGLE: u8 = 1 << 1;
    pub const OVERHEAT: u8 = 1 << 2;
    pub const RANGE: u8 = 1 << 3;
    pub const CHECKSUM: u8 = 1 << 4;
    pub const OVERLOAD: u8 = 1 << 5;
}

/// `!(sum of bytes from ID to the last parameter) & 0xFF`.
pub fn checksum(id_to_last_param: &[u8]) -> u8 {
    let mut s: u8 = 0;
    for b in id_to_last_param {
        s = s.wrapping_add(*b);
    }
    !s
}

/// 16-bit value to register bytes in address order.
pub fn put_u16(series: Series, v: u16) -> [u8; 2] {
    match series {
        Series::Scs => v.to_be_bytes(),
        Series::Sts => v.to_le_bytes(),
    }
}

/// Register bytes in address order to a 16-bit value.
pub fn get_u16(series: Series, b: [u8; 2]) -> u16 {
    match series {
        Series::Scs => u16::from_be_bytes(b),
        Series::Sts => u16::from_le_bytes(b),
    }
}

/// Sign-magnitude decode: bit `sign_bit` is the direction, the bits below are the magnitude.
pub fn decode_signed(raw: u16, sign_bit: u8) -> i16 {
    let mask = (1u32 << sign_bit) - 1;
    let mag = (raw as u32 & mask) as i32;
    let v = if raw as u32 & (1u32 << sign_bit) != 0 { -mag } else { mag };
    v.clamp(i16::MIN as i32, i16::MAX as i32) as i16
}

/// Sign-magnitude encode (inverse of [`decode_signed`]), magnitude saturated.
pub fn encode_signed(v: i16, sign_bit: u8) -> u16 {
    let mask = (1u32 << sign_bit) - 1;
    let mag = (v as i32).unsigned_abs().min(mask);
    let mut r = mag as u16;
    if v < 0 {
        r |= 1u16 << sign_bit;
    }
    r
}

/// Writes a packet with a parameter writer; returns the length or 0 when `out` is too small.
fn frame(id: u8, code: u8, n_params: usize, out: &mut [u8], fill: impl FnOnce(&mut [u8])) -> usize {
    let total = OVERHEAD + n_params;
    if out.len() < total || n_params + 2 > 255 {
        return 0;
    }
    out[0] = HEADER;
    out[1] = HEADER;
    out[2] = id;
    out[3] = (n_params + 2) as u8;
    out[4] = code;
    fill(&mut out[5..5 + n_params]);
    out[total - 1] = checksum(&out[2..total - 1]);
    total
}

pub fn encode_ping(id: u8, out: &mut [u8]) -> usize {
    frame(id, instr::PING, 0, out, |_| {})
}

pub fn encode_read(id: u8, addr: u8, len: u8, out: &mut [u8]) -> usize {
    frame(id, instr::READ, 2, out, |p| {
        p[0] = addr;
        p[1] = len;
    })
}

pub fn encode_write(id: u8, addr: u8, data: &[u8], out: &mut [u8]) -> usize {
    frame(id, instr::WRITE, 1 + data.len(), out, |p| {
        p[0] = addr;
        p[1..].copy_from_slice(data);
    })
}

pub fn encode_reg_write(id: u8, addr: u8, data: &[u8], out: &mut [u8]) -> usize {
    frame(id, instr::REG_WRITE, 1 + data.len(), out, |p| {
        p[0] = addr;
        p[1..].copy_from_slice(data);
    })
}

pub fn encode_action(out: &mut [u8]) -> usize {
    frame(BROADCAST, instr::ACTION, 0, out, |_| {})
}

/// SYNC_WRITE to `BROADCAST`: params = addr, data_len, then per servo id + data_len bytes.
/// Items whose data is not exactly `data_len` long make the call return 0.
pub fn encode_sync_write(addr: u8, data_len: u8, items: &[(u8, &[u8])], out: &mut [u8]) -> usize {
    if items.iter().any(|(_, d)| d.len() != data_len as usize) {
        return 0;
    }
    let n = 2 + items.len() * (1 + data_len as usize);
    frame(BROADCAST, instr::SYNC_WRITE, n, out, |p| {
        p[0] = addr;
        p[1] = data_len;
        let mut k = 2;
        for (id, d) in items {
            p[k] = *id;
            p[k + 1..k + 1 + d.len()].copy_from_slice(d);
            k += 1 + d.len();
        }
    })
}

/// SYNC_READ to `BROADCAST`: params = addr, len, ids. Each listed servo answers with its own
/// status packet carrying `len` bytes, in the order of the list.
pub fn encode_sync_read(addr: u8, len: u8, ids: &[u8], out: &mut [u8]) -> usize {
    frame(BROADCAST, instr::SYNC_READ, 2 + ids.len(), out, |p| {
        p[0] = addr;
        p[1] = len;
        p[2..].copy_from_slice(ids);
    })
}

/// Status packet (servo side): `error` in the CODE position.
pub fn encode_status(id: u8, error: u8, params: &[u8], out: &mut [u8]) -> usize {
    frame(id, error, params.len(), out, |p| p.copy_from_slice(params))
}

/// A decoded packet borrowing its parameters from the input buffer.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Packet<'a> {
    pub id: u8,
    /// Instruction (instruction packet) or error byte (status packet).
    pub code: u8,
    pub params: &'a [u8],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecodeError {
    /// The bytes so far are a valid prefix; wait for more.
    Incomplete,
    /// `buf` does not start with `0xFF 0xFF` followed by an id other than 0xFF.
    BadHeader,
    BadChecksum,
    /// LEN below 2.
    BadLength,
}

/// Decodes one packet at the start of `buf`. Returns the packet and the bytes consumed.
/// On `BadHeader`, `BadChecksum` or `BadLength` the caller drops one byte and retries
/// (see [`find_packet`]).
pub fn decode(buf: &[u8]) -> Result<(Packet<'_>, usize), DecodeError> {
    if buf.is_empty() {
        return Err(DecodeError::Incomplete);
    }
    if buf[0] != HEADER {
        return Err(DecodeError::BadHeader);
    }
    if buf.len() < 2 {
        return Err(DecodeError::Incomplete);
    }
    if buf[1] != HEADER {
        return Err(DecodeError::BadHeader);
    }
    if buf.len() < 3 {
        return Err(DecodeError::Incomplete);
    }
    if buf[2] == HEADER {
        // A third 0xFF: the real header starts one byte later.
        return Err(DecodeError::BadHeader);
    }
    if buf.len() < 4 {
        return Err(DecodeError::Incomplete);
    }
    let len = buf[3] as usize;
    if len < 2 {
        return Err(DecodeError::BadLength);
    }
    let total = 4 + len;
    if buf.len() < total {
        return Err(DecodeError::Incomplete);
    }
    if checksum(&buf[2..total - 1]) != buf[total - 1] {
        return Err(DecodeError::BadChecksum);
    }
    Ok((Packet { id: buf[2], code: buf[4], params: &buf[5..total - 1] }, total))
}

/// Scans `buf` for the first valid packet, skipping noise. Returns the packet and the index
/// just after it, or `None` when no complete valid packet is present.
pub fn find_packet(buf: &[u8]) -> Option<(Packet<'_>, usize)> {
    let mut start = 0;
    while start < buf.len() {
        match decode(&buf[start..]) {
            Ok((p, n)) => return Some((p, start + n)),
            Err(DecodeError::Incomplete) => return None,
            Err(_) => start += 1,
        }
    }
    None
}

/// Bus time of `bytes` at `baud` (8N1, 10 bits per byte), in microseconds, rounded up.
pub fn wire_us(bytes: usize, baud: u32) -> u32 {
    ((bytes as u64 * 10 * 1_000_000).div_ceil(baud as u64)) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ping_matches_manual_example() {
        let mut b = [0u8; 16];
        let n = encode_ping(1, &mut b);
        assert_eq!(&b[..n], &[0xFF, 0xFF, 0x01, 0x02, 0x01, 0xFB]);
        let (p, used) = decode(&b[..n]).unwrap();
        assert_eq!((p.id, p.code, p.params.len(), used), (1, instr::PING, 0, 6));
    }

    #[test]
    fn read_present_position_bytes() {
        // READ id 1, addr 0x38, 2 bytes: 1+4+2+0x38+2 = 0x41, !0x41 = 0xBE.
        let mut b = [0u8; 16];
        let n = encode_read(1, 0x38, 2, &mut b);
        assert_eq!(&b[..n], &[0xFF, 0xFF, 0x01, 0x04, 0x02, 0x38, 0x02, 0xBE]);
    }

    #[test]
    fn write_goal_position_both_orders() {
        let mut b = [0u8; 16];
        // STS id 1 goal 2048 (0x0800) little-endian: params 2A 00 08.
        let n = encode_write(1, sts::GOAL_POSITION, &put_u16(Series::Sts, 2048), &mut b);
        let sum: u32 = [0x01u32, 0x05, 0x03, 0x2A, 0x00, 0x08].iter().sum();
        assert_eq!(&b[..n], &[0xFF, 0xFF, 0x01, 0x05, 0x03, 0x2A, 0x00, 0x08, !(sum as u8)]);
        assert_eq!(b[n - 1], 0xC4);
        // SCS id 1 goal 512 (0x0200) big-endian: params 2A 02 00.
        let n = encode_write(1, scs::GOAL_POSITION, &put_u16(Series::Scs, 512), &mut b);
        assert_eq!(&b[..n - 1], &[0xFF, 0xFF, 0x01, 0x05, 0x03, 0x2A, 0x02, 0x00]);
        assert_eq!(get_u16(Series::Scs, [0x02, 0x00]), 512);
        assert_eq!(get_u16(Series::Sts, [0x00, 0x08]), 2048);
    }

    #[test]
    fn sync_write_layout() {
        let mut b = [0u8; 64];
        let a = put_u16(Series::Sts, 0x0800);
        let c = put_u16(Series::Sts, 0x0400);
        let n = encode_sync_write(sts::GOAL_POSITION, 2, &[(1, &a), (2, &c)], &mut b);
        // LEN = (data_len + 1) * n + 4 = 10 (same as SDK SCS::syncWrite).
        assert_eq!(&b[..n - 1], &[0xFF, 0xFF, 0xFE, 0x0A, 0x83, 0x2A, 0x02, 0x01, 0x00, 0x08, 0x02, 0x00, 0x04]);
        assert_eq!(b[n - 1], checksum(&b[2..n - 1]));
        assert_eq!(n, 14);
        // Wrong item length rejected.
        assert_eq!(encode_sync_write(42, 2, &[(1, &[1u8][..])], &mut b), 0);
    }

    #[test]
    fn sync_read_layout() {
        let mut b = [0u8; 32];
        let n = encode_sync_read(0x38, 6, &[1, 2, 3], &mut b);
        // LEN = ids + 4 (SDK SCS::syncReadPacketTx).
        assert_eq!(&b[..n - 1], &[0xFF, 0xFF, 0xFE, 0x07, 0x82, 0x38, 0x06, 1, 2, 3]);
        let expect = !((0xFEu32 + 7 + 0x82 + 0x38 + 6 + 1 + 2 + 3) as u8);
        assert_eq!(b[n - 1], expect);
    }

    #[test]
    fn status_decode_and_errors() {
        let mut b = [0u8; 16];
        let n = encode_status(3, 0, &[0x00, 0x08, 0x00, 0x00, 0x05, 0x04], &mut b);
        let (p, used) = decode(&b[..n]).unwrap();
        assert_eq!(p.id, 3);
        assert_eq!(p.code, 0);
        assert_eq!(p.params, &[0x00, 0x08, 0x00, 0x00, 0x05, 0x04]);
        assert_eq!(used, n);
        // Load 0x0405: bit 10 set, magnitude 5.
        assert_eq!(decode_signed(get_u16(Series::Sts, [0x05, 0x04]), sts::LOAD_SIGN_BIT), -5);
        // Partial buffers.
        for k in 0..n {
            assert_eq!(decode(&b[..k]).unwrap_err(), DecodeError::Incomplete, "prefix {k}");
        }
        // Checksum error.
        let mut bad = b;
        bad[6] ^= 0x10;
        assert_eq!(decode(&bad[..n]).unwrap_err(), DecodeError::BadChecksum);
        // Header error and LEN error.
        assert_eq!(decode(&[0x00, 0xFF]).unwrap_err(), DecodeError::BadHeader);
        assert_eq!(decode(&[0xFF, 0xFF, 0x01, 0x01, 0x00]).unwrap_err(), DecodeError::BadLength);
        // Noise before a packet is skipped.
        let mut noisy = [0u8; 20];
        noisy[0] = 0x13;
        noisy[1] = 0xFF;
        noisy[2..2 + n].copy_from_slice(&b[..n]);
        let (p, end) = find_packet(&noisy[..2 + n]).unwrap();
        assert_eq!((p.id, end), (3, 2 + n));
    }

    #[test]
    fn signed_round_trip() {
        for v in [-1000i16, -1, 0, 1, 1000] {
            assert_eq!(decode_signed(encode_signed(v, 10), 10), v);
            assert_eq!(decode_signed(encode_signed(v, 15), 15), v);
        }
        assert_eq!(encode_signed(-5000, 10), 0x7FF);
    }

    #[test]
    fn small_buffer_returns_zero() {
        let mut b = [0u8; 5];
        assert_eq!(encode_ping(1, &mut b), 0);
    }

    #[test]
    fn wire_time() {
        assert_eq!(wire_us(1, 1_000_000), 10);
        assert_eq!(wire_us(62, 1_000_000), 620);
    }
}
