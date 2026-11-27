//! Probe descriptors ("fiches de sonde") and hub information, in CBOR (`PROTOCOL.md`, section 4).
//!
//! Each probe carries its descriptor in an I2C EEPROM, after the TEDS of IEEE 1451.4: model,
//! serial, revision, chip, and per channel the quantity, the unit, the full scale and the
//! calibration (polynomial from raw code to the unit, uncertainty, certificate). Maps use small
//! integer keys to fit a 2 kB EEPROM; unknown keys are skipped, so a newer descriptor still reads.

use std::fmt;

use minicbor::{Decode, Encode};
use serde::Deserialize;
use serde::de::IntoDeserializer;
use serde::de::value::{Error as ValueError, StrDeserializer};
use viaform_measure::{
    Calibration, CalibrationMethod, CalibrationModel, Certificate, Component, Evaluation,
    Quantity, Traceability, Uncertainty, Unit,
};

use crate::crc::crc16;

/// Descriptor format version this build writes.
pub const DESCRIPTOR_VERSION: u8 = 1;
/// EEPROM room for a descriptor (24C16 = 2 kB; the length prefix takes 2 bytes).
pub const MAX_DESCRIPTOR_BYTES: usize = 2046;

/// One line of a calibration uncertainty budget.
#[derive(Debug, Clone, PartialEq, Encode, Decode)]
#[cbor(array)]
pub struct BudgetLine {
    #[n(0)]
    pub source: String,
    /// Standard uncertainty, in the channel unit.
    #[n(1)]
    pub u: f64,
    /// Type A (statistics on repeated readings) rather than type B.
    #[n(2)]
    pub type_a: bool,
}

/// Calibration stored on the probe: `value_in_unit = sum(coeffs[i] * raw^i)`.
#[derive(Debug, Clone, PartialEq, Encode, Decode)]
#[cbor(map)]
pub struct CalibrationDescriptor {
    #[n(0)]
    pub id: String,
    /// `YYYY-MM-DD`.
    #[n(1)]
    pub date: String,
    #[n(2)]
    pub valid_until: Option<String>,
    /// `viaform.measure` calibration method (`reference_mass`, `shunt`, `factory`...).
    #[n(3)]
    pub method: String,
    #[n(4)]
    pub coeffs: Vec<f64>,
    /// Standard uncertainty of the calibrated value, in the channel unit.
    #[n(5)]
    pub u: f64,
    /// Coverage factor the certificate states.
    #[n(6)]
    pub k: f64,
    #[n(7)]
    pub certificate: Option<String>,
    #[n(8)]
    pub issuer: Option<String>,
    /// `iso17025`, `manufacturer`, `internal` or `none`.
    #[n(9)]
    pub traceability: Option<String>,
    #[n(10)]
    pub budget: Option<Vec<BudgetLine>>,
}

#[derive(Debug, Clone, PartialEq, Encode, Decode)]
#[cbor(map)]
pub struct ChannelDescriptor {
    #[n(0)]
    pub voie: u8,
    /// `viaform.measure` quantity name (`force`, `strain`, `temperature`, `current`...).
    #[n(1)]
    pub quantity: String,
    /// `viaform.measure` unit symbol of the calibrated value (`N`, `m/m`, `degC`, `A`...).
    #[n(2)]
    pub unit: String,
    #[n(3)]
    pub label: Option<String>,
    #[n(4)]
    pub max_rate_hz: u16,
    /// Full scale, `[low, high]`, in `unit`.
    #[n(5)]
    pub range: [f64; 2],
    /// Significant bits of the raw code (24 for the ADS1220).
    #[n(6)]
    pub raw_bits: u8,
    /// Absent: never calibrated.
    #[n(7)]
    pub calibration: Option<CalibrationDescriptor>,
}

