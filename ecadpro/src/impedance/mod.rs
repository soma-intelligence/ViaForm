//! Controlled impedance: line geometries, analysis by closed-form formulas or by the 2D field
//! solver, inverse synthesis (width or gap for a target), and geometry taken from a stackup.

pub mod formulas;
pub mod solver;

use crate::consts::delay_ps_per_mm;
use crate::stackup::{Layer, Role, Stackup};
use serde::{Deserialize, Serialize};

/// Solder mask over a microstrip: thickness (mm) and Dk.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct MaskSpec {
    pub thickness: f64,
    pub er: f64,
}

/// A line cross-section, lengths in millimetres. `h` is the substrate under a microstrip;
/// `h_above` / `h_below` are the gaps from the strip faces to the planes of a stripline.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "structure", rename_all = "snake_case", deny_unknown_fields)]
pub enum Geometry {
    Microstrip {
        width: f64,
        h: f64,
        thickness: f64,
        er: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mask: Option<MaskSpec>,
    },
    Stripline {
        width: f64,
        h_above: f64,
        h_below: f64,
        thickness: f64,
        er: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        er_below: Option<f64>,
    },
    Cpwg {
        width: f64,
        gap: f64,
        h: f64,
        thickness: f64,
        er: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mask: Option<MaskSpec>,
    },
    DiffMicrostrip {
        width: f64,
        gap: f64,
        h: f64,
        thickness: f64,
        er: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mask: Option<MaskSpec>,
    },
    DiffStripline {
        width: f64,
        gap: f64,
        h_above: f64,
        h_below: f64,
        thickness: f64,
        er: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        er_below: Option<f64>,
    },
}

impl Geometry {
    pub fn name(&self) -> &'static str {
        match self {
            Geometry::Microstrip { .. } => "microstrip",
            Geometry::Stripline { .. } => "stripline",
            Geometry::Cpwg { .. } => "cpwg",
            Geometry::DiffMicrostrip { .. } => "diff_microstrip",
            Geometry::DiffStripline { .. } => "diff_stripline",
        }
    }
    pub fn is_pair(&self) -> bool {
        matches!(
            self,
            Geometry::DiffMicrostrip { .. } | Geometry::DiffStripline { .. }
        )
    }
    pub fn width(&self) -> f64 {
        match self {
            Geometry::Microstrip { width, .. }
            | Geometry::Stripline { width, .. }
            | Geometry::Cpwg { width, .. }
            | Geometry::DiffMicrostrip { width, .. }
            | Geometry::DiffStripline { width, .. } => *width,
        }
    }
    pub fn gap(&self) -> Option<f64> {
        match self {
            Geometry::Cpwg { gap, .. }
            | Geometry::DiffMicrostrip { gap, .. }
            | Geometry::DiffStripline { gap, .. } => Some(*gap),
            _ => None,
        }
    }
    fn set_width(&mut self, v: f64) {
        match self {
            Geometry::Microstrip { width, .. }
            | Geometry::Stripline { width, .. }
            | Geometry::Cpwg { width, .. }
            | Geometry::DiffMicrostrip { width, .. }
            | Geometry::DiffStripline { width, .. } => *width = v,
        }
    }
    fn set_gap(&mut self, v: f64) {
        if let Geometry::Cpwg { gap, .. }
        | Geometry::DiffMicrostrip { gap, .. }
        | Geometry::DiffStripline { gap, .. } = self
        {
            *gap = v;
        }
    }
    /// Dielectric height scale (for search brackets).
    fn scale(&self) -> f64 {
        match self {
            Geometry::Microstrip { h, .. }
            | Geometry::Cpwg { h, .. }
            | Geometry::DiffMicrostrip { h, .. } => *h,
            Geometry::Stripline {
                h_above,
                h_below,
                thickness,
                ..
            }
            | Geometry::DiffStripline {
                h_above,
                h_below,
                thickness,
                ..
            } => h_above + h_below + thickness,
        }
    }

    /// Every length > 0 (thickness >= 0), every Dk >= 1.
    pub fn check(&self) -> Result<(), String> {
        let mut lens = vec![("width", self.width())];
        let mut ers = Vec::new();
        let thick;
        match self {
            Geometry::Microstrip {
                h,
                thickness,
                er,
                mask,
                ..
            }
            | Geometry::Cpwg {
                h,
                thickness,
                er,
                mask,
                ..
            }
            | Geometry::DiffMicrostrip {
                h,
                thickness,
                er,
                mask,
                ..
            } => {
                lens.push(("h", *h));
                thick = *thickness;
                ers.push(*er);
                if let Some(m) = mask {
                    lens.push(("mask.thickness", m.thickness));
                    ers.push(m.er);
                }
            }
            Geometry::Stripline {
                h_above,
                h_below,
                thickness,
                er,
                er_below,
                ..
            }
            | Geometry::DiffStripline {
                h_above,
                h_below,
                thickness,
                er,
                er_below,
                ..
            } => {
                lens.push(("h_above", *h_above));
                lens.push(("h_below", *h_below));
                thick = *thickness;
                ers.push(*er);
                ers.extend(er_below.iter());
            }
        }
        if let Some(g) = self.gap() {
            lens.push(("gap", g));
        }
        for (n, v) in lens {
            if !(v.is_finite() && v > 0.0) {
                return Err(format!("{n} must be > 0 (got {v})"));
            }
        }
        if !(thick.is_finite() && thick >= 0.0) {
            return Err(format!("thickness must be >= 0 (got {thick})"));
        }
        for e in ers {
            if !(e.is_finite() && e >= 1.0) {
                return Err(format!("Dk must be >= 1 (got {e})"));
            }
        }
        Ok(())
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum Method {
    #[default]
    Formula,
    Solver,
}

/// Result of one analysis. Single-ended structures fill `z0`; pairs fill the modal values and
/// `z0` with the uncoupled single line.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Analysis {
    pub structure: &'static str,
    pub method: Method,
    pub model: String,
    pub z0: f64,
    pub eps_eff: f64,
    pub delay_ps_per_mm: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub z_diff: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub z_odd: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub z_comm: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub z_even: Option<f64>,
    pub warnings: Vec<String>,
}

