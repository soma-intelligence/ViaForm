//! Layer stack: copper and dielectric layers top to bottom, with Dk and Df given at a reference
//! frequency and extended over frequency by the Djordjevic-Sarkar wideband Debye model.
//!
//! Layer names follow `viaform-pcb` (`F.Cu`, `In1.Cu`.. `In<n>.Cu`, `B.Cu`).

use serde::{Deserialize, Serialize};
use std::f64::consts::{LN_10, PI};

/// Default frequency at which Dk/Df are quoted when the source does not say (1 GHz).
pub const DEFAULT_FREQ_HZ: f64 = 1e9;

fn default_freq() -> f64 {
    DEFAULT_FREQ_HZ
}

/// What a copper layer carries.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    #[default]
    Signal,
    Plane,
    Mixed,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum DielectricKind {
    #[default]
    Core,
    Prepreg,
}

/// A dielectric material: Dk (relative permittivity) and Df (loss tangent) at `freq_hz`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Material {
    pub dk: f64,
    pub df: f64,
    #[serde(default = "default_freq")]
    pub freq_hz: f64,
}

impl Material {
    pub fn new(dk: f64, df: f64, freq_hz: f64) -> Self {
        Material { dk, df, freq_hz }
    }

    /// Dk and Df at `f_hz`, by the wideband Debye model of A. R. Djordjevic, R. M. Biljic,
    /// V. D. Likar-Smiljanic and T. K. Sarkar, "Wideband frequency-domain characterization of
    /// FR-4 and time-domain causality", IEEE Trans. EMC 43(4), 2001:
    ///
    /// `eps(w) = eps_inf + a * log10((w2 + j w) / (w1 + j w))`, with `w1 = 2 pi 1e4` and
    /// `w2 = 2 pi 1e12` rad/s (the usual m1 = 4, m2 = 12). `a` and `eps_inf` are fitted so the
    /// model returns exactly (Dk, Df) at the reference frequency. Causal by construction.
    pub fn at(&self, f_hz: f64) -> (f64, f64) {
        if self.df <= 0.0 || f_hz.is_nan() || f_hz <= 0.0 {
            return (self.dk, self.df.max(0.0));
        }
        let (re0, im0) = ds_log(self.freq_hz);
        // eps = eps' - j eps'', eps'' = Dk * Df; Im(log) < 0, so a > 0.
        let a = -self.dk * self.df / im0;
        let eps_inf = self.dk - a * re0;
        let (re, im) = ds_log(f_hz);
        let dk = eps_inf + a * re;
        let df = -a * im / dk;
        (dk, df)
    }
}

/// log10((w2 + j w)/(w1 + j w)) as (re, im).
fn ds_log(f_hz: f64) -> (f64, f64) {
    let w = 2.0 * PI * f_hz;
    let w1 = 2.0 * PI * 1e4;
    let w2 = 2.0 * PI * 1e12;
    let re = 0.5 * ((w2 * w2 + w * w) / (w1 * w1 + w * w)).log10();
    let im = ((w / w2).atan() - (w / w1).atan()) / LN_10;
    (re, im)
}

/// One layer of the stack.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Layer {
    Copper {
        name: String,
        thickness_mm: f64,
        #[serde(default)]
        role: Role,
    },
    Dielectric {
        #[serde(default)]
        kind: DielectricKind,
        thickness_mm: f64,
        #[serde(default)]
        material: String,
        dk: f64,
        df: f64,
        #[serde(default = "default_freq")]
        freq_hz: f64,
    },
}

impl Layer {
    pub fn thickness(&self) -> f64 {
        match self {
            Layer::Copper { thickness_mm, .. } | Layer::Dielectric { thickness_mm, .. } => {
                *thickness_mm
            }
        }
    }
    pub fn is_copper(&self) -> bool {
        matches!(self, Layer::Copper { .. })
    }
    /// The material of a dielectric layer.
    pub fn material(&self) -> Option<Material> {
        match self {
            Layer::Dielectric {
                dk, df, freq_hz, ..
            } => Some(Material::new(*dk, *df, *freq_hz)),
            Layer::Copper { .. } => None,
        }
    }
}

/// Solder mask over the outer layers.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Mask {
    pub thickness_mm: f64,
    pub dk: f64,
    #[serde(default)]
    pub df: f64,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Stackup {
    pub name: String,
    /// Where the numbers come from (fab page, datasheet), with the date read.
    #[serde(default)]
    pub source: String,
    /// Top to bottom; starts and ends with copper, alternating with dielectrics.
    pub layers: Vec<Layer>,
    #[serde(default)]
    pub mask: Option<Mask>,
}

