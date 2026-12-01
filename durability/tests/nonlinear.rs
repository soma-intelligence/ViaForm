//! Nonlinear reference solver: J2 uniaxial tension (bilinear curve, plastic flow), elastic
//! cantilever against beam theory, plastic collapse of a cantilever, contact on a rigid plane.

use viaform_durability::nonlinear::bar::{BarElement, BarModel, BarSupport};
use viaform_durability::nonlinear::plate::{Dof, ElementKind, PlateLoad, PlateModel, PlateSupport, RigidPlane};
use viaform_durability::nonlinear::{J2Material, Monitor, NewtonOptions, NonlinearModel, NonlinearStudy, solve_nonlinear};

const E: f64 = 200_000.0;
const NU: f64 = 0.3;
const SY: f64 = 250.0;
const ET: f64 = 2_000.0;

fn bilinear(eps: f64) -> f64 {
    let ey = SY / E;
    if eps.abs() <= ey { E * eps } else { eps.signum() * (SY + ET * (eps.abs() - ey)) }
}

fn steel() -> J2Material {
    J2Material::bilinear(E, NU, SY, ET)
}

#[test]
fn bar_displacement_control_follows_the_bilinear_curve() {
    let m = BarModel {
        nodes: vec![0.0, 25.0, 50.0, 75.0, 100.0],
        elements: (0..4).map(|i| BarElement { nodes: [i, i + 1], area: 4.0 }).collect(),
        material: steel(),
        supports: vec![BarSupport { node: 0, value: 0.0 }, BarSupport { node: 4, value: 2.0 }],
        loads: vec![],
        wall: None,
    };
    let s = solve_nonlinear(&m, &NewtonOptions { steps: 20, ..Default::default() }).unwrap();
    assert!(s.converged);
    for r in &s.steps {
        let eps = 0.02 * r.lambda;
        let sig = r.f_int[4] / 4.0;
        assert!((sig - bilinear(eps)).abs() < 1e-8 * SY, "λ {} σ {sig} want {}", r.lambda, bilinear(eps));
    }
}

/// Strip `lx` by `ly`, left edge on rollers, right edge pulled by `ux`.
fn strip(kind: ElementKind, ux: f64) -> PlateModel {
    let (lx, ly) = (10.0, 2.0);
    let mut p = PlateModel::rectangle(kind, [0.0, 0.0], lx, ly, 5, 2, 1.0, steel());
    for n in p.nodes_at(0, 0.0, 1e-9) {
        p.supports.push(PlateSupport { node: n, dof: Dof::X, value: 0.0 });
        if p.nodes[n][1].abs() < 1e-9 {
            p.supports.push(PlateSupport { node: n, dof: Dof::Y, value: 0.0 });
        }
    }
    for n in p.nodes_at(0, lx, 1e-9) {
        p.supports.push(PlateSupport { node: n, dof: Dof::X, value: ux });
    }
    p
}

#[test]
fn plate_uniaxial_tension_is_bilinear_with_plastic_flow() {
    for kind in [ElementKind::Q4, ElementKind::Q8] {
        let p = strip(kind, 0.1); // 1 % strain
        let left: Vec<Monitor> = p.nodes_at(0, 0.0, 1e-9).into_iter().map(|n| Monitor { node: n, dof: Dof::X }).collect();
        let study = NonlinearStudy { model: NonlinearModel::Plate(p.clone()), options: NewtonOptions { steps: 10, ..Default::default() }, monitor: left };
        let rep = study.run().unwrap();
        assert!(rep.converged, "{kind:?}: {}", rep.message);
        for pt in &rep.path {
            let eps = 0.01 * pt.lambda;
            let sig = -pt.force.iter().sum::<f64>() / 2.0;
            assert!((sig - bilinear(eps)).abs() < 1e-6 * SY, "{kind:?} λ {} σ {sig} want {}", pt.lambda, bilinear(eps));
            assert!(pt.iterations <= 8, "{kind:?}: {} Newton iterations (quadratic convergence expected)", pt.iterations);
        }
        // Lateral strain: elastic Poisson plus plastic incompressibility.
        let sig = bilinear(0.01);
        let eyy = -NU * sig / E - 0.5 * (0.01 - sig / E);
        let top = p.nodes.iter().position(|n| (n[0] - 10.0).abs() < 1e-9 && (n[1] - 2.0).abs() < 1e-9).unwrap();
        let uy = rep.displacement[top][1];
        assert!((uy - 2.0 * eyy).abs() < 1e-6, "{kind:?}: uy {uy} want {}", 2.0 * eyy);
        assert!(rep.plastic_points > 0 && (rep.max_plastic_strain - (0.01 - sig / E)).abs() < 1e-8);
    }
}

fn cantilever(nx: usize, ny: usize, mat: J2Material) -> PlateModel {
    let (l, h) = (100.0, 10.0);
    let mut p = PlateModel::rectangle(ElementKind::Q8, [0.0, 0.0], l, h, nx, ny, 1.0, mat);
    for n in p.nodes_at(0, 0.0, 1e-9) {
        p.supports.push(PlateSupport { node: n, dof: Dof::X, value: 0.0 });
        p.supports.push(PlateSupport { node: n, dof: Dof::Y, value: 0.0 });
    }
    p
}

