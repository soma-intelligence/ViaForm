//! Reassembly of the stream: sequence numbers unwrapped, duplicates dropped, gaps tracked and
//! filled when the hub replays them, samples stitched per channel (`PROTOCOL.md`, section 6).
//!
//! The 16-bit sequence number wraps every 65 536 frames. The hub never keeps more than 32 768
//! frames in its ring, so a frame is always within half the sequence space of the newest one and
//! the unwrapping below is unambiguous.

use std::collections::{BTreeMap, BTreeSet};

use crate::frame::{DataFrame, EventKind, FrameError, GapFrame, GapReason, Heartbeat, StreamFrame};

/// An event from the stream, on the hub clock.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HubEvent {
    pub kind: EventKind,
    pub port: u8,
    pub voie: u8,
    pub t_us: u64,
    pub value: i32,
}

/// What one call to [`Reassembler::ingest`] did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IngestReport {
    pub accepted: usize,
    pub duplicates: usize,
    pub heartbeats: usize,
    /// Frames rejected (CRC, version, unknown type), with the reason.
    pub errors: Vec<FrameError>,
    /// Sequence numbers newly found missing.
    pub new_missing: usize,
    /// Missing frames that arrived (replayed by the hub).
    pub filled: usize,
}

/// A run of samples whose times leave a hole on a channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hole {
    /// Hub time of the first missing sample, µs.
    pub t_us: u64,
    /// Missing samples.
    pub count: u64,
}

/// Samples of one channel, in time order.
#[derive(Debug, Clone, PartialEq)]
pub struct ChannelSamples {
    pub port: u8,
    pub voie: u8,
    pub dt_us: u32,
    /// Hub time of each sample, µs.
    pub t_us: Vec<u64>,
    pub raw: Vec<i32>,
    pub holes: Vec<Hole>,
}

impl ChannelSamples {
    pub fn is_continuous(&self) -> bool {
        self.holes.is_empty()
    }

    pub fn rate_hz(&self) -> f64 {
        1e6 / f64::from(self.dt_us)
    }
}

#[derive(Debug, Clone, Default)]
struct ChannelBuffer {
    dt_us: u32,
    /// First-sample time to samples.
    blocks: BTreeMap<u64, Vec<i32>>,
}

/// Host-side reassembly of one hub stream.
#[derive(Debug, Clone)]
pub struct Reassembler {
    /// Sequence number of the first frame of the session (the hub restarts at 0 on `START`).
    first_seq: u64,
    highest: Option<u64>,
    missing: BTreeSet<u64>,
    lost: BTreeSet<u64>,
    channels: BTreeMap<(u8, u8), ChannelBuffer>,
    events: Vec<HubEvent>,
    hub_gaps: Vec<GapFrame>,
    last_heartbeat: Option<Heartbeat>,
    pub frames: u64,
    pub duplicates: u64,
    pub errors: u64,
}

impl Default for Reassembler {
    fn default() -> Self {
        Self::new()
    }
}

impl Reassembler {
    /// A session whose first frame carries sequence number 0.
    pub fn new() -> Self {
        Self::starting_at(0)
    }

    pub fn starting_at(first_seq: u16) -> Self {
        Reassembler {
            first_seq: u64::from(first_seq),
            highest: None,
            missing: BTreeSet::new(),
            lost: BTreeSet::new(),
            channels: BTreeMap::new(),
            events: Vec::new(),
            hub_gaps: Vec::new(),
            last_heartbeat: None,
            frames: 0,
            duplicates: 0,
            errors: 0,
        }
    }

    /// Unwrap a 16-bit sequence number next to the newest one seen.
    fn unwrap(&self, s: u16) -> u64 {
        let reference = self.highest.unwrap_or(self.first_seq);
        let base = reference & !0xFFFF;
        let candidates = [
            base.wrapping_sub(0x1_0000) | u64::from(s),
            base | u64::from(s),
            (base + 0x1_0000) | u64::from(s),
        ];
        *candidates
            .iter()
            .filter(|c| **c < u64::MAX / 2)
            .min_by_key(|c| c.abs_diff(reference))
            .expect("one candidate is always near")
    }