#[derive(Debug, Clone, PartialEq, Encode, Decode)]
#[cbor(map)]
pub struct ProbeDescriptor {
    #[n(0)]
    pub v: u8,
    #[n(1)]
    pub model: String,
    #[n(2)]
    pub serial: String,
    #[n(3)]
    pub hw_rev: String,
    /// Converter on the probe (`ADS1220`, `MAX31856`, `INA228`, `BME280`).
    #[n(4)]
    pub chip: String,
    /// Day the probe was made.
    #[n(5)]
    pub made: Option<String>,
    #[n(6)]
    pub channels: Vec<ChannelDescriptor>,
}

/// Hub identity, CBOR on `hub_info`.
#[derive(Debug, Clone, PartialEq, Encode, Decode)]
#[cbor(map)]
pub struct HubInfo {
    #[n(0)]
    pub protocol: u8,
    #[n(1)]
    pub model: String,
    #[n(2)]
    pub serial: String,
    #[n(3)]
    pub firmware: String,
    /// Battery %, absent on USB power.
    #[n(4)]
    pub battery: Option<u8>,
    /// Bit 0 Wi-Fi, 1 PSRAM, 2 IMU, 3 BME280, 4 knock input.
    #[n(5)]
    pub caps: u32,
    /// Frames the ring holds (at most 32768, half the sequence space).
    #[n(6)]
    pub ring_frames: u32,
    /// Renewed on every connection; enters every command MAC.
    #[n(7)]
    pub nonce: u32,
    #[n(8)]
    pub key_set: bool,
}

/// Why a descriptor is not usable.
#[derive(Debug, Clone, PartialEq)]
pub enum DescriptorError {
    Cbor(String),
    TooLarge(usize),
    /// Field path and problem.
    Invalid(Vec<(String, String)>),
    BadCrc,
}

impl fmt::Display for DescriptorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DescriptorError::Cbor(e) => write!(f, "descriptor is not valid CBOR: {e}"),
            DescriptorError::TooLarge(n) => {
                write!(f, "descriptor is {n} bytes, the EEPROM holds {MAX_DESCRIPTOR_BYTES}")
            }
            DescriptorError::Invalid(list) => {
                let parts: Vec<String> = list.iter().map(|(p, m)| format!("{p}: {m}")).collect();
                write!(f, "invalid descriptor: {}", parts.join("; "))
            }
            DescriptorError::BadCrc => f.write_str("descriptor CRC does not match"),
        }
    }
}

impl std::error::Error for DescriptorError {}

fn parse_enum<'de, T: Deserialize<'de>>(s: &'de str) -> Option<T> {
    let d: StrDeserializer<'de, ValueError> = s.into_deserializer();
    T::deserialize(d).ok()
}

fn is_date(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && b.iter()
            .enumerate()
            .all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit())
}

impl CalibrationDescriptor {
    pub fn method(&self) -> Option<CalibrationMethod> {
        parse_enum(&self.method)
    }

    pub fn traceability(&self) -> Option<Traceability> {
        self.traceability.as_deref().and_then(parse_enum)
    }

    /// Calibrated value of a raw code, in the channel unit.
    pub fn apply(&self, raw: f64) -> f64 {
        self.coeffs.iter().rev().fold(0.0, |acc, c| acc * raw + c)
    }

    /// `d value / d raw` at `raw`.
    pub fn slope(&self, raw: f64) -> f64 {
        self.coeffs
            .iter()
            .enumerate()
            .skip(1)
            .rev()
            .fold(0.0, |acc, (i, c)| acc * raw + i as f64 * c)
    }

