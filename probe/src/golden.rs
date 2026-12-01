//! Reference vectors: the same bytes appear in `PROTOCOL.md`, in `tests/data/golden.txt` and
//! in the firmware host test (`hardware/sensor-kit/firmware/test`). An implementation of the
//! protocol in another language checks itself against them.

use crate::command::{ChannelRate, Command};
use crate::descriptor::{HubInfo, PortEntry, PortState, encode_ports};
use crate::frame::{
    DataFrame, Echo, EventFrame, EventKind, GapFrame, GapReason, Heartbeat, Ping, Response,
    Status, StreamFrame,
};

/// Command key of the vectors (32 bytes of 0x07) and hub nonce.
pub const KEY: [u8; 32] = [0x07; 32];
pub const NONCE: u32 = 0xDEAD_BEEF;

/// `(name, bytes)` in a fixed order.
pub fn vectors() -> Vec<(&'static str, Vec<u8>)> {
    vec![
        (
            "data",
            StreamFrame::Data(DataFrame {
                seq: 0x0102,
                port: 1,
                voie: 0,
                t0_us: 1_000_000,
                dt_us: 12_500,
                raw: vec![100, -100, 8_388_607, -8_388_608],
            })
            .encode(),
        ),
        (
            "gap",
            StreamFrame::Gap(GapFrame {
                seq: 0x0200,
                port: 0xFF,
                voie: 0xFF,
                t0_us: 0,
                count: 12,
                reason: GapReason::ResumeTooOld,
            })
            .encode(),
        ),
        (
            "event",
            StreamFrame::Event(EventFrame {
                seq: 7,
                kind: EventKind::Knock,
                port: 0,
                voie: 0,
                t_us: 5_123_456,
                value: 0,
            })
            .encode(),
        ),
        (
            "heartbeat",
            StreamFrame::Heartbeat(Heartbeat {
                last_seq: 7,
                t_us: 6_000_000,
                battery: 255,
                oldest_seq: 0,
                unacked: 3,
                flags: 0b0101,
            })
            .encode(),
        ),
        (
            "ping",
            Ping {
                id: 1,
                t_host_ns: 1_000_000_000,
            }
            .encode(),
        ),
        (
            "echo",
            Echo {
                id: 1,
                t_host_ns: 1_000_000_000,
                t_rx_us: 4_200_000,
                t_tx_us: 4_200_150,
            }
            .encode(),
        ),
        (
            "response",
            Response {
                seq: 1,
                status: Status::Ok,
            }
            .encode(),
        ),
        (
            "cmd_start",
            Command::Start(vec![
                ChannelRate {
                    port: 1,
                    voie: 0,
                    rate_hz: 80,
                },
                ChannelRate {
                    port: 3,
                    voie: 0,
                    rate_hz: 80,
                },
            ])
            .encode(1, &KEY, NONCE),
        ),
        ("cmd_ack", Command::Ack(0x0010).encode(2, &KEY, NONCE)),
        (
            "hub_info",
            HubInfo {
                protocol: 1,
                model: "VF-HUB-1-E1".into(),
                serial: "7F3A".into(),
                firmware: "0.1.0".into(),
                battery: None,
                caps: 0b1_1010,
                ring_frames: 32_768,
                nonce: NONCE,
                key_set: true,
            }
            .to_cbor(),
        ),
        (
            "ports",
            encode_ports(&[
                PortEntry {
                    port: 0,
                    state: PortState::Builtin,
                    descriptor_len: 0x0150,
                    descriptor_crc: 0xBEEF,
                },
                PortEntry {
                    port: 1,
                    state: PortState::Eeprom,
                    descriptor_len: 0x0200,
                    descriptor_crc: 0x1234,
                },
            ]),
        ),
    ]
}
