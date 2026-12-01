//! Quasi-static 2D field solver for transmission-line cross-sections.
//!
//! Method: Laplace's equation `div(eps grad phi) = 0` by bilinear (Q1) finite elements on a
//! graded rectilinear grid, solved by conjugate gradients with a Jacobi preconditioner. The
//! grid has a line at every conductor and dielectric edge and refines geometrically towards
//! them. Each signal conductor is set to 1 V in turn (others and grounds at 0 V); the
//! capacitance matrix per unit length is `C_ij = phi_i' K phi_j`, which is the field energy form
//! (variational: it converges from above). The same with every dielectric replaced by vacuum
//! gives `C0`; then `L = mu0 eps0 C0^-1` and the modal impedances follow (quasi-TEM).
//!
//! Background: the textbook finite element treatment of Laplace's equation, e.g. J. Jin,
//! "The Finite Element Method in Electromagnetics", 3rd ed., Wiley, 2014, chapters 4-5, and the
//! quasi-TEM line parameters from C. R. Paul, "Analysis of Multiconductor Transmission Lines",
//! 2nd ed., Wiley, 2008, chapter 5.
//!
//! Boundaries: a ground plane is a Dirichlet edge; the other outer edges are Neumann (zero
//! normal field), placed far enough that their effect stays well below 1 %.

#![allow(clippy::needless_range_loop)] // structured-grid index arithmetic reads clearer with indices

use crate::consts::{C0, EPS0, MU0};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x0: f64,
    pub x1: f64,
    pub y0: f64,
    pub y1: f64,
}

impl Rect {
    pub fn new(x0: f64, x1: f64, y0: f64, y1: f64) -> Self {
        Rect {
            x0: x0.min(x1),
            x1: x0.max(x1),
            y0: y0.min(y1),
            y1: y0.max(y1),
        }
    }
    fn contains(&self, x: f64, y: f64, tol: f64) -> bool {
        x >= self.x0 - tol && x <= self.x1 + tol && y >= self.y0 - tol && y <= self.y1 + tol
    }
}

/// A dielectric rectangle; later regions paint over earlier ones.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Region {
    pub rect: Rect,
    pub er: f64,
}

/// Ground (0 V) or signal conductor number `k` (0-based).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Net {
    Ground,
    Signal(usize),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Conductor {
    pub rect: Rect,
    pub net: Net,
}

/// A cross-section. y = 0 is the bottom edge, y grows upwards; the domain is
/// `[x_min, x_max] x [0, y_max]`.
#[derive(Clone, Debug, PartialEq)]
pub struct Section {
    pub x_min: f64,
    pub x_max: f64,
    pub y_max: f64,
    pub bottom_ground: bool,
    pub top_ground: bool,
    pub background_er: f64,
    pub regions: Vec<Region>,
    pub conductors: Vec<Conductor>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Options {
    /// Grid refinement factor: 1 is the default, 2 roughly doubles the lines per direction.
    pub quality: f64,
    /// Relative residual at which CG stops.
    pub tol: f64,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            quality: 1.0,
            tol: 1e-8,
        }
    }
}

/// Per-unit-length matrices (SI: F/m and H/m) and grid statistics.
#[derive(Clone, Debug, PartialEq)]
pub struct Solution {
    pub c: Vec<Vec<f64>>,
    pub c0: Vec<Vec<f64>>,
    pub l: Vec<Vec<f64>>,
    pub nodes: usize,
    pub iterations: usize,
}

/// Single-line and pair results.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Modal {
    pub z0: f64,
    pub eps_eff: f64,
}

impl Solution {
    /// Single conductor: `Z0 = 1 / (c sqrt(C C0))`, `eeff = C / C0`.
    pub fn single(&self) -> Modal {
        let (c, c0) = (self.c[0][0], self.c0[0][0]);
        Modal {
            z0: 1.0 / (C0 * (c * c0).sqrt()),
            eps_eff: c / c0,
        }
    }

    /// Differential mode of a pair (`I1 = -I2`): `Ldiff = L11 + L22 - 2 L12`,
    /// `1/Cdiff = P11 + P22 - 2 P12` with `P = C^-1`; equals 2 Zodd for a symmetric pair.
    pub fn differential(&self) -> Modal {
        let p = inv2(&self.c);
        let l = &self.l;
        let ld = l[0][0] + l[1][1] - 2.0 * l[0][1];
        let cd = 1.0 / (p[0][0] + p[1][1] - 2.0 * p[0][1]);
        Modal {
            z0: (ld / cd).sqrt(),
            eps_eff: C0 * C0 * ld * cd,
        }
    }