#[test]
fn elastic_cantilever_matches_beam_theory() {
    let (l, h, p_tip) = (100.0, 10.0, 100.0);
    let mut p = cantilever(20, 2, J2Material { e: E, nu: NU, sy: 1.0e9, h: 0.0 });
    // Uniform shear on the tip edge, consistent Q8 loads (1/6, 4/6, 1/6 per element edge).
    let mut tip: Vec<usize> = p.nodes_at(0, l, 1e-9);
    tip.sort_by(|&a, &b| p.nodes[a][1].total_cmp(&p.nodes[b][1]));
    let per_edge = p_tip / 2.0;
    for (k, &n) in tip.iter().enumerate() {
        let w = if k == 0 || k == tip.len() - 1 { 1.0 / 6.0 } else if k % 2 == 1 { 4.0 / 6.0 } else { 2.0 / 6.0 };
        p.loads.push(PlateLoad { node: n, force: [0.0, -w * per_edge] });
    }
    let s = solve_nonlinear(&p, &NewtonOptions { steps: 1, ..Default::default() }).unwrap();
    let u = &s.steps[0].u;
    let mid = *tip.iter().find(|&&n| (p.nodes[n][1] - h / 2.0).abs() < 1e-9).unwrap();
    let i = h.powi(3) / 12.0;
    let g = E / (2.0 * (1.0 + NU));
    let timoshenko = p_tip * l.powi(3) / (3.0 * E * i) + p_tip * l / (5.0 / 6.0 * g * h);
    let got = -u[2 * mid + 1];
    eprintln!("tip deflection {got:.5} mm, Timoshenko {timoshenko:.5} mm");
    assert!((got - timoshenko).abs() / timoshenko < 0.03, "tip deflection {got} vs {timoshenko}");
    // Bending stress at mid span, top fibre: M c / I.
    let gs = p.gauss_stresses(u, &s.states).unwrap();
    let near = gs.iter().filter(|g| (g.at[0] - 50.0).abs() < 2.0).map(|g| g.stress[0].abs()).fold(0.0, f64::max);
    let theory = p_tip * 50.0 * (h / 2.0) / i;
    assert!(near < theory * 1.05 && near > theory * 0.8, "σ near mid span {near} vs M c / I {theory}");
}

#[test]
fn cantilever_collapses_at_the_plastic_moment() {
    // Perfectly plastic: tip load tends to Mp / L = sy b h² / (4 L) = 62.5 N.
    let mat = J2Material { e: E, nu: NU, sy: SY, h: 0.0 };
    let mut p = cantilever(10, 4, mat);
    let tip: Vec<usize> = p.nodes_at(0, 100.0, 1e-9);
    let mid = *tip.iter().find(|&&n| (p.nodes[n][1] - 5.0).abs() < 1e-9).unwrap();
    p.supports.push(PlateSupport { node: mid, dof: Dof::Y, value: -8.0 });
    let s = solve_nonlinear(&p, &NewtonOptions { steps: 16, max_iter: 40, ..Default::default() }).unwrap();
    assert!(s.converged, "{}", s.message);
    let dof = 2 * mid + 1;
    let f: Vec<f64> = s.steps.iter().map(|r| -r.f_int[dof]).collect();
    let p_lim = SY * 1.0 * 100.0 / (4.0 * 100.0);
    let last = *f.last().unwrap();
    eprintln!("collapse load {last:.2} N, Mp / L = {p_lim:.2} N");
    assert!(last > 0.97 * p_lim && last < 1.12 * p_lim, "collapse load {last} vs {p_lim}");
    // First yield at My / L = 2/3 Mp / L: the curve bends over well past it.
    assert!(f.iter().zip(f.iter().skip(1)).all(|(a, b)| b >= &(a - 1e-9)), "load path {f:?}");
}

#[test]
fn block_pressed_on_a_rigid_plane() {
    let mut p = PlateModel::rectangle(ElementKind::Q4, [0.0, 0.0], 10.0, 10.0, 4, 4, 1.0, J2Material { e: E, nu: NU, sy: 1.0e9, h: 0.0 });
    for n in p.nodes_at(0, 0.0, 1e-9) {
        p.supports.push(PlateSupport { node: n, dof: Dof::X, value: 0.0 });
    }
    let top = p.nodes_at(1, 10.0, 1e-9);
    let total = 1000.0;
    for &n in &top {
        let w = if p.nodes[n][0].abs() < 1e-9 || (p.nodes[n][0] - 10.0).abs() < 1e-9 { 0.5 } else { 1.0 };
        p.loads.push(PlateLoad { node: n, force: [0.0, -w * total / 4.0] });
    }
    p.contact = Some(RigidPlane { point: [0.0, 0.0], normal: [0.0, 1.0], penalty: 1.0e8 });
    let s = solve_nonlinear(&p, &NewtonOptions { steps: 2, ..Default::default() }).unwrap();
    assert!(s.converged, "{}", s.message);
    let last = s.steps.last().unwrap();
    assert!((last.contact_force - total).abs() < 1e-6 * total, "contact force {}", last.contact_force);
    let gs = p.gauss_stresses(&last.u, &s.states).unwrap();
    for g in gs {
        assert!((g.stress[1] + 100.0).abs() < 1.0, "σyy {}", g.stress[1]);
    }
    // Lift-off: pulling up instead leaves no contact force.
    for l in &mut p.loads {
        l.force[1] = -l.force[1];
    }
    p.supports.push(PlateSupport { node: top[0], dof: Dof::Y, value: 0.01 });
    let s2 = solve_nonlinear(&p, &NewtonOptions { steps: 1, ..Default::default() }).unwrap();
    assert!(s2.steps.last().unwrap().contact_force.abs() < 1e-9);
}
