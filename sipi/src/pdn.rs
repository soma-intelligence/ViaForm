//! Power integrity: lumped PDN impedance over frequency (regulator, plane pair, decoupling
//! capacitors with ESR, ESL and mounting inductance), target impedance, a greedy decoupling
//! chooser, and the DC drop of a meshed plane from its sheet resistance.

use crate::math::{C64, EPS0, MU0, logspace};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::f64::consts::PI;

/// Copper resistivity at 20 C, ohm m.
pub const COPPER_RHO: f64 = 1.72e-8;

/// A decoupling capacitor type and how many are fitted.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Capacitor {
    #[serde(default)]
    pub name: String,
    /// Capacitance, F (derated value).
    pub c: f64,
    /// Equivalent series resistance, ohm.
    pub esr: f64,
    /// Equivalent series inductance of the part, H.
    pub esl: f64,
    /// Mounting loop inductance (pads, traces, vias), H.
    #[serde(default)]
    pub mount_l: f64,
    #[serde(default = "one")]
    pub count: u32,
}

fn one() -> u32 {
    1
}

impl Capacitor {
    /// Impedance of one part with its mounting.
    pub fn z_one(&self, f: f64) -> C64 {
        let w = 2.0 * PI * f;
        C64::new(self.esr, w * (self.esl + self.mount_l) - 1.0 / (w * self.c))
    }
    /// Self-resonant frequency with mounting, Hz.
    pub fn srf(&self) -> f64 {
        1.0 / (2.0 * PI * ((self.esl + self.mount_l) * self.c).sqrt())
    }
}

/// A power-ground plane pair.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Plane {
    /// Overlap area, m^2.
    pub area: f64,
    /// Dielectric thickness between the planes, m.
    pub separation: f64,
    /// Relative permittivity.
    pub er: f64,
    /// Loss tangent.
    #[serde(default)]
    pub df: f64,
}

impl Plane {
    pub fn capacitance(&self) -> f64 {
        EPS0 * self.er * self.area / self.separation
    }
    pub fn z(&self, f: f64) -> C64 {
        let w = 2.0 * PI * f;
        // Y = j w C (1 - j df)
        C64::new(w * self.capacitance() * self.df, w * self.capacitance()).inv()
    }
}

/// Simplified regulator: flat output resistance and an inductance for its loop bandwidth.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Vrm {
    pub r: f64,
    pub l: f64,
}

/// Branches in parallel across the rail at the load.
#[derive(Clone, Debug, Default, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Pdn {
    #[serde(default)]
    pub vrm: Option<Vrm>,
    #[serde(default)]
    pub plane: Option<Plane>,
    #[serde(default)]
    pub caps: Vec<Capacitor>,
}

impl Pdn {
    pub fn z(&self, f: f64) -> C64 {
        let w = 2.0 * PI * f;
        let mut y = C64::ZERO;
        if let Some(v) = &self.vrm {
            y += C64::new(v.r, w * v.l).inv();
        }
        if let Some(p) = &self.plane {
            y += p.z(f).inv();
        }
        for c in &self.caps {
            if c.count > 0 {
                y += c.z_one(f).inv().scale(f64::from(c.count));
            }
        }
        if y.abs() == 0.0 { C64::new(f64::INFINITY, 0.0) } else { y.inv() }
    }

    /// `|Z|` over `freqs`.
    pub fn curve(&self, freqs: &[f64]) -> Vec<f64> {
        freqs.iter().map(|&f| self.z(f).abs()).collect()
    }
}

/// Target impedance `V * ripple / I_step`.
pub fn target_impedance(voltage: f64, ripple: f64, i_step: f64) -> f64 {
    voltage * ripple / i_step
}

/// Loop inductance of a signal-return via pair, `mu0 h / pi * ln(s / r)`.
pub fn via_pair_inductance(height: f64, spacing: f64, radius: f64) -> f64 {
    MU0 * height / PI * (spacing / radius).ln()
}

/// Request for [`choose_decaps`].
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DecapRequest {
    /// Network before adding parts (regulator, plane, parts already placed).
    #[serde(default)]
    pub base: Pdn,
    /// Parts to choose from (`count` ignored).
    pub library: Vec<Capacitor>,
    /// Target impedance, ohm.
    pub target: f64,
    pub f_lo: f64,
    pub f_hi: f64,
    #[serde(default = "default_points")]
    pub points: usize,
    /// Most parts added in total.
    #[serde(default = "default_max")]
    pub max_parts: u32,
}