    /// Common mode (both lines together, `I1 = I2`, current per pair): equals Zeven / 2.
    pub fn common(&self) -> Modal {
        let l = &self.l;
        let c = &self.c;
        let lc = (l[0][0] + l[1][1] + 2.0 * l[0][1]) / 4.0;
        let cc = c[0][0] + c[1][1] + 2.0 * c[0][1];
        Modal {
            z0: (lc / cc).sqrt(),
            eps_eff: C0 * C0 * lc * cc,
        }
    }
}

fn inv2(m: &[Vec<f64>]) -> [[f64; 2]; 2] {
    let det = m[0][0] * m[1][1] - m[0][1] * m[1][0];
    [
        [m[1][1] / det, -m[0][1] / det],
        [-m[1][0] / det, m[0][0] / det],
    ]
}

/// Graded grid lines through every key coordinate.
fn grade(mut keys: Vec<f64>, hmin: f64, ratio: f64, hmax: f64) -> Vec<f64> {
    keys.sort_by(f64::total_cmp);
    keys.dedup_by(|a, b| (*a - *b).abs() < 1e-9);
    let mut out = vec![keys[0]];
    for w in keys.windows(2) {
        let (a, b) = (w[0], w[1]);
        let len = b - a;
        let (mut left, mut right) = (Vec::new(), Vec::new());
        let (mut hl, mut hr, mut sum) = (hmin, hmin, 0.0);
        while sum < len {
            if hl <= hr {
                left.push(hl);
                sum += hl;
                hl = (hl * ratio).min(hmax);
            } else {
                right.push(hr);
                sum += hr;
                hr = (hr * ratio).min(hmax);
            }
        }
        let scale = len / sum;
        let mut x = a;
        for h in left.iter().chain(right.iter().rev()) {
            x += h * scale;
            out.push(x);
        }
        *out.last_mut().expect("non-empty") = b;
    }
    out
}

struct Grid {
    xs: Vec<f64>,
    ys: Vec<f64>,
    /// Relative permittivity per cell (nx-1) x (ny-1), row-major in y.
    er: Vec<f64>,
    /// Fixed potential per node: None = free, Some(Net).
    fixed: Vec<Option<Net>>,
}

impl Grid {
    fn nx(&self) -> usize {
        self.xs.len()
    }
    fn node(&self, i: usize, j: usize) -> usize {
        j * self.nx() + i
    }
}

fn build_grid(s: &Section, opt: &Options) -> Grid {
    let mut kx = vec![s.x_min, s.x_max];
    let mut ky = vec![0.0, s.y_max];
    let clip_x = |x: f64| x.clamp(s.x_min, s.x_max);
    let clip_y = |y: f64| y.clamp(0.0, s.y_max);
    for c in &s.conductors {
        kx.extend([clip_x(c.rect.x0), clip_x(c.rect.x1)]);
        ky.extend([clip_y(c.rect.y0), clip_y(c.rect.y1)]);
    }
    for r in &s.regions {
        kx.extend([clip_x(r.rect.x0), clip_x(r.rect.x1)]);
        ky.extend([clip_y(r.rect.y0), clip_y(r.rect.y1)]);
    }
    // Finest step: a third of the smallest feature, at most 1/30 of the smallest conductor side.
    let min_gap = |v: &Vec<f64>| {
        let mut v = v.clone();
        v.sort_by(f64::total_cmp);
        v.windows(2)
            .map(|w| w[1] - w[0])
            .filter(|d| *d > 1e-9)
            .fold(f64::INFINITY, f64::min)
    };
    let feat = min_gap(&kx).min(min_gap(&ky));
    let q = opt.quality.max(0.25);
    // Very thin features (a 0.1 um strip) need no finer step than 1/60 of the narrowest
    // horizontal feature: the singular field sits at the strip edges, not across the foil.
    let hmin = (feat / (3.0 * q)).max(min_gap(&kx) / (60.0 * q));
    let ratio = 1.0 + 0.25 / q;
    let span = (s.x_max - s.x_min).max(s.y_max);
    let hmax = span / (12.0 * q);
    let xs = grade(kx, hmin, ratio, hmax);
    let ys = grade(ky, hmin, ratio, hmax);
    let (nx, ny) = (xs.len(), ys.len());
    let mut er = vec![s.background_er; (nx - 1) * (ny - 1)];
    for j in 0..ny - 1 {
        let yc = 0.5 * (ys[j] + ys[j + 1]);
        for i in 0..nx - 1 {
            let xc = 0.5 * (xs[i] + xs[i + 1]);
            for r in &s.regions {
                if r.rect.contains(xc, yc, 0.0) {
                    er[j * (nx - 1) + i] = r.er;
                }
            }
        }
    }
    let tol = 1e-9 * span;
    let mut fixed = vec![None; nx * ny];
    for j in 0..ny {
        for i in 0..nx {
            let n = j * nx + i;
            if (j == 0 && s.bottom_ground) || (j == ny - 1 && s.top_ground) {
                fixed[n] = Some(Net::Ground);
            }
            for c in &s.conductors {
                if c.rect.contains(xs[i], ys[j], tol) {
                    fixed[n] = Some(c.net);
                }
            }
        }
    }
    Grid { xs, ys, er, fixed }
}

