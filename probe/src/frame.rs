//! Byte frames of the probe protocol (`PROTOCOL.md`, sections 5 to 7).
//!
//! Every frame starts with `'V' 'F'`, a version byte and a type byte, and ends with a CRC-16
//! (CCITT-FALSE) of everything before it. Multi-byte fields are little-endian.

use std::fmt;

use crate::crc::crc16;

/// `'V' 'F'`.
pub const MAGIC: [u8; 2] = [0x56, 0x46];
/// Protocol version written in every frame.
pub const VERSION: u8 = 1;

pub const TYPE_DATA: u8 = 0x50;
pub const TYPE_GAP: u8 = 0x51;
pub const TYPE_EVENT: u8 = 0x52;
pub const TYPE_HEARTBEAT: u8 = 0x53;
pub const TYPE_RESPONSE: u8 = 0x6F;
pub const TYPE_PING: u8 = 0x70;
pub const TYPE_ECHO: u8 = 0x71;

/// Bytes of a data frame around its samples (header 21 + CRC 2).
pub const DATA_OVERHEAD: usize = 23;
/// Most samples in one data frame: 23 + 4 x 55 = 243 bytes fit the 244-byte payload of a
/// 247-byte ATT MTU.
pub const MAX_SAMPLES: usize = 55;
pub const GAP_LEN: usize = 23;
pub const EVENT_LEN: usize = 23;
pub const HEARTBEAT_LEN: usize = 22;
pub const RESPONSE_LEN: usize = 9;
pub const PING_LEN: usize = 18;
pub const ECHO_LEN: usize = 34;

/// Port number of the hub's own sensors (ambient BME280, sync IMU).
pub const HUB_PORT: u8 = 0;

/// Raw samples of one channel, on a uniform grid of the hub clock.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataFrame {
    pub seq: u16,
    pub port: u8,
    pub voie: u8,
    /// Hub clock (µs since hub boot) of the first sample, taken when its conversion started.
    pub t0_us: u64,
    /// Sample period, µs.
    pub dt_us: u32,
    /// Raw converter codes, before calibration.
    pub raw: Vec<i32>,
}

/// Why the hub reports lost data.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum GapReason {
    /// The ring buffer was full: samples were never framed.
    RingFull = 1,
    /// The sensor did not answer in time: samples were skipped.
    SensorTimeout = 2,
    /// A resume asked for frames already overwritten: `count` frames from `seq` on are gone for
    /// good. This gap frame is not sequenced itself (like a heartbeat, it is not stored).
    ResumeTooOld = 3,
}

impl GapReason {
    fn from_u8(v: u8) -> Option<Self> {
        match v {
            1 => Some(GapReason::RingFull),
            2 => Some(GapReason::SensorTimeout),
            3 => Some(GapReason::ResumeTooOld),
            _ => None,
        }
    }
}

/// Data the hub knows it lost.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GapFrame {
    /// Sequence number of this frame; for [`GapReason::ResumeTooOld`], the first lost frame.
    pub seq: u16,
    /// `0xFF` for [`GapReason::ResumeTooOld`].
    pub port: u8,
    pub voie: u8,
    /// First lost sample (hub clock), or 0 for lost frames.
    pub t0_us: u64,
    /// Lost samples, or lost frames for [`GapReason::ResumeTooOld`].
    pub count: u32,
    pub reason: GapReason,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum EventKind {
    /// Tap on the part, seen by the hub's piezo or IMU: aligns video and sensors.
    Knock = 1,
    /// The hub LED flashed (filmed by the phone).
    Flash = 2,
    Button = 3,
    Tare = 4,
    Start = 5,
    Stop = 6,
}

