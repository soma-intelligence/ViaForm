//! Field-oriented current control: Clarke and Park transforms, space-vector PWM, the dq PI
//! current loop with a voltage-circle limit and anti-windup. Amplitude-invariant transforms
//! (|i_dq| = phase current amplitude). Runs at 20 kHz on the HK-MD (one PWM period).

use super::math::{clamp, sin_cos, sqrt};

const SQRT3: f32 = 1.732_050_8;
const INV_SQRT3: f32 = 0.577_350_26;

/// Two measured phase currents (a, b; c = -a - b) to alpha/beta.
pub fn clarke(ia: f32, ib: f32) -> (f32, f32) {
    (ia, (ia + 2.0 * ib) * INV_SQRT3)
}

pub fn park(alpha: f32, beta: f32, sin: f32, cos: f32) -> (f32, f32) {
    (alpha * cos + beta * sin, -alpha * sin + beta * cos)
}

pub fn inv_park(d: f32, q: f32, sin: f32, cos: f32) -> (f32, f32) {
    (d * cos - q * sin, d * sin + q * cos)
}

/// Phase voltages from alpha/beta.
pub fn inv_clarke(alpha: f32, beta: f32) -> [f32; 3] {
    [alpha, -0.5 * alpha + 0.5 * SQRT3 * beta, -0.5 * alpha - 0.5 * SQRT3 * beta]
}

/// Space-vector PWM by min-max zero-sequence injection: duty 0..1 per phase (centre-aligned
/// PWM, high side on for `duty` of the period). Linear up to |v| = vbus / sqrt(3).
pub fn svpwm(alpha: f32, beta: f32, vbus: f32) -> [f32; 3] {
    let v = inv_clarke(alpha, beta);
    let max = v[0].max(v[1]).max(v[2]);
    let min = v[0].min(v[1]).min(v[2]);
    let off = -0.5 * (max + min);
    let inv = if vbus > 1.0 { 1.0 / vbus } else { 0.0 };
    [clamp(0.5 + (v[0] + off) * inv, 0.0, 1.0), clamp(0.5 + (v[1] + off) * inv, 0.0, 1.0), clamp(0.5 + (v[2] + off) * inv, 0.0, 1.0)]
}

/// Largest voltage vector SVPWM can make, with 5 % kept for the bootstrap refresh and the
/// current-sampling window (low side on at the PWM centre).
pub fn v_max(vbus: f32) -> f32 {
    vbus * INV_SQRT3 * 0.95
}

/// PI with clamped integrator.
#[derive(Clone, Copy, Debug, Default)]
pub struct Pi {
    pub kp: f32,
    pub ki: f32,
    pub integ: f32,
}