const KX: [[f64; 4]; 4] = [
    [2., -2., -1., 1.],
    [-2., 2., 1., -1.],
    [-1., 1., 2., -2.],
    [1., -1., -2., 2.],
];
const KY: [[f64; 4]; 4] = [
    [2., 1., -1., -2.],
    [1., 2., -2., -1.],
    [-1., -2., 2., 1.],
    [-2., -1., 1., 2.],
];

/// `y = K x` for the Q1 stiffness with cell permittivities `er` (node order 00, 10, 11, 01).
fn apply(g: &Grid, er: &[f64], x: &[f64], y: &mut [f64]) {
    y.iter_mut().for_each(|v| *v = 0.0);
    let nx = g.nx();
    for j in 0..g.ys.len() - 1 {
        let dy = g.ys[j + 1] - g.ys[j];
        for i in 0..nx - 1 {
            let dx = g.xs[i + 1] - g.xs[i];
            let e = er[j * (nx - 1) + i];
            let a = e * dy / dx / 6.0;
            let b = e * dx / dy / 6.0;
            let n = [
                g.node(i, j),
                g.node(i + 1, j),
                g.node(i + 1, j + 1),
                g.node(i, j + 1),
            ];
            let v = [x[n[0]], x[n[1]], x[n[2]], x[n[3]]];
            for r in 0..4 {
                let mut acc = 0.0;
                for c in 0..4 {
                    acc += (a * KX[r][c] + b * KY[r][c]) * v[c];
                }
                y[n[r]] += acc;
            }
        }
    }
}

fn diagonal(g: &Grid, er: &[f64]) -> Vec<f64> {
    let nx = g.nx();
    let mut d = vec![0.0; g.fixed.len()];
    for j in 0..g.ys.len() - 1 {
        let dy = g.ys[j + 1] - g.ys[j];
        for i in 0..nx - 1 {
            let dx = g.xs[i + 1] - g.xs[i];
            let e = er[j * (nx - 1) + i];
            let v = e * (dy / dx + dx / dy) / 3.0;
            for n in [
                g.node(i, j),
                g.node(i + 1, j),
                g.node(i + 1, j + 1),
                g.node(i, j + 1),
            ] {
                d[n] += v;
            }
        }
    }
    d
}