/// A validation finding. `error` findings make the stackup unusable.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Issue {
    pub severity: &'static str,
    pub code: &'static str,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub layer: Option<usize>,
}

impl Issue {
    fn err(code: &'static str, layer: Option<usize>, message: String) -> Self {
        Issue {
            severity: "error",
            code,
            message,
            layer,
        }
    }
    fn warn(code: &'static str, layer: Option<usize>, message: String) -> Self {
        Issue {
            severity: "warning",
            code,
            message,
            layer,
        }
    }
}

/// The surroundings of one copper layer: dielectric directly above and below (None on the
/// outside), and whether there is copper beyond them.
#[derive(Clone, Debug, PartialEq)]
pub struct Neighbourhood {
    pub copper_index: usize,
    pub thickness: f64,
    pub above: Option<(f64, Material)>,
    pub below: Option<(f64, Material)>,
}

impl Stackup {
    /// Copper layer names, top to bottom.
    pub fn copper_names(&self) -> Vec<String> {
        self.layers
            .iter()
            .filter_map(|l| match l {
                Layer::Copper { name, .. } => Some(name.clone()),
                _ => None,
            })
            .collect()
    }

    pub fn copper_count(&self) -> usize {
        self.layers.iter().filter(|l| l.is_copper()).count()
    }

    pub fn total_thickness(&self) -> f64 {
        self.layers.iter().map(Layer::thickness).sum()
    }

    /// Index in `layers` of the copper layer called `name`.
    pub fn layer_index(&self, name: &str) -> Option<usize> {
        self.layers
            .iter()
            .position(|l| matches!(l, Layer::Copper { name: n, .. } if n == name))
    }

    /// Depth (from the top surface) of the top face of `layers[i]`.
    pub fn depth_of(&self, i: usize) -> f64 {
        self.layers[..i].iter().map(Layer::thickness).sum()
    }

    /// Dielectric next to the copper layer `name`.
    pub fn neighbourhood(&self, name: &str) -> Option<Neighbourhood> {
        let i = self.layer_index(name)?;
        let get = |j: Option<usize>| {
            j.and_then(|j| self.layers.get(j))
                .and_then(|l| l.material().map(|m| (l.thickness(), m)))
        };
        Some(Neighbourhood {
            copper_index: i,
            thickness: self.layers[i].thickness(),
            above: get(i.checked_sub(1)),
            below: get(Some(i + 1)),
        })
    }

    /// Distance between the facing surfaces of two copper layers and the thickness-weighted
    /// Dk of the dielectrics between (inner copper adds length, not permittivity).
    pub fn span(&self, from: &str, to: &str, f_hz: f64) -> Option<(f64, f64)> {
        let (a, b) = (self.layer_index(from)?, self.layer_index(to)?);
        let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
        let (mut t, mut td, mut tk) = (0.0, 0.0, 0.0);
        for l in &self.layers[lo + 1..hi] {
            t += l.thickness();
            if let Some(m) = l.material() {
                td += l.thickness();
                tk += l.thickness() * m.at(f_hz).0;
            }
        }
        Some((t, if td > 0.0 { tk / td } else { 1.0 }))
    }