impl Pi {
    pub fn step(&mut self, err: f32, dt: f32, lim: f32) -> f32 {
        self.integ = clamp(self.integ + self.ki * err * dt, -lim, lim);
        self.kp * err + self.integ
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FocOut {
    pub duty: [f32; 3],
    pub id: f32,
    pub iq: f32,
    pub vd: f32,
    pub vq: f32,
    /// True when the voltage circle limited the output (speed or current at its ceiling).
    pub saturated: bool,
}

/// dq current controller. Gains by pole-zero cancellation: kp = L wc, ki = R wc, so the
/// closed loop is first order with bandwidth wc (default 2 kHz at a 20 kHz loop).
#[derive(Clone, Copy, Debug)]
pub struct CurrentLoop {
    pub d: Pi,
    pub q: Pi,
    pub dt: f32,
    pub pole_pairs: f32,
    /// Back-EMF constant per mechanical rad/s, for the q-axis feed-forward.
    pub ke: f32,
    pub l: f32,
    /// Angle advance for the output voltage, in PWM periods: the voltage is applied while the
    /// rotor turns. 0.5 when the new duties apply at once (the SIL plant); the RP2354A loads
    /// them at the next period start, so `hk_md` sets 1.5.
    pub advance: f32,
}

impl CurrentLoop {
    pub fn new(r: f32, l: f32, pole_pairs: u8, ke: f32, dt: f32, bandwidth_hz: f32) -> Self {
        let wc = core::f32::consts::TAU * bandwidth_hz;
        let pi = Pi { kp: l * wc, ki: r * wc, integ: 0.0 };
        Self { d: pi, q: pi, dt, pole_pairs: pole_pairs as f32, ke, l, advance: 0.5 }
    }

    pub fn reset(&mut self) {
        self.d.integ = 0.0;
        self.q.integ = 0.0;
    }

    /// One period: measured currents, electrical angle, mechanical speed (rad/s, for the
    /// decoupling and back-EMF feed-forward), current references, bus voltage.
    #[allow(clippy::too_many_arguments)]
    pub fn step(&mut self, ia: f32, ib: f32, theta_e: f32, w_mech: f32, id_ref: f32, iq_ref: f32, vbus: f32) -> FocOut {
        let (s, c) = sin_cos(theta_e);
        let (al, be) = clarke(ia, ib);
        let (id, iq) = park(al, be, s, c);
        let vmax = v_max(vbus);
        let we = w_mech * self.pole_pairs;
        let ff_d = -we * self.l * iq;
        let ff_q = we * self.l * id + self.ke * w_mech;
        let mut vd = self.d.step(id_ref - id, self.dt, vmax) + ff_d;
        let mut vq = self.q.step(iq_ref - iq, self.dt, vmax) + ff_q;
        // Voltage circle: d first (field), q gets what is left.
        vd = clamp(vd, -vmax, vmax);
        let q_room = sqrt(vmax * vmax - vd * vd);
        let saturated = vq > q_room || vq < -q_room;
        if saturated {
            vq = clamp(vq, -q_room, q_room);
            // Anti-windup: hold the integrator where it produces the limited output.
            self.q.integ = clamp(vq - ff_q - self.q.kp * (iq_ref - iq), -vmax, vmax);
        }
        let (s2, c2) = sin_cos(theta_e + we * self.dt * self.advance);
        let (va, vb) = inv_park(vd, vq, s2, c2);
        FocOut { duty: svpwm(va, vb, vbus), id, iq, vd, vq, saturated }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn park_roundtrip_and_balanced_currents() {
        // Balanced phase currents of amplitude 10 A at angle th give iq = 10 when aligned.
        for k in 0..36 {
            let th = k as f32 * 0.17;
            let ia = -10.0 * th.sin();
            let ib = -10.0 * (th - 2.094_395_1).sin();
            let (al, be) = clarke(ia, ib);
            let (s, c) = sin_cos(th);
            let (d, q) = park(al, be, s, c);
            assert!(d.abs() < 1e-3 && (q - 10.0).abs() < 1e-3, "{d} {q}");
            let (a2, b2) = inv_park(d, q, s, c);
            assert!((a2 - al).abs() < 1e-4 && (b2 - be).abs() < 1e-4);
        }
    }

    #[test]
    fn svpwm_linear_range_and_centering() {
        let vb = 12.0;
        let vm = vb / SQRT3;
        for k in 0..64 {
            let th = k as f32 * 0.1;
            let d = svpwm(vm * th.cos(), vm * th.sin(), vb);
            let mx = d[0].max(d[1]).max(d[2]);
            let mn = d[0].min(d[1]).min(d[2]);
            assert!(mx <= 1.0 + 1e-5 && mn >= -1e-5, "{d:?}");
            assert!((mx + mn - 1.0).abs() < 1e-4, "centred {d:?}");
            // Line-to-line voltage is preserved.
            let v = inv_clarke(vm * th.cos(), vm * th.sin());
            assert!(((d[0] - d[1]) * vb - (v[0] - v[1])).abs() < 1e-3);
        }
        assert_eq!(svpwm(0.0, 0.0, 12.0), [0.5; 3]);
    }

    #[test]
    fn current_loop_tracks_on_rl_load() {
        // Locked rotor: each phase is R + L; the loop must settle iq to the reference.
        let (r, l, dt) = (0.025, 6.0e-6, 1.0 / 20_000.0);
        let mut cl = CurrentLoop::new(r, l, 7, 0.0, dt, 2000.0);
        let th = 0.7f32;
        let (mut id, mut iq) = (0.0f32, 0.0f32);
        let mut last = FocOut::default();
        for _ in 0..200 {
            let (s, c) = sin_cos(th);
            let (al, be) = inv_park(id, iq, s, c);
            let ia = al;
            let ib = -0.5 * al + 0.5 * SQRT3 * be;
            last = cl.step(ia, ib, th, 0.0, 0.0, 20.0, 12.0);
            // Plant in dq (exact discretisation of R-L over one period).
            let a = (-r / l * dt).exp();
            id = id * a + (1.0 - a) * last.vd / r;
            iq = iq * a + (1.0 - a) * last.vq / r;
        }
        assert!((iq - 20.0).abs() < 0.2 && id.abs() < 0.2, "id {id} iq {iq}");
        assert!(!last.saturated);
    }

    #[test]
    fn voltage_circle_limits_and_flags() {
        let mut cl = CurrentLoop::new(0.025, 6e-6, 7, 0.003, 5e-5, 2000.0);
        let o = cl.step(0.0, 0.0, 0.0, 3000.0, 0.0, 30.0, 12.0);
        assert!(o.saturated);
        assert!((o.vd * o.vd + o.vq * o.vq).sqrt() <= v_max(12.0) + 1e-3);
    }
}