fn default_points() -> usize {
    200
}
fn default_max() -> u32 {
    200
}

/// Result of [`choose_decaps`].
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct DecapChoice {
    /// Parts added, by library name, with counts.
    pub added: Vec<Capacitor>,
    pub total_parts: u32,
    pub pass: bool,
    /// Largest `|Z| / target` over the band.
    pub worst_ratio: f64,
    pub worst_freq: f64,
    pub freqs: Vec<f64>,
    pub z: Vec<f64>,
    pub target: f64,
}

fn worst(p: &Pdn, freqs: &[f64], target: f64) -> (f64, f64) {
    freqs.iter().map(|&f| (p.z(f).abs() / target, f)).fold((0.0, 0.0), |a, b| if b.0 > a.0 { b } else { a })
}

/// Greedy decoupling: adds, one at a time, the library part that most lowers the worst
/// `|Z| / target` over the band (ties go to the larger capacitance), until the curve is under
/// the target, no part helps any more, or `max_parts` is reached. Anti-resonances are
/// seen because the whole curve is re-evaluated at every step.
pub fn choose_decaps(req: &DecapRequest) -> Result<DecapChoice, String> {
    if req.library.is_empty() {
        return Err("decap library is empty".into());
    }
    if !(req.target > 0.0 && req.f_lo > 0.0 && req.f_hi > req.f_lo) {
        return Err("need target > 0 and 0 < f_lo < f_hi".into());
    }
    for c in &req.library {
        if !(c.c > 0.0 && c.esr >= 0.0 && c.esl >= 0.0 && c.mount_l >= 0.0) {
            return Err(format!("library part `{}` needs c > 0 and non-negative esr, esl, mount_l", c.name));
        }
    }
    let freqs = logspace(req.f_lo, req.f_hi, req.points.max(2));
    let mut pdn = req.base.clone();
    let base_len = pdn.caps.len();
    let mut counts = vec![0u32; req.library.len()];
    for c in &req.library {
        pdn.caps.push(Capacitor { count: 0, ..c.clone() });
    }
    let mut cur = worst(&pdn, &freqs, req.target);
    let mut total = 0;
    while cur.0 > 1.0 && total < req.max_parts {
        let mut best: Option<(usize, (f64, f64))> = None;
        for i in 0..req.library.len() {
            pdn.caps[base_len + i].count += 1;
            let w = worst(&pdn, &freqs, req.target);
            pdn.caps[base_len + i].count -= 1;
            let better = match best {
                None => true,
                Some((bi, bw)) => w.0 < bw.0 - 1e-12 || ((w.0 - bw.0).abs() <= 1e-12 && req.library[i].c > req.library[bi].c),
            };
            if better {
                best = Some((i, w));
            }
        }
        let Some((i, w)) = best else { break };
        if w.0 >= cur.0 - 1e-12 {
            break; // nothing helps
        }
        pdn.caps[base_len + i].count += 1;
        counts[i] += 1;
        total += 1;
        cur = w;
    }
    let added = req
        .library
        .iter()
        .zip(&counts)
        .filter(|(_, n)| **n > 0)
        .map(|(c, n)| Capacitor { count: *n, ..c.clone() })
        .collect();
    Ok(DecapChoice {
        added,
        total_parts: total,
        pass: cur.0 <= 1.0,
        worst_ratio: cur.0,
        worst_freq: cur.1,
        z: pdn.curve(&freqs),
        freqs,
        target: req.target,
    })
}

/// A fixed-voltage cell (regulator output).
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct DcSource {
    pub x: usize,
    pub y: usize,
    pub v: f64,
}

/// A cell drawing current.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct DcLoad {
    pub x: usize,
    pub y: usize,
    /// Current drawn, A.
    pub i: f64,
}

/// A rectangle of cells with no copper, inclusive bounds.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Void {
    pub x0: usize,
    pub y0: usize,
    pub x1: usize,
    pub y1: usize,
}

/// A plane cut into `nx * ny` rectangular cells.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct DcPlane {
    pub nx: usize,
    pub ny: usize,
    /// Cell size along x and y, m.
    pub dx: f64,
    pub dy: f64,
    /// Sheet resistance, ohm per square (copper: 1.72e-8 / thickness).
    pub sheet_r: f64,
    pub sources: Vec<DcSource>,
    pub loads: Vec<DcLoad>,
    #[serde(default)]
    pub voids: Vec<Void>,
}