    /// Every problem found, errors first.
    pub fn validate(&self) -> Vec<Issue> {
        let mut out = Vec::new();
        if self.layers.is_empty() {
            out.push(Issue::err(
                "empty",
                None,
                "the stackup has no layers".into(),
            ));
            return out;
        }
        if !self.layers[0].is_copper() || !self.layers[self.layers.len() - 1].is_copper() {
            out.push(Issue::err(
                "outer_not_copper",
                None,
                "the first and last layers must be copper".into(),
            ));
        }
        for (i, w) in self.layers.windows(2).enumerate() {
            if w[0].is_copper() == w[1].is_copper() {
                let what = if w[0].is_copper() {
                    "copper layers"
                } else {
                    "dielectrics"
                };
                out.push(Issue::err(
                    "not_alternating",
                    Some(i + 1),
                    format!(
                        "layers {i} and {} are both {what}: copper and dielectric must alternate",
                        i + 1
                    ),
                ));
            }
        }
        let n = self.copper_count();
        if n < 1 {
            out.push(Issue::err("no_copper", None, "no copper layer".into()));
        } else if n > 2 && n % 2 == 1 {
            out.push(Issue::warn(
                "odd_count",
                None,
                format!("{n} copper layers: odd counts cost as the next even count and warp"),
            ));
        }
        let mut names = std::collections::HashSet::new();
        for (i, l) in self.layers.iter().enumerate() {
            let t = l.thickness();
            if !(t.is_finite() && t > 0.0) {
                out.push(Issue::err(
                    "thickness",
                    Some(i),
                    format!("layer {i}: thickness must be > 0 (got {t})"),
                ));
                continue;
            }
            match l {
                Layer::Copper { name, .. } => {
                    if name.is_empty() {
                        out.push(Issue::err(
                            "name",
                            Some(i),
                            format!("layer {i}: copper layer without a name"),
                        ));
                    } else if !names.insert(name.clone()) {
                        out.push(Issue::err(
                            "duplicate_name",
                            Some(i),
                            format!("layer {i}: copper name `{name}` used twice"),
                        ));
                    }
                    if !(0.005..=0.5).contains(&t) {
                        out.push(Issue::warn(
                            "copper_thickness",
                            Some(i),
                            format!("layer {i}: copper {t} mm is outside 5 um..0.5 mm"),
                        ));
                    }
                }
                Layer::Dielectric {
                    dk, df, freq_hz, ..
                } => {
                    if !(dk.is_finite() && *dk >= 1.0 && *dk <= 30.0) {
                        out.push(Issue::err(
                            "dk",
                            Some(i),
                            format!("layer {i}: Dk must be in 1..30 (got {dk})"),
                        ));
                    }
                    if !(df.is_finite() && *df >= 0.0 && *df < 0.2) {
                        out.push(Issue::err(
                            "df",
                            Some(i),
                            format!("layer {i}: Df must be in 0..0.2 (got {df})"),
                        ));
                    }
                    if !(freq_hz.is_finite() && *freq_hz > 0.0) {
                        out.push(Issue::err(
                            "freq",
                            Some(i),
                            format!("layer {i}: reference frequency must be > 0"),
                        ));
                    }
                    if t < 0.025 {
                        out.push(Issue::warn("thin_dielectric", Some(i), format!("layer {i}: dielectric {t} mm is thinner than one 1027-glass prepreg (~0.025 mm)")));
                    }
                }
            }
        }
        // KiCad names when the count allows it.
        let cu = self.copper_names();
        if cu.len() >= 2 {
            let mut want = vec!["F.Cu".to_string()];
            want.extend((1..cu.len() - 1).map(|k| format!("In{k}.Cu")));
            want.push("B.Cu".into());
            if cu != want {
                out.push(Issue::warn(
                    "names",
                    None,
                    format!("copper names {cu:?} differ from the PCB engine's {want:?}"),
                ));
            }
        }
        // Symmetry: an unbalanced build bows in reflow.
        let th: Vec<f64> = self.layers.iter().map(Layer::thickness).collect();
        let sym = th
            .iter()
            .zip(th.iter().rev())
            .all(|(a, b)| (a - b).abs() <= 0.1 * a.max(*b) + 1e-9);
        if !sym {
            out.push(Issue::warn(
                "asymmetric",
                None,
                "layer thicknesses are not mirror-symmetric: risk of bow and twist".into(),
            ));
        }
        if let Some(m) = &self.mask
            && !(m.thickness_mm > 0.0 && m.dk >= 1.0)
        {
            out.push(Issue::err(
                "mask",
                None,
                "solder mask needs thickness > 0 and Dk >= 1".into(),
            ));
        }
        out.sort_by_key(|i| i.severity != "error");
        out
    }

    pub fn is_valid(&self) -> bool {
        self.validate().iter().all(|i| i.severity != "error")
    }
}

fn cu(name: &str, t: f64, role: Role) -> Layer {
    Layer::Copper {
        name: name.into(),
        thickness_mm: t,
        role,
    }
}

fn diel(kind: DielectricKind, t: f64, material: &str, dk: f64, df: f64) -> Layer {
    Layer::Dielectric {
        kind,
        thickness_mm: t,
        material: material.into(),
        dk,
        df,
        freq_hz: DEFAULT_FREQ_HZ,
    }
}

/// FR-4 loss tangent used where the fab publishes none (typical FR-4 near 1 GHz).
pub const TYPICAL_FR4_DF: f64 = 0.02;
/// LPI solder mask: typical 15 um over copper, Dk 3.8 (generic datasheet values).
fn lpi_mask() -> Option<Mask> {
    Some(Mask {
        thickness_mm: 0.015,
        dk: 3.8,
        df: 0.025,
    })
}

