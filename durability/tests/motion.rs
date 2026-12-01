//! Motion studies against closed forms: simple pendulum (period, energy, rod tension), driven
//! and free crank-slider (kinematics, power balance, slider equilibrium, energy), driven slide.

use std::f64::consts::PI;

use viaform_durability::motion::{BodySpec, JointKind, JointSpec, Law, Mechanism, MotionOptions, MotorSpec, Side, simulate};

fn body(name: &str, mass: f64, inertia: [f64; 3], pos: [f64; 3]) -> BodySpec {
    BodySpec { name: name.into(), mass, inertia: inertia.to_vec(), position: pos, orientation: None, velocity: [0.0; 3], angular_velocity: [0.0; 3] }
}

fn joint(name: &str, kind: JointKind, a: &str, b: &str, point: [f64; 3], axis: Option<[f64; 3]>) -> JointSpec {
    JointSpec { name: name.into(), kind, body_a: a.into(), body_b: b.into(), point, axis }
}

/// Complete elliptic integral of the first kind, by the arithmetic-geometric mean.
fn ellip_k(k: f64) -> f64 {
    let (mut a, mut b) = (1.0f64, (1.0 - k * k).sqrt());
    for _ in 0..30 {
        let (an, bn) = (0.5 * (a + b), (a * b).sqrt());
        a = an;
        b = bn;
    }
    PI / (2.0 * a)
}

#[test]
fn pendulum_period_energy_and_tension() {
    let (m, l, g) = (2.0, 1.0, 9.81);
    let th0 = 30f64.to_radians();
    let ic = 2.0 / 5.0 * m * 0.01f64.powi(2); // small sphere, 1 cm radius
    let mech = Mechanism {
        name: "pendulum".into(),
        gravity: [0.0, -g, 0.0],
        bodies: vec![body("bob", m, [ic, ic, ic], [l * th0.sin(), -l * th0.cos(), 0.0])],
        joints: vec![joint("pivot", JointKind::Revolute, "ground", "bob", [0.0; 3], Some([0.0, 0.0, 1.0]))],
        motors: vec![],
    };
    let opt = MotionOptions { t_end: 6.0, dt: 1.0e-3, ..Default::default() };
    let r = simulate(&mech, &opt).unwrap();
    // Exact period of the physical pendulum at 30 degrees.
    let w0 = (m * g * l / (ic + m * l * l)).sqrt();
    let t_exact = 4.0 / w0 * ellip_k((th0 / 2.0).sin());
    // Upward zero crossings of x.
    let x: Vec<f64> = r.bodies[0].position.iter().map(|p| p[0]).collect();
    let mut cross = Vec::new();
    for i in 1..x.len() {
        if x[i - 1] < 0.0 && x[i] >= 0.0 {
            cross.push(r.t[i - 1] + (r.t[i] - r.t[i - 1]) * (-x[i - 1]) / (x[i] - x[i - 1]));
        }
    }
    assert!(cross.len() >= 2, "{cross:?}");
    let period = (cross[cross.len() - 1] - cross[0]) / (cross.len() - 1) as f64;
    assert!((period - t_exact).abs() / t_exact < 1e-3, "period {period} vs {t_exact}");
    // Energy conserved.
    let e0 = r.energy[0];
    let drift = r.energy.iter().map(|e| (e - e0).abs()).fold(0.0, f64::max);
    assert!(drift / (m * g * l * (1.0 - th0.cos())) < 1e-3, "energy drift {drift}");
    // Tension at the bottom: m g (3 - 2 cos θ0), along +y on the bob.
    let i_bot = (0..r.t.len()).min_by(|&a, &b| x[a].abs().total_cmp(&x[b].abs())).unwrap();
    let f = r.joints[0].force[i_bot];
    let want = m * g * (3.0 - 2.0 * th0.cos());
    assert!((f[1] - want).abs() / want < 5e-3, "tension {:?} vs {want}", f);
    assert!(r.constraint_error.iter().all(|e| *e < 1e-6));
}

