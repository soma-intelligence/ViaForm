//! R5 closed loop: the HK-MD driver code against the muscle-unit plant at 20 kHz, through the
//! real sample path (shunt amplifier counts, encoder frames). Checks the R5 targets with the
//! firmware in the loop: last 40 deg of closure <= 30 ms, full flexion <= 80 ms, tendon pull
//! >= 60 N at a stall, a catch hold over 1 s, e-stop response, and the 12 V bus under
//! regeneration (five units braking together into the driver bay's bank and chopper).

use handkit_fw_core::r5::driver::{ADC_PER_AMP, DT, Driver, PwmOut, Samples, State, VBUS_PER_COUNT};
use handkit_fw_core::r5::muscle::{Mode, Setpoint};
use handkit_fw_core::r5::plant::{Bus, Load, Plant};
use handkit_fw_core::r5::{F_IMPACT_DESIGN, UnitParams, catch::X_FULL};

fn samples(pl: &Plant, run: bool, vbus: f32) -> Samples {
    let (ia, ib) = pl.phase_currents();
    let raw = |i: f32| (2048.0 - i * ADC_PER_AMP).clamp(0.0, 4095.0) as u16;
    Samples { ia_raw: raw(ia), ib_raw: raw(ib), vbus_raw: (vbus / VBUS_PER_COUNT) as u16, temp_raw: 1900, enc: pl.encoder_frame(), run }
}

fn step(d: &mut Driver, pl: &mut Plant, run: bool) -> PwmOut {
    let o = d.tick(&samples(pl, run, 12.0));
    pl.step(o.duty, o.enable, 12.0, DT);
    o
}

/// Boots a driver on a plant until Ready (calibrate, align, home).
fn ready(load: Load) -> (Driver, Plant) {
    ready_with(UnitParams::FINGER, load)
}

fn ready_with(p: UnitParams, load: Load) -> (Driver, Plant) {
    let mut pl = Plant::new(p, load);
    // Rotor starts at an arbitrary angle; the driver must find the electrical zero.
    pl.theta = 1.234;
    pl.elec_offset = 0.4;
    let mut d = Driver::new(p);
    for _ in 0..200_000 {
        step(&mut d, &mut pl, true);
        if d.state == State::Ready {
            break;
        }
    }
    assert_eq!(d.state, State::Ready, "fault {:?}", d.fault);
    (d, pl)
}

/// Runs a Move to `x` and returns the time (s) until the finger is within 0.2 mm of it.
fn time_to(d: &mut Driver, pl: &mut Plant, x: f32) -> f32 {
    d.on_setpoint(Setpoint { mode: Mode::Move, x, f_max: 0.0, ..Default::default() }, false);
    let mut t = 0.0;
    while t < 0.5 {
        // The hub refreshes the setpoint at 1 kHz.
        if (t / DT) as u32 % 20 == 0 {
            d.on_setpoint(Setpoint { mode: Mode::Move, x, ..Default::default() }, false);
        }
        step(d, pl, true);
        t += DT;
        if (pl.x - x).abs() < 0.0002 && pl.v.abs() < 0.05 {
            return t;
        }
    }
    panic!("did not reach {x}: at {} m, state {:?} fault {:?} undervolt {} rejects {}", pl.x, d.state, d.fault, d.undervolt, d.enc_rejects);
}

fn settle_at(d: &mut Driver, pl: &mut Plant, x: f32) {
    d.on_setpoint(Setpoint { mode: Mode::Move, x, ..Default::default() }, false);
    for i in 0..10_000 {
        if i % 20 == 0 {
            d.on_setpoint(Setpoint { mode: Mode::Move, x, ..Default::default() }, false);
        }
        step(d, pl, true);
    }
}