/// DC drop result.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct DcDrop {
    /// Row-major voltages (`y * nx + x`); `None` for voids and copper cut off from every source.
    pub voltage: Vec<Option<f64>>,
    /// Highest source voltage minus the lowest cell voltage, V.
    pub max_drop: f64,
    pub worst_cell: [usize; 2],
    /// Largest current per unit width crossing a cell edge, A/m.
    pub max_current_density: f64,
    pub total_current: f64,
    pub iterations: usize,
}

/// Sheet resistance of a copper layer of `thickness` metres.
pub fn copper_sheet_resistance(thickness: f64) -> f64 {
    COPPER_RHO / thickness
}

impl DcPlane {
    /// Solves the resistive mesh by conjugate gradients.
    pub fn solve(&self) -> Result<DcDrop, String> {
        let (nx, ny) = (self.nx, self.ny);
        if nx == 0 || ny == 0 || nx * ny > 4_000_000 {
            return Err("grid must have between 1 and 4 million cells".into());
        }
        if !(self.dx > 0.0 && self.dy > 0.0 && self.sheet_r > 0.0) {
            return Err("dx, dy and sheet_r must be positive".into());
        }
        if self.sources.is_empty() {
            return Err("at least one source cell is needed".into());
        }
        let idx = |x: usize, y: usize| y * nx + x;
        let n = nx * ny;
        let mut copper = vec![true; n];
        for v in &self.voids {
            for y in v.y0..=v.y1.min(ny - 1) {
                for x in v.x0..=v.x1.min(nx - 1) {
                    copper[idx(x, y)] = false;
                }
            }
        }
        let mut fixed: Vec<Option<f64>> = vec![None; n];
        for s in &self.sources {
            if s.x >= nx || s.y >= ny || !copper[idx(s.x, s.y)] {
                return Err(format!("source at ({}, {}) is off the copper", s.x, s.y));
            }
            fixed[idx(s.x, s.y)] = Some(s.v);
        }
        let mut load = vec![0.0; n];
        for l in &self.loads {
            if l.x >= nx || l.y >= ny || !copper[idx(l.x, l.y)] {
                return Err(format!("load at ({}, {}) is off the copper", l.x, l.y));
            }
            load[idx(l.x, l.y)] += l.i;
        }
        // Copper reachable from a source.
        let mut reach = vec![false; n];
        let mut stack: Vec<usize> = self.sources.iter().map(|s| idx(s.x, s.y)).collect();
        while let Some(c) = stack.pop() {
            if reach[c] {
                continue;
            }
            reach[c] = true;
            let (x, y) = (c % nx, c / nx);
            for (xx, yy) in neighbours(x, y, nx, ny) {
                let k = idx(xx, yy);
                if copper[k] && !reach[k] {
                    stack.push(k);
                }
            }
        }
        for l in &self.loads {
            if !reach[idx(l.x, l.y)] {
                return Err(format!("load at ({}, {}) has no copper path to a source", l.x, l.y));
            }
        }
        let gx = self.dy / (self.sheet_r * self.dx);
        let gy = self.dx / (self.sheet_r * self.dy);
        let g_edge = |a: usize, b: usize| if a / nx == b / nx { gx } else { gy };
        // Unknowns: reachable, not fixed.
        let mut map = vec![usize::MAX; n];
        let mut cells = Vec::new();
        for c in 0..n {
            if reach[c] && fixed[c].is_none() {
                map[c] = cells.len();
                cells.push(c);
            }
        }
        let m = cells.len();
        // A v = b with A the conductance Laplacian over unknowns.
        let mut b = vec![0.0; m];
        let mut diag = vec![0.0; m];
        let mut nbrs: Vec<Vec<(usize, f64)>> = vec![Vec::new(); m];
        for (u, &c) in cells.iter().enumerate() {
            b[u] = -load[c];
            let (x, y) = (c % nx, c / nx);
            for (xx, yy) in neighbours(x, y, nx, ny) {
                let k = idx(xx, yy);
                if !reach[k] {
                    continue;
                }
                let g = g_edge(c, k);
                diag[u] += g;
                match fixed[k] {
                    Some(v) => b[u] += g * v,
                    None => nbrs[u].push((map[k], g)),
                }
            }
        }
        let apply = |v: &[f64], out: &mut [f64]| {
            for u in 0..m {
                let mut s = diag[u] * v[u];
                for (j, g) in &nbrs[u] {
                    s -= g * v[*j];
                }
                out[u] = s;
            }
        };
        let vmax = self.sources.iter().map(|s| s.v).fold(f64::NEG_INFINITY, f64::max);
        let mut x = vec![vmax; m];
        let mut r = vec![0.0; m];
        apply(&x, &mut r);
        for u in 0..m {
            r[u] = b[u] - r[u];
        }
        // Jacobi preconditioner.
        let mut z: Vec<f64> = r.iter().zip(&diag).map(|(a, d)| a / d).collect();
        let mut p = z.clone();
        let mut rz: f64 = r.iter().zip(&z).map(|(a, b)| a * b).sum();
        let bnorm = b.iter().map(|v| v * v).sum::<f64>().sqrt().max(1e-30);
        let mut ap = vec![0.0; m];
        let mut it = 0;
        while it < 20 * m.max(10) {
            let rn = r.iter().map(|v| v * v).sum::<f64>().sqrt();
            if rn <= 1e-12 * bnorm {
                break;
            }
            apply(&p, &mut ap);
            let pap: f64 = p.iter().zip(&ap).map(|(a, b)| a * b).sum();
            if pap <= 0.0 {
                break;
            }
            let alpha = rz / pap;
            for u in 0..m {
                x[u] += alpha * p[u];
                r[u] -= alpha * ap[u];
            }
            for u in 0..m {
                z[u] = r[u] / diag[u];
            }
            let rz2: f64 = r.iter().zip(&z).map(|(a, b)| a * b).sum();
            let beta = rz2 / rz;
            rz = rz2;
            for u in 0..m {
                p[u] = z[u] + beta * p[u];
            }
            it += 1;
        }
        let mut voltage = vec![None; n];
        for c in 0..n {
            if reach[c] {
                voltage[c] = Some(fixed[c].unwrap_or_else(|| x[map[c]]));
            }
        }
        let mut vmin = f64::INFINITY;
        let mut worst_cell = [0, 0];
        for (c, v) in voltage.iter().enumerate() {
            if let Some(v) = v
                && *v < vmin
            {
                vmin = *v;
                worst_cell = [c % nx, c / nx];
            }
        }
        let mut jmax: f64 = 0.0;
        for c in 0..n {
            let Some(v) = voltage[c] else { continue };
            let (xx, yy) = (c % nx, c / nx);
            if xx + 1 < nx
                && let Some(w) = voltage[c + 1]
            {
                jmax = jmax.max((v - w).abs() * gx / self.dy);
            }
            if yy + 1 < ny
                && let Some(w) = voltage[c + nx]
            {
                jmax = jmax.max((v - w).abs() * gy / self.dx);
            }
        }
        Ok(DcDrop {
            voltage,
            max_drop: vmax - vmin,
            worst_cell,
            max_current_density: jmax,
            total_current: self.loads.iter().map(|l| l.i).sum(),
            iterations: it,
        })
    }
}

