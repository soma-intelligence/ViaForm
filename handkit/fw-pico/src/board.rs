#![allow(dead_code)] // Pin numbers documented as constants; the HAL takes typed pins.
//! HandKit carrier board pin map, as fixed by the electronics workstream
//! (`docs/handkit/pcb/electrical.md` section 2, 2026-11-26). Every pin the firmware uses is a
//! constant below and in `docs/handkit/firmware/bring-up.md`. The `main.rs` HAL calls take
//! typed pins, so a change here must be mirrored there.
//!
//! | Pico pin | Function |
//! |---|---|
//! | GP0 (UART0 TX) | fingers bus TX (ids 2, 3, 5, 6, 8, 9, 11, 12: the 8 STS3215 flexors), 74HC126 gate 1 |
//! | GP1 (UART0 RX) | fingers bus RX, through 1 k |
//! | GP2 | fingers bus direction: high = transmit |
//! | GP3, GP4, GP5 | 4051 mux select S0, S1, S2 |
//! | GP6 | e-stop loop input, pull-up, NC contact to GND (J25) |
//! | GP7 | thumb bus direction: high = transmit |
//! | GP8 (UART1 TX) | thumb bus TX (ids 13, 15, 16 STS3215 in the forearm; ids 1, 4, 7, 10, 14 SC09 in the palm on the 900 mm J18 lead), gate 2 |
//! | GP9 (UART1 RX) | thumb bus RX, through 1 k |
//! | GP10 (PIO0 SM0) | wrist bus TX (ids 17-18), gate 3 |
//! | GP11 (PIO0 SM1) | wrist bus RX, through 1 k |
//! | GP12 | wrist bus direction: high = transmit |
//! | GP13 (PWM6 B) | both fans' PWM (J26, J27 pin 4), 25 kHz (R3) |
//! | GP14 | fan 1 tach (J26 pin 3), open collector, pull-up on, 2 pulses per turn (R3) |
//! | GP16 | fan 2 tach (J27 pin 3), same (R3) |
//! | GP15 | board status LED D3 (not driven by the firmware yet) |
//! | GP25 | status LED (on the Pico) |
//! | GP26 (ADC0) | 4051 common: FSR dividers (Y0 thumb .. Y4 little) |
//! | GP27 (ADC1) | servo supply sense, divider 22 k / 10 k |
//! | GP28 (ADC2) | supply current: MCP6002 x40 on 2 x 5 mOhm = 0.1 V/A, offset at start-up |
//!
//! Free: GP17 to GP22.

/// Bus pins (TX, RX, direction) per bus: fingers (UART0), thumb (UART1), wrist (PIO0).
pub const BUS_PINS: [(u8, u8, u8); 3] = [(0, 1, 2), (8, 9, 7), (10, 11, 12)];
/// Fingers bus pins, kept for the single-bus bring-up notes.
pub const BUS_TX: u8 = 0;
pub const BUS_RX: u8 = 1;
/// Direction pins drive the 74HC126 gate enables (active high): high = transmit.
pub const BUS_DIR: u8 = 2;
/// Level of the direction pin while transmitting.
pub const DIR_TX_HIGH: bool = true;
/// Servo bus baud rate (Feetech default, SPEC section 5).
pub const BUS_BAUD: u32 = 1_000_000;
/// Mux select pins S0..S2.
pub const MUX_S: [u8; 3] = [3, 4, 5];
/// Mux input of each FSR, fw-core order (thumb, index, middle, ring, little).
pub const FSR_MUX_CH: [u8; 5] = [0, 1, 2, 3, 4];
/// Settling time after a mux switch before the ADC sample, microseconds.
pub const MUX_SETTLE_US: u32 = 10;
/// E-stop loop input (GP6, J25): the e-stop's second normally closed contact (NC #2) to GND with
/// the 10k pull-up (R24): low = loop closed = run, high = pressed or wire broken (fail safe).
/// R2 board: the first contact (NC #1) cuts the supply's AC side; this input still turns
/// torque off within 4 ms while the supply output decays.
pub const ESTOP: u8 = 6;
pub const ESTOP_PRESSED_HIGH: bool = true;
/// Fans (R3): one PWM for both on GP13, tach inputs GP14 (fan 1) and GP16 (fan 2).
pub const FAN_PWM: u8 = 13;
pub const FAN_TACH: [u8; 2] = [14, 16];
/// Fan PWM frequency (Intel 4-pin fan spec), Hz.
pub const FAN_PWM_HZ: u32 = 25_000;
/// Tach pulses per fan turn.
pub const FAN_PULSES_PER_REV: u32 = 2;
/// Tach counting window, ms (fw-core `FAN_RPM_PERIOD_US`).
pub const FAN_RPM_PERIOD_MS: u32 = 500;
/// Pins left free on the R3 board.
pub const FREE_PINS: [u8; 6] = [17, 18, 19, 20, 21, 22];
/// Status LED (GP25 on the Pico 2).
pub const LED: u8 = 25;
/// FSR mux common on ADC0 (GP26).
pub const ADC_FSR: u8 = 26;
/// Supply sense on ADC1 (GP27).
pub const ADC_SUPPLY: u8 = 27;
/// Supply current amplifier on ADC2 (GP28): 0.1 V/A on the R2 board, 33 A full scale (fw-core
/// `isense_ma`, `Config::isense_mv_per_a`).
pub const ADC_CURRENT: u8 = 28;
/// ADC2 samples averaged for the zero-current offset at start-up.
pub const ISENSE_CAL_SAMPLES: u32 = 64;
/// Supply divider ratio (22 k over 10 k: Vin = Vadc * 3.2).
pub const SUPPLY_DIVIDER: f32 = 3.2;
/// ADC reference (Pico 2 ADC_VREF = 3.3 V), millivolts, and full scale (12 bit).
pub const ADC_VREF_MV: f32 = 3300.0;
pub const ADC_FULL: f32 = 4095.0;

/// USB identity. 0x1209 is pid.codes; PID 0x0001 is its test PID: request a real PID before
/// shipping kits (recorded in docs/handkit/GAPS.md).
pub const USB_VID: u16 = 0x1209;
pub const USB_PID: u16 = 0x0001;
pub const USB_MANUFACTURER: &str = "ViaForm";
pub const USB_PRODUCT: &str = "HandKit";