    /// The same calibration in the `viaform.measure` model (`output_unit` is the channel unit).
    pub fn to_measure(&self, unit: Unit) -> Calibration {
        let budget: Vec<Component> = self
            .budget
            .iter()
            .flatten()
            .map(|b| Component {
                source: b.source.clone(),
                evaluation: if b.type_a {
                    Evaluation::A
                } else {
                    Evaluation::B
                },
                standard: b.u,
            })
            .collect();
        let rss = budget.iter().map(|c| c.standard * c.standard).sum::<f64>().sqrt();
        let uncertainty = Uncertainty {
            standard: self.u.max(rss),
            k: self.k,
            evaluation: if budget.is_empty() {
                Evaluation::B
            } else {
                Evaluation::Combined
            },
            dof: None,
            budget,
        };
        Calibration {
            id: self.id.clone(),
            date: self.date.clone(),
            valid_until: self.valid_until.clone(),
            method: self.method().unwrap_or(CalibrationMethod::Factory),
            model: CalibrationModel::Polynomial {
                coeffs: self.coeffs.clone(),
            },
            output_unit: unit,
            uncertainty: Some(uncertainty),
            certificate: self.certificate.as_ref().map(|n| Certificate {
                number: n.clone(),
                issuer: self.issuer.clone().unwrap_or_else(|| "unknown".into()),
                traceability: self.traceability().unwrap_or(Traceability::None),
                uri: None,
            }),
        }
    }

    fn check(&self, p: &str, out: &mut Vec<(String, String)>) {
        let mut err = |f: &str, m: &str| out.push((format!("{p}.{f}"), m.to_string()));
        if self.id.trim().is_empty() {
            err("id", "must not be empty");
        }
        if !is_date(&self.date) {
            err("date", "must be YYYY-MM-DD");
        }
        if let Some(v) = &self.valid_until
            && (!is_date(v) || v.as_str() < self.date.as_str())
        {
            err("valid_until", "must be a date on or after the calibration date");
        }
        if self.method().is_none() {
            err("method", "is not a viaform.measure calibration method");
        }
        if self.coeffs.is_empty() || self.coeffs.iter().any(|c| !c.is_finite()) {
            err("coeffs", "needs at least one finite coefficient");
        } else if self.coeffs.len() < 2 || self.coeffs[1] == 0.0 {
            err("coeffs", "needs a non-zero linear term");
        }
        if !(self.u.is_finite() && self.u > 0.0) {
            err("u", "must be a positive standard uncertainty");
        }
        if !(self.k > 0.0 && self.k <= 10.0) {
            err("k", "must lie in (0, 10]");
        }
        if self.traceability.is_some() && self.traceability().is_none() {
            err("traceability", "must be iso17025, manufacturer, internal or none");
        }
        for (i, b) in self.budget.iter().flatten().enumerate() {
            if b.source.trim().is_empty() || !(b.u.is_finite() && b.u > 0.0) {
                err(&format!("budget[{i}]"), "needs a source and a positive uncertainty");
            }
        }
    }
}

impl ChannelDescriptor {
    pub fn quantity(&self) -> Option<Quantity> {
        parse_enum(&self.quantity)
    }

    pub fn unit(&self) -> Option<Unit> {
        self.unit.parse().ok()
    }

    /// Full scale (rated capacity), in the channel unit: the larger end of `range` in absolute
    /// value. Errors "in % of full scale" divide by this.
    pub fn full_scale(&self) -> f64 {
        self.range[0].abs().max(self.range[1].abs())
    }
}

impl ProbeDescriptor {
    pub fn channel(&self, voie: u8) -> Option<&ChannelDescriptor> {
        self.channels.iter().find(|c| c.voie == voie)
    }

    pub fn channel_mut(&mut self, voie: u8) -> Option<&mut ChannelDescriptor> {
        self.channels.iter_mut().find(|c| c.voie == voie)
    }

