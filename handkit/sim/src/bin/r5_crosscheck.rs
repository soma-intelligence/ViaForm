//! R5 cross-check, viaform-phys side: a ball thrown onto a fixed TPU pad with the pad law and
//! restitution the MuJoCo training model uses (handkit/sim/py/hk5/contact.py), over a grid of
//! ball mass, radius, impact speed and target restitution. Writes one JSON row per case to
//! stdout: rebound ratio, peak penetration, contact duration. The MuJoCo side and the
//! comparison are in handkit/sim/py/hk5/crosscheck.py.
//!
//! Pad point stiffness K = pi E R strain_max (secant of F = pi E R d^2 / t at the allowed
//! compression, contact.py); damping from the target restitution as a linear spring-damper:
//! zeta from the unilateral restitution (as contact.py), SAP dissipation tau_d = c / k =
//! 2 zeta sqrt(m / K).
use serde_json::json;
use viaform_kin::math::{Iso3, UnitQuat};
use viaform_kin::nalgebra::Translation3;
use viaform_phys::{ModelBuilder, Settings, ShapeSpec, World};

const PAD_E: f64 = 4.0e6;
const STRAIN: f64 = 0.5;

/// Restitution of a unilateral linear spring-damper (released when the force reaches 0).
fn e_unilateral(z: f64) -> f64 {
    let (mut x, mut v, dt) = (0.0f64, 1.0f64, 2e-5);
    loop {
        let a = -(x + 2.0 * z * v);
        v += a * dt;
        x += v * dt;
        if x + 2.0 * z * v <= 0.0 || x < 0.0 {
            return (-v).max(0.0);
        }
    }
}

/// Damping ratio for restitution e on a unilateral contact (as hk5/contact.py).
fn zeta_for(e: f64) -> f64 {
    let (mut lo, mut hi) = (0.0f64, 3.0f64);
    for _ in 0..40 {
        let mid = 0.5 * (lo + hi);
        if e_unilateral(mid) > e { lo = mid } else { hi = mid }
    }
    0.5 * (lo + hi)
}

fn case(m: f64, r: f64, v: f64, e: f64, dt: f64) -> serde_json::Value {
    let k = std::f64::consts::PI * PAD_E * r * STRAIN;
    let z = zeta_for(e);
    let tau_d = 2.0 * z * (m / k).sqrt();
    let mut b = ModelBuilder::empty();
    b.contact.stiffness = k;
    b.contact.dissipation = tau_d;
    b.contact.margin = 0.0005;
    // Pad: a 6 mm box, top face at z = 0.
    b.geom(0, "pad", ShapeSpec::Box { size: [0.2, 0.2, 0.006] }, Iso3::from_parts(Translation3::new(0.0, 0.0, -0.003), UnitQuat::identity()), 0.8);
    let start = Iso3::from_parts(Translation3::new(0.0, 0.0, r + 0.002), UnitQuat::identity());
    let link = b.free_shape("ball", ShapeSpec::Sphere { radius: r }, m, start, 0.8).unwrap();
    let model = b.build().unwrap();
    let s = Settings { dt, gravity: [0.0; 3], ..Default::default() };
    let mut w = World::new(model, s);
    let nv = w.v.len();
    let mut v0 = vec![0.0; nv];
    // Free joint velocity layout: phys keeps the free body's velocity in its body frame
    // (identity at start): linear z is the third entry.
    v0[2] = -v;
    w.set_v(&v0).unwrap();
    let mut pen: f64 = 0.0;
    let mut t_in = None;
    let mut t_out = None;
    let mut vout: f64 = 0.0;
    let steps = (0.05 / dt) as usize;
    for i in 0..steps {
        w.step().unwrap();
        let zc = w.poses()[link].translation.vector.z;
        let d = zc - r;
        if d < 0.0 {
            pen = pen.max(-d);
            if t_in.is_none() {
                t_in = Some(i as f64 * dt);
            }
        } else if t_in.is_some() && t_out.is_none() {
            t_out = Some(i as f64 * dt);
        }
        let r_ = w.poses()[link].rotation;
        let vz = (r_ * viaform_kin::math::Vec3::new(w.v[0], w.v[1], w.v[2])).z;
        vout = vout.max(vz);
    }
    json!({"mass": m, "radius": r, "speed": v, "e_target": e, "K": k, "tau_d": tau_d,
           "rebound": vout / v, "pen_mm": pen * 1000.0, "allow_mm": 0.006 * STRAIN * 1000.0,
           "contact_ms": match (t_in, t_out) { (Some(a), Some(b)) => (b - a) * 1000.0, _ => f64::NAN }})
}

fn main() {
    let mut rows = vec![];
    for &m in &[0.002, 0.057, 0.150] {
        for &r in &[0.020, 0.035, 0.050] {
            for &v in &[2.0, 5.0, 9.0] {
                for &e in &[0.15, 0.30, 0.45] {
                    let dt = if m < 0.02 { 0.000125 } else { 0.00025 };
                    rows.push(case(m, r, v, e, dt));
                }
            }
        }
    }
    println!("{}", serde_json::to_string(&rows).unwrap());
}
