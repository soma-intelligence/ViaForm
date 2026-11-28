//! Firmware in the loop for the R5 sim (handkit/sim/py/hk5/fwloop.py is the Python side).
//!
//! Each muscle unit runs the real fw-core `Driver` (calibrate, align, home, then the 20 kHz
//! FOC current loop, the muscle controller and the force / I2t / thermal limits) against the
//! fw-core `Plant` motor model for the electrical side only: the rotor angle and speed are
//! imposed every 50 us from the MuJoCo spool slide (MuJoCo owns all the mechanics: rotor
//! inertia as armature, tendons, fingers, ball). The unit's drive force for the next 1 ms is
//! the mean of kt * iq (true plant current) over the 20 PWM periods, through the stage.
//!
//! Protocol (little-endian f32):
//!   boot:  host sends nothing; the bridge boots the 11 drivers and writes 11 x [x_ready]
//!          (firmware tendon excursion at Ready, m) then waits for ticks.
//!   init:  host sends 11 x [x_meas] (firmware frame); the bridge walks each rotor there in
//!          Off mode over 200 ms and replies 11 x [driver x].
//!   tick:  host sends 11 x [mode, x, v, k, b, f, f_max, x_meas, v_meas] (99 f32): the
//!          setpoint in firmware units plus the measured spool excursion (firmware frame, m)
//!          and speed (m/s) from MuJoCo. The bridge replies 11 x [f_drive, iq, x_fw, f_hat,
//!          flags] (55 f32). EOF ends the run.
use std::io::{Read, Write};

use handkit_fw_core::r5::driver::{ADC_PER_AMP, DT, Driver, Samples, State, VBUS_PER_COUNT};
use handkit_fw_core::r5::muscle::{Mode, Setpoint};
use handkit_fw_core::r5::plant::{Load, Plant};
use handkit_fw_core::r5::{N_UNITS, params};

const SUB: usize = 20; // 20 kHz PWM periods per 1 kHz control tick

fn samples(pl: &Plant) -> Samples {
    let (ia, ib) = pl.phase_currents();
    let raw = |i: f32| (2048.0 - i * ADC_PER_AMP).clamp(0.0, 4095.0) as u16;
    Samples { ia_raw: raw(ia), ib_raw: raw(ib), vbus_raw: (12.0 / VBUS_PER_COUNT) as u16, temp_raw: 1900, enc: pl.encoder_frame(), run: true }
}

fn read_f32s(inp: &mut impl Read, n: usize) -> Option<Vec<f32>> {
    let mut b = vec![0u8; n * 4];
    inp.read_exact(&mut b).ok()?;
    Some(b.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect())
}

fn main() {
    let mut drv: Vec<Driver> = Vec::with_capacity(N_UNITS);
    let mut pls: Vec<Plant> = Vec::with_capacity(N_UNITS);
    let mut x_ready = [0f32; N_UNITS];
    let mut th_ready = [0f32; N_UNITS];
    for i in 0..N_UNITS {
        let p = params(i);
        let mut pl = Plant::new(p, Load::FINGER);
        pl.theta = 0.37 + 0.71 * i as f32;
        pl.elec_offset = 0.1 * i as f32;
        let mut d = Driver::new(p);
        for _ in 0..200_000 {
            let o = d.tick(&samples(&pl));
            pl.step(o.duty, o.enable, 12.0, DT);
            if d.state == State::Ready {
                break;
            }
        }
        if d.state != State::Ready {
            eprintln!("unit {i} did not reach Ready: {:?}", d.fault);
            std::process::exit(2);
        }
        // From here MuJoCo owns the mechanics: no tendon or friction in the fw plant.
        pl.k_tendon = 0.0;
        pl.c_tendon = 0.0;
        pl.friction = 0.0;
        pl.w = 0.0;
        x_ready[i] = d.x();
        th_ready[i] = pl.theta;
        drv.push(d);
        pls.push(pl);
    }
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let mut inp = stdin.lock();
    let mut out = std::io::BufWriter::new(stdout.lock());
    let mut buf: Vec<u8> = Vec::with_capacity(N_UNITS * 5 * 4);
    for v in x_ready {
        buf.extend_from_slice(&v.to_le_bytes());
    }
    out.write_all(&buf).unwrap();
    out.flush().unwrap();
    // Init: the host sends the measured excursion of every unit (firmware frame). The rotor is
    // walked there over 200 ms with the unit Off (as a hand moved by the hand of a person
    // before the run), so the encoder tracker follows without a jump.
    let Some(x0) = read_f32s(&mut inp, N_UNITS) else { return };
    buf.clear();
    for i in 0..N_UNITS {
        let p = drv[i].p;
        let th1 = th_ready[i] + (x0[i] - x_ready[i]) * p.ratio / p.spool_r;
        let n = 4000;
        drv[i].on_setpoint(Setpoint { mode: Mode::Off, ..Default::default() }, false);
        for k in 0..=n {
            let s = k as f32 / n as f32;
            let th = th_ready[i] + (th1 - th_ready[i]) * (3.0 * s * s - 2.0 * s * s * s);
            pls[i].theta = th;
            pls[i].w = 0.0;
            if k % SUB == 0 {
                drv[i].on_setpoint(Setpoint { mode: Mode::Off, ..Default::default() }, false);
            }
            let o = drv[i].tick(&samples(&pls[i]));
            pls[i].step(o.duty, o.enable, 12.0, DT);
        }
        th_ready[i] = th1;
        x_ready[i] = x0[i];
        buf.extend_from_slice(&drv[i].x().to_le_bytes());
    }
    out.write_all(&buf).unwrap();
    out.flush().unwrap();
    while let Some(v) = read_f32s(&mut inp, N_UNITS * 9) {
        buf.clear();
        for i in 0..N_UNITS {
            let a = &v[i * 9..i * 9 + 9];
            let p = drv[i].p;
            let sp = Setpoint { mode: Mode::from_u8(a[0] as u8), x: a[1], v: a[2], k: a[3], b: a[4], f: a[5], f_max: a[6] };
            drv[i].on_setpoint(sp, false);
            // Rotor angle and speed from the MuJoCo spool (firmware frame).
            let th0 = th_ready[i] + (a[7] - x_ready[i]) * p.ratio / p.spool_r;
            let w = a[8] * p.ratio / p.spool_r;
            let mut tau = 0.0f32;
            let mut iq = 0.0f32;
            for k in 0..SUB {
                pls[i].theta = th0 + w * DT * k as f32;
                pls[i].w = w;
                let o = drv[i].tick(&samples(&pls[i]));
                pls[i].step(o.duty, o.enable, 12.0, DT);
                tau += p.kt() * pls[i].iq;
                iq += pls[i].iq;
            }
            tau /= SUB as f32;
            iq /= SUB as f32;
            let f_drive = tau * p.ratio * p.eta / p.spool_r;
            let st = drv[i].status();
            let flags = st.flags as f32 + 256.0 * st.fault as f32 + 4096.0 * st.state as f32;
            for x in [f_drive, iq, drv[i].x(), st.f, flags] {
                buf.extend_from_slice(&x.to_le_bytes());
            }
        }
        out.write_all(&buf).unwrap();
        out.flush().unwrap();
    }
}