    /// Every problem, each with its path.
    pub fn check(&self) -> Result<(), DescriptorError> {
        let mut out: Vec<(String, String)> = Vec::new();
        if self.v != DESCRIPTOR_VERSION {
            out.push((
                "v".into(),
                format!("version {} is not {DESCRIPTOR_VERSION}", self.v),
            ));
        }
        for (f, v) in [
            ("model", &self.model),
            ("serial", &self.serial),
            ("hw_rev", &self.hw_rev),
            ("chip", &self.chip),
        ] {
            if v.trim().is_empty() {
                out.push((f.into(), "must not be empty".into()));
            }
        }
        if let Some(m) = &self.made
            && !is_date(m)
        {
            out.push(("made".into(), "must be YYYY-MM-DD".into()));
        }
        if self.channels.is_empty() {
            out.push(("channels".into(), "a probe has at least one channel".into()));
        }
        for (i, c) in self.channels.iter().enumerate() {
            let p = format!("channels[{i}]");
            if self.channels[..i].iter().any(|o| o.voie == c.voie) {
                out.push((format!("{p}.voie"), format!("duplicate channel {}", c.voie)));
            }
            match (c.quantity(), c.unit()) {
                (None, _) => out.push((format!("{p}.quantity"), format!("unknown quantity `{}`", c.quantity))),
                (_, None) => out.push((format!("{p}.unit"), format!("unknown unit `{}`", c.unit))),
                (Some(q), Some(u)) if u.quantity() != q => out.push((
                    format!("{p}.unit"),
                    format!("unit `{u}` measures {}, not {q}", u.quantity()),
                )),
                _ => {}
            }
            if !(c.range[0].is_finite() && c.range[1].is_finite() && c.range[0] < c.range[1]) {
                out.push((format!("{p}.range"), "must be [low, high] with low < high".into()));
            }
            if c.max_rate_hz == 0 {
                out.push((format!("{p}.max_rate_hz"), "must be positive".into()));
            }
            if !(1..=32).contains(&c.raw_bits) {
                out.push((format!("{p}.raw_bits"), "must lie in 1..=32".into()));
            }
            if let Some(cal) = &c.calibration {
                cal.check(&format!("{p}.calibration"), &mut out);
            }
        }
        if out.is_empty() {
            Ok(())
        } else {
            Err(DescriptorError::Invalid(out))
        }
    }

    /// CBOR bytes for the EEPROM.
    pub fn to_cbor(&self) -> Vec<u8> {
        minicbor::to_vec(self).expect("writing CBOR to a Vec does not fail")
    }

    /// Read and check a descriptor.
    pub fn from_cbor(bytes: &[u8]) -> Result<Self, DescriptorError> {
        if bytes.len() > MAX_DESCRIPTOR_BYTES {
            return Err(DescriptorError::TooLarge(bytes.len()));
        }
        let d: ProbeDescriptor =
            minicbor::decode(bytes).map_err(|e| DescriptorError::Cbor(e.to_string()))?;
        d.check()?;
        Ok(d)
    }
}

impl HubInfo {
    pub fn to_cbor(&self) -> Vec<u8> {
        minicbor::to_vec(self).expect("writing CBOR to a Vec does not fail")
    }

    pub fn from_cbor(bytes: &[u8]) -> Result<Self, DescriptorError> {
        minicbor::decode(bytes).map_err(|e| DescriptorError::Cbor(e.to_string()))
    }
}

// ------------------------------------------------------------------ ports and descriptor reads

/// State of one port, from the `ports` characteristic.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum PortState {
    Empty = 0,
    /// Descriptor read from the probe EEPROM.
    Eeprom = 1,
    /// EEPROM blank or absent: the hub serves its built-in nominal descriptor ("virtual TEDS").
    Builtin = 2,
    /// The chip did not answer.
    ChipMissing = 3,
    /// The EEPROM holds bytes whose CRC fails.
    EepromCorrupt = 4,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PortEntry {
    pub port: u8,
    pub state: PortState,
    pub descriptor_len: u16,
    /// CRC-16 of the descriptor bytes: the host keeps descriptors by this value.
    pub descriptor_crc: u16,
}

/// `count u8 | count x (port u8, state u8, len u16, crc u16)`.
pub fn encode_ports(list: &[PortEntry]) -> Vec<u8> {
    let mut v = vec![list.len() as u8];
    for p in list {
        v.push(p.port);
        v.push(p.state as u8);
        v.extend_from_slice(&p.descriptor_len.to_le_bytes());
        v.extend_from_slice(&p.descriptor_crc.to_le_bytes());
    }
    v
}