/// Potential with signal `k` at 1 V, by preconditioned CG on the free nodes.
fn solve_one(g: &Grid, er: &[f64], diag: &[f64], k: usize, tol: f64) -> (Vec<f64>, usize) {
    let n = g.fixed.len();
    let free: Vec<bool> = g.fixed.iter().map(Option::is_none).collect();
    let mut phi: Vec<f64> = g
        .fixed
        .iter()
        .map(|f| if *f == Some(Net::Signal(k)) { 1.0 } else { 0.0 })
        .collect();
    let mut kp = vec![0.0; n];
    apply(g, er, &phi, &mut kp);
    let mut r: Vec<f64> = (0..n).map(|i| if free[i] { -kp[i] } else { 0.0 }).collect();
    let r0 = r.iter().map(|v| v * v).sum::<f64>().sqrt();
    if r0 == 0.0 {
        return (phi, 0);
    }
    let mut z: Vec<f64> = (0..n)
        .map(|i| if free[i] { r[i] / diag[i] } else { 0.0 })
        .collect();
    let mut p = z.clone();
    let mut rz: f64 = r.iter().zip(&z).map(|(a, b)| a * b).sum();
    let mut ap = vec![0.0; n];
    let max_it = 20 * n.max(100);
    let mut it = 0;
    while it < max_it {
        it += 1;
        apply(g, er, &p, &mut ap);
        for i in 0..n {
            if !free[i] {
                ap[i] = 0.0;
            }
        }
        let pap: f64 = p.iter().zip(&ap).map(|(a, b)| a * b).sum();
        let alpha = rz / pap;
        for i in 0..n {
            phi[i] += alpha * p[i];
            r[i] -= alpha * ap[i];
        }
        let rn = r.iter().map(|v| v * v).sum::<f64>().sqrt();
        if rn <= tol * r0 {
            break;
        }
        for i in 0..n {
            z[i] = if free[i] { r[i] / diag[i] } else { 0.0 };
        }
        let rz_new: f64 = r.iter().zip(&z).map(|(a, b)| a * b).sum();
        let beta = rz_new / rz;
        rz = rz_new;
        for i in 0..n {
            p[i] = z[i] + beta * p[i];
        }
    }
    (phi, it)
}

fn cap_matrix(g: &Grid, er: &[f64], nsig: usize, tol: f64) -> (Vec<Vec<f64>>, usize) {
    let diag = diagonal(g, er);
    let mut its = 0;
    let phis: Vec<Vec<f64>> = (0..nsig)
        .map(|k| {
            let (p, i) = solve_one(g, er, &diag, k, tol);
            its += i;
            p
        })
        .collect();
    let mut kp = vec![0.0; g.fixed.len()];
    let mut c = vec![vec![0.0; nsig]; nsig];
    for j in 0..nsig {
        apply(g, er, &phis[j], &mut kp);
        for (i, row) in c.iter_mut().enumerate() {
            row[j] = EPS0 * phis[i].iter().zip(&kp).map(|(a, b)| a * b).sum::<f64>();
        }
    }
    // Symmetrise round-off.
    for i in 0..nsig {
        for j in 0..i {
            let m = 0.5 * (c[i][j] + c[j][i]);
            c[i][j] = m;
            c[j][i] = m;
        }
    }
    (c, its)
}

/// Solve a section with one or two signal conductors.
pub fn solve(s: &Section, opt: &Options) -> Result<Solution, String> {
    let nsig = s
        .conductors
        .iter()
        .filter_map(|c| match c.net {
            Net::Signal(k) => Some(k + 1),
            Net::Ground => None,
        })
        .max()
        .unwrap_or(0);
    if !(1..=2).contains(&nsig) {
        return Err(format!(
            "the solver handles one or two signal conductors (got {nsig})"
        ));
    }
    if !(s.x_max > s.x_min && s.y_max > 0.0) {
        return Err("empty domain".into());
    }
    if !s.bottom_ground && !s.top_ground && !s.conductors.iter().any(|c| c.net == Net::Ground) {
        return Err("the section needs a ground (plane or conductor)".into());
    }
    for r in &s.regions {
        if !(r.er >= 1.0 && r.er.is_finite()) {
            return Err(format!("dielectric with Dk {} (must be >= 1)", r.er));
        }
    }
    let g = build_grid(s, opt);
    if g.fixed.len() > 2_000_000 {
        return Err("grid too large: check the section's proportions".into());
    }
    let (c, i1) = cap_matrix(&g, &g.er, nsig, opt.tol);
    let air = vec![1.0; g.er.len()];
    let (c0, i2) = cap_matrix(&g, &air, nsig, opt.tol);
    let l = if nsig == 1 {
        vec![vec![MU0 * EPS0 / c0[0][0]]]
    } else {
        let p = inv2(&c0);
        (0..2)
            .map(|i| (0..2).map(|j| MU0 * EPS0 * p[i][j]).collect())
            .collect()
    };
    Ok(Solution {
        c,
        c0,
        l,
        nodes: g.fixed.len(),
        iterations: i1 + i2,
    })
}

