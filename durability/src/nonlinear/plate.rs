//! Plane stress plate: isoparametric 4-node (Q4, 2x2 Gauss) and 8-node serendipity (Q8,
//! 3x3 Gauss) quadrilaterals, J2 plasticity at each Gauss point, optional rigid plane contact
//! (penalty on nodes). Small strains. mm, N, MPa.
//!
//! Q4 locks in bending (shear locking); use Q8 for beams and anything bent.

use serde::{Deserialize, Serialize};

use super::material::{J2Material, PointState, plane_stress};
use super::solver::{Assembly, Structure};
use crate::linalg::Mat;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ElementKind {
    Q4,
    Q8,
}

impl ElementKind {
    pub fn nodes(self) -> usize {
        match self {
            ElementKind::Q4 => 4,
            ElementKind::Q8 => 8,
        }
    }

    /// Gauss points `(ξ, η, weight)`.
    pub fn gauss(self) -> Vec<(f64, f64, f64)> {
        let (pts, w): (Vec<f64>, Vec<f64>) = match self {
            ElementKind::Q4 => {
                let a = 1.0 / 3f64.sqrt();
                (vec![-a, a], vec![1.0, 1.0])
            }
            ElementKind::Q8 => {
                let a = (0.6f64).sqrt();
                (vec![-a, 0.0, a], vec![5.0 / 9.0, 8.0 / 9.0, 5.0 / 9.0])
            }
        };
        let mut g = Vec::new();
        for (j, &eta) in pts.iter().enumerate() {
            for (i, &xi) in pts.iter().enumerate() {
                g.push((xi, eta, w[i] * w[j]));
            }
        }
        g
    }