#[test]
fn closure_meets_r5_speed_targets() {
    let (mut d, mut pl) = ready(Load::FINGER);
    // Full flexion, rest to rest.
    let t_full = time_to(&mut d, &mut pl, X_FULL);
    settle_at(&mut d, &mut pl, X_FULL - 0.00908);
    // Last 40 deg (MCP and PIP together): the last 9.08 mm.
    let t40 = time_to(&mut d, &mut pl, X_FULL);
    println!("full flexion {:.1} ms, last 40 deg {:.1} ms", t_full * 1e3, t40 * 1e3);
    assert!(t40 <= 0.030, "last 40 deg took {t40}");
    assert!(t_full <= 0.080, "full flexion took {t_full}");
}

/// Full-speed closure into a rigid object at 8 mm: (steady mean, steady max, impact peak,
/// contact speed m/s, final estimate, final tension).
fn stall_run(j_k: f32) -> (f32, f32, f32, f32, f32, f32) {
    let load = Load { contact_at: Some(0.008), k_contact: 50_000.0, ..Load::FINGER };
    let drv = UnitParams::FINGER;
    let mut pl = Plant::new(UnitParams { j_rotor: drv.j_rotor * j_k, ..drv }, load);
    pl.theta = 1.234;
    pl.elec_offset = 0.4;
    let mut d = Driver::new(drv);
    while d.state != State::Ready {
        step(&mut d, &mut pl, true);
    }
    let (mut peak, mut v_contact, mut tail_sum, mut tail_n, mut tail_max) = (0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32);
    for i in 0..8000 {
        if i % 20 == 0 {
            d.on_setpoint(Setpoint { mode: Mode::Move, x: X_FULL, ..Default::default() }, false);
        }
        let before = pl.x;
        step(&mut d, &mut pl, true);
        if before < 0.008 && pl.x >= 0.008 {
            v_contact = pl.w / drv.ratio * drv.spool_r;
        }
        peak = peak.max(pl.tension);
        if i >= 7000 {
            tail_sum += pl.tension;
            tail_n += 1.0;
            tail_max = tail_max.max(pl.tension);
        }
    }
    (tail_sum / tail_n, tail_max, peak, v_contact, d.status().f, pl.tension)
}

#[test]
fn stall_pull_reaches_60n_and_respects_the_cap() {
    // The steady pull must reach 60 N and stay under the 90 N cap. The first impact peak is
    // the rotor's momentum (1.43 kg reflected at about 0.94 m/s) on the series tendon: no
    // current can stop it, so it is over the cap. It is bounded by the design impact load
    // `F_IMPACT_DESIGN` (the FEA load case, docs/handkit/fea/load_cases-input.json), checked
    // here up to 2 x the estimated rotor inertia.
    let p = UnitParams::FINGER;
    let (steady, tail_max, peak, v_contact, est, tension) = stall_run(1.0);
    println!("stall: steady {steady:.1} N (max {tail_max:.1}), impact peak {peak:.1} N at {v_contact:.2} m/s, estimate {est:.1} N");
    assert!(steady >= 60.0, "{steady}");
    assert!(tail_max <= p.f_cap_peak * 1.05, "steady max {tail_max}");
    assert!((est - tension).abs() < 8.0, "estimate {est} vs {tension}");
    assert!(peak <= F_IMPACT_DESIGN, "impact {peak} over the design load {F_IMPACT_DESIGN}");
    for jk in [1.25f32, 1.5, 2.0] {
        let (steady, tail_max, peak, v, _, _) = stall_run(jk);
        println!("stall J x {jk:.2}: steady {steady:.1} N (max {tail_max:.1}), impact peak {peak:.1} N at {v:.2} m/s");
        assert!(peak <= F_IMPACT_DESIGN, "J x {jk}: impact {peak}");
        assert!(tail_max <= p.f_cap_peak * 1.05, "J x {jk}: steady max {tail_max}");
    }
}