pub fn decode_ports(b: &[u8]) -> Option<Vec<PortEntry>> {
    let n = *b.first()? as usize;
    if b.len() != 1 + 6 * n {
        return None;
    }
    b[1..]
        .chunks(6)
        .map(|c| {
            let state = match c[1] {
                0 => PortState::Empty,
                1 => PortState::Eeprom,
                2 => PortState::Builtin,
                3 => PortState::ChipMissing,
                4 => PortState::EepromCorrupt,
                _ => return None,
            };
            Some(PortEntry {
                port: c[0],
                state,
                descriptor_len: u16::from_le_bytes([c[2], c[3]]),
                descriptor_crc: u16::from_le_bytes([c[4], c[5]]),
            })
        })
        .collect()
}

/// Bytes of descriptor data in one read of `descriptor` (fits a 247-byte MTU with room).
pub const DESCRIPTOR_READ_CHUNK: usize = 232;

/// Hub side: the answer to a read of `descriptor` after the host wrote `port, offset`.
/// `port u8 | total u16 | offset u16 | crc u16 | data`.
pub fn descriptor_read(port: u8, descriptor: &[u8], offset: u16) -> Vec<u8> {
    let start = usize::from(offset).min(descriptor.len());
    let end = (start + DESCRIPTOR_READ_CHUNK).min(descriptor.len());
    let mut v = vec![port];
    v.extend_from_slice(&(descriptor.len() as u16).to_le_bytes());
    v.extend_from_slice(&(start as u16).to_le_bytes());
    v.extend_from_slice(&crc16(descriptor).to_le_bytes());
    v.extend_from_slice(&descriptor[start..end]);
    v
}

/// Host side: reads a descriptor in chunks.
#[derive(Debug, Clone)]
pub struct DescriptorReader {
    port: u8,
    total: Option<u16>,
    crc: u16,
    buf: Vec<u8>,
}

impl DescriptorReader {
    pub fn new(port: u8) -> Self {
        DescriptorReader {
            port,
            total: None,
            crc: 0,
            buf: Vec::new(),
        }
    }

    /// The `port, offset` bytes to write before the next read, or `None` when complete.
    pub fn next_request(&self) -> Option<[u8; 3]> {
        if self.total.is_some_and(|t| self.buf.len() >= usize::from(t)) {
            return None;
        }
        let off = (self.buf.len() as u16).to_le_bytes();
        Some([self.port, off[0], off[1]])
    }

    /// Feed one read answer.
    pub fn push(&mut self, chunk: &[u8]) -> Result<(), DescriptorError> {
        let bad = |m: &str| DescriptorError::Invalid(vec![("read".into(), m.into())]);
        if chunk.len() < 7 || chunk[0] != self.port {
            return Err(bad("answer is for another port or too short"));
        }
        let total = u16::from_le_bytes([chunk[1], chunk[2]]);
        let offset = u16::from_le_bytes([chunk[3], chunk[4]]);
        let crc = u16::from_le_bytes([chunk[5], chunk[6]]);
        if self.total.is_some_and(|t| t != total) || (self.total.is_some() && crc != self.crc) {
            return Err(bad("descriptor changed during the read"));
        }
        if usize::from(offset) != self.buf.len() {
            return Err(bad("answer offset does not follow the bytes read"));
        }
        self.total = Some(total);
        self.crc = crc;
        self.buf.extend_from_slice(&chunk[7..]);
        if self.buf.len() > usize::from(total) {
            return Err(bad("more bytes than the total"));
        }
        Ok(())
    }

    /// The whole descriptor, CRC checked and decoded.
    pub fn finish(self) -> Result<(ProbeDescriptor, Vec<u8>), DescriptorError> {
        if self.total != Some(self.buf.len() as u16) {
            return Err(DescriptorError::Invalid(vec![(
                "read".into(),
                "descriptor not complete".into(),
            )]));
        }
        if crc16(&self.buf) != self.crc {
            return Err(DescriptorError::BadCrc);
        }
        let d = ProbeDescriptor::from_cbor(&self.buf)?;
        Ok((d, self.buf))
    }
}