/// Crank-slider: crank r, rod l, slider on x; crank angle θ0 at t = 0.
fn crank_slider(th0: f64, drive: Option<f64>, spin: f64) -> (Mechanism, f64, f64) {
    let (r, l) = (0.1f64, 0.3f64);
    let a = [r * th0.cos(), r * th0.sin(), 0.0];
    let xb = r * th0.cos() + (l * l - (r * th0.sin()).powi(2)).sqrt();
    let phi = (a[1]).atan2(a[0] - xb); // rod direction from B to A
    let rod_q = [((phi - PI) / 2.0).cos(), 0.0, 0.0, ((phi - PI) / 2.0).sin()];
    let crank_q = [(th0 / 2.0).cos(), 0.0, 0.0, (th0 / 2.0).sin()];
    let mut crank = body("crank", 1.0, [1e-4, 1.0 * r * r / 12.0, 1.0 * r * r / 12.0], [a[0] / 2.0, a[1] / 2.0, 0.0]);
    crank.orientation = Some(crank_q);
    crank.angular_velocity = [0.0, 0.0, spin];
    let mut rod = body("rod", 1.5, [1e-4, 1.5 * l * l / 12.0, 1.5 * l * l / 12.0], [(a[0] + xb) / 2.0, a[1] / 2.0, 0.0]);
    rod.orientation = Some(rod_q);
    let slider = body("slider", 2.0, [1e-3, 1e-3, 1e-3], [xb, 0.0, 0.0]);
    let z = Some([0.0, 0.0, 1.0]);
    let mech = Mechanism {
        name: "crank-slider".into(),
        gravity: [0.0, -9.81, 0.0],
        bodies: vec![crank, rod, slider],
        joints: vec![
            joint("main", JointKind::Revolute, "ground", "crank", [0.0; 3], z),
            joint("crank_pin", JointKind::Revolute, "crank", "rod", a, z),
            joint("wrist_pin", JointKind::Revolute, "rod", "slider", [xb, 0.0, 0.0], z),
            joint("guide", JointKind::Prismatic, "ground", "slider", [xb, 0.0, 0.0], Some([1.0, 0.0, 0.0])),
        ],
        motors: drive.map(|w| vec![MotorSpec { name: "drive".into(), joint: "main".into(), law: Law::ConstantVelocity { velocity: w } }]).unwrap_or_default(),
    };
    (mech, r, l)
}