    /// Record arrival of `seq`; returns false for a duplicate.
    fn arrive(&mut self, seq: u64, report: &mut IngestReport) -> bool {
        if seq < self.first_seq {
            report.duplicates += 1;
            self.duplicates += 1;
            return false;
        }
        match self.highest {
            None => {
                for s in self.first_seq..seq {
                    self.missing.insert(s);
                    report.new_missing += 1;
                }
                self.highest = Some(seq);
            }
            Some(h) if seq > h => {
                for s in h + 1..seq {
                    self.missing.insert(s);
                    report.new_missing += 1;
                }
                self.highest = Some(seq);
            }
            Some(_) => {
                if self.missing.remove(&seq) {
                    report.filled += 1;
                } else {
                    report.duplicates += 1;
                    self.duplicates += 1;
                    return false;
                }
            }
        }
        true
    }

    /// Feed one notification (or several frames back to back).
    pub fn ingest(&mut self, bytes: &[u8]) -> IngestReport {
        let mut report = IngestReport::default();
        let (frames, err) = StreamFrame::decode_all(bytes);
        if let Some(e) = err {
            self.errors += 1;
            report.errors.push(e);
        }
        for f in frames {
            self.ingest_frame(f, &mut report);
        }
        report
    }

    /// Feed one decoded frame.
    pub fn ingest_frame(&mut self, f: StreamFrame, report: &mut IngestReport) {
        if let StreamFrame::Heartbeat(h) = f {
            report.heartbeats += 1;
            let last = self.unwrap(h.last_seq);
            // The heartbeat says frames up to `last` exist: any not seen is missing.
            if self.highest.is_none_or(|hi| last > hi) && last + 1 > self.first_seq {
                let from = self.highest.map_or(self.first_seq, |hi| hi + 1);
                for s in from..=last {
                    if self.missing.insert(s) {
                        report.new_missing += 1;
                    }
                }
                self.highest = Some(last);
            }
            self.last_heartbeat = Some(h);
            return;
        }
        if let StreamFrame::Gap(g) = &f
            && g.reason == GapReason::ResumeTooOld
        {
            // Not sequenced: `seq` is the first frame lost, `count` frames are gone for good.
            let first = self.unwrap(g.seq);
            let last = first + u64::from(g.count.max(1)) - 1;
            for s in first..=last {
                self.missing.remove(&s);
                if s >= self.first_seq {
                    self.lost.insert(s);
                }
            }
            if self.highest.is_none_or(|h| last > h) {
                let from = self.highest.map_or(self.first_seq, |h| h + 1);
                for s in from..first {
                    if self.missing.insert(s) {
                        report.new_missing += 1;
                    }
                }
                self.highest = Some(last);
            }
            self.hub_gaps.push(g.clone());
            return;
        }
        let seq = self.unwrap(f.seq().expect("non-heartbeat frames carry a sequence number"));
        if !self.arrive(seq, report) {
            return;
        }
        report.accepted += 1;
        self.frames += 1;
        match f {
            StreamFrame::Data(d) => self.store(d),
            StreamFrame::Event(e) => self.events.push(HubEvent {
                kind: e.kind,
                port: e.port,
                voie: e.voie,
                t_us: e.t_us,
                value: e.value,
            }),
            StreamFrame::Gap(g) => self.hub_gaps.push(g),
            StreamFrame::Heartbeat(_) => unreachable!(),
        }
    }

    fn store(&mut self, d: DataFrame) {
        let buf = self.channels.entry((d.port, d.voie)).or_default();
        buf.dt_us = d.dt_us;
        buf.blocks.entry(d.t0_us).or_insert(d.raw);
    }

    /// Sequence numbers still missing (may arrive on a replay).
    pub fn missing(&self) -> Vec<u64> {
        self.missing.iter().copied().collect()
    }

    /// Frames the hub said are gone for good.
    pub fn lost(&self) -> Vec<u64> {
        self.lost.iter().copied().collect()
    }

    /// Frames missing or lost: zero means the stream is complete.
    pub fn gap_count(&self) -> usize {
        self.missing.len() + self.lost.len()
    }

    /// Highest sequence number up to which every frame arrived (or is known lost): the value for
    /// `ACK` and `RESUME`. `None` before the first frame.
    pub fn contiguous(&self) -> Option<u16> {
        let h = self.highest?;
        let upto = match self.missing.first() {
            Some(&m) if m == self.first_seq => return None,
            Some(&m) => m - 1,
            None => h,
        };
        Some((upto & 0xFFFF) as u16)
    }

    pub fn events(&self) -> &[HubEvent] {
        &self.events
    }

