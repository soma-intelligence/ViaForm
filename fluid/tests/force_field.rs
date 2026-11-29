//! Per-cell body force field (Guo forcing per cell): a uniform field must reproduce the uniform
//! `Config.body_force`, and a local field must put exactly its momentum into a periodic box.

use viaform_fluid::{Collision, Config, Face, Solver};

fn channel(collision: Collision, g: [f64; 3]) -> Config {
    // Walls on the y faces, periodic x and z, a small 3D block so every code path runs.
    Config {
        dims: [6, 12, 5],
        tau: 0.7,
        collision,
        smagorinsky: Some(0.14),
        body_force: g,
        faces: [
            Face::Periodic,
            Face::Periodic,
            Face::Wall { velocity: [0.0; 3] },
            Face::Wall { velocity: [0.0; 3] },
            Face::Periodic,
            Face::Periodic,
        ],
    }
}

#[test]
fn uniform_force_field_equals_body_force() {
    let g = [2e-5, -3e-6, 7e-6];
    for col in [Collision::Bgk, Collision::Regularized] {
        let mut a = Solver::new(channel(col, g)).unwrap();
        let mut b = Solver::new(channel(col, [0.0; 3])).unwrap();
        let n = a.macroscopic().len();
        b.set_force_field(vec![g; n]);
        a.run(400);
        b.run(400);
        let mut worst: f64 = 0.0;
        for (ma, mb) in a.macroscopic().iter().zip(b.macroscopic()) {
            for k in 0..4 {
                worst = worst.max((ma[k] - mb[k]).abs());
            }
        }
        println!("{col:?}: max difference {worst:e}");
        assert!(worst <= 1e-12, "{col:?}: {worst}");
        let u = a.velocity(3, 6, 2);
        assert!(u[0] > 1e-4, "the force must drive the flow: {u:?}");
    }
}

#[test]
fn local_force_field_momentum_balance() {
    // Fully periodic box, force on a small blob: total momentum grows by the summed force
    // every step (Guo: u = (j + F/2) / rho, so sum rho u = sum j + sum F / 2).
    let dims = [10, 10, 10];
    let mut s = Solver::new(Config::periodic(dims, 0.6)).unwrap();
    let n = dims[0] * dims[1] * dims[2];
    let mut field = vec![[0.0; 3]; n];
    let mut total = [0.0; 3];
    for z in 4..7 {
        for y in 3..6 {
            for x in 5..7 {
                let f = [1e-5 * (x as f64), -2e-6, 4e-6 * (z as f64 - 5.0)];
                field[s.index(x, y, z)] = f;
                for a in 0..3 {
                    total[a] += f[a];
                }
            }
        }
    }
    s.set_force_field(field);
    let steps = 200;
    s.run(steps);
    let mut mom = [0.0; 3];
    for m in s.macroscopic() {
        for a in 0..3 {
            mom[a] += m[0] * m[a + 1];
        }
    }
    for a in 0..3 {
        let expect = (steps as f64 - 0.5) * total[a];
        assert!(
            (mom[a] - expect).abs() < 1e-10 * (1.0 + expect.abs()),
            "axis {a}: momentum {} expected {expect}",
            mom[a]
        );
    }
    // An empty field removes it: nothing changes the momentum any more.
    s.set_force_field(Vec::new());
    s.run(1);
    let mut m2 = [0.0; 3];
    for m in s.macroscopic() {
        for a in 0..3 {
            m2[a] += m[0] * m[a + 1];
        }
    }
    for a in 0..3 {
        let expect = steps as f64 * total[a];
        assert!((m2[a] - expect).abs() < 1e-10 * (1.0 + expect.abs()), "axis {a}");
    }
}
