//! E3 on the simulated hub: calibrate the load cell with 5 masses, check it on 3 others, error
//! under 0.5 % of full scale; write the new calibration to the probe and read it back.

mod common;

use common::{Rig, read_descriptors};
use viaform_probe::calibrate::{self, CalPoint, FitModel};
use viaform_probe::command::descriptor_chunks;
use viaform_probe::frame::Status;
use viaform_probe::kit::{G_STANDARD, PORT_BRIDGE};
use viaform_probe::session::ChannelSpec;
use viaform_probe::sim::Signal;

const SEC: u64 = 1_000_000_000;
/// Each mass sits 6 s on the cell; the first 2 s settle, the last 4 s are averaged.
const HOLD_S: f64 = 6.0;
const CAL_MASSES_KG: [f64; 5] = [0.0, 1.0, 2.0, 3.5, 5.0];
const CHECK_MASSES_KG: [f64; 3] = [0.5, 2.5, 4.2];
/// OIML class M1 masses: maximum permissible error about 50 mg per kg (rectangular).
fn u_mass_n(kg: f64) -> f64 {
    (50e-6 * kg.max(0.1)) / 3f64.sqrt() * G_STANDARD
}

#[test]
fn five_masses_calibrate_three_others_check_under_half_a_percent() {
    let all: Vec<f64> = CAL_MASSES_KG.iter().chain(&CHECK_MASSES_KG).copied().collect();
    let steps: Vec<(f64, f64)> = all
        .iter()
        .enumerate()
        .map(|(i, kg)| (2.0 + i as f64 * HOLD_S, kg * G_STANDARD))
        .collect();
    let mut rig = Rig::k1(
        21,
        move |p, v| (p == PORT_BRIDGE && v == 0).then(|| Signal::Steps(steps.clone())),
        vec![ChannelSpec::new(PORT_BRIDGE, 0)],
    );
    rig.start(&[(PORT_BRIDGE, 0, 80)]);
    rig.run((2.0 * SEC as f64 + all.len() as f64 * HOLD_S * SEC as f64) as u64 + 2 * SEC);
    assert_eq!(rig.session.stream.gap_count(), 0);

    // Mean raw code over each plateau (hub times from the true times of the simulation).
    let points: Vec<CalPoint> = all
        .iter()
        .enumerate()
        .map(|(i, kg)| {
            let from = 2.0 + i as f64 * HOLD_S + 2.0;
            let to = 2.0 + (i + 1) as f64 * HOLD_S - 0.05;
            let a = rig.hub.hub_us((from * 1e9) as u64);
            let b = rig.hub.hub_us((to * 1e9) as u64);
            let (raw, n) = rig.session.mean_raw(PORT_BRIDGE, 0, a, b).expect("samples");
            assert!(n >= 300, "{n} samples on the {kg} kg plateau");
            CalPoint {
                applied: kg * G_STANDARD,
                u_applied: u_mass_n(*kg),
                raw,
            }
        })
        .collect();
    let (cal_pts, check_pts) = points.split_at(CAL_MASSES_KG.len());

    let nominal = rig.session.probes[&PORT_BRIDGE].channels[0].clone();
    let fs = nominal.full_scale();
    // The nominal (datasheet) calibration is off by the sensitivity of this unit (2.031 mV/V).
    let before = calibrate::check(nominal.calibration.as_ref().unwrap(), check_pts, fs);
    assert!(before.max_error_pct_fs > 1.0, "nominal error {} % FS", before.max_error_pct_fs);

    let fit = calibrate::fit(cal_pts, FitModel::Poly1).expect("fit");
    let cal = fit.to_descriptor("cal-E17F3AP1-01", "2026-12-03", "reference_mass", Some("2027-12-03"), "ViaForm user calibration");
    let report = calibrate::check(&cal, check_pts, fs);
    assert!(
        report.max_error_pct_fs < 0.5,
        "control error {} % FS, points {:?}",
        report.max_error_pct_fs,
        report.points
    );
    // The k = 2 interval holds the applied value on the control points.
    assert_eq!(report.covered, CHECK_MASSES_KG.len(), "{report:?}");
    assert!(cal.u < 0.005 * fs, "u = {} N", cal.u);

    // Write it to the probe EEPROM through `control`, read the port again.
    let mut d = rig.session.probes[&PORT_BRIDGE].clone();
    d.channel_mut(0).unwrap().calibration = Some(cal.clone());
    d.check().expect("descriptor");
    for c in descriptor_chunks(PORT_BRIDGE, &d.to_cbor()) {
        assert_eq!(rig.command(c), Status::Ok);
    }
    let back = read_descriptors(&rig.hub);
    assert_eq!(back[&PORT_BRIDGE], d);

    // The session converts with the new calibration: a 2.5 kg plateau reads 24.52 N.
    rig.session.probes.insert(PORT_BRIDGE, d);
    let conv = rig.session.converter(PORT_BRIDGE, 0).unwrap();
    let v = conv.value_si(check_pts[1].raw.round() as i32);
    assert!((v - 2.5 * G_STANDARD).abs() < 0.005 * fs, "{v} N");
}
