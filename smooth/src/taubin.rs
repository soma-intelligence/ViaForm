//! Level 1: Taubin smoothing (a shrinking Laplacian step `lambda`, then an inflating one `mu`,
//! per pass), which takes the voxel steps off without the shrink of plain Laplacian smoothing.
//!
//! Sharp edges: edges whose faces meet at more than `feature_angle_deg`, and any edge the
//! caller names, form creases. A vertex on exactly two crease edges slides along its crease
//! only; a vertex on one or on three and more (a corner, a crease end) stays put. Frozen
//! vertices never move. With `preserve_volume`, a last even offset of the free vertices along
//! their normals puts the enclosed volume back on the raw mesh's.

use serde::{Deserialize, Serialize};
use viaform_learn::Smoothing;

use crate::SmoothError;
use crate::mesh::{Mesh, correct_volume, cross, dot, norm, sorted, sub};

/// Parameters of level 1. `passes`, `lambda` and `mu` are the fields of
/// `viaform_learn::Smoothing::Taubin`, under the same names and meaning.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TaubinParams {
    /// Shrink-then-inflate passes.
    pub passes: usize,
    /// Shrink factor, 0..1.
    pub lambda: f64,
    /// Inflate factor, negative, a little larger in size than `lambda`.
    pub mu: f64,
    /// Dihedral angle over which an edge is a crease, degrees; `None` finds no crease (voxel
    /// steps meet at 90°, so a crease angle under that would keep every step).
    pub feature_angle_deg: Option<f64>,
    /// Offset the free vertices at the end so the volume is the raw mesh's.
    pub preserve_volume: bool,
}

impl Default for TaubinParams {
    /// Twelve passes at 0.5 and -0.53, the generative engine's own Taubin constants.
    fn default() -> Self {
        Self { passes: 12, lambda: 0.5, mu: -0.53, feature_angle_deg: None, preserve_volume: true }
    }
}

impl TaubinParams {
    pub fn validate(&self) -> Result<(), SmoothError> {
        if !(self.lambda.is_finite() && self.lambda > 0.0 && self.lambda < 1.0) {
            return Err(SmoothError::Input("lambda must lie strictly between 0 and 1".into()));
        }
        if !(self.mu.is_finite() && self.mu < 0.0 && self.mu > -1.0) {
            return Err(SmoothError::Input("mu must lie strictly between -1 and 0".into()));
        }
        if self.passes > 10_000 {
            return Err(SmoothError::Input("passes must be at most 10000".into()));
        }
        if let Some(a) = self.feature_angle_deg
            && !(a.is_finite() && a > 0.0 && a < 180.0)
        {
            return Err(SmoothError::Input("feature_angle_deg must lie strictly between 0 and 180".into()));
        }
        Ok(())
    }

    /// The smoothing as the learning store records it.
    pub fn to_learn(&self) -> Smoothing {
        Smoothing::Taubin { passes: self.passes, lambda: self.lambda, mu: self.mu }
    }
}

/// What [`taubin`] held back.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaubinReport {
    /// Vertices that slid along a crease only.
    pub crease_vertices: usize,
    /// Crease ends and corners, kept in place.
    pub corner_vertices: usize,
    pub frozen_vertices: usize,
}

/// Smooths `mesh` in place. `frozen[i]` keeps vertex `i` where it is (shorter or empty masks
/// freeze nothing past their end); `sharp` names crease edges on top of the angle rule.
pub fn taubin(mesh: &mut Mesh, p: &TaubinParams, frozen: &[bool], sharp: &[[u32; 2]]) -> TaubinReport {
    let n = mesh.positions.len();
    let is_frozen = |i: usize| frozen.get(i).copied().unwrap_or(false);
    let target = mesh.volume();
    let creases = crease_edges(mesh, p.feature_angle_deg, sharp);
    let mut neighbours: Vec<Vec<u32>> = vec![Vec::new(); n];
    for e in mesh.edges() {
        neighbours[e[0] as usize].push(e[1]);
        neighbours[e[1] as usize].push(e[0]);
    }
    let mut crease_nb: Vec<Vec<u32>> = vec![Vec::new(); n];
    for e in &creases {
        crease_nb[e[0] as usize].push(e[1]);
        crease_nb[e[1] as usize].push(e[0]);
    }
    let mut report = TaubinReport::default();
    // Who each vertex averages over; empty = fixed.
    let mut over: Vec<&[u32]> = Vec::with_capacity(n);
    for i in 0..n {
        if is_frozen(i) {
            report.frozen_vertices += 1;
            over.push(&[]);
        } else {
            match crease_nb[i].len() {
                0 => over.push(&neighbours[i]),
                2 => {
                    report.crease_vertices += 1;
                    over.push(&crease_nb[i]);
                }
                _ => {
                    report.corner_vertices += 1;
                    over.push(&[]);
                }
            }
        }
    }
    let mut delta = vec![[0.0; 3]; n];
    for _ in 0..p.passes {
        for f in [p.lambda, p.mu] {
            for i in 0..n {
                let nb = over[i];
                if nb.is_empty() {
                    delta[i] = [0.0; 3];
                    continue;
                }
                let mut c = [0.0; 3];
                for &j in nb {
                    let q = mesh.positions[j as usize];
                    for a in 0..3 {
                        c[a] += q[a];
                    }
                }
                let pi = mesh.positions[i];
                delta[i] = std::array::from_fn(|a| f * (c[a] / nb.len() as f64 - pi[a]));
            }
            for (pos, d) in mesh.positions.iter_mut().zip(&delta) {
                for a in 0..3 {
                    pos[a] += d[a];
                }
            }
        }
    }
    if p.preserve_volume && p.passes > 0 {
        let movable: Vec<bool> = (0..n).map(|i| !over[i].is_empty() && crease_nb[i].is_empty()).collect();
        let edge = mean_edge(mesh);
        correct_volume(mesh, target, &movable, 0.5 * edge);
    }
    report
}

/// Crease edges: named ones, and those whose two faces turn by more than `angle` degrees.
fn crease_edges(mesh: &Mesh, angle: Option<f64>, sharp: &[[u32; 2]]) -> Vec<[u32; 2]> {
    let mut out: Vec<[u32; 2]> = sharp.iter().map(|e| sorted(e[0], e[1])).filter(|e| e[0] != e[1] && (e[1] as usize) < mesh.positions.len()).collect();
    if let Some(angle) = angle {
        let cos_max = angle.to_radians().cos();
        let normals: Vec<[f64; 3]> = (0..mesh.triangles.len())
            .map(|t| {
                let [a, b, c] = mesh.tri(t);
                let f = cross(sub(b, a), sub(c, a));
                let l = norm(f);
                if l > 0.0 { f.map(|x| x / l) } else { f }
            })
            .collect();
        let mut faces: std::collections::HashMap<[u32; 2], Vec<usize>> = std::collections::HashMap::new();
        for (ti, t) in mesh.triangles.iter().enumerate() {
            for k in 0..3 {
                faces.entry(sorted(t[k], t[(k + 1) % 3])).or_default().push(ti);
            }
        }
        for (e, f) in faces {
            if f.len() == 2 && dot(normals[f[0]], normals[f[1]]) < cos_max {
                out.push(e);
            }
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

pub(crate) fn mean_edge(mesh: &Mesh) -> f64 {
    let e = mesh.edges();
    if e.is_empty() {
        return 0.0;
    }
    e.iter().map(|e| norm(sub(mesh.positions[e[0] as usize], mesh.positions[e[1] as usize]))).sum::<f64>() / e.len() as f64
}