impl Analysis {
    /// The value a synthesis targets: Zdiff for a pair, Z0 otherwise.
    pub fn main(&self) -> f64 {
        self.z_diff.unwrap_or(self.z0)
    }
}

fn single(
    structure: &'static str,
    method: Method,
    model: &str,
    z0: f64,
    eps_eff: f64,
    warnings: Vec<String>,
) -> Analysis {
    Analysis {
        structure,
        method,
        model: model.into(),
        z0,
        eps_eff,
        delay_ps_per_mm: delay_ps_per_mm(eps_eff),
        z_diff: None,
        z_odd: None,
        z_comm: None,
        z_even: None,
        warnings,
    }
}

/// Effective Dk of a stripline between two dielectrics: the two halves are parallel-plate
/// capacitors from the strip to each plane, so each Dk weighs by 1 / (distance to its plane).
fn mix(er: f64, er_below: Option<f64>, h_above: f64, h_below: f64, t: f64) -> f64 {
    match er_below {
        Some(eb) => {
            let (ga, gb) = (1.0 / (h_above + t / 2.0), 1.0 / (h_below + t / 2.0));
            (er * ga + eb * gb) / (ga + gb)
        }
        None => er,
    }
}

fn offset_warning(h_above: f64, h_below: f64, w: &mut Vec<String>) {
    let r = h_above.max(h_below) / h_above.min(h_below);
    if r > 2.5 {
        w.push(format!("strip {r:.1}x closer to one plane: the offset formula can drift by several percent, use the solver"));
    }
}