/// Built-in stackups from public fab data. Dk values are the fab's; the frequency they hold at
/// is not stated by either fab and is taken as 1 GHz; Df is the typical FR-4 value (not
/// published by the fab) unless noted.
pub fn templates() -> Vec<Stackup> {
    use DielectricKind::*;
    use Role::*;
    const JLC: &str = "JLCPCB impedance page https://jlcpcb.com/impedance (read 2026-11-27)";
    vec![
        Stackup {
            name: "jlcpcb_2l_1.6".into(),
            source: format!(
                "{JLC}: core Dk 4.6, outer copper 1 oz; core thickness = 1.6 mm minus copper (derived, the page lists no two-layer build)"
            ),
            layers: vec![
                cu("F.Cu", 0.035, Signal),
                diel(Core, 1.53, "FR-4 core", 4.6, TYPICAL_FR4_DF),
                cu("B.Cu", 0.035, Signal),
            ],
            mask: lpi_mask(),
        },
        Stackup {
            name: "jlcpcb_4l_jlc04161h_7628".into(),
            source: format!("{JLC}: JLC04161H-7628, 7628 prepreg Dk 4.4, core Dk 4.6"),
            layers: vec![
                cu("F.Cu", 0.035, Signal),
                diel(Prepreg, 0.2104, "7628 x1", 4.4, TYPICAL_FR4_DF),
                cu("In1.Cu", 0.0152, Plane),
                diel(Core, 1.065, "FR-4 core", 4.6, TYPICAL_FR4_DF),
                cu("In2.Cu", 0.0152, Plane),
                diel(Prepreg, 0.2104, "7628 x1", 4.4, TYPICAL_FR4_DF),
                cu("B.Cu", 0.035, Signal),
            ],
            mask: lpi_mask(),
        },
        Stackup {
            name: "jlcpcb_6l_3313_2116".into(),
            source: format!(
                "{JLC}: six-layer \"no requirement\" build, 3313 prepreg Dk 4.1, 2116 prepreg Dk 4.16, core Dk 4.6 (layers sum to 1.55 mm)"
            ),
            layers: vec![
                cu("F.Cu", 0.035, Signal),
                diel(Prepreg, 0.0994, "3313 x1", 4.1, TYPICAL_FR4_DF),
                cu("In1.Cu", 0.0152, Plane),
                diel(Core, 0.55, "FR-4 core", 4.6, TYPICAL_FR4_DF),
                cu("In2.Cu", 0.0152, Signal),
                diel(Prepreg, 0.1164, "2116 x1", 4.16, TYPICAL_FR4_DF),
                cu("In3.Cu", 0.0152, Signal),
                diel(Core, 0.55, "FR-4 core", 4.6, TYPICAL_FR4_DF),
                cu("In4.Cu", 0.0152, Plane),
                diel(Prepreg, 0.0994, "3313 x1", 4.1, TYPICAL_FR4_DF),
                cu("B.Cu", 0.035, Signal),
            ],
            mask: lpi_mask(),
        },
        Stackup {
            name: "pcbway_4l_1.6_7628".into(),
            source: "PCBWay laminated structure page https://www.pcbway.com/multi-layer-laminated-structure.html (read 2026-11-27): 4 layers 1.6 mm, 1 oz outer (0.5 oz plated), 1 oz inner, 7628 RC46% Dk 4.74 at 0.1855 mm after lamination, core 1.03 mm Dk 4.6".into(),
            layers: vec![
                cu("F.Cu", 0.035, Signal),
                diel(Prepreg, 0.1855, "7628 RC46%", 4.74, TYPICAL_FR4_DF),
                cu("In1.Cu", 0.035, Plane),
                diel(Core, 1.03, "FR-4 core", 4.6, TYPICAL_FR4_DF),
                cu("In2.Cu", 0.035, Plane),
                diel(Prepreg, 0.1855, "7628 RC46%", 4.74, TYPICAL_FR4_DF),
                cu("B.Cu", 0.035, Signal),
            ],
            mask: lpi_mask(),
        },
    ]
}

pub fn template(name: &str) -> Option<Stackup> {
    templates().into_iter().find(|s| s.name == name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debye_model_hits_reference_and_falls() {
        let m = Material::new(4.4, 0.02, 1e9);
        let (dk, df) = m.at(1e9);
        assert!((dk - 4.4).abs() < 1e-12 && (df - 0.02).abs() < 1e-12);
        let (dk_lo, _) = m.at(1e6);
        let (dk_hi, _) = m.at(10e9);
        assert!(dk_lo > 4.4 && dk_hi < 4.4, "{dk_lo} {dk_hi}");
        // Roughly flat Df across the band, the point of the model.
        let (_, df_hi) = m.at(10e9);
        assert!((df_hi - 0.02).abs() < 0.004);
    }
}
