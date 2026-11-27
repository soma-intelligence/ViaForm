//! 1D bar: two-node elements along x, one integration point each, uniaxial J2 plasticity, and
//! an optional rigid wall (penalty contact). mm, N, MPa.

use serde::{Deserialize, Serialize};

use super::material::{J2Material, PointState, uniaxial};
use super::solver::{Assembly, Structure};
use crate::linalg::Mat;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BarElement {
    pub nodes: [usize; 2],
    /// Cross-section area, mm².
    pub area: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BarSupport {
    pub node: usize,
    /// Prescribed displacement at λ = 1, mm.
    #[serde(default)]
    pub value: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BarLoad {
    pub node: usize,
    /// Force at λ = 1, N.
    pub force: f64,
}

/// A rigid wall at `x`; `normal` (+1 or -1) points from the wall into the allowed side.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Wall {
    pub x: f64,
    pub normal: f64,
    /// Penalty stiffness, N/mm.
    pub penalty: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BarModel {
    pub nodes: Vec<f64>,
    pub elements: Vec<BarElement>,
    pub material: J2Material,
    #[serde(default)]
    pub supports: Vec<BarSupport>,
    #[serde(default)]
    pub loads: Vec<BarLoad>,
    #[serde(default)]
    pub wall: Option<Wall>,
}

impl BarModel {
    pub fn check(&self) -> Result<(), String> {
        self.material.check()?;
        let n = self.nodes.len();
        for (i, e) in self.elements.iter().enumerate() {
            if e.nodes.iter().any(|&k| k >= n) || e.nodes[0] == e.nodes[1] {
                return Err(format!("bar element {i}: bad nodes {:?}", e.nodes));
            }
            if (self.nodes[e.nodes[1]] - self.nodes[e.nodes[0]]).abs() <= 0.0 || e.area <= 0.0 {
                return Err(format!("bar element {i}: zero length or area"));
            }
        }
        if let Some(s) = self.supports.iter().find(|s| s.node >= n) {
            return Err(format!("support on missing node {}", s.node));
        }
        if let Some(l) = self.loads.iter().find(|l| l.node >= n) {
            return Err(format!("load on missing node {}", l.node));
        }
        if let Some(w) = &self.wall
            && (w.normal.abs() != 1.0 || w.penalty <= 0.0)
        {
            return Err("wall: normal must be +1 or -1 and penalty > 0".into());
        }
        Ok(())
    }

    /// Strain and stress per element at displacement `u` with `states`.
    pub fn element_fields(&self, u: &[f64], states: &[PointState]) -> Vec<(f64, f64)> {
        self.elements
            .iter()
            .zip(states)
            .map(|(e, st)| {
                let [a, b] = e.nodes;
                let eps = (u[b] - u[a]) / (self.nodes[b] - self.nodes[a]);
                (eps, uniaxial(&self.material, eps, st).0)
            })
            .collect()
    }
}

impl Structure for BarModel {
    fn ndof(&self) -> usize {
        self.nodes.len()
    }

    fn fixed(&self) -> Vec<(usize, f64)> {
        self.supports.iter().map(|s| (s.node, s.value)).collect()
    }

    fn external(&self) -> Vec<f64> {
        let mut f = vec![0.0; self.nodes.len()];
        for l in &self.loads {
            f[l.node] += l.force;
        }
        f
    }

    fn initial_states(&self) -> Vec<PointState> {
        vec![PointState::default(); self.elements.len()]
    }

    fn assemble(&self, u: &[f64], states: &[PointState]) -> Result<Assembly, String> {
        let n = self.nodes.len();
        let mut k = Mat::zeros(n, n);
        let mut f = vec![0.0; n];
        let mut out = Vec::with_capacity(states.len());
        for (e, st) in self.elements.iter().zip(states) {
            let [a, b] = e.nodes;
            let l = self.nodes[b] - self.nodes[a];
            let eps = (u[b] - u[a]) / l;
            let (sig, et, ns) = uniaxial(&self.material, eps, st);
            out.push(ns);
            let kk = et * e.area / l.abs();
            let fa = sig * e.area * l.signum();
            f[a] -= fa;
            f[b] += fa;
            k.add(a, a, kk);
            k.add(b, b, kk);
            k.add(a, b, -kk);
            k.add(b, a, -kk);
        }
        let (mut active, mut total) = (0, 0.0);
        if let Some(w) = &self.wall {
            for i in 0..n {
                let g = w.normal * (self.nodes[i] + u[i] - w.x);
                if g <= 0.0 {
                    active += 1;
                    total += -w.penalty * g;
                    f[i] += w.penalty * g * w.normal;
                    k.add(i, i, w.penalty);
                }
            }
        }
        Ok(Assembly { k, f_int: f, states: out, contact_active: active, contact_force: total })
    }
}

#[cfg(test)]
mod tests {
    use super::super::solver::{NewtonOptions, solve_nonlinear};
    use super::*;

    fn bar(n: usize) -> BarModel {
        BarModel {
            nodes: (0..=n).map(|i| 100.0 * i as f64 / n as f64).collect(),
            elements: (0..n).map(|i| BarElement { nodes: [i, i + 1], area: 10.0 }).collect(),
            material: J2Material::bilinear(200_000.0, 0.3, 250.0, 2_000.0),
            supports: vec![BarSupport { node: 0, value: 0.0 }],
            loads: vec![],
            wall: None,
        }
    }

    #[test]
    fn load_control_past_yield() {
        // 3500 N on 10 mm²: 350 MPa, eps = 250/E + 100/Et.
        let mut m = bar(4);
        m.loads.push(BarLoad { node: 4, force: 3500.0 });
        let s = solve_nonlinear(&m, &NewtonOptions { steps: 7, ..Default::default() }).unwrap();
        assert!(s.converged, "{}", s.message);
        let tip = s.steps.last().unwrap().u[4];
        let eps = 250.0 / 200_000.0 + 100.0 / 2_000.0;
        assert!((tip - 100.0 * eps).abs() < 1e-8, "{tip}");
    }

    #[test]
    fn wall_takes_the_load_after_the_gap() {
        // Tip 0.05 mm from a wall, pushed with 5000 N (elastic bar stiffness 20000 N/mm).
        let mut m = bar(2);
        m.material = J2Material { e: 200_000.0, nu: 0.3, sy: 1.0e6, h: 0.0 };
        m.loads.push(BarLoad { node: 2, force: 5000.0 });
        m.wall = Some(Wall { x: 100.05, normal: -1.0, penalty: 1.0e9 });
        let s = solve_nonlinear(&m, &NewtonOptions::default()).unwrap();
        let last = s.steps.last().unwrap();
        // The bar carries k * gap = 1000 N, the wall the remaining 4000 N.
        assert!((last.contact_force - 4000.0).abs() < 1.0, "{}", last.contact_force);
        assert!((last.u[2] - 0.05).abs() < 1e-5);
    }
}