/// Analyse with closed-form formulas (`f_hz` drives microstrip dispersion of eeff only).
pub fn analyze_formula(g: &Geometry, f_hz: f64) -> Result<Analysis, String> {
    g.check()?;
    let m = Method::Formula;
    let mut w = Vec::new();
    Ok(match *g {
        Geometry::Microstrip {
            width,
            h,
            thickness,
            er,
            mask,
        } => {
            let u = width / h;
            if !(0.01..=100.0).contains(&u) {
                w.push(format!(
                    "w/h = {u:.3} outside the Hammerstad-Jensen range 0.01..100"
                ));
            }
            if mask.is_some() {
                w.push("the formula ignores the solder mask (it lowers Z0 by a few ohms): use the solver".into());
            }
            let l = formulas::microstrip_hj(width, h, thickness, er);
            let e = formulas::microstrip_eeff_kj(l.eps_eff, er, u, f_hz, h);
            single(
                "microstrip",
                m,
                "Hammerstad-Jensen 1980, Kirschning-Jansen 1982 dispersion",
                l.z0,
                e,
                w,
            )
        }
        Geometry::Stripline {
            width,
            h_above,
            h_below,
            thickness,
            er,
            er_below,
        } => {
            let b = h_above + h_below + thickness;
            let e = mix(er, er_below, h_above, h_below, thickness);
            if er_below.is_some_and(|eb| (eb - er).abs() > 1e-9) {
                w.push(format!("two dielectrics: the formula uses their distance-weighted Dk {e:.3}; the solver models both"));
            }
            offset_warning(h_above, h_below, &mut w);
            if width / (b - thickness) > 10.0 {
                w.push("w/(b-t) above 10: outside Wheeler's stated accuracy".into());
            }
            let (z, model) = if (h_above - h_below).abs() <= 0.01 * b {
                (
                    formulas::stripline_wheeler(width, b, thickness, e),
                    "Wheeler 1978 (Wadell 4.2)",
                )
            } else {
                (
                    formulas::stripline_offset(width, h_above, h_below, thickness, e),
                    "Cohn offset stripline (Wadell 4.2.3) over Wheeler 1978",
                )
            };
            single("stripline", m, model, z, e, w)
        }
        Geometry::Cpwg {
            width,
            gap,
            h,
            thickness,
            er,
            mask,
        } => {
            if thickness > 0.1 * gap {
                w.push("thick metal against the gap: the zero-thickness formula reads high, use the solver".into());
            }
            if mask.is_some() {
                w.push("the formula ignores the solder mask: use the solver".into());
            }
            let l = formulas::cpwg(width, gap, h, er);
            single(
                "cpwg",
                m,
                "Ghione-Naldi conductor-backed CPW (Wadell 3.4.3), zero thickness",
                l.z0,
                l.eps_eff,
                w,
            )
        }
        Geometry::DiffMicrostrip {
            width,
            gap,
            h,
            thickness,
            er,
            mask,
        } => {
            let (u, sh) = (width / h, gap / h);
            if !(0.1..=2.0).contains(&u) || !(0.2..=3.0).contains(&sh) {
                w.push(format!("w/h = {u:.2}, s/h = {sh:.2} outside the IPC-2141A range (0.1..2, 0.2..3): use the solver"));
            }
            if mask.is_some() {
                w.push("the formula ignores the solder mask: use the solver".into());
            }
            let l = formulas::microstrip_hj(width, h, thickness, er);
            let e = formulas::microstrip_eeff_kj(l.eps_eff, er, u, f_hz, h);
            let zd = formulas::diff_microstrip_ipc(width, gap, h, thickness, er);
            let mut a = single(
                "diff_microstrip",
                m,
                "IPC-2141A coupling over Hammerstad-Jensen Z0",
                l.z0,
                e,
                w,
            );
            a.z_diff = Some(zd);
            a.z_odd = Some(zd / 2.0);
            a
        }
        Geometry::DiffStripline {
            width,
            gap,
            h_above,
            h_below,
            thickness,
            er,
            er_below,
        } => {
            let b = h_above + h_below + thickness;
            let e = mix(er, er_below, h_above, h_below, thickness);
            if (h_above - h_below).abs() > 0.01 * b {
                w.push("off-centre pair: the formula treats it as centred, use the solver".into());
            }
            let p = formulas::coupled_stripline(width, gap, b, thickness, e);
            let z0 = formulas::stripline_wheeler(width, b, thickness, e);
            let mut a = single(
                "diff_stripline",
                m,
                "Cohn 1955 coupled stripline, Wheeler thickness ratio",
                z0,
                e,
                w,
            );
            a.z_diff = Some(p.z_diff());
            a.z_odd = Some(p.z_odd);
            a.z_even = Some(p.z_even);
            a.z_comm = Some(p.z_comm());
            a
        }
    })
}

/// The solver section for a geometry.
pub fn section(g: &Geometry) -> solver::Section {
    let coat = |m: &Option<MaskSpec>| {
        m.map(|m| solver::Coating {
            t: m.thickness,
            er: m.er,
        })
    };
    match g {
        Geometry::Microstrip {
            width,
            h,
            thickness,
            er,
            mask,
        } => solver::microstrip(*width, None, *h, *thickness, *er, coat(mask)),
        Geometry::DiffMicrostrip {
            width,
            gap,
            h,
            thickness,
            er,
            mask,
        } => solver::microstrip(*width, Some(*gap), *h, *thickness, *er, coat(mask)),
        Geometry::Stripline {
            width,
            h_above,
            h_below,
            thickness,
            er,
            er_below,
        } => solver::stripline(
            *width,
            None,
            *h_above,
            *h_below,
            *thickness,
            *er,
            er_below.unwrap_or(*er),
        ),
        Geometry::DiffStripline {
            width,
            gap,
            h_above,
            h_below,
            thickness,
            er,
            er_below,
        } => solver::stripline(
            *width,
            Some(*gap),
            *h_above,
            *h_below,
            *thickness,
            *er,
            er_below.unwrap_or(*er),
        ),
        Geometry::Cpwg {
            width,
            gap,
            h,
            thickness,
            er,
            mask,
        } => solver::cpwg(
            *width,
            *gap,
            *h,
            *thickness,
            *er,
            (5.0 * (width + 2.0 * gap)).max(10.0 * h),
            coat(mask),
        ),
    }
}