#[test]
fn driven_crank_slider() {
    let w = 4.0 * PI; // 2 rev/s
    let th0 = 30f64.to_radians();
    let (mech, r, l) = crank_slider(th0, Some(w), 0.0);
    let opt = MotionOptions { t_end: 1.0, dt: 1.0e-3, record_every: 5, ..Default::default() };
    let res = simulate(&mech, &opt).unwrap();
    assert!(res.warnings.iter().any(|w| w.contains("redundant")), "{:?}", res.warnings);
    let slider = res.bodies.iter().position(|b| b.name == "slider").unwrap();
    let ms = 2.0;
    for i in 0..res.t.len() {
        let th = th0 + w * res.t[i];
        // Kinematics.
        let x = r * th.cos() + (l * l - (r * th.sin()).powi(2)).sqrt();
        assert!((res.bodies[slider].position[i][0] - x).abs() < 1e-5, "t {} x {} vs {x}", res.t[i], res.bodies[slider].position[i][0]);
        // Motor angle follows the law.
        assert!((res.motors[0].position[i] - w * res.t[i]).abs() < 1e-5, "t {} motor {} vs {}", res.t[i], res.motors[0].position[i], w * res.t[i]);
        // Slider equilibrium along x: the wrist pin pushes the slider (guide has no x force).
        let fx_pin = res.joints[2].force[i][0];
        let fx_guide = res.joints[3].force[i][0];
        let ax = res.bodies[slider].acceleration[i][0];
        assert!((fx_pin + fx_guide - ms * ax).abs() < 1e-6 * (1.0 + ms * ax.abs()), "slider x balance at {}", res.t[i]);
        assert!(fx_guide.abs() < 1e-6 * (1.0 + fx_pin.abs()));
        // Vertical: pin + guide + weight = m ay (= 0).
        let fy = res.joints[2].force[i][1] + res.joints[3].force[i][1] - ms * 9.81;
        assert!(fy.abs() < 1e-5 * (1.0 + fx_pin.abs()), "slider y balance {fy}");
    }
    // Power balance: motor work = change of mechanical energy.
    let n = res.t.len() - 1;
    let de = res.energy[n] - res.energy[0];
    let peak_power = res.motors[0].power.iter().map(|p| p.abs()).fold(0.0, f64::max);
    assert!((res.motor_work[n] - de).abs() < 1e-3 * peak_power * res.t[n], "work {} vs dE {de}", res.motor_work[n]);
    // Instantaneous power vs dE/dt (central difference).
    for i in 1..n {
        let dedt = (res.energy[i + 1] - res.energy[i - 1]) / (res.t[i + 1] - res.t[i - 1]);
        assert!((res.motors[0].power[i] - dedt).abs() < 0.01 * peak_power, "P {} vs dE/dt {dedt}", res.motors[0].power[i]);
    }
    // Crank pin: action and reaction (the wrench on the crank is minus the wrench on the rod).
    let a = res.wrench("crank_pin", Side::A, false, &mech).unwrap();
    let b = res.wrench("crank_pin", Side::B, false, &mech).unwrap();
    assert_eq!(a.t.len(), res.t.len());
    let nrm = |v: [f64; 3]| (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    for i in 0..a.t.len() {
        assert!((nrm(a.force[i]) - nrm(b.force[i])).abs() < 1e-9 * (1.0 + nrm(a.force[i])));
    }
    // The crank pin carries the rod and slider inertia: its peak force is well above their weight.
    let peak = a.force.iter().map(|f| nrm(*f)).fold(0.0, f64::max);
    assert!(peak > 3.5 * 9.81, "{peak}");
}

#[test]
fn free_crank_slider_keeps_its_energy() {
    let (mech, _, _) = crank_slider(40f64.to_radians(), None, 8.0);
    let opt = MotionOptions { t_end: 2.0, dt: 5.0e-4, record_every: 10, ..Default::default() };
    let res = simulate(&mech, &opt).unwrap();
    let e0 = res.energy[0];
    let scale = res.kinetic[0].max(1.0);
    let drift = res.energy.iter().map(|e| (e - e0).abs()).fold(0.0, f64::max);
    assert!(drift / scale < 2e-3, "drift {drift} of {scale}");
    assert!(res.constraint_error.iter().all(|e| *e < 1e-6), "{:?}", res.constraint_error.iter().cloned().fold(0.0, f64::max));
}

#[test]
fn driven_slide_force_is_mass_times_acceleration() {
    // A 3 kg block on a horizontal guide, driven by 0.05 sin(2π t): force = m ẍ, guide carries m g.
    let m = 3.0;
    let mech = Mechanism {
        name: "slide".into(),
        gravity: [0.0, -9.81, 0.0],
        bodies: vec![body("block", m, [0.01, 0.01, 0.01], [0.0, 0.0, 0.0])],
        joints: vec![joint("guide", JointKind::Prismatic, "ground", "block", [0.0; 3], Some([1.0, 0.0, 0.0]))],
        motors: vec![MotorSpec { name: "screw".into(), joint: "guide".into(), law: Law::Sine { amplitude: 0.05, frequency_hz: 1.0, phase: 0.0, offset: 0.0 } }],
    };
    let res = simulate(&mech, &MotionOptions { t_end: 1.0, dt: 1.0e-3, record_every: 10, ..Default::default() }).unwrap();
    for i in 0..res.t.len() {
        let t = res.t[i];
        let w = 2.0 * PI;
        let acc = -0.05 * w * w * (w * t).sin();
        assert!((res.motors[0].effort[i] - m * acc).abs() < 1e-4 * m * 0.05 * w * w, "{} vs {}", res.motors[0].effort[i], m * acc);
        assert!((res.joints[0].force[i][1] - m * 9.81).abs() < 1e-6);
        assert!((res.bodies[0].position[i][0] - 0.05 * (w * t).sin()).abs() < 1e-7);
    }
}

#[test]
fn spherical_pendulum_conserves_energy() {
    let (m, l) = (1.0, 0.5);
    let mut bob = body("bob", m, [1e-4, 1e-4, 1e-4], [l * 0.5f64.sin(), 0.0, -l * 0.5f64.cos()]);
    bob.velocity = [0.0, 1.2, 0.0];
    let mech = Mechanism {
        name: "conical".into(),
        gravity: [0.0, 0.0, -9.81],
        bodies: vec![bob],
        joints: vec![joint("ball", JointKind::Spherical, "ground", "bob", [0.0; 3], None)],
        motors: vec![],
    };
    let res = simulate(&mech, &MotionOptions { t_end: 3.0, dt: 1.0e-3, record_every: 10, ..Default::default() }).unwrap();
    let e0 = res.energy[0];
    let drift = res.energy.iter().map(|e| (e - e0).abs()).fold(0.0, f64::max);
    assert!(drift < 1e-3 * res.kinetic[0].max(0.1), "drift {drift}");
    for p in &res.bodies[0].position {
        let d = (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt();
        assert!((d - l).abs() < 1e-6);
    }
}