#[test]
fn catch_hold_keeps_the_peak_cap_over_one_second() {
    // A ball in the hand: contact at 12 mm, the hub asks Force 80 N (about 10 N at the tip).
    let load = Load { contact_at: Some(0.012), k_contact: 30_000.0, ..Load::FINGER };
    let (mut d, mut pl) = ready(load);
    let sp = Setpoint { mode: Mode::Force, f: 80.0, v: 0.3, f_max: UnitParams::FINGER.f_cap_peak, ..Default::default() };
    let mut min_after_settle = f32::MAX;
    for i in 0..(1.2 / DT) as u32 {
        if i % 20 == 0 {
            d.on_setpoint(sp, false);
        }
        step(&mut d, &mut pl, true);
        if i as f32 * DT > 0.2 {
            min_after_settle = min_after_settle.min(pl.tension);
        }
    }
    println!("hold: tension {:.1} N after 1.2 s, minimum {:.1} N from 0.2 s", pl.tension, min_after_settle);
    assert!(min_after_settle >= 70.0, "{min_after_settle}");
}

/// One multi-unit bus run: `n` finger units close fully together, then open together, on one
/// modelled 12 V bus. The plants have `j_k` x the nominal rotor inertia; the drivers keep the
/// nominal parameters (as real firmware before identification). With `hub`, the hub runs in
/// the loop at 1 kHz: it reads every unit's status, applies its 55 A supply budget, and its
/// SETPOINTS frame goes through the encoder, the byte stream and the drivers' `bus::Rx`.
struct BusRun {
    v_min: f32,
    v_max: f32,
    e_chop: f32,
    /// Closing time of the slowest unit (to within 0.5 mm of full), s.
    t_close: f32,
    /// Periods any unit spent in under-voltage ride-through, and peak supply current.
    uv_ticks: u32,
    i_psu_peak: f32,
    frames: u32,
}

fn bus_run(n: usize, j_k: f32, bus0: Bus, hub_on: bool) -> BusRun {
    use handkit_fw_core::r5::bus::{self, Rx, SETPOINTS_LEN, T_SETPOINTS};
    use handkit_fw_core::r5::driver::Status;
    use handkit_fw_core::r5::hub::Hub;
    use handkit_fw_core::r5::{N_UNITS, link::ty};
    let drv_p = UnitParams::FINGER;
    let plant_p = UnitParams { j_rotor: drv_p.j_rotor * j_k, ..drv_p };
    let mut units: Vec<(Driver, Plant, Rx)> = (0..n)
        .map(|_| {
            let mut pl = Plant::new(plant_p, Load::FINGER);
            pl.theta = 1.234;
            pl.elec_offset = 0.4;
            let mut d = Driver::new(drv_p);
            for _ in 0..200_000 {
                step(&mut d, &mut pl, true);
                if d.state == State::Ready {
                    break;
                }
            }
            assert_eq!(d.state, State::Ready);
            (d, pl, Rx::new())
        })
        .collect();
    let mut hub = Hub::new();
    hub.on_host(ty::ARM, &[1]);
    let mut bus = bus0;
    let (mut t_close, mut uv_ticks, mut i_psu_peak, mut frames, mut seq) = (0.0f32, 0u32, 0.0f32, 0u32, 0u8);
    for (ph, target) in [X_FULL, 0.0005].into_iter().enumerate() {
        let mut done = vec![false; n];
        for i in 0..(0.25 / DT) as u32 {
            if i % 20 == 0 {
                if hub_on {
                    hub.on_host(ty::HELLO, &[]);
                    let mut st = [Status::default(); N_UNITS];
                    for (k, (d, _, _)) in units.iter().enumerate() {
                        st[k] = d.status();
                    }
                    for k in 0..N_UNITS {
                        hub.track[k] = if k < n { Setpoint { mode: Mode::Move, x: target, ..Default::default() } } else { Setpoint::default() };
                    }
                    let out = hub.cycle(true, &st);
                    let mut f = [0u8; SETPOINTS_LEN];
                    bus::encode_setpoints(seq, &out.cmds, &mut f);
                    seq = seq.wrapping_add(1);
                    for (k, (d, _, rx)) in units.iter_mut().enumerate() {
                        let got = f.iter().filter_map(|&b| rx.push(b)).filter(|&t| t == T_SETPOINTS).count();
                        assert_eq!(got, 1);
                        let (_, c) = bus::decode_setpoint(rx.frame(), k as u8 + 1).unwrap();
                        d.on_setpoint(c.sp, c.clear);
                        d.lim.supply_share = c.share;
                        frames += 1;
                    }
                } else {
                    for (d, _, _) in units.iter_mut() {
                        d.on_setpoint(Setpoint { mode: Mode::Move, x: target, ..Default::default() }, false);
                    }
                }
            }
            let mut i_units = 0.0;
            for (k, (d, pl, _)) in units.iter_mut().enumerate() {
                let o = d.tick(&samples(pl, true, bus.v));
                pl.step(o.duty, o.enable, bus.v, DT);
                i_units += pl.i_bus;
                if d.undervolt {
                    uv_ticks += 1;
                }
                if !done[k] && (pl.x - target).abs() < 0.0005 {
                    done[k] = true;
                    if ph == 0 {
                        t_close = t_close.max(i as f32 * DT);
                    }
                }
                assert_eq!(d.state, State::Ready, "unit {k} fault {:?} at {:.2} V", d.fault, bus.v);
            }
            bus.step(i_units, DT);
            i_psu_peak = i_psu_peak.max(bus.i_psu);
        }
        assert!(done.iter().all(|r| *r), "phase {ph}: {done:?}");
    }
    BusRun { v_min: bus.v_min, v_max: bus.v_max, e_chop: bus.e_chop, t_close, uv_ticks, i_psu_peak, frames }
}

