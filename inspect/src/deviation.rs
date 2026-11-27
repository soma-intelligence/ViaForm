//! Signed deviation map, sampled on the design mesh so maps of different parts and captures
//! compare vertex for vertex.
//!
//! Sign: positive where the made part has material outside the design surface (along the outward
//! normal), negative where it is inside (shrinkage, a hole printed small reads positive on the hole
//! wall because its normal points into the hole).

use serde::Serialize;

use crate::geom::{V3, add, dot, norm, scale, sub};
use crate::grid::{PointGrid, TriGrid};
use crate::mesh::Mesh;

#[derive(Debug, Clone)]
pub struct DevSpec {
    /// Farther than this, a vertex has no partner (not seen by the scan).
    pub max_distance_mm: f64,
    pub signed: bool,
    /// Local robust averaging radius (median), against scan noise. Zero: nearest partner only.
    pub patch_mm: f64,
    pub bin_mm: f64,
}

impl Default for DevSpec {
    fn default() -> Self {
        DevSpec {
            max_distance_mm: 1.0,
            signed: true,
            patch_mm: 1.0,
            bin_mm: 0.05,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Stats {
    /// Area-weighted over the covered vertices.
    pub mean_mm: f64,
    pub std_mm: f64,
    pub rms_mm: f64,
    pub p95_abs_mm: f64,
    pub min_mm: f64,
    pub max_mm: f64,
    /// Covered vertices over all vertices.
    pub coverage: f64,
    pub vertices: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct Histogram {
    pub bin_mm: f64,
    /// Lower edge of the first bin.
    pub start_mm: f64,
    pub counts: Vec<u32>,
}

/// The worst place, for the viewer to fly to.
#[derive(Debug, Clone, Serialize)]
pub struct Spot {
    pub vertex: usize,
    pub position: V3,
    pub deviation_mm: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct DevResult {
    /// One value per design vertex; `NaN` where the scan saw nothing (written `null`).
    #[serde(skip)]
    pub per_vertex: Vec<f64>,
    pub stats: Stats,
    pub histogram: Histogram,
    pub worst: Option<Spot>,
    pub signed: bool,
}

/// Per-vertex area (a third of each adjacent triangle).
pub fn vertex_areas(mesh: &Mesh) -> Vec<f64> {
    let mut a = vec![0.0; mesh.vertices.len()];
    for (t, tri) in mesh.triangles.iter().enumerate() {
        let w = 0.5 * norm(mesh.face_cross(t)) / 3.0;
        for &v in tri {
            a[v as usize] += w;
        }
    }
    a
}

fn median(v: &mut [f64]) -> f64 {
    v.sort_by(f64::total_cmp);
    let n = v.len();
    if n % 2 == 1 {
        v[n / 2]
    } else {
        0.5 * (v[n / 2 - 1] + v[n / 2])
    }
}

/// Deviation of a point cloud (design frame) from the design mesh.
///
/// Each scan point is measured against its own closest design face (signed along that face's
/// normal), then each design vertex takes the median of the points within `patch_mm` that face
/// the same way. Measuring along a vertex normal would bias every sharp edge (the normal there
/// is a diagonal between two faces).
pub fn from_cloud(model: &Mesh, points: &[V3], spec: &DevSpec) -> DevResult {
    let normals = model.vertex_normals();
    let maxd = spec.max_distance_mm.max(1e-6);
    let tris = TriGrid::new(model);
    // (signed distance, normal of the face it was measured against) per scan point.
    let measured: Vec<Option<(f64, V3)>> = points
        .iter()
        .map(|&q| {
            let h = tris.closest(q, maxd)?;
            let n = tris.normal(h.triangle);
            let d = sub(q, h.point);
            let along = dot(d, n);
            let s = if h.feature == crate::grid::Feature::Face {
                along
            } else if along < 0.0 {
                -h.distance
            } else {
                h.distance
            };
            Some((s, n))
        })
        .collect();
    let kept: Vec<usize> = (0..points.len()).filter(|&i| measured[i].is_some()).collect();
    let kept_pts: Vec<V3> = kept.iter().map(|&i| points[i]).collect();
    let r = spec.patch_mm.max(0.0);
    let grid = PointGrid::new(&kept_pts, r.max(maxd).max(0.2));
    let per_vertex: Vec<f64> = model
        .vertices
        .iter()
        .zip(&normals)
        .map(|(&v, &n)| {
            let same_side = |k: u32| -> Option<f64> {
                let (s, fnrm) = measured[kept[k as usize]]?;
                (dot(fnrm, n) > 0.0).then_some(s)
            };
            let mut near: Vec<f64> = if r > 0.0 {
                grid.within(v, r).into_iter().filter_map(same_side).collect()
            } else {
                Vec::new()
            };
            if near.is_empty()
                && let Some(s) = grid.nearest(v, maxd).and_then(|(k, _)| same_side(k))
            {
                near.push(s);
            }
            if near.is_empty() { f64::NAN } else { median(&mut near) }
        })
        .collect();
    finish(model, per_vertex, spec)
}

/// Deviation of a scan mesh (design frame) from the design mesh: its vertices and face centres
/// are measured as a cloud.
pub fn from_mesh(model: &Mesh, scan: &Mesh, spec: &DevSpec) -> DevResult {
    let mut pts = scan.vertices.clone();
    for t in 0..scan.triangles.len() {
        let [a, b, c] = scan.tri(t);
        pts.push(scale(add(a, add(b, c)), 1.0 / 3.0));
    }
    from_cloud(model, &pts, spec)
}

fn finish(model: &Mesh, mut per_vertex: Vec<f64>, spec: &DevSpec) -> DevResult {
    if !spec.signed {
        for d in per_vertex.iter_mut() {
            *d = d.abs();
        }
    }
    let areas = vertex_areas(model);
    let covered: Vec<(f64, f64)> = per_vertex
        .iter()
        .zip(&areas)
        .filter(|(d, _)| !d.is_nan())
        .map(|(d, a)| (*d, a.max(1e-12)))
        .collect();
    let wsum: f64 = covered.iter().map(|c| c.1).sum();
    let (mean, std, rms) = if covered.is_empty() {
        (f64::NAN, f64::NAN, f64::NAN)
    } else {
        let mean = covered.iter().map(|(d, w)| d * w).sum::<f64>() / wsum;
        let var = covered.iter().map(|(d, w)| w * (d - mean).powi(2)).sum::<f64>() / wsum;
        let ms = covered.iter().map(|(d, w)| w * d * d).sum::<f64>() / wsum;
        (mean, var.sqrt(), ms.sqrt())
    };
    let p95 = {
        let mut abs: Vec<(f64, f64)> = covered.iter().map(|(d, w)| (d.abs(), *w)).collect();
        abs.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut acc = 0.0;
        let mut out = f64::NAN;
        for (d, w) in &abs {
            acc += w;
            out = *d;
            if acc >= 0.95 * wsum {
                break;
            }
        }
        out
    };
    let min = covered.iter().map(|c| c.0).fold(f64::INFINITY, f64::min);
    let max = covered.iter().map(|c| c.0).fold(f64::NEG_INFINITY, f64::max);
    let bin = spec.bin_mm.max(1e-6);
    let histogram = if covered.is_empty() {
        Histogram {
            bin_mm: bin,
            start_mm: 0.0,
            counts: Vec::new(),
        }
    } else {
        let start = (min / bin).floor() * bin;
        let nb = (((max - start) / bin).floor() as usize + 1).min(10_000);
        let mut counts = vec![0u32; nb];
        for (d, _) in &covered {
            let k = (((d - start) / bin).floor() as usize).min(nb - 1);
            counts[k] += 1;
        }
        Histogram {
            bin_mm: bin,
            start_mm: start,
            counts,
        }
    };
    let worst = per_vertex
        .iter()
        .enumerate()
        .filter(|(_, d)| !d.is_nan())
        .max_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))
        .map(|(i, d)| Spot {
            vertex: i,
            position: model.vertices[i],
            deviation_mm: *d,
        });
    let stats = Stats {
        mean_mm: mean,
        std_mm: std,
        rms_mm: rms,
        p95_abs_mm: p95,
        min_mm: if covered.is_empty() { f64::NAN } else { min },
        max_mm: if covered.is_empty() { f64::NAN } else { max },
        coverage: covered.len() as f64 / model.vertices.len().max(1) as f64,
        vertices: model.vertices.len(),
    };
    DevResult {
        per_vertex,
        stats,
        histogram,
        worst,
        signed: spec.signed,
    }
}

/// Per-vertex map as little-endian `f32` (NaN where unseen), the blob a record points at.
pub fn map_bytes(per_vertex: &[f64]) -> Vec<u8> {
    per_vertex
        .iter()
        .flat_map(|d| (*d as f32).to_le_bytes())
        .collect()
}

/// Statistics over a subset of vertices (a face region), area-weighted.
pub fn region_mean(model: &Mesh, per_vertex: &[f64], vertices: &[usize]) -> Option<(f64, f64)> {
    let areas = vertex_areas(model);
    let vals: Vec<(f64, f64)> = vertices
        .iter()
        .filter(|&&v| !per_vertex[v].is_nan())
        .map(|&v| (per_vertex[v], areas[v].max(1e-12)))
        .collect();
    if vals.is_empty() {
        return None;
    }
    let w: f64 = vals.iter().map(|x| x.1).sum();
    let mean = vals.iter().map(|(d, a)| d * a).sum::<f64>() / w;
    let var = vals.iter().map(|(d, a)| a * (d - mean).powi(2)).sum::<f64>() / w;
    Some((mean, var.sqrt()))
}

/// Shift each vertex along its normal by `offset(vertex index)` (builds as-made test meshes).
pub fn offset_along_normals(mesh: &Mesh, offset: impl Fn(usize) -> f64) -> Mesh {
    let n = mesh.vertex_normals();
    let mut m = mesh.clone();
    for (i, p) in m.vertices.iter_mut().enumerate() {
        *p = add(*p, scale(n[i], offset(i)));
    }
    m
}
