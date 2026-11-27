//! Fatigue studies against hand calculations: Goodman safety factor, Miner sum, Marin factors,
//! multiaxial reductions, superposition from a wrench history.

use viaform_durability::fatigue::history::{UnitStress, WrenchSeries};
use viaform_durability::fatigue::marin::{Loading, MarinInput, Section, Surface};
use viaform_durability::fatigue::material::{Family, FatigueMaterial};
use viaform_durability::fatigue::sn::KneeRule;
use viaform_durability::fatigue::study::{FatigueStudy, MaterialSpec, Reduction, StressInput};
use viaform_durability::fatigue::{MeanCorrection, multiaxial::SignRule};

fn steel() -> FatigueMaterial {
    FatigueMaterial { name: "test steel".into(), family: Family::Steel, su: 600.0, sy: 500.0, e: 2.0e5, s_1e3: 540.0, se_prime: 250.0, n_e: 1.0e6, endurance_limit: true, source: "hand".into(), verified: true }
}

fn study(mat: FatigueMaterial, history: StressInput) -> FatigueStudy {
    FatigueStudy {
        material: MaterialSpec::Full(mat),
        marin: None,
        kf: 1.0,
        mean: MeanCorrection::Goodman,
        knee: KneeRule::Material,
        gate: 0.0,
        target_repeats: 1.0e6,
        duration_s: None,
        history,
        reduction: Reduction::SignedVonMises,
        sign: SignRule::Principal,
        plane_step_deg: 10.0,
    }
}

#[test]
fn goodman_safety_factor_by_hand() {
    // σ between 50 and 250 MPa: Sa = 100, Sm = 150. Se = 250, Su = 600.
    // Goodman: n = 1 / (100/250 + 150/600) = 1 / 0.65 = 1.5385; Sar = 133.3 < Se: infinite life.
    let s = study(steel(), StressInput::Uniaxial { s: vec![50.0, 250.0, 50.0], t: vec![] });
    let r = s.run().unwrap();
    assert_eq!(r.cycle_count, 1.0);
    assert!((r.cycles[0].equivalent - 100.0 / 0.75).abs() < 1e-9);
    assert_eq!(r.damage_per_repeat, 0.0);
    assert!(r.repeats_to_failure.is_none());
    let n = r.safety_factor.unwrap();
    assert!((n - 1.0 / 0.65).abs() < 1e-6, "{n}");
    assert!((r.yield_safety_factor - 2.0).abs() < 1e-12);
}

#[test]
fn miner_sum_by_hand() {
    // Aluminium-like curve through (1e3, 270) and (1e7, 90), no endurance limit, no mean.
    let mat = FatigueMaterial { name: "al".into(), family: Family::Aluminium, su: 300.0, sy: 260.0, e: 7.0e4, s_1e3: 270.0, se_prime: 90.0, n_e: 1.0e7, endurance_limit: false, source: "hand".into(), verified: true };
    // b = log10(90/270) / 4 = -0.119280; a = 270 / 1e3^b = 615.4.
    let b = (90.0f64 / 270.0).log10() / 4.0;
    let a = 270.0 / 1.0e3f64.powf(b);
    let life = |s: f64| (s / a).powf(1.0 / b);
    // One pass: -150, 150, then 1000 x (-100, 100), back to -150. ASTM rainflow: 1000 full
    // cycles at ±100 nested in one cycle at ±150 (two half cycles).
    let mut h = vec![-150.0, 150.0];
    for _ in 0..1000 {
        h.extend([-100.0, 100.0]);
    }
    h.push(-150.0);
    let mut st = study(mat, StressInput::Uniaxial { s: h, t: vec![] });
    st.mean = MeanCorrection::None;
    let r = st.run().unwrap();
    assert_eq!(r.cycle_count, 1001.0);
    let d = 1.0 / life(150.0) + 1000.0 / life(100.0);
    assert!((r.damage_per_repeat - d).abs() / d < 1e-12, "{} vs {d}", r.damage_per_repeat);
    // N(150) = (150 / 615.5)^(1 / b) = 0.2437^-8.384 = 1.38e5 cycles.
    assert!((life(150.0) - 1.38e5).abs() / 1.38e5 < 0.01, "N(150) = {}", life(150.0));
    let reps = r.repeats_to_failure.unwrap();
    assert!((reps * r.damage_per_repeat - 1.0).abs() < 1e-12);
    // Safety factor for 1e3 passes: that many passes at the scaled history give D = 1.
    st.target_repeats = 1.0e3;
    let sf = st.run().unwrap().safety_factor.unwrap();
    let scaled = 1.0 / life(150.0 * sf) + 1000.0 / life(100.0 * sf);
    assert!((scaled * 1.0e3 - 1.0).abs() < 1e-8, "{sf} {scaled}");
}