impl EventKind {
    fn from_u8(v: u8) -> Option<Self> {
        match v {
            1 => Some(EventKind::Knock),
            2 => Some(EventKind::Flash),
            3 => Some(EventKind::Button),
            4 => Some(EventKind::Tare),
            5 => Some(EventKind::Start),
            6 => Some(EventKind::Stop),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            EventKind::Knock => "knock",
            EventKind::Flash => "flash",
            EventKind::Button => "button",
            EventKind::Tare => "tare",
            EventKind::Start => "start",
            EventKind::Stop => "stop",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventFrame {
    pub seq: u16,
    pub kind: EventKind,
    pub port: u8,
    pub voie: u8,
    pub t_us: u64,
    pub value: i32,
}

/// Sent once a second, never stored or replayed: says which sequenced frame was the last one
/// handed to the radio, so the host sees a gap at the tail of a burst.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Heartbeat {
    /// Last sequenced frame handed to the radio before this heartbeat (not consumed by it).
    pub last_seq: u16,
    pub t_us: u64,
    /// Battery, %, or 255 when unknown (USB powered).
    pub battery: u8,
    /// Oldest sequence number still in the ring.
    pub oldest_seq: u16,
    /// Frames in the ring not yet acknowledged.
    pub unacked: u16,
    /// Bit 0 streaming, bit 1 link encrypted, bit 2 key set, bit 3 ring overflowed since start.
    pub flags: u8,
}

/// Frames notified on the `stream` characteristic.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StreamFrame {
    Data(DataFrame),
    Gap(GapFrame),
    Event(EventFrame),
    Heartbeat(Heartbeat),
}

impl StreamFrame {
    /// The sequence number this frame consumed (`None` for a heartbeat and a resume gap).
    pub fn seq(&self) -> Option<u16> {
        match self {
            StreamFrame::Data(f) => Some(f.seq),
            StreamFrame::Gap(f) if f.reason == GapReason::ResumeTooOld => None,
            StreamFrame::Gap(f) => Some(f.seq),
            StreamFrame::Event(f) => Some(f.seq),
            StreamFrame::Heartbeat(_) => None,
        }
    }
}

/// Host to hub on `clock` (write without response).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ping {
    pub id: u32,
    /// Host monotonic clock when sent, ns.
    pub t_host_ns: u64,
}

/// Hub to host on `clock` (notification).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Echo {
    pub id: u32,
    pub t_host_ns: u64,
    /// Hub clock when the ping arrived.
    pub t_rx_us: u64,
    /// Hub clock just before the echo was queued.
    pub t_tx_us: u64,
}

/// Status of a command, indicated on `control`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Status {
    Ok = 0,
    BadCrc = 1,
    BadMac = 2,
    Replay = 3,
    BadPayload = 4,
    UnsupportedRate = 5,
    NoKey = 6,
    Busy = 7,
    EepromError = 8,
    UnknownCommand = 9,
}

impl Status {
    pub fn from_u8(v: u8) -> Option<Self> {
        use Status::*;
        [
            Ok,
            BadCrc,
            BadMac,
            Replay,
            BadPayload,
            UnsupportedRate,
            NoKey,
            Busy,
            EepromError,
            UnknownCommand,
        ]
        .into_iter()
        .find(|s| *s as u8 == v)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Response {
    /// Sequence number of the command answered.
    pub seq: u16,
    pub status: Status,
}

/// Why bytes are not a frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FrameError {
    TooShort { need: usize, got: usize },
    BadMagic,
    UnsupportedVersion(u8),
    UnknownType(u8),
    BadCrc { expected: u16, found: u16 },
    /// A field holds a value the protocol does not define.
    BadField(&'static str),
}

impl fmt::Display for FrameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FrameError::TooShort { need, got } => {
                write!(f, "frame too short: {got} bytes, need {need}")
            }
            FrameError::BadMagic => f.write_str("frame does not start with 'VF'"),
            FrameError::UnsupportedVersion(v) => write!(
                f,
                "frame version {v} is not supported (this build reads version {VERSION})"
            ),
            FrameError::UnknownType(t) => write!(f, "unknown frame type 0x{t:02X}"),
            FrameError::BadCrc { expected, found } => {
                write!(f, "CRC mismatch: computed 0x{expected:04X}, frame says 0x{found:04X}")
            }
            FrameError::BadField(name) => write!(f, "invalid value in field `{name}`"),
        }
    }
}

impl std::error::Error for FrameError {}

// ------------------------------------------------------------------ little-endian helpers

pub(crate) struct Writer(pub Vec<u8>);

impl Writer {
    pub fn header(ty: u8, cap: usize) -> Self {
        let mut v = Vec::with_capacity(cap);
        v.extend_from_slice(&MAGIC);
        v.push(VERSION);
        v.push(ty);
        Writer(v)
    }
    pub fn u8(&mut self, v: u8) {
        self.0.push(v);
    }
    pub fn u16(&mut self, v: u16) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    pub fn u32(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    pub fn i32(&mut self, v: i32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    pub fn u64(&mut self, v: u64) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    pub fn bytes(&mut self, b: &[u8]) {
        self.0.extend_from_slice(b);
    }
    /// Append the CRC and return the frame.
    pub fn finish(mut self) -> Vec<u8> {
        let c = crc16(&self.0);
        self.0.extend_from_slice(&c.to_le_bytes());
        self.0
    }
}

pub(crate) struct Reader<'a> {
    b: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    pub fn new(b: &'a [u8], at: usize) -> Self {
        Reader { b, at }
    }
    pub fn u8(&mut self) -> u8 {
        let v = self.b[self.at];
        self.at += 1;
        v
    }
    pub fn u16(&mut self) -> u16 {
        let v = u16::from_le_bytes([self.b[self.at], self.b[self.at + 1]]);
        self.at += 2;
        v
    }
    pub fn u32(&mut self) -> u32 {
        let mut a = [0u8; 4];
        a.copy_from_slice(&self.b[self.at..self.at + 4]);
        self.at += 4;
        u32::from_le_bytes(a)
    }
    pub fn i32(&mut self) -> i32 {
        self.u32() as i32
    }
    pub fn u64(&mut self) -> u64 {
        let mut a = [0u8; 8];
        a.copy_from_slice(&self.b[self.at..self.at + 8]);
        self.at += 8;
        u64::from_le_bytes(a)
    }
    pub fn rest(&self) -> &'a [u8] {
        &self.b[self.at..]
    }
}

