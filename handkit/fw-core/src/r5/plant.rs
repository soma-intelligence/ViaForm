//! Muscle-unit plant: the 2207 motor (dq electrical model, back-EMF), rotor + cycloid inertia,
//! the spool, a series-elastic tendon and a finger lumped at the tendon (mass, passive
//! extension spring, joint stops, optional contact with an object). Used by the R5 tests and
//! by the simulator (`handkit/sim`) as the motor side of the loop. All numbers in tendon
//! coordinates at the spool: x = tendon pulled in (m), F = tendon tension (N).
//!
//! The finger excursion runs 0 (open) to `x_full` (22.0 mm, MCP 90 + PIP 105 deg); the last
//! 40 deg of closure is the last 9.08 mm.

use super::UnitParams;
use super::encoder;
use super::muscle::{CHAIN_K, SeriesSpring};
use super::foc::{clarke, inv_park, park};
use super::math::{abs, clamp, sign, sin_cos, wrap_2pi};

#[derive(Clone, Copy, Debug)]
pub struct Load {
    /// Finger mass reduced to the tendon, kg (actuator.json: 30 g).
    pub mass: f32,
    /// Passive extension spring at the tendon (extensor slack, skin), N/m and preload N.
    pub k_pass: f32,
    pub f_pass0: f32,
    /// Viscous loss at the joints, N s/m.
    pub c: f32,
    /// Finger travel, m.
    pub x_full: f32,
    /// Contact: an object meets the finger at this excursion (m), contact stiffness N/m.
    pub contact_at: Option<f32>,
    pub k_contact: f32,
}

impl Load {
    pub const FINGER: Load = Load { mass: 0.03, k_pass: 200.0, f_pass0: 2.0, c: 2.0, x_full: 0.022, contact_at: None, k_contact: 8000.0 };
}

#[derive(Clone, Copy, Debug)]
pub struct Plant {
    pub p: UnitParams,
    pub load: Load,
    /// Linear stiffness from the rotor to the finger, N/m: UHMWPE 0.7 mm line (about 300 mm,
    /// 80 kN/m) in series with the printed stage, `CHAIN_K` (20 kN/m; 0 = no tendon), and the
    /// tendon damping N s/m.
    pub k_tendon: f32,
    /// Series spring in the tendon (R5 CAD law, [`SeriesSpring`]): flexors 5.7 N/mm with a
    /// 5 N preload, coil bind at 68 N; closed loops line only.
    pub spring: SeriesSpring,
    pub c_tendon: f32,
    /// Coulomb friction of the stage at the motor, N m.
    pub friction: f32,
    pub id: f32,
    pub iq: f32,
    /// Motor shaft angle (rad, multi-turn) and speed (rad/s).
    pub theta: f32,
    pub w: f32,
    /// Finger excursion (m) and speed.
    pub x: f32,
    pub v: f32,
    /// Encoder zero offset: electrical angle = pole_pairs * (theta) - offset (the driver must
    /// find it at bring-up; the plant has 0).
    pub elec_offset: f32,
    /// Tendon tension (N) after the last step.
    pub tension: f32,
    /// Current drawn from the 12 V bus over the last step, A (negative = regeneration).
    pub i_bus: f32,
}

impl Plant {
    pub fn new(p: UnitParams, load: Load) -> Self {
        Self { p, load, k_tendon: CHAIN_K, spring: SeriesSpring::for_params(&p), c_tendon: 5.0, friction: 0.002, id: 0.0, iq: 0.0, theta: 0.0, w: 0.0, x: 0.0, v: 0.0, elec_offset: 0.0, tension: 0.0, i_bus: 0.0 }
    }

    /// Tendon pulled in at the spool, m.
    pub fn x_spool(&self) -> f32 {
        self.theta / self.p.ratio * self.p.spool_r
    }

    /// Phase currents a, b as the shunts see them.
    pub fn phase_currents(&self) -> (f32, f32) {
        let (s, c) = sin_cos(self.p.pole_pairs as f32 * self.theta - self.elec_offset);
        let (al, be) = inv_park(self.id, self.iq, s, c);
        (al, -0.5 * al + 0.866_025_4 * be)
    }