fn report(name: &str, r: &BusRun) {
    println!(
        "{name}: bus {:.2} .. {:.2} V, chopper {:.2} J, slowest full closure {:.1} ms, ride-through {} periods, supply peak {:.1} A",
        r.v_min, r.v_max, r.e_chop, r.t_close * 1e3, r.uv_ticks, r.i_psu_peak
    );
}

#[test]
fn five_units_closing_and_braking_together_on_the_elbow_bus() {
    // Nominal: five units, elbow-cap bank, hub budget in the loop.
    let r = bus_run(5, 1.0, Bus::ELBOW, true);
    report("5 units, J x1, elbow bus, hub", &r);
    assert!(r.v_max < 16.0, "{}", r.v_max);
    assert!(r.v_min > 9.5, "{}", r.v_min);
    assert_eq!(r.uv_ticks, 0);
    assert!(r.t_close < 0.050, "{}", r.t_close);
    assert_eq!(r.frames, 5 * 500, "every SETPOINTS frame decoded");
}

#[test]
fn bus_holds_with_2x_inertia_six_units_and_50_mohm_together() {
    // Review 2 finding 1, all three stresses at once: the bus must stay above the foldback
    // zero (8 V), so far from the 7 V ride-through threshold that no unit stops driving.
    let weak = Bus { r_psu: 0.05, ..Bus::ELBOW };
    let r = bus_run(6, 2.0, weak, true);
    report("6 units, J x2, 50 mOhm, hub", &r);
    assert!(r.v_min > 8.0, "{}", r.v_min);
    assert_eq!(r.uv_ticks, 0);
    assert!(r.v_max < 16.0, "{}", r.v_max);
    // Foldback alone (hub off) must also hold it: the hub's 1 ms budget is a second layer.
    let r = bus_run(6, 2.0, weak, false);
    report("6 units, J x2, 50 mOhm, no hub", &r);
    assert!(r.v_min > 8.0, "{}", r.v_min);
    assert_eq!(r.uv_ticks, 0);
    // The cases of the review one at a time, for the record.
    // "7 units": the five flexors plus OPP and TAB (twelve units since 2026-11-27, two motorised
    // thumb axes), all moving at once.
    for (name, n, jk, b) in [("J x1.1", 5, 1.1, Bus::ELBOW), ("6 units", 6, 1.0, Bus::ELBOW), ("7 units", 7, 1.0, Bus::ELBOW), ("7 units, J x2, 50 mOhm", 7, 2.0, weak), ("50 mOhm", 5, 1.0, weak), ("bay bus as built", 5, 1.0, Bus::R5)] {
        let r = bus_run(n, jk, b, true);
        report(name, &r);
        assert!(r.v_min > 8.0 && r.uv_ticks == 0, "{name}: {}", r.v_min);
    }
}