// ---------------------------------------------------------------- standard sections

/// Solder mask coating: thickness over the substrate and the strip, and its Dk.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Coating {
    pub t: f64,
    pub er: f64,
}

/// Strips of width `w` centred on x = 0 (one) or around it with gap `s` (two).
fn strips(w: f64, s: Option<f64>) -> Vec<(f64, f64)> {
    match s {
        None => vec![(-w / 2.0, w / 2.0)],
        Some(s) => vec![(-s / 2.0 - w, -s / 2.0), (s / 2.0, s / 2.0 + w)],
    }
}

/// Microstrip (or edge-coupled pair when `s` is given) on substrate `h`, strip thickness `t`.
pub fn microstrip(
    w: f64,
    s: Option<f64>,
    h: f64,
    t: f64,
    er: f64,
    mask: Option<Coating>,
) -> Section {
    let st = strips(w, s);
    let span = st.last().expect("strip").1 - st[0].0;
    let half = span / 2.0 + (20.0 * h).max(4.0 * span);
    let mut regions = vec![Region {
        rect: Rect::new(-half, half, 0.0, h),
        er,
    }];
    if let Some(m) = mask {
        regions.push(Region {
            rect: Rect::new(-half, half, h, h + m.t),
            er: m.er,
        });
        for (a, b) in &st {
            regions.push(Region {
                rect: Rect::new(a - m.t, b + m.t, h, h + t + m.t),
                er: m.er,
            });
        }
    }
    let conductors = st
        .iter()
        .enumerate()
        .map(|(k, (a, b))| Conductor {
            rect: Rect::new(*a, *b, h, h + t),
            net: Net::Signal(k),
        })
        .collect();
    Section {
        x_min: -half,
        x_max: half,
        y_max: h + t + (20.0 * h).max(4.0 * span),
        bottom_ground: true,
        top_ground: false,
        background_er: 1.0,
        regions,
        conductors,
    }
}

/// Stripline (or edge-coupled pair): `h2` from the lower plane to the strip, `h1` from the strip
/// top to the upper plane; `er_below` fills `[0, h2]`, `er_above` the rest (the prepreg flows
/// around the strip).
pub fn stripline(
    w: f64,
    s: Option<f64>,
    h1: f64,
    h2: f64,
    t: f64,
    er_above: f64,
    er_below: f64,
) -> Section {
    let st = strips(w, s);
    let span = st.last().expect("strip").1 - st[0].0;
    let b = h1 + h2 + t;
    let half = span / 2.0 + 8.0 * b;
    Section {
        x_min: -half,
        x_max: half,
        y_max: b,
        bottom_ground: true,
        top_ground: true,
        background_er: er_above,
        regions: vec![Region {
            rect: Rect::new(-half, half, 0.0, h2),
            er: er_below,
        }],
        conductors: st
            .iter()
            .enumerate()
            .map(|(k, (a, bb))| Conductor {
                rect: Rect::new(*a, *bb, h2, h2 + t),
                net: Net::Signal(k),
            })
            .collect(),
    }
}

/// Grounded coplanar waveguide: strip `w`, gaps `s` to side grounds of width `g` on the
/// substrate, ground plane under the substrate `h`.
pub fn cpwg(w: f64, s: f64, h: f64, t: f64, er: f64, g: f64, mask: Option<Coating>) -> Section {
    let mut sec = microstrip(w, None, h, t, er, mask);
    let half = (w / 2.0 + s + g).max(sec.x_max);
    let old = sec.x_min;
    sec.x_min = -half;
    sec.x_max = half;
    for r in sec.regions.iter_mut() {
        if (r.rect.x0 - old).abs() < 1e-12 {
            r.rect.x0 = -half;
            r.rect.x1 = half;
        }
    }
    let gx = w / 2.0 + s;
    sec.conductors.push(Conductor {
        rect: Rect::new(-gx - g, -gx, h, h + t),
        net: Net::Ground,
    });
    sec.conductors.push(Conductor {
        rect: Rect::new(gx, gx + g, h, h + t),
        net: Net::Ground,
    });
    if let Some(m) = mask {
        for x in [-gx - g, gx] {
            sec.regions.push(Region {
                rect: Rect::new(x - m.t, x + g + m.t, h, h + t + m.t),
                er: m.er,
            });
        }
    }
    sec
}