/// Check magic, version and length, then the CRC over `bytes[..len - 2]`.
pub(crate) fn check(bytes: &[u8], len: usize) -> Result<(), FrameError> {
    if bytes.len() < len {
        return Err(FrameError::TooShort {
            need: len,
            got: bytes.len(),
        });
    }
    let expected = crc16(&bytes[..len - 2]);
    let found = u16::from_le_bytes([bytes[len - 2], bytes[len - 1]]);
    if expected != found {
        return Err(FrameError::BadCrc { expected, found });
    }
    Ok(())
}

fn head(bytes: &[u8]) -> Result<u8, FrameError> {
    if bytes.len() < 4 {
        return Err(FrameError::TooShort {
            need: 4,
            got: bytes.len(),
        });
    }
    if bytes[..2] != MAGIC {
        return Err(FrameError::BadMagic);
    }
    if bytes[2] != VERSION {
        return Err(FrameError::UnsupportedVersion(bytes[2]));
    }
    Ok(bytes[3])
}

/// Length of the frame at the start of `bytes`, from its header, when the type is known.
pub fn frame_len(bytes: &[u8]) -> Result<usize, FrameError> {
    match head(bytes)? {
        TYPE_DATA => {
            if bytes.len() < 21 {
                return Err(FrameError::TooShort {
                    need: 21,
                    got: bytes.len(),
                });
            }
            Ok(DATA_OVERHEAD + 4 * bytes[20] as usize)
        }
        TYPE_GAP => Ok(GAP_LEN),
        TYPE_EVENT => Ok(EVENT_LEN),
        TYPE_HEARTBEAT => Ok(HEARTBEAT_LEN),
        TYPE_RESPONSE => Ok(RESPONSE_LEN),
        TYPE_PING => Ok(PING_LEN),
        TYPE_ECHO => Ok(ECHO_LEN),
        t => Err(FrameError::UnknownType(t)),
    }
}

// ------------------------------------------------------------------ stream frames

impl DataFrame {
    pub fn encode(&self) -> Vec<u8> {
        assert!(
            !self.raw.is_empty() && self.raw.len() <= MAX_SAMPLES,
            "a data frame carries 1 to {MAX_SAMPLES} samples"
        );
        let mut w = Writer::header(TYPE_DATA, DATA_OVERHEAD + 4 * self.raw.len());
        w.u16(self.seq);
        w.u8(self.port);
        w.u8(self.voie);
        w.u64(self.t0_us);
        w.u32(self.dt_us);
        w.u8(self.raw.len() as u8);
        for &r in &self.raw {
            w.i32(r);
        }
        w.finish()
    }

    /// Hub time of sample `i`, µs.
    pub fn t_us(&self, i: usize) -> u64 {
        self.t0_us + u64::from(self.dt_us) * i as u64
    }
}

impl StreamFrame {
    /// Encode for the `stream` characteristic.
    pub fn encode(&self) -> Vec<u8> {
        match self {
            StreamFrame::Data(d) => d.encode(),
            StreamFrame::Gap(g) => {
                let mut w = Writer::header(TYPE_GAP, GAP_LEN);
                w.u16(g.seq);
                w.u8(g.port);
                w.u8(g.voie);
                w.u64(g.t0_us);
                w.u32(g.count);
                w.u8(g.reason as u8);
                w.finish()
            }
            StreamFrame::Event(e) => {
                let mut w = Writer::header(TYPE_EVENT, EVENT_LEN);
                w.u16(e.seq);
                w.u8(e.kind as u8);
                w.u8(e.port);
                w.u8(e.voie);
                w.u64(e.t_us);
                w.i32(e.value);
                w.finish()
            }
            StreamFrame::Heartbeat(h) => {
                let mut w = Writer::header(TYPE_HEARTBEAT, HEARTBEAT_LEN);
                w.u16(h.last_seq);
                w.u64(h.t_us);
                w.u8(h.battery);
                w.u16(h.oldest_seq);
                w.u16(h.unacked);
                w.u8(h.flags);
                w.finish()
            }
        }
    }