#[test]
fn ride_through_keeps_the_unit_ready_and_resumes() {
    // A deep sag (supply dropped to 6 V for 20 ms): bridge off, no fault, the unit pulls
    // again as soon as the bus is back.
    let load = Load { contact_at: Some(0.012), k_contact: 30_000.0, ..Load::FINGER };
    let (mut d, mut pl) = ready(load);
    let sp = Setpoint { mode: Mode::Force, f: 60.0, v: 0.3, f_max: 90.0, ..Default::default() };
    let mut v = 12.0;
    let mut off_seen = false;
    for i in 0..(0.4 / DT) as u32 {
        if i % 20 == 0 {
            d.on_setpoint(sp, false);
        }
        let t = i as f32 * DT;
        v = if (0.2..0.22).contains(&t) { 6.0 } else { 12.0 };
        let o = d.tick(&samples(&pl, true, v));
        pl.step(o.duty, o.enable, v, DT);
        if (0.201..0.219).contains(&t) {
            assert!(!o.enable);
            off_seen = true;
        }
        assert_ne!(d.state, State::Fault, "{:?}", d.fault);
    }
    assert!(off_seen && !d.undervolt && v == 12.0);
    assert!(pl.tension > 50.0, "{}", pl.tension);
}

#[test]
fn bad_encoder_frames_turn_the_bridge_off_within_one_frame() {
    // Review 2 finding 4: CRC error, a jump the CRC missed, and a stale (repeated) frame, at
    // speed during a closure: the bridge is off in that very period, never steered on the old
    // angle; the closure carries on at the next good frame; 21 bad frames in a row fault.
    let (mut d, mut pl) = ready(Load::FINGER);
    let x = X_FULL;
    for i in 0..400 {
        if i % 20 == 0 {
            d.on_setpoint(Setpoint { mode: Mode::Move, x, ..Default::default() }, false);
        }
        step(&mut d, &mut pl, true);
    }
    assert!(pl.w.abs() > 300.0, "{}", pl.w);
    let mut prev = pl.encoder_frame();
    for (k, kind) in ["crc", "jump", "stale"].iter().enumerate() {
        let mut s = samples(&pl, true, 12.0);
        match *kind {
            "crc" => s.enc[2] ^= 0x01,
            "jump" => {
                let c = handkit_fw_core::r5::encoder::decode(s.enc).unwrap();
                s.enc = handkit_fw_core::r5::encoder::encode((c + 2000) % 16384, 0);
            }
            _ => s.enc = prev,
        }
        let o = d.tick(&s);
        assert!(!o.enable, "{kind}: bridge still on");
        assert_eq!(d.state, State::Ready, "{kind}");
        pl.step(o.duty, o.enable, 12.0, DT);
        // Good frames again: driving at once.
        let good = pl.encoder_frame();
        let o = step(&mut d, &mut pl, true);
        assert!(o.enable, "{kind}: no recovery");
        prev = good;
        let _ = k;
    }
    // A dead link: 20 bad frames ride through with the bridge off, the 21st faults.
    for n in 1..=21 {
        let mut s = samples(&pl, true, 12.0);
        s.enc = [0, 0, 0x3f];
        let o = d.tick(&s);
        pl.step(o.duty, o.enable, 12.0, DT);
        assert!(!o.enable);
        if n <= 20 {
            assert_eq!(d.state, State::Ready, "{n}");
        }
    }
    assert_eq!(d.state, State::Fault);
}