#[test]
fn marin_reduces_life_and_is_reported() {
    let base = study(FatigueMaterial::preset("1045").unwrap(), StressInput::Uniaxial { s: vec![0.0, 300.0, -300.0, 0.0], t: vec![] });
    let mut corr = base.clone();
    corr.marin = Some(MarinInput { surface: Surface::Machined, section: Some(Section::Round { d: 32.0 }), rotating: true, loading: Loading::Bending, reliability: Some(0.99), ..Default::default() });
    let r0 = base.run().unwrap();
    let r1 = corr.run().unwrap();
    let m = r1.marin.as_ref().unwrap();
    // ka 0.818, kb 0.856, ke 0.814.
    assert!((m.k - 0.8175 * 0.8564 * 0.814).abs() < 2e-3, "{}", m.k);
    assert!((r1.curve.se - m.k * 315.0).abs() < 1e-9);
    // ±300 MPa: below the bare endurance limit 315 MPa, above the corrected one.
    assert!(r0.repeats_to_failure.is_none());
    assert!(r1.repeats_to_failure.unwrap() < 1.0e6);
}

#[test]
fn critical_plane_matches_uniaxial_for_a_uniaxial_tensor() {
    let mat = steel();
    let s: Vec<f64> = (0..41).map(|i| 320.0 * (i as f64 * 0.5).sin()).collect();
    let tensors: Vec<[f64; 6]> = s.iter().map(|&x| [x, 0.0, 0.0, 0.0, 0.0, 0.0]).collect();
    let uni = study(mat.clone(), StressInput::Uniaxial { s, t: vec![] }).run().unwrap();
    let mut cp = study(mat.clone(), StressInput::Tensor { stress: tensors.clone(), t: vec![] });
    cp.reduction = Reduction::CriticalPlane;
    cp.plane_step_deg = 5.0;
    let r = cp.run().unwrap();
    let n = r.plane_normal.unwrap();
    assert!(n[0].abs() > 0.999, "{n:?}");
    assert!((r.damage_per_repeat - uni.damage_per_repeat).abs() < 1e-9 * uni.damage_per_repeat.max(1e-30));
    // Signed von Mises gives the same for a uniaxial tensor.
    let mut vm = study(mat, StressInput::Tensor { stress: tensors, t: vec![] });
    vm.reduction = Reduction::SignedVonMises;
    assert!((vm.run().unwrap().damage_per_repeat - uni.damage_per_repeat).abs() < 1e-9 * uni.damage_per_repeat);
}

#[test]
fn wrench_history_superposes_to_stress() {
    // A shaft section: bending stress 0.8 MPa per N m of mz, torsion shear 0.4 MPa per N m of mx.
    let n = 64;
    let t: Vec<f64> = (0..=n).map(|i| i as f64 / n as f64).collect();
    let w = WrenchSeries {
        body: "shaft".into(),
        source: "joint:bearing".into(),
        t: t.clone(),
        force: vec![[0.0; 3]; n + 1],
        torque: t.iter().map(|&x| [100.0, 0.0, 250.0 * (2.0 * std::f64::consts::PI * x).sin()]).collect(),
        at: vec![],
        accel: vec![],
    };
    let unit = vec![UnitStress { channel: "mz".into(), stress: [0.8, 0.0, 0.0, 0.0, 0.0, 0.0] }, UnitStress { channel: "mx".into(), stress: [0.0, 0.0, 0.0, 0.4, 0.0, 0.0] }];
    let mut st = study(steel(), StressInput::Wrench { wrench: w, unit });
    st.duration_s = None;
    let r = st.run().unwrap();
    // Bending ±200 MPa with a steady 40 MPa shear: von Mises peak sqrt(200² + 3·40²) = 211.7.
    assert!((r.max_stress - (200.0f64.powi(2) + 3.0 * 1600.0).sqrt()).abs() < 0.5, "{}", r.max_stress);
    assert!(r.safety_factor.unwrap() > 1.0);
}
