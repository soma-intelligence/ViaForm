//! Synthetic scans with a known truth, for the tests and the demo: the made part (design with
//! chosen faces moved), sampled with noise, posed on the measuring mat with three reference balls,
//! and read by a scanner whose scale is off.

use crate::geom::{Rigid, Rng, V3, add, scale};
use crate::mesh::Mesh;

#[derive(Debug, Clone)]
pub struct SynthSpec {
    pub seed: u64,
    /// Points sampled on the part.
    pub points: usize,
    /// Standard deviation of the noise along the surface normal, mm.
    pub noise_mm: f64,
    /// Faces moved along their outward normal: `(region, mm)`.
    pub offsets: Vec<(String, f64)>,
    /// Design to mat (where the part lies when scanned).
    pub pose: Rigid,
    /// The scanner reads lengths this many times too large.
    pub scan_scale: f64,
    /// Reference balls: diameter and centres on the mat, mm.
    pub sphere_diameter_mm: f64,
    pub sphere_centers: Vec<V3>,
    pub sphere_points: usize,
}

impl Default for SynthSpec {
    fn default() -> Self {
        SynthSpec {
            seed: 1,
            points: 40_000,
            noise_mm: 0.02,
            offsets: Vec::new(),
            pose: Rigid::IDENTITY,
            scan_scale: 1.0,
            sphere_diameter_mm: 12.7,
            sphere_centers: Vec::new(),
            sphere_points: 2500,
        }
    }
}

/// Three ball centres on an equilateral triangle of side `spacing` around `center`, resting on
/// the mat (Z = radius).
pub fn equilateral_spheres(center: V3, spacing: f64, diameter: f64) -> Vec<V3> {
    let r = spacing / 3f64.sqrt();
    (0..3)
        .map(|k| {
            let a = std::f64::consts::FRAC_PI_2 + std::f64::consts::TAU * k as f64 / 3.0;
            [center[0] + r * a.cos(), center[1] + r * a.sin(), diameter / 2.0]
        })
        .collect()
}

/// The made part: each named face moved by its offset along its mean outward normal (vertices
/// shared with other faces move too, so walls stretch as on a real part).
pub fn made_part(model: &Mesh, offsets: &[(String, f64)]) -> Mesh {
    let mut m = model.clone();
    for (region, mm) in offsets {
        let Some(tris) = model.regions.get(region) else {
            continue;
        };
        let mut n = [0.0; 3];
        for &t in tris {
            n = add(n, model.face_cross(t as usize));
        }
        let Some(n) = crate::geom::normalize(n) else {
            continue;
        };
        let mut moved = vec![false; model.vertices.len()];
        for &t in tris {
            for &v in &model.triangles[t as usize] {
                moved[v as usize] = true;
            }
        }
        for (i, p) in m.vertices.iter_mut().enumerate() {
            if moved[i] {
                *p = add(*p, scale(n, *mm));
            }
        }
    }
    m
}

/// A synthetic scan (point cloud in scanner units, roughly mm).
pub fn scan(model: &Mesh, spec: &SynthSpec) -> Vec<V3> {
    let made = made_part(model, &spec.offsets);
    let mut rng = Rng::new(spec.seed ^ 0xA5A5);
    let mut pts: Vec<V3> = made
        .sample(spec.points, spec.seed)
        .into_iter()
        .map(|(p, n, _)| spec.pose.apply(add(p, scale(n, spec.noise_mm * rng.normal()))))
        .collect();
    let r = spec.sphere_diameter_mm / 2.0;
    for c in &spec.sphere_centers {
        let mut k = 0;
        while k < spec.sphere_points {
            // Uniform on the sphere, keeping the part above the mat contact (z > -0.3 r).
            let z = rng.uniform() * 2.0 - 1.0;
            if z < -0.3 {
                continue;
            }
            let ph = rng.uniform() * std::f64::consts::TAU;
            let s = (1.0 - z * z).sqrt();
            let rr = r + spec.noise_mm * rng.normal();
            pts.push([c[0] + rr * s * ph.cos(), c[1] + rr * s * ph.sin(), c[2] + rr * z]);
            k += 1;
        }
    }
    pts.into_iter().map(|p| scale(p, spec.scan_scale)).collect()
}