    /// Decode one frame occupying exactly `bytes`.
    pub fn decode(bytes: &[u8]) -> Result<Self, FrameError> {
        let (f, used) = Self::decode_prefix(bytes)?;
        if used != bytes.len() {
            return Err(FrameError::BadField("length"));
        }
        Ok(f)
    }

    /// Decode the frame at the start of `bytes`; returns it and its length.
    pub fn decode_prefix(bytes: &[u8]) -> Result<(Self, usize), FrameError> {
        let len = frame_len(bytes)?;
        check(bytes, len)?;
        let mut r = Reader::new(bytes, 4);
        let f = match bytes[3] {
            TYPE_DATA => {
                let seq = r.u16();
                let port = r.u8();
                let voie = r.u8();
                let t0_us = r.u64();
                let dt_us = r.u32();
                let n = r.u8() as usize;
                if n == 0 || n > MAX_SAMPLES {
                    return Err(FrameError::BadField("n"));
                }
                let raw = (0..n).map(|_| r.i32()).collect();
                StreamFrame::Data(DataFrame {
                    seq,
                    port,
                    voie,
                    t0_us,
                    dt_us,
                    raw,
                })
            }
            TYPE_GAP => {
                let seq = r.u16();
                let port = r.u8();
                let voie = r.u8();
                let t0_us = r.u64();
                let count = r.u32();
                let reason = GapReason::from_u8(r.u8()).ok_or(FrameError::BadField("reason"))?;
                StreamFrame::Gap(GapFrame {
                    seq,
                    port,
                    voie,
                    t0_us,
                    count,
                    reason,
                })
            }
            TYPE_EVENT => {
                let seq = r.u16();
                let kind = EventKind::from_u8(r.u8()).ok_or(FrameError::BadField("kind"))?;
                StreamFrame::Event(EventFrame {
                    seq,
                    kind,
                    port: r.u8(),
                    voie: r.u8(),
                    t_us: r.u64(),
                    value: r.i32(),
                })
            }
            TYPE_HEARTBEAT => StreamFrame::Heartbeat(Heartbeat {
                last_seq: r.u16(),
                t_us: r.u64(),
                battery: r.u8(),
                oldest_seq: r.u16(),
                unacked: r.u16(),
                flags: r.u8(),
            }),
            t => return Err(FrameError::UnknownType(t)),
        };
        Ok((f, len))
    }

    /// Split a buffer holding several frames back to back (UDP datagram, USB serial read).
    /// Stops at the first error and returns the frames read so far with it.
    pub fn decode_all(bytes: &[u8]) -> (Vec<StreamFrame>, Option<FrameError>) {
        let mut out = Vec::new();
        let mut at = 0;
        while at < bytes.len() {
            match Self::decode_prefix(&bytes[at..]) {
                Ok((f, n)) => {
                    out.push(f);
                    at += n;
                }
                Err(e) => return (out, Some(e)),
            }
        }
        (out, None)
    }
}

// ------------------------------------------------------------------ clock and response