/// Analyse with the 2D field solver (quasi-static).
pub fn analyze_solver(g: &Geometry, opt: &solver::Options) -> Result<Analysis, String> {
    g.check()?;
    let sol = solver::solve(&section(g), opt)?;
    let model = format!("2D FEM field solver ({} nodes)", sol.nodes);
    if g.is_pair() {
        let d = sol.differential();
        let c = sol.common();
        // Uncoupled single line: same structure without the partner.
        let lone = match g.clone() {
            Geometry::DiffMicrostrip {
                width,
                h,
                thickness,
                er,
                mask,
                ..
            } => Geometry::Microstrip {
                width,
                h,
                thickness,
                er,
                mask,
            },
            Geometry::DiffStripline {
                width,
                h_above,
                h_below,
                thickness,
                er,
                er_below,
                ..
            } => Geometry::Stripline {
                width,
                h_above,
                h_below,
                thickness,
                er,
                er_below,
            },
            _ => unreachable!(),
        };
        let s1 = solver::solve(&section(&lone), opt)?.single();
        let mut a = single(
            g.name(),
            Method::Solver,
            &model,
            s1.z0,
            d.eps_eff,
            Vec::new(),
        );
        a.z_diff = Some(d.z0);
        a.z_odd = Some(d.z0 / 2.0);
        a.z_comm = Some(c.z0);
        a.z_even = Some(2.0 * c.z0);
        Ok(a)
    } else {
        let s = sol.single();
        Ok(single(
            g.name(),
            Method::Solver,
            &model,
            s.z0,
            s.eps_eff,
            Vec::new(),
        ))
    }
}

pub fn analyze(
    g: &Geometry,
    method: Method,
    f_hz: f64,
    opt: &solver::Options,
) -> Result<Analysis, String> {
    match method {
        Method::Formula => analyze_formula(g, f_hz),
        Method::Solver => analyze_solver(g, opt),
    }
}

/// What a synthesis varies.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Variable {
    Width,
    Gap,
}

/// Find the width (or gap) giving `target` ohms (Zdiff for pairs, Z0 otherwise). Returns the
/// solved geometry and its analysis. Formula: bisection in log space to 1e-10; solver:
/// secant from the formula's answer to 0.01 %.
pub fn synthesize(
    g: &Geometry,
    target: f64,
    var: Variable,
    method: Method,
    f_hz: f64,
    opt: &solver::Options,
) -> Result<(Geometry, Analysis), String> {
    if !(target.is_finite() && target > 0.0) {
        return Err("target impedance must be > 0".into());
    }
    if var == Variable::Gap && g.gap().is_none() {
        return Err(format!("{} has no gap to solve for", g.name()));
    }
    g.check()?;
    let with = |x: f64| {
        let mut gg = g.clone();
        match var {
            Variable::Width => gg.set_width(x),
            Variable::Gap => gg.set_gap(x),
        }
        gg
    };
    let fz = |x: f64| analyze_formula(&with(x), f_hz).map(|a| a.main());
    let sc = g.scale();
    let (mut lo, mut hi) = (sc * 1e-3, sc * 50.0);
    let (zlo, zhi) = (fz(lo)?, fz(hi)?);
    // Z falls with width and rises with gap.
    let rising = zhi > zlo;
    let (zmin, zmax) = if rising { (zlo, zhi) } else { (zhi, zlo) };
    if !(target > zmin && target < zmax) {
        return Err(format!(
            "target {target} ohm out of reach: {} gives {zmin:.2}..{zmax:.2} ohm over {:.4}..{:.1} mm",
            g.name(),
            lo,
            hi
        ));
    }
    for _ in 0..200 {
        let mid = (lo * hi).sqrt();
        let z = fz(mid)?;
        if (z < target) == rising {
            lo = mid;
        } else {
            hi = mid;
        }
        if hi / lo - 1.0 < 1e-11 {
            break;
        }
    }
    let mut x = (lo * hi).sqrt();
    if method == Method::Solver {
        let zs = |x: f64| analyze_solver(&with(x), opt).map(|a| a.main());
        let (mut x0, mut z0) = (x, zs(x)?);
        let mut x1 = x * if (z0 < target) == rising { 1.05 } else { 0.95 };
        let mut z1 = zs(x1)?;
        for _ in 0..20 {
            if (z1 - target).abs() <= 1e-4 * target {
                break;
            }
            let slope = (z1 - z0) / (x1.ln() - x0.ln());
            if slope == 0.0 || !slope.is_finite() {
                break;
            }
            let step = ((target - z1) / slope).clamp(-0.5, 0.5);
            let x2 = x1 * step.exp();
            x0 = x1;
            z0 = z1;
            x1 = x2;
            z1 = zs(x1)?;
        }
        x = x1;
    }
    let gg = with(x);
    let a = analyze(&gg, method, f_hz, opt)?;
    Ok((gg, a))
}

