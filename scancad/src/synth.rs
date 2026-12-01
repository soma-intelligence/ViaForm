//! Synthetic scans for tests and the demo: the scene of ScanKit `ParametricTests.swift` (in mm)
//! and noisy triangle meshes of simple prismatic parts.

use std::f64::consts::PI;

use crate::geom::{Rng, V3};
use crate::mesh::{Mesh, Sample};

/// The ScanKit test scene, scaled to mm: a 400 x 300 mm table top at y = 700, a cylinder
/// (r 50, h 200) standing at (500, 700, 0) and a sphere (r 80) at (-500, 900, 100). Uniform
/// noise of +/- 0.8 mm on the surface distance, exact normals.
pub fn parametric_scene(seed: u64) -> Vec<Sample> {
    let mut rng = Rng::new(seed);
    let mut out = Vec::with_capacity(28_000);
    let s = |p: V3, n: V3| Sample { p, n, tri: u32::MAX };
    for _ in 0..12_000 {
        let noise = rng.range(-0.8, 0.8);
        out.push(s(V3::new(rng.range(-200.0, 200.0), 700.0 + noise, rng.range(-150.0, 150.0)), V3::Y));
    }
    for _ in 0..8_000 {
        let a = rng.range(0.0, 2.0 * PI);
        let h = rng.range(0.0, 200.0);
        let noise = rng.range(-0.8, 0.8);
        let d = V3::new(a.cos(), 0.0, a.sin());
        out.push(s(V3::new(500.0, 700.0, 0.0) + d * (50.0 + noise) + V3::new(0.0, h, 0.0), d));
    }
    for _ in 0..8_000 {
        let v = rng.unit_vector();
        let noise = rng.range(-0.8, 0.8);
        out.push(s(V3::new(-500.0, 900.0, 100.0) + v * (80.0 + noise), v));
    }
    out
}

/// Add Gaussian noise of standard deviation `sigma` (mm) to every vertex.
pub fn add_noise(mesh: &mut Mesh, sigma: f64, seed: u64) {
    let mut rng = Rng::new(seed);
    for p in &mut mesh.positions {
        *p += V3::new(rng.gauss(), rng.gauss(), rng.gauss()) * sigma;
    }
    mesh.normals = None;
}

/// A rectangular plate `w x d x h` (corner at the origin, +Z up) with a vertical through hole
/// of radius `r` centred at `(cx, cy)`. Structured mesh: `n` angular steps (the four corners
/// are always included), `rings` radial rings on the caps, `layers` on the walls.
#[allow(clippy::too_many_arguments)]
pub fn plate_with_hole(w: f64, d: f64, h: f64, cx: f64, cy: f64, r: f64, n: usize, rings: usize, layers: usize) -> Mesh {
    let mut angles: Vec<f64> = (0..n).map(|k| 2.0 * PI * k as f64 / n as f64).collect();
    for c in [(w, d), (0.0, d), (0.0, 0.0), (w, 0.0)] {
        let a = (c.1 - cy).atan2(c.0 - cx).rem_euclid(2.0 * PI);
        angles.push(a);
    }
    angles.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    angles.dedup_by(|a, b| (*a - *b).abs() < 1e-9);
    let m = angles.len();
    let outer: Vec<(f64, f64)> = angles
        .iter()
        .map(|&a| {
            let (dx, dy) = (a.cos(), a.sin());
            let mut t = f64::INFINITY;
            if dx > 1e-12 {
                t = t.min((w - cx) / dx);
            }
            if dx < -1e-12 {
                t = t.min(-cx / dx);
            }
            if dy > 1e-12 {
                t = t.min((d - cy) / dy);
            }
            if dy < -1e-12 {
                t = t.min(-cy / dy);
            }
            (cx + dx * t, cy + dy * t)
        })
        .collect();
    let inner: Vec<(f64, f64)> = angles.iter().map(|&a| (cx + r * a.cos(), cy + r * a.sin())).collect();
    let mut mesh = Mesh::default();
    // Cap grid: ring j from inner (0) to outer (rings), angle k.
    let cap = |mesh: &mut Mesh, z: f64, up: bool| {
        let base = mesh.positions.len() as u32;
        for j in 0..=rings {
            let t = j as f64 / rings as f64;
            for k in 0..m {
                let (ix, iy) = inner[k];
                let (ox, oy) = outer[k];
                mesh.positions.push(V3::new(ix + (ox - ix) * t, iy + (oy - iy) * t, z));
            }
        }
        for j in 0..rings {
            for k in 0..m {
                let k2 = (k + 1) % m;
                let a = base + (j * m + k) as u32;
                let b = base + (j * m + k2) as u32;
                let c = base + ((j + 1) * m + k2) as u32;
                let dd = base + ((j + 1) * m + k) as u32;
                // Counter clockwise angles, inner to outer: (a, b, c) faces +Z.
                if up {
                    mesh.triangles.push([a, dd, c]);
                    mesh.triangles.push([a, c, b]);
                } else {
                    mesh.triangles.push([a, c, dd]);
                    mesh.triangles.push([a, b, c]);
                }
            }
        }
    };
    cap(&mut mesh, h, true);
    cap(&mut mesh, 0.0, false);
    let wall = |mesh: &mut Mesh, ring: &[(f64, f64)], outward: bool, extra: usize| {
        // Subdivide each edge so long straight edges still get vertices.
        let mut loop_pts: Vec<(f64, f64)> = Vec::new();
        for k in 0..ring.len() {
            let (a, b) = (ring[k], ring[(k + 1) % ring.len()]);
            for s in 0..extra {
                let t = s as f64 / extra as f64;
                loop_pts.push((a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t));
            }
        }
        let l = loop_pts.len();
        let base = mesh.positions.len() as u32;
        for i in 0..=layers {
            let z = h * i as f64 / layers as f64;
            for &(x, y) in &loop_pts {
                mesh.positions.push(V3::new(x, y, z));
            }
        }
        for i in 0..layers {
            for k in 0..l {
                let k2 = (k + 1) % l;
                let a = base + (i * l + k) as u32;
                let b = base + (i * l + k2) as u32;
                let c = base + ((i + 1) * l + k2) as u32;
                let dd = base + ((i + 1) * l + k) as u32;
                if outward {
                    mesh.triangles.push([a, b, c]);
                    mesh.triangles.push([a, c, dd]);
                } else {
                    mesh.triangles.push([a, c, b]);
                    mesh.triangles.push([a, dd, c]);
                }
            }
        }
    };
    wall(&mut mesh, &outer, true, 3);
    wall(&mut mesh, &inner, false, 1);
    mesh
}