    /// Shape functions and their derivatives `(N, dN/dξ, dN/dη)`. Corner nodes counter
    /// clockwise from (-1,-1), then (Q8) mid-side nodes 4 (bottom), 5 (right), 6 (top), 7 (left).
    pub fn shape(self, xi: f64, eta: f64) -> (Vec<f64>, Vec<f64>, Vec<f64>) {
        const C: [(f64, f64); 4] = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)];
        match self {
            ElementKind::Q4 => {
                let mut n = vec![0.0; 4];
                let mut dx = vec![0.0; 4];
                let mut de = vec![0.0; 4];
                for (k, &(a, b)) in C.iter().enumerate() {
                    n[k] = 0.25 * (1.0 + a * xi) * (1.0 + b * eta);
                    dx[k] = 0.25 * a * (1.0 + b * eta);
                    de[k] = 0.25 * b * (1.0 + a * xi);
                }
                (n, dx, de)
            }
            ElementKind::Q8 => {
                let mut n = vec![0.0; 8];
                let mut dx = vec![0.0; 8];
                let mut de = vec![0.0; 8];
                for (k, &(a, b)) in C.iter().enumerate() {
                    n[k] = 0.25 * (1.0 + a * xi) * (1.0 + b * eta) * (a * xi + b * eta - 1.0);
                    dx[k] = 0.25 * a * (1.0 + b * eta) * (2.0 * a * xi + b * eta);
                    de[k] = 0.25 * b * (1.0 + a * xi) * (a * xi + 2.0 * b * eta);
                }
                // Mid-sides on η = ±1 (nodes 4, 6) and ξ = ±1 (nodes 5, 7).
                for (k, b) in [(4usize, -1.0f64), (6, 1.0)] {
                    n[k] = 0.5 * (1.0 - xi * xi) * (1.0 + b * eta);
                    dx[k] = -xi * (1.0 + b * eta);
                    de[k] = 0.5 * b * (1.0 - xi * xi);
                }
                for (k, a) in [(5usize, 1.0f64), (7, -1.0)] {
                    n[k] = 0.5 * (1.0 + a * xi) * (1.0 - eta * eta);
                    dx[k] = 0.5 * a * (1.0 - eta * eta);
                    de[k] = -eta * (1.0 + a * xi);
                }
                (n, dx, de)
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Dof {
    X,
    Y,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlateSupport {
    pub node: usize,
    pub dof: Dof,
    #[serde(default)]
    pub value: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlateLoad {
    pub node: usize,
    /// Force at λ = 1, N.
    pub force: [f64; 2],
}

/// A rigid plane (a line in 2D) through `point`; `normal` points into the allowed side.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RigidPlane {
    pub point: [f64; 2],
    pub normal: [f64; 2],
    /// Penalty stiffness per node, N/mm.
    pub penalty: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlateModel {
    pub kind: ElementKind,
    pub nodes: Vec<[f64; 2]>,
    pub elements: Vec<Vec<usize>>,
    /// Thickness, mm.
    pub thickness: f64,
    pub material: J2Material,
    #[serde(default)]
    pub supports: Vec<PlateSupport>,
    #[serde(default)]
    pub loads: Vec<PlateLoad>,
    #[serde(default)]
    pub contact: Option<RigidPlane>,
}

/// Stress at one Gauss point.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GaussStress {
    pub element: usize,
    pub at: [f64; 2],
    /// `[σxx, σyy, τxy]`, MPa.
    pub stress: [f64; 3],
    pub von_mises: f64,
    /// Equivalent plastic strain.
    pub alpha: f64,
}

impl PlateModel {
    /// A structured `lx` by `ly` rectangle from `origin`, `nx` by `ny` elements.
    #[allow(clippy::too_many_arguments)]
    pub fn rectangle(kind: ElementKind, origin: [f64; 2], lx: f64, ly: f64, nx: usize, ny: usize, thickness: f64, material: J2Material) -> PlateModel {
        let mut nodes = Vec::new();
        let mut elements = Vec::new();
        match kind {
            ElementKind::Q4 => {
                let id = |i: usize, j: usize| j * (nx + 1) + i;
                for j in 0..=ny {
                    for i in 0..=nx {
                        nodes.push([origin[0] + lx * i as f64 / nx as f64, origin[1] + ly * j as f64 / ny as f64]);
                    }
                }
                for j in 0..ny {
                    for i in 0..nx {
                        elements.push(vec![id(i, j), id(i + 1, j), id(i + 1, j + 1), id(i, j + 1)]);
                    }
                }
            }
            ElementKind::Q8 => {
                // Grid of (2nx+1) x (2ny+1) points, element centres skipped.
                let mut map = vec![usize::MAX; (2 * nx + 1) * (2 * ny + 1)];
                for j in 0..=2 * ny {
                    for i in 0..=2 * nx {
                        if i % 2 == 1 && j % 2 == 1 {
                            continue;
                        }
                        map[j * (2 * nx + 1) + i] = nodes.len();
                        nodes.push([origin[0] + lx * i as f64 / (2 * nx) as f64, origin[1] + ly * j as f64 / (2 * ny) as f64]);
                    }
                }
                let id = |i: usize, j: usize| map[j * (2 * nx + 1) + i];
                for j in 0..ny {
                    for i in 0..nx {
                        let (x, y) = (2 * i, 2 * j);
                        elements.push(vec![id(x, y), id(x + 2, y), id(x + 2, y + 2), id(x, y + 2), id(x + 1, y), id(x + 2, y + 1), id(x + 1, y + 2), id(x, y + 1)]);
                    }
                }
            }
        }
        PlateModel { kind, nodes, elements, thickness, material, supports: vec![], loads: vec![], contact: None }
    }

    /// Nodes with `|coord[axis] - value| <= tol`.
    pub fn nodes_at(&self, axis: usize, value: f64, tol: f64) -> Vec<usize> {
        (0..self.nodes.len()).filter(|&i| (self.nodes[i][axis] - value).abs() <= tol).collect()
    }

    pub fn check(&self) -> Result<(), String> {
        self.material.check()?;
        if self.thickness <= 0.0 {
            return Err("plate thickness must be > 0".into());
        }
        let nn = self.nodes.len();
        for (i, e) in self.elements.iter().enumerate() {
            if e.len() != self.kind.nodes() || e.iter().any(|&k| k >= nn) {
                return Err(format!("plate element {i}: needs {} valid nodes", self.kind.nodes()));
            }
        }
        if let Some(s) = self.supports.iter().find(|s| s.node >= nn) {
            return Err(format!("support on missing node {}", s.node));
        }
        if let Some(l) = self.loads.iter().find(|l| l.node >= nn) {
            return Err(format!("load on missing node {}", l.node));
        }
        if let Some(c) = &self.contact
            && (c.penalty <= 0.0 || (c.normal[0].hypot(c.normal[1]) - 1.0).abs() > 1e-6)
        {
            return Err("contact: normal must be a unit vector and penalty > 0".into());
        }
        Ok(())
    }

    fn ngauss(&self) -> usize {
        self.kind.gauss().len()
    }

    /// `(B 3x2n, det J, position)` at a Gauss point.
    fn bmatrix(&self, e: &[usize], xi: f64, eta: f64) -> Result<GaussGeometry, String> {
        let (n, dxi, deta) = self.kind.shape(xi, eta);
        let (mut j11, mut j12, mut j21, mut j22) = (0.0, 0.0, 0.0, 0.0);
        let mut at = [0.0; 2];
        for (k, &node) in e.iter().enumerate() {
            let [x, y] = self.nodes[node];
            j11 += dxi[k] * x;
            j12 += dxi[k] * y;
            j21 += deta[k] * x;
            j22 += deta[k] * y;
            at[0] += n[k] * x;
            at[1] += n[k] * y;
        }
        let det = j11 * j22 - j12 * j21;
        if det <= 0.0 {
            return Err("plate element with zero or negative Jacobian (check node order)".into());
        }
        // Columns of B per dof: rows εxx, εyy, γxy.
        let mut b = vec![[0.0; 3]; 2 * e.len()];
        for k in 0..e.len() {
            let dx = (j22 * dxi[k] - j12 * deta[k]) / det;
            let dy = (-j21 * dxi[k] + j11 * deta[k]) / det;
            b[2 * k] = [dx, 0.0, dy];
            b[2 * k + 1] = [0.0, dy, dx];
        }
        Ok((b, det, at))
    }

    /// Stresses at the Gauss points for displacement `u` and states.
    pub fn gauss_stresses(&self, u: &[f64], states: &[PointState]) -> Result<Vec<GaussStress>, String> {
        let gp = self.kind.gauss();
        let mut out = Vec::new();
        for (ei, e) in self.elements.iter().enumerate() {
            for (g, &(xi, eta, _)) in gp.iter().enumerate() {
                let (b, _, at) = self.bmatrix(e, xi, eta)?;
                let eps = strain(&b, e, u);
                let st = &states[ei * gp.len() + g];
                let (s, _, _) = plane_stress(&self.material, &eps, st)?;
                let vm = (s[0] * s[0] - s[0] * s[1] + s[1] * s[1] + 3.0 * s[2] * s[2]).sqrt();
                out.push(GaussStress { element: ei, at, stress: s, von_mises: vm, alpha: st.alpha });
            }
        }
        Ok(out)
    }
}

/// Strain-displacement columns, Jacobian determinant and position at a Gauss point.
type GaussGeometry = (Vec<[f64; 3]>, f64, [f64; 2]);

fn strain(b: &[[f64; 3]], e: &[usize], u: &[f64]) -> [f64; 3] {
    let mut eps = [0.0; 3];
    for (k, &node) in e.iter().enumerate() {
        for d in 0..2 {
            let ui = u[2 * node + d];
            for r in 0..3 {
                eps[r] += b[2 * k + d][r] * ui;
            }
        }
    }
    eps
}

impl Structure for PlateModel {
    fn ndof(&self) -> usize {
        2 * self.nodes.len()
    }

    fn fixed(&self) -> Vec<(usize, f64)> {
        self.supports.iter().map(|s| (2 * s.node + if s.dof == Dof::X { 0 } else { 1 }, s.value)).collect()
    }

    fn external(&self) -> Vec<f64> {
        let mut f = vec![0.0; self.ndof()];
        for l in &self.loads {
            f[2 * l.node] += l.force[0];
            f[2 * l.node + 1] += l.force[1];
        }
        f
    }

    fn initial_states(&self) -> Vec<PointState> {
        vec![PointState::default(); self.elements.len() * self.ngauss()]
    }

    fn assemble(&self, u: &[f64], states: &[PointState]) -> Result<Assembly, String> {
        let n = self.ndof();
        let mut k = Mat::zeros(n, n);
        let mut f = vec![0.0; n];
        let gp = self.kind.gauss();
        let mut out = Vec::with_capacity(states.len());
        for (ei, e) in self.elements.iter().enumerate() {
            let dofs: Vec<usize> = e.iter().flat_map(|&nd| [2 * nd, 2 * nd + 1]).collect();
            let m = dofs.len();
            let mut ke = vec![0.0; m * m];
            let mut fe = vec![0.0; m];
            for (g, &(xi, eta, w)) in gp.iter().enumerate() {
                let (b, det, _) = self.bmatrix(e, xi, eta)?;
                let eps = strain(&b, e, u);
                let (s, c, ns) = plane_stress(&self.material, &eps, &states[ei * gp.len() + g])?;
                out.push(ns);
                let dv = w * det * self.thickness;
                for i in 0..m {
                    fe[i] += dv * (b[i][0] * s[0] + b[i][1] * s[1] + b[i][2] * s[2]);
                    let cb: [f64; 3] = std::array::from_fn(|r| (0..3).map(|q| c[r][q] * b[i][q]).sum());
                    for j in 0..m {
                        ke[j * m + i] += dv * (b[j][0] * cb[0] + b[j][1] * cb[1] + b[j][2] * cb[2]);
                    }
                }
            }
            for i in 0..m {
                f[dofs[i]] += fe[i];
                for j in 0..m {
                    k.add(dofs[i], dofs[j], ke[i * m + j]);
                }
            }
        }
        let (mut active, mut total) = (0, 0.0);
        if let Some(c) = &self.contact {
            let nv = c.normal;
            for i in 0..self.nodes.len() {
                let p = [self.nodes[i][0] + u[2 * i], self.nodes[i][1] + u[2 * i + 1]];
                let g = (p[0] - c.point[0]) * nv[0] + (p[1] - c.point[1]) * nv[1];
                if g <= 0.0 {
                    active += 1;
                    total += -c.penalty * g;
                    for a in 0..2 {
                        f[2 * i + a] += c.penalty * g * nv[a];
                        for bb in 0..2 {
                            k.add(2 * i + a, 2 * i + bb, c.penalty * nv[a] * nv[bb]);
                        }
                    }
                }
            }
        }
        Ok(Assembly { k, f_int: f, states: out, contact_active: active, contact_force: total })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shape_functions_partition_unity() {
        for kind in [ElementKind::Q4, ElementKind::Q8] {
            for &(xi, eta) in &[(0.3, -0.7), (0.0, 0.0), (-1.0, 1.0)] {
                let (n, dx, de) = kind.shape(xi, eta);
                assert!((n.iter().sum::<f64>() - 1.0).abs() < 1e-12);
                assert!(dx.iter().sum::<f64>().abs() < 1e-12);
                assert!(de.iter().sum::<f64>().abs() < 1e-12);
            }
        }
    }
}