/// Requested line on a stackup layer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LineKind {
    Single,
    /// Edge-coupled pair with this gap.
    Diff(f64),
    /// Grounded coplanar with this gap to the side grounds (outer layers only).
    Coplanar(f64),
}

/// Geometry of a line of `width` on copper layer `layer`. Outer layers give a microstrip over
/// the next dielectric (solder mask from the stackup); inner layers an off-centre stripline
/// between the dielectrics on each side. The neighbouring copper layers are taken as solid
/// references; a warning says so when one of them is a signal layer.
pub fn geometry_on_layer(
    st: &Stackup,
    layer: &str,
    width: f64,
    kind: LineKind,
    f_hz: f64,
) -> Result<(Geometry, Vec<String>), String> {
    let i = st
        .layer_index(layer)
        .ok_or_else(|| format!("no copper layer `{layer}` in stackup `{}`", st.name))?;
    let n = st.layers.len();
    if n < 3 {
        return Err("the stackup needs at least two copper layers".into());
    }
    let t = st.layers[i].thickness();
    let mut warns = Vec::new();
    let mut check_ref = |j: usize| {
        if let Some(Layer::Copper {
            name,
            role: Role::Signal,
            ..
        }) = st.layers.get(j)
        {
            warns.push(format!("reference layer {name} is a signal layer: assumed to be a solid plane under the line"));
        }
    };
    let diel = |j: usize| -> Result<(f64, f64), String> {
        let l = &st.layers[j];
        let m = l
            .material()
            .ok_or_else(|| format!("layer {j} next to `{layer}` is not a dielectric"))?;
        Ok((l.thickness(), m.at(f_hz).0))
    };
    let mask = st.mask.as_ref().map(|m| MaskSpec {
        thickness: m.thickness_mm,
        er: m.dk,
    });
    let g = if i == 0 || i == n - 1 {
        let j = if i == 0 { 1 } else { n - 2 };
        check_ref(if i == 0 { 2 } else { n - 3 });
        let (h, er) = diel(j)?;
        match kind {
            LineKind::Single => Geometry::Microstrip {
                width,
                h,
                thickness: t,
                er,
                mask,
            },
            LineKind::Diff(gap) => Geometry::DiffMicrostrip {
                width,
                gap,
                h,
                thickness: t,
                er,
                mask,
            },
            LineKind::Coplanar(gap) => Geometry::Cpwg {
                width,
                gap,
                h,
                thickness: t,
                er,
                mask,
            },
        }
    } else {
        check_ref(i - 2);
        check_ref(i + 2);
        let (h_above, er) = diel(i - 1)?;
        let (h_below, eb) = diel(i + 1)?;
        let er_below = if (eb - er).abs() > 1e-12 {
            Some(eb)
        } else {
            None
        };
        match kind {
            LineKind::Single => Geometry::Stripline {
                width,
                h_above,
                h_below,
                thickness: t,
                er,
                er_below,
            },
            LineKind::Diff(gap) => Geometry::DiffStripline {
                width,
                gap,
                h_above,
                h_below,
                thickness: t,
                er,
                er_below,
            },
            LineKind::Coplanar(_) => {
                return Err("coplanar lines are modelled on outer layers only".into());
            }
        }
    };
    Ok((g, warns))
}