    /// Encoder frame for the current shaft angle.
    pub fn encoder_frame(&self) -> [u8; 3] {
        let a = wrap_2pi(self.theta);
        let c = ((a / core::f32::consts::TAU) * encoder::COUNTS as f32) as u32 % encoder::COUNTS;
        encoder::encode(c as u16, 0)
    }

    /// One step of `dt` with the bridge at `duty` (0..1 per phase, `enabled` false = all
    /// MOSFETs off: the currents decay through the body diodes, modelled as zero voltage).
    pub fn step(&mut self, duty: [f32; 3], enabled: bool, vbus: f32, dt: f32) {
        let p = self.p;
        let pp = p.pole_pairs as f32;
        // Bridge voltage is held in the stationary frame for the period (as real PWM does);
        // the rotor frame turns under it during the sub-steps.
        // Bridge off: the body diodes conduct only while the line back-EMF exceeds the bus;
        // below that the phase currents collapse within microseconds (no braking).
        let open = !enabled && 1.732 * p.ke() * abs(self.w) < vbus;
        if open {
            self.id = 0.0;
            self.iq = 0.0;
        }
        let (va, vb) = if enabled {
            let m = (duty[0] + duty[1] + duty[2]) / 3.0;
            let v = [(duty[0] - m) * vbus, (duty[1] - m) * vbus, (duty[2] - m) * vbus];
            clarke(v[0], v[1])
        } else {
            (0.0, 0.0)
        };
        let we = pp * self.w;
        let r = p.r_total();
        let l = p.l_total();
        let n = 8;
        let h = dt / n as f32;
        let mut energy = 0.0;
        for k in 0..if open { 0 } else { n } {
            let (s, c) = sin_cos(pp * (self.theta + self.w * h * k as f32) - self.elec_offset);
            let (vd, vq) = park(va, vb, s, c);
            // Bridge output power in the amplitude-invariant frame.
            energy += 1.5 * (vd * self.id + vq * self.iq) * h;
            let did = (vd - r * self.id + we * l * self.iq) / l;
            let diq = (vq - r * self.iq - we * l * self.id - p.ke() * self.w) / l;
            self.id += did * h;
            self.iq += diq * h;
            if !enabled {
                // Diodes clamp the decay; do not let the model reverse the current.
                if abs(self.id) < 0.5 {
                    self.id = 0.0;
                }
                if abs(self.iq) < 0.5 {
                    self.iq = 0.0;
                }
            }
        }
        self.i_bus = if enabled && vbus > 1.0 { energy / dt / vbus } else { 0.0 };
        // Mechanics, semi-implicit Euler.
        let j = p.j_rotor * 1.25;
        let stretch = self.x_spool() - self.x;
        let rate = self.w / p.ratio * p.spool_r - self.v;
        let t = if stretch > 0.0 { (self.spring.force(stretch, self.k_tendon) + self.c_tendon * rate).max(0.0) } else { 0.0 };
        self.tension = t;
        // Spool soft stop at x = 0 (tendon anchor against its end stop, homing reference).
        let xs = self.x_spool();
        let stop = if xs < 0.0 { 50_000.0 * xs + 50.0 * (self.w / p.ratio * p.spool_r).min(0.0) } else { 0.0 };
        let tau_load = (t + stop) * p.spool_r / p.ratio / p.eta;
        let tau_f = if abs(self.w) > 1e-3 { self.friction * sign(self.w) } else { 0.0 };
        self.w += (p.kt() * self.iq - tau_load - tau_f) / j * dt;
        self.theta += self.w * dt;
        let ld = self.load;
        let mut f = t - ld.f_pass0 - ld.k_pass * self.x - ld.c * self.v;
        if let Some(at) = ld.contact_at
            && self.x > at
        {
            f -= ld.k_contact * (self.x - at) + 20.0 * self.v.max(0.0);
        }
        self.v += f / ld.mass * dt;
        self.x += self.v * dt;
        if self.x < 0.0 {
            self.x = 0.0;
            self.v = self.v.max(0.0);
        }
        if self.x > ld.x_full {
            self.x = ld.x_full;
            self.v = self.v.min(0.0);
        }
        self.x = clamp(self.x, 0.0, ld.x_full);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::r5::foc::inv_clarke;

    #[test]
    fn free_spin_reaches_no_load_speed() {
        // Constant q voltage, no load: speed settles near vq / ke.
        let p = UnitParams::FINGER;
        let mut pl = Plant::new(p, Load::FINGER);
        pl.k_tendon = 0.0;
        pl.c_tendon = 0.0;
        pl.friction = 0.0;
        let dt = 5e-5;
        for _ in 0..40_000 {
            // Command vq = 6 V aligned with the rotor.
            // Voltage at the mid-period rotor angle (as the firmware's angle advance does).
            let (s, c) = sin_cos(p.pole_pairs as f32 * (pl.theta + pl.w * dt * 0.5));
            let (al, be) = inv_park(0.0, 2.0, s, c);
            let v = inv_clarke(al, be);
            let d = [0.5 + v[0] / 12.0, 0.5 + v[1] / 12.0, 0.5 + v[2] / 12.0];
            pl.step(d, true, 12.0, dt);
        }
        let w0 = 2.0 / p.ke();
        assert!((pl.w - w0).abs() / w0 < 0.05, "{} vs {}", pl.w, w0);
    }
}

/// The 12 V bus at the drivers: the supply behind an ideal diode (it sources up to
/// `i_psu_max`, never sinks), the bus bank `c` and the brake chopper (a comparator turns a
/// power resistor across the bus at `v_on`, off again at `v_off`). Drivers draw `i_units`.
#[derive(Clone, Copy, Debug)]
pub struct Bus {
    pub v: f32,
    pub c: f32,
    pub v_set: f32,
    pub r_psu: f32,
    pub i_psu_max: f32,
    pub chopper: bool,
    pub r_chop: f32,
    pub v_on: f32,
    pub v_off: f32,
    pub chop_on: bool,
    pub v_max: f32,
    pub v_min: f32,
    /// Energy burnt in the chopper resistor, J.
    pub e_chop: f32,
    pub i_psu: f32,
}

impl Bus {
    /// The first R5 layout (driver bay beside the supply, superseded): RSP-750-12 (62.5 A), 6 x 3300 uF 25 V, 1 ohm chopper at 15.0 V.
    pub const R5: Bus = Bus {
        v: 12.0,
        c: 6.0 * 3300e-6,
        v_set: 12.0,
        r_psu: 0.01,
        i_psu_max: 62.5,
        chopper: true,
        r_chop: 1.0,
        v_on: 15.0,
        v_off: 14.5,
        chop_on: false,
        v_max: 12.0,
        v_min: 12.0,
        e_chop: 0.0,
        i_psu: 0.0,
    };

    /// R5 in the elbow cap (review 2): the RSP-750-12 in its box behind the ideal diode,
    /// 1.5 m of 10 AWG pair to the cap (10 mOhm loop) plus the supply's own 10 mOhm, the
    /// 19.8 mF bank and the chopper in the cap next to the drivers.
    pub const ELBOW: Bus = Bus { r_psu: 0.02, ..Bus::R5 };

    pub fn step(&mut self, i_units: f32, dt: f32) {
        self.i_psu = clamp((self.v_set - self.v) / self.r_psu, 0.0, self.i_psu_max);
        if self.chopper {
            if self.v >= self.v_on {
                self.chop_on = true;
            } else if self.v <= self.v_off {
                self.chop_on = false;
            }
        }
        let i_ch = if self.chopper && self.chop_on { self.v / self.r_chop } else { 0.0 };
        self.e_chop += self.v * i_ch * dt;
        self.v += (self.i_psu - i_units - i_ch) / self.c * dt;
        self.v_max = self.v_max.max(self.v);
        self.v_min = self.v_min.min(self.v);
    }
}