/// A vertical cylinder of radius `r` from `z0` to `z0 + h` at `(cx, cy)`, side and top cap.
pub fn boss(cx: f64, cy: f64, z0: f64, r: f64, h: f64, n: usize, layers: usize) -> Mesh {
    let mut mesh = Mesh::default();
    for i in 0..=layers {
        let z = z0 + h * i as f64 / layers as f64;
        for k in 0..n {
            let a = 2.0 * PI * k as f64 / n as f64;
            mesh.positions.push(V3::new(cx + r * a.cos(), cy + r * a.sin(), z));
        }
    }
    for i in 0..layers {
        for k in 0..n {
            let k2 = (k + 1) % n;
            let a = (i * n + k) as u32;
            let b = (i * n + k2) as u32;
            let c = ((i + 1) * n + k2) as u32;
            let d = ((i + 1) * n + k) as u32;
            mesh.triangles.push([a, b, c]);
            mesh.triangles.push([a, c, d]);
        }
    }
    // Top cap as rings to keep triangles small.
    let rings = 6;
    let top = z0 + h;
    let centre = mesh.positions.len() as u32;
    mesh.positions.push(V3::new(cx, cy, top));
    let first = mesh.positions.len() as u32;
    for j in 1..=rings {
        let rr = r * j as f64 / rings as f64;
        for k in 0..n {
            let a = 2.0 * PI * k as f64 / n as f64;
            mesh.positions.push(V3::new(cx + rr * a.cos(), cy + rr * a.sin(), top));
        }
    }
    let at = |j: usize, k: usize| first + ((j - 1) * n + k % n) as u32;
    for k in 0..n {
        mesh.triangles.push([centre, at(1, k), at(1, k + 1)]);
    }
    for j in 1..rings {
        for k in 0..n {
            let (a, b, c, d) = (at(j, k), at(j, k + 1), at(j + 1, k + 1), at(j + 1, k));
            mesh.triangles.push([a, d, c]);
            mesh.triangles.push([a, c, b]);
        }
    }
    mesh
}

/// UV sphere.
pub fn sphere(c: V3, r: f64, n: usize) -> Mesh {
    let mut mesh = Mesh::default();
    let rows = n / 2;
    for i in 0..=rows {
        let phi = PI * i as f64 / rows as f64;
        for k in 0..n {
            let th = 2.0 * PI * k as f64 / n as f64;
            mesh.positions.push(c + V3::new(phi.sin() * th.cos(), phi.sin() * th.sin(), phi.cos()) * r);
        }
    }
    for i in 0..rows {
        for k in 0..n {
            let k2 = (k + 1) % n;
            let a = (i * n + k) as u32;
            let b = (i * n + k2) as u32;
            let cc = ((i + 1) * n + k2) as u32;
            let d = ((i + 1) * n + k) as u32;
            mesh.triangles.push([a, d, cc]);
            mesh.triangles.push([a, cc, b]);
        }
    }
    mesh
}

/// The calibration-style part used by tests and the demo: a 80 x 50 x 10 mm plate with an
/// 8 mm radius hole at (25, 25) and a 10 mm radius, 15 mm tall boss at (60, 25).
pub fn stepped_part() -> Mesh {
    let mut m = plate_with_hole(80.0, 50.0, 10.0, 25.0, 25.0, 8.0, 160, 14, 8);
    m.append(&boss(60.0, 25.0, 10.0, 10.0, 15.0, 120, 12));
    m
}