impl Ping {
    pub fn encode(&self) -> Vec<u8> {
        let mut w = Writer::header(TYPE_PING, PING_LEN);
        w.u32(self.id);
        w.u64(self.t_host_ns);
        w.finish()
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, FrameError> {
        expect_type(bytes, TYPE_PING, PING_LEN)?;
        let mut r = Reader::new(bytes, 4);
        Ok(Ping {
            id: r.u32(),
            t_host_ns: r.u64(),
        })
    }
}

impl Echo {
    pub fn encode(&self) -> Vec<u8> {
        let mut w = Writer::header(TYPE_ECHO, ECHO_LEN);
        w.u32(self.id);
        w.u64(self.t_host_ns);
        w.u64(self.t_rx_us);
        w.u64(self.t_tx_us);
        w.finish()
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, FrameError> {
        expect_type(bytes, TYPE_ECHO, ECHO_LEN)?;
        let mut r = Reader::new(bytes, 4);
        Ok(Echo {
            id: r.u32(),
            t_host_ns: r.u64(),
            t_rx_us: r.u64(),
            t_tx_us: r.u64(),
        })
    }
}

impl Response {
    pub fn encode(&self) -> Vec<u8> {
        let mut w = Writer::header(TYPE_RESPONSE, RESPONSE_LEN);
        w.u16(self.seq);
        w.u8(self.status as u8);
        w.finish()
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, FrameError> {
        expect_type(bytes, TYPE_RESPONSE, RESPONSE_LEN)?;
        let mut r = Reader::new(bytes, 4);
        let seq = r.u16();
        let status = Status::from_u8(r.u8()).ok_or(FrameError::BadField("status"))?;
        Ok(Response { seq, status })
    }
}

fn expect_type(bytes: &[u8], ty: u8, len: usize) -> Result<(), FrameError> {
    let t = head(bytes)?;
    if t != ty {
        return Err(FrameError::UnknownType(t));
    }
    check(bytes, len)?;
    if bytes.len() != len {
        return Err(FrameError::BadField("length"));
    }
    Ok(())
}

/// Lower-case hex, for fixtures and the protocol document.
pub fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Parse hex, ignoring whitespace.
pub fn from_hex(s: &str) -> Option<Vec<u8>> {
    let clean: Vec<u8> = s.bytes().filter(|c| !c.is_ascii_whitespace()).collect();
    if !clean.len().is_multiple_of(2) {
        return None;
    }
    clean
        .chunks(2)
        .map(|p| u8::from_str_radix(std::str::from_utf8(p).ok()?, 16).ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data() -> DataFrame {
        DataFrame {
            seq: 0x0102,
            port: 1,
            voie: 0,
            t0_us: 1_000_000,
            dt_us: 12_500,
            raw: vec![100, -100, 8_388_607, -8_388_608],
        }
    }

    #[test]
    fn data_round_trip() {
        let f = StreamFrame::Data(data());
        let b = f.encode();
        assert_eq!(b.len(), DATA_OVERHEAD + 16);
        assert_eq!(StreamFrame::decode(&b).unwrap(), f);
    }

    #[test]
    fn every_stream_type_round_trips() {
        let frames = [
            StreamFrame::Gap(GapFrame {
                seq: 9,
                port: 2,
                voie: 1,
                t0_us: 5,
                count: 3,
                reason: GapReason::RingFull,
            }),
            StreamFrame::Event(EventFrame {
                seq: 10,
                kind: EventKind::Knock,
                port: 0,
                voie: 0,
                t_us: 77,
                value: -4,
            }),
            StreamFrame::Heartbeat(Heartbeat {
                last_seq: 10,
                t_us: 88,
                battery: 255,
                oldest_seq: 0,
                unacked: 4,
                flags: 0b1011,
            }),
        ];
        let mut all = Vec::new();
        for f in &frames {
            let b = f.encode();
            assert_eq!(StreamFrame::decode(&b).unwrap(), *f);
            all.extend(b);
        }
        let (back, err) = StreamFrame::decode_all(&all);
        assert!(err.is_none());
        assert_eq!(back, frames);
    }

    #[test]
    fn corruption_is_caught() {
        let mut b = StreamFrame::Data(data()).encode();
        b[10] ^= 0x40;
        assert!(matches!(
            StreamFrame::decode(&b),
            Err(FrameError::BadCrc { .. })
        ));
        let mut b = StreamFrame::Data(data()).encode();
        b[2] = 2;
        assert_eq!(
            StreamFrame::decode(&b),
            Err(FrameError::UnsupportedVersion(2))
        );
        assert!(matches!(
            StreamFrame::decode(&b[..10]),
            Err(FrameError::UnsupportedVersion(2))
        ));
        let b = StreamFrame::Data(data()).encode();
        assert!(matches!(
            StreamFrame::decode(&b[..b.len() - 1]),
            Err(FrameError::TooShort { .. })
        ));
    }

    #[test]
    fn clock_frames_round_trip() {
        let p = Ping {
            id: 7,
            t_host_ns: 123_456_789,
        };
        assert_eq!(Ping::decode(&p.encode()).unwrap(), p);
        let e = Echo {
            id: 7,
            t_host_ns: 123_456_789,
            t_rx_us: 10,
            t_tx_us: 12,
        };
        assert_eq!(Echo::decode(&e.encode()).unwrap(), e);
        let r = Response {
            seq: 3,
            status: Status::BadMac,
        };
        assert_eq!(Response::decode(&r.encode()).unwrap(), r);
    }

    #[test]
    fn hex_round_trip() {
        let b = vec![0x00, 0xab, 0xff];
        assert_eq!(from_hex(&to_hex(&b)).unwrap(), b);
        assert_eq!(from_hex("00 ab\nff").unwrap(), b);
        assert!(from_hex("abc").is_none());
    }
}