fn neighbours(x: usize, y: usize, nx: usize, ny: usize) -> impl Iterator<Item = (usize, usize)> {
    let mut v = Vec::with_capacity(4);
    if x > 0 {
        v.push((x - 1, y));
    }
    if x + 1 < nx {
        v.push((x + 1, y));
    }
    if y > 0 {
        v.push((x, y - 1));
    }
    if y + 1 < ny {
        v.push((x, y + 1));
    }
    v.into_iter()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strip_drop_is_ohms_law() {
        // 10 x 1 strip, source at the left end, 1 A drawn at the right end: 9 squares.
        let p = DcPlane {
            nx: 10,
            ny: 1,
            dx: 1e-3,
            dy: 1e-3,
            sheet_r: 0.5e-3,
            sources: vec![DcSource { x: 0, y: 0, v: 1.0 }],
            loads: vec![DcLoad { x: 9, y: 0, i: 1.0 }],
            voids: vec![],
        };
        let r = p.solve().unwrap();
        assert!((r.max_drop - 9.0 * 0.5e-3).abs() < 1e-12, "{}", r.max_drop);
        assert_eq!(r.worst_cell, [9, 0]);
        assert!((r.max_current_density - 1.0 / 1e-3).abs() < 1e-6);
    }

    #[test]
    fn plane_capacitance() {
        let p = Plane { area: 0.01, separation: 100e-6, er: 4.0, df: 0.0 };
        assert!((p.capacitance() - EPS0 * 4.0 * 0.01 / 100e-6).abs() < 1e-18);
    }
}