#[test]
fn closure_time_against_rotor_inertia() {
    // Speed targets rest on an estimated rotor inertia: rerun the closed loop at 1 to 2 x.
    let mut rows = vec![];
    for k in [1.0f32, 1.25, 1.5, 2.0] {
        let p = UnitParams { j_rotor: UnitParams::FINGER.j_rotor * k, ..UnitParams::FINGER };
        let (mut d, mut pl) = ready_with(p, Load::FINGER);
        let t_full = time_to(&mut d, &mut pl, X_FULL);
        settle_at(&mut d, &mut pl, X_FULL - 0.00908);
        let t40 = time_to(&mut d, &mut pl, X_FULL);
        println!("J x {k:.2}: full {:.1} ms, last 40 deg {:.1} ms", t_full * 1e3, t40 * 1e3);
        rows.push((k, t40, t_full));
    }
    // The nominal (x 1) and the +50 % case must meet SPEC 4T; x 2 is reported only.
    for (k, t40, tf) in rows {
        if k <= 1.5 {
            assert!(t40 <= 0.030 && tf <= 0.080, "J x {k}: {t40} {tf}");
        }
    }
}

#[test]
fn wrist_loop_unit_homes_where_it_stands() {
    // Cable-loop units (WFX, WDV, PRO) have no soft stop: zero after the alignment, no 3 s
    // timeout (sim request 2, docs/handkit/sim/fw_requests.md).
    let p = UnitParams::WRIST;
    let mut pl = Plant::new(p, Load::FINGER);
    pl.theta = 6.0 * 0.0012 / p.spool_r; // 1.2 mm of loop already taken up
    pl.elec_offset = 0.4;
    let mut d = Driver::new(p);
    let mut t = 0.0;
    while d.state != State::Ready && t < 1.0 {
        step(&mut d, &mut pl, true);
        t += DT;
    }
    assert_eq!(d.state, State::Ready);
    assert!(t < 0.5, "{t}");
    assert!(d.x().abs() < 0.0005, "{}", d.x());
}

#[test]
fn estop_cuts_the_bridge_in_one_period() {
    let (mut d, mut pl) = ready(Load::FINGER);
    d.on_setpoint(Setpoint { mode: Mode::Force, f: 20.0, ..Default::default() }, false);
    assert!(step(&mut d, &mut pl, true).enable);
    let o = step(&mut d, &mut pl, false);
    assert!(!o.enable);
    assert_eq!(d.state, State::Stopped);
}

#[test]
#[ignore]
fn debug_trace() {
    let (mut d, mut pl) = ready(Load::FINGER);
    println!("ready: elec_zero {} home {} x {} pl.x {} theta {}", d.elec_zero, d.home, d.x(), pl.x, pl.theta);
    for i in 0..2000 {
        if i % 20 == 0 {
            d.on_setpoint(Setpoint { mode: Mode::Move, x: X_FULL, ..Default::default() }, false);
        }
        let o = step(&mut d, &mut pl, true);
        if i % 100 == 0 {
            println!("{i} st {:?} f {:?} en {} id {:.2} iq {:.2} pl.iq {:.2} pl.id {:.2} x {:.4} plx {:.4} xref {:.4} T {:.1} w {:.0}", d.state, d.fault, o.enable, d.id, d.iq, pl.iq, pl.id, d.x(), pl.x, d.muscle.x_ref, pl.tension, pl.w);
        }
    }
}

#[test]
#[ignore]
fn debug_hold() {
    let load = Load { contact_at: Some(0.012), k_contact: 30_000.0, ..Load::FINGER };
    let (mut d, mut pl) = ready(load);
    let sp = Setpoint { mode: Mode::Force, f: 80.0, v: 0.3, f_max: UnitParams::FINGER.f_cap_peak, ..Default::default() };
    for i in 0..(1.2 / DT) as u32 {
        if i % 20 == 0 {
            d.on_setpoint(sp, false);
        }
        step(&mut d, &mut pl, true);
        if i % 400 == 0 {
            println!("{:.3} x {:.4} v {:.3} T {:.1} fhat {:.1} iq {:.1} cap {:.1}", i as f32 * DT, pl.x, pl.v, pl.tension, d.muscle.obs.f_hat, d.iq, d.lim.f_cap);
        }
    }
}
