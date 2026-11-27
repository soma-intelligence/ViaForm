//! `viaform-probe`: the ViaForm connected sensor kit, host side (real-to-virtual loop 4).
//!
//! The hub (ESP32-S3) streams raw converter codes over BLE; this crate is everything the host
//! does with them, independent of CoreBluetooth:
//!
//! * [`frame`] and [`command`]: the byte frames of `PROTOCOL.md` (stream, clock, control with
//!   HMAC-SHA256);
//! * [`descriptor`]: probe descriptors ("fiches de sonde") in CBOR, hub info, port list;
//! * [`reassembly`]: sequence numbers unwrapped, gaps detected and refilled by the hub replay,
//!   samples stitched per channel;
//! * [`convert`] and [`calibrate`]: raw code to SI value with a GUM uncertainty, calibration from
//!   reference points and its check;
//! * [`clock`]: hub clock to host clock from pings, knocks and flashes;
//! * [`session`]: a session and the `viaform.measure/1` record (`sensor_stream`) it produces;
//! * [`kit`]: the K1 probes and their nominal descriptors;
//! * [`sim`]: a simulated hub (ADS1220, MAX31856, INA228, BME280) speaking the same protocol.

#![forbid(unsafe_code)]

pub mod calibrate;
pub mod clock;
pub mod command;
pub mod convert;
pub mod crc;
pub mod descriptor;
pub mod frame;
pub mod golden;
pub mod kit;
pub mod reassembly;
pub mod session;
pub mod sim;

pub use calibrate::{CalFit, CalPoint, FitModel};
pub use clock::{ClockModel, ClockSync, SyncEvent};
pub use command::{ChannelRate, Command};
pub use convert::Converter;
pub use descriptor::{ChannelDescriptor, DescriptorReader, HubInfo, ProbeDescriptor};
pub use frame::{DataFrame, StreamFrame};
pub use reassembly::Reassembler;
pub use session::{ChannelSpec, RecordMeta, Session};

/// GATT service and characteristic UUIDs (`PROTOCOL.md`, section 2). Provisional until
/// reserved: `5646` is "VF", the rest spells "probe" and "viafor" in ASCII.
pub mod uuid {
    pub const SERVICE: &str = "56460001-7072-6f62-6500-766961666f72";
    pub const HUB_INFO: &str = "56460002-7072-6f62-6500-766961666f72";
    pub const PORTS: &str = "56460003-7072-6f62-6500-766961666f72";
    pub const DESCRIPTOR: &str = "56460004-7072-6f62-6500-766961666f72";
    pub const CONTROL: &str = "56460005-7072-6f62-6500-766961666f72";
    pub const STREAM: &str = "56460006-7072-6f62-6500-766961666f72";
    pub const CLOCK: &str = "56460007-7072-6f62-6500-766961666f72";
}