    pub fn hub_gaps(&self) -> &[GapFrame] {
        &self.hub_gaps
    }

    pub fn last_heartbeat(&self) -> Option<&Heartbeat> {
        self.last_heartbeat.as_ref()
    }

    /// Channels that received data.
    pub fn channel_keys(&self) -> Vec<(u8, u8)> {
        self.channels.keys().copied().collect()
    }

    /// Samples of a channel stitched in time order, with the holes between frames.
    pub fn samples(&self, port: u8, voie: u8) -> Option<ChannelSamples> {
        let buf = self.channels.get(&(port, voie))?;
        let dt = u64::from(buf.dt_us.max(1));
        let mut out = ChannelSamples {
            port,
            voie,
            dt_us: buf.dt_us,
            t_us: Vec::new(),
            raw: Vec::new(),
            holes: Vec::new(),
        };
        let mut next: Option<u64> = None;
        for (&t0, raw) in &buf.blocks {
            if let Some(expect) = next {
                if t0 > expect + dt / 2 {
                    out.holes.push(Hole {
                        t_us: expect,
                        count: (t0 - expect + dt / 2) / dt,
                    });
                } else if t0 + dt / 2 < expect {
                    // Overlap: keep the samples already stitched.
                    let skip = ((expect - t0 + dt / 2) / dt) as usize;
                    for (i, &r) in raw.iter().enumerate().skip(skip) {
                        out.t_us.push(t0 + dt * i as u64);
                        out.raw.push(r);
                    }
                    next = Some(t0 + dt * raw.len() as u64);
                    continue;
                }
            }
            for (i, &r) in raw.iter().enumerate() {
                out.t_us.push(t0 + dt * i as u64);
                out.raw.push(r);
            }
            next = Some(t0 + dt * raw.len() as u64);
        }
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data(seq: u16, t0: u64) -> Vec<u8> {
        StreamFrame::Data(DataFrame {
            seq,
            port: 1,
            voie: 0,
            t0_us: t0,
            dt_us: 1000,
            raw: vec![1, 2, 3, 4],
        })
        .encode()
    }

    #[test]
    fn gaps_are_found_then_filled() {
        let mut r = Reassembler::new();
        r.ingest(&data(0, 0));
        let rep = r.ingest(&data(3, 12_000));
        assert_eq!(rep.new_missing, 2);
        assert_eq!(r.missing(), vec![1, 2]);
        assert_eq!(r.contiguous(), Some(0));
        r.ingest(&data(1, 4000));
        r.ingest(&data(2, 8000));
        assert_eq!(r.gap_count(), 0);
        assert_eq!(r.contiguous(), Some(3));
        let rep = r.ingest(&data(2, 8000));
        assert_eq!(rep.duplicates, 1);
        let s = r.samples(1, 0).unwrap();
        assert_eq!(s.raw.len(), 16);
        assert!(s.is_continuous());
    }

    #[test]
    fn sequence_wraps() {
        let mut r = Reassembler::starting_at(65_534);
        for (i, s) in [65_534u16, 65_535, 0, 1].iter().enumerate() {
            r.ingest(&data(*s, i as u64 * 4000));
        }
        assert_eq!(r.gap_count(), 0);
        assert_eq!(r.contiguous(), Some(1));
        assert_eq!(r.frames, 4);
    }

    #[test]
    fn heartbeat_reveals_a_lost_tail() {
        let mut r = Reassembler::new();
        r.ingest(&data(0, 0));
        r.ingest(
            &StreamFrame::Heartbeat(Heartbeat {
                last_seq: 2,
                t_us: 0,
                battery: 255,
                oldest_seq: 0,
                unacked: 2,
                flags: 1,
            })
            .encode(),
        );
        assert_eq!(r.missing(), vec![1, 2]);
    }

    #[test]
    fn channel_holes_are_reported() {
        let mut r = Reassembler::new();
        r.ingest(&data(0, 0));
        r.ingest(&data(1, 8000)); // 4 samples missing at 4000..8000
        let s = r.samples(1, 0).unwrap();
        assert_eq!(s.holes, vec![Hole { t_us: 4000, count: 4 }]);
    }

    #[test]
    fn missing_first_frames_count() {
        let mut r = Reassembler::new();
        r.ingest(&data(2, 8000));
        assert_eq!(r.missing(), vec![0, 1]);
        assert_eq!(r.contiguous(), None);
    }
}
