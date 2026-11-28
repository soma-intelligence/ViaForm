//! Bring-up identification of the rotor inertia (the speed targets rest on it: review
//! 2026-11-27 finding 13). Procedure, with the tendon unhooked from the spool:
//! 1. spin up at a constant q current `iq` (3 A) and fit the acceleration `a_drive`;
//! 2. turn the bridge off and fit the coast-down deceleration `a_coast` (friction only);
//! 3. J = Kt iq / (a_drive - a_coast): friction cancels.
//! The hub runs it as a host command per unit and reports J against the 2.3e-6 kg m2 (x 1.25)
//! the timing model assumes.

/// Least-squares slope of speed against time.
#[derive(Clone, Copy, Debug, Default)]
pub struct SlopeFit {
    n: f32,
    st: f32,
    sw: f32,
    stt: f32,
    stw: f32,
}

impl SlopeFit {
    pub fn add(&mut self, t: f32, w: f32) {
        self.n += 1.0;
        self.st += t;
        self.sw += w;
        self.stt += t * t;
        self.stw += t * w;
    }

    /// Slope, rad/s^2 (0 with fewer than 2 samples).
    pub fn slope(&self) -> f32 {
        let d = self.n * self.stt - self.st * self.st;
        if self.n < 2.0 || d == 0.0 { 0.0 } else { (self.n * self.stw - self.st * self.sw) / d }
    }
}

/// Total inertia at the motor shaft, kg m2, from the two fitted slopes.
pub fn inertia(kt: f32, iq: f32, a_drive: f32, a_coast: f32) -> f32 {
    let da = a_drive - a_coast;
    if da <= 0.0 { f32::INFINITY } else { kt * iq / da }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::r5::UnitParams;
    use crate::r5::driver::DT;
    use crate::r5::foc::CurrentLoop;
    use crate::r5::plant::{Load, Plant};

    #[test]
    fn spin_up_and_coast_give_the_inertia() {
        let p = UnitParams::FINGER;
        let mut pl = Plant::new(p, Load::FINGER);
        pl.k_tendon = 0.0;
        pl.c_tendon = 0.0;
        let mut cl = CurrentLoop::new(p.r_total(), p.l_total(), p.pole_pairs, p.ke(), DT, 2000.0);
        let (mut up, mut down) = (SlopeFit::default(), SlopeFit::default());
        // The driver uses its measured iq (mean over the fit window), not the reference.
        let (mut iq_sum, mut iq_n) = (0.0f32, 0.0f32);
        let mut t = 0.0;
        for k in 0..2000 {
            let (ia, ib) = pl.phase_currents();
            let th = p.pole_pairs as f32 * pl.theta;
            let o = cl.step(ia, ib, th, pl.w, 0.0, 3.0, 12.0);
            pl.step(o.duty, true, 12.0, DT);
            t += DT;
            if k >= 400 {
                up.add(t, pl.w);
                iq_sum += o.iq;
                iq_n += 1.0;
            }
        }
        for _ in 0..2000 {
            pl.step([0.5; 3], false, 12.0, DT);
            t += DT;
            down.add(t, pl.w);
        }
        let j = inertia(p.kt(), iq_sum / iq_n, up.slope(), down.slope());
        let truth = p.j_rotor * 1.25;
        assert!((j - truth).abs() / truth < 0.05, "{j} vs {truth}");
    }
}
