//! A whole fatigue study: material and corrections, a stress history at one point, rainflow,
//! Miner, life and fatigue safety factor.

use serde::{Deserialize, Serialize};

use super::damage::{CycleDamage, DamageModel};
use super::history::{LoadHistory, StressHistory, UnitStress, WrenchSeries, superpose};
use super::marin::{MarinFactors, MarinInput};
use super::material::{Family, FatigueMaterial};
use super::mean::MeanCorrection;
use super::multiaxial::{SignRule, hemisphere, normal_stress, signed_max_principal, signed_von_mises};
use super::rainflow::{Cycle, rainflow};
use super::sn::{KneeRule, SnCurve};
use crate::linalg::von_mises;

/// A preset name or a full material.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum MaterialSpec {
    Name(String),
    Full(FatigueMaterial),
}

impl MaterialSpec {
    pub fn resolve(&self) -> Result<FatigueMaterial, String> {
        match self {
            MaterialSpec::Name(n) => FatigueMaterial::preset(n).ok_or_else(|| {
                let names: Vec<String> = FatigueMaterial::presets().into_iter().map(|m| m.name).collect();
                format!("unknown material `{n}` (presets: {})", names.join(", "))
            }),
            MaterialSpec::Full(m) => {
                m.check()?;
                Ok(m.clone())
            }
        }
    }
}

/// The stress history at the point studied.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum StressInput {
    /// A scalar stress history, MPa (already an equivalent or a uniaxial stress).
    Uniaxial {
        s: Vec<f64>,
        #[serde(default)]
        t: Vec<f64>,
    },
    /// Voigt tensors `xx yy zz xy yz zx`, MPa.
    Tensor {
        stress: Vec<[f64; 6]>,
        #[serde(default)]
        t: Vec<f64>,
    },
    /// Load channels and the stress per unit of each.
    Superposed { loads: LoadHistory, unit: Vec<UnitStress> },
    /// A wrench series (from `motion.loads` or `phys/`) and the stress per unit of `fx`..`mz`.
    Wrench { wrench: WrenchSeries, unit: Vec<UnitStress> },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Reduction {
    #[default]
    SignedVonMises,
    MaxPrincipal,
    CriticalPlane,
}

fn one() -> f64 {
    1.0
}
fn million() -> f64 {
    1.0e6
}
fn ten() -> f64 {
    10.0
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FatigueStudy {
    pub material: MaterialSpec,
    #[serde(default)]
    pub marin: Option<MarinInput>,
    /// Fatigue notch factor on amplitude and mean (1: none).
    #[serde(default = "one")]
    pub kf: f64,
    #[serde(default)]
    pub mean: MeanCorrection,
    #[serde(default)]
    pub knee: KneeRule,
    /// Rainflow hysteresis gate, MPa (0: every reversal).
    #[serde(default)]
    pub gate: f64,
    /// Passes of the history the part must survive (for the safety factor).
    #[serde(default = "million")]
    pub target_repeats: f64,
    /// Duration of one pass, s (default: from `t` when given).
    #[serde(default)]
    pub duration_s: Option<f64>,
    pub history: StressInput,
    #[serde(default)]
    pub reduction: Reduction,
    #[serde(default)]
    pub sign: SignRule,
    #[serde(default = "ten")]
    pub plane_step_deg: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FatigueReport {
    pub material: String,
    pub verified: bool,
    pub source: String,
    pub curve: SnCurve,
    pub marin: Option<MarinFactors>,
    pub reduction: Reduction,
    /// Worst plane normal (critical plane only).
    pub plane_normal: Option<[f64; 3]>,
    /// Rainflow rows with their damage (the worst plane for critical plane).
    pub cycles: Vec<CycleDamage>,
    pub cycle_count: f64,
    /// Miner sum for one pass of the history.
    pub damage_per_repeat: f64,
    /// Passes to failure (`null`: infinite).
    pub repeats_to_failure: Option<f64>,
    pub seconds_to_failure: Option<f64>,
    pub target_repeats: f64,
    /// Load scale that brings `target_repeats` passes to `D = 1` (`null`: no finite scale).
    pub safety_factor: Option<f64>,
    /// Largest stress (scalar history, or von Mises of the tensors), notch included, MPa, and
    /// `Sy` over it (first-cycle yield check), capped at 999.
    pub max_stress: f64,
    pub yield_safety_factor: f64,
    pub warnings: Vec<String>,
}

const MAX_ROWS: usize = 5000;

/// Cap on reported safety factors (as `generative/`'s stress study).
pub const SF_CAP: f64 = 999.0;

impl FatigueStudy {
    pub fn run(&self) -> Result<FatigueReport, String> {
        let mat = self.material.resolve()?;
        let mut warnings = Vec::new();
        if !mat.verified {
            warnings.push(format!("material `{}` data not verified: {}", mat.name, mat.source));
        }
        let marin = match &self.marin {
            Some(m) => {
                if mat.family == Family::Polymer && m.ka.is_none() && m.surface != super::marin::Surface::Polished {
                    warnings.push("surface factor equations are fitted on steels; give ka directly for a polymer".into());
                }
                let f = m.factors(mat.su)?;
                warnings.extend(f.warnings.iter().cloned());
                Some(f)
            }
            None => None,
        };
        if !(self.kf.is_finite() && self.kf >= 1.0) {
            return Err(format!("kf must be >= 1 (got {})", self.kf));
        }
        if !(self.target_repeats.is_finite() && self.target_repeats > 0.0) {
            return Err("target_repeats must be > 0".into());
        }
        let curve = SnCurve::from_material(&mat, marin.as_ref())?;
        let model = DamageModel { curve: &curve, mean: self.mean, knee: self.knee, su: mat.su, sy: mat.sy, kf: self.kf };

        let (t, tensors, scalar) = match &self.history {
            StressInput::Uniaxial { s, t } => (t.clone(), None, Some(s.clone())),
            StressInput::Tensor { stress, t } => (t.clone(), Some(stress.clone()), None),
            StressInput::Superposed { loads, unit } => {
                let h = superpose(loads, unit)?;
                (h.t, Some(h.stress), None)
            }
            StressInput::Wrench { wrench, unit } => {
                let h: StressHistory = superpose(&LoadHistory::from_wrench(wrench)?, unit)?;
                (h.t, Some(h.stress), None)
            }
        };
        let n = scalar.as_ref().map_or_else(|| tensors.as_ref().map_or(0, Vec::len), Vec::len);
        if n < 2 {
            return Err("the stress history needs at least two samples".into());
        }
        if !t.is_empty() && t.len() != n {
            return Err(format!("history: {} times for {n} samples", t.len()));
        }
        if scalar.as_ref().is_some_and(|s| s.iter().any(|v| !v.is_finite())) || tensors.as_ref().is_some_and(|h| h.iter().flatten().any(|v| !v.is_finite())) {
            return Err("the stress history has a non-finite value".into());
        }
        let duration = self.duration_s.or_else(|| (t.len() >= 2).then(|| t[t.len() - 1] - t[0]));

        let mut plane_normal = None;
        let (cycles, max_stress): (Vec<Cycle>, f64) = match (&scalar, &tensors) {
            (Some(s), _) => {
                if self.reduction != Reduction::SignedVonMises {
                    warnings.push("scalar history: reduction ignored".into());
                }
                (rainflow(s, self.gate), s.iter().fold(0.0f64, |m, v| m.max(v.abs())))
            }
            (None, Some(h)) => {
                let vm_max = h.iter().map(von_mises).fold(0.0, f64::max);
                match self.reduction {
                    Reduction::SignedVonMises => {
                        let s: Vec<f64> = h.iter().map(|x| signed_von_mises(x, self.sign)).collect();
                        (rainflow(&s, self.gate), vm_max)
                    }
                    Reduction::MaxPrincipal => {
                        let s: Vec<f64> = h.iter().map(signed_max_principal).collect();
                        (rainflow(&s, self.gate), vm_max)
                    }
                    Reduction::CriticalPlane => {
                        let mut best: Option<(f64, f64, [f64; 3], Vec<Cycle>)> = None;
                        for nrm in hemisphere(self.plane_step_deg) {
                            let sn = normal_stress(h, nrm);
                            let c = rainflow(&sn, self.gate);
                            let d = model.damage(&c, 1.0);
                            let peak = sn.iter().fold(0.0f64, |m, v| m.max(v.abs()));
                            // Rank by damage, then by peak normal stress (all planes below the knee).
                            let better = match &best {
                                None => true,
                                Some((bd, bp, _, _)) => d > *bd || (d == *bd && peak > *bp),
                            };
                            if better {
                                best = Some((d, peak, nrm, c));
                            }
                        }
                        let (_, _, nrm, c) = best.ok_or("no plane")?;
                        plane_normal = Some(nrm);
                        (c, vm_max)
                    }
                }
            }
            (None, None) => unreachable!(),
        };

        let damage = model.damage(&cycles, 1.0);
        let repeats = (damage > 0.0).then(|| 1.0 / damage);
        let seconds = match (repeats, duration) {
            (Some(r), Some(d)) if d > 0.0 => Some(r * d),
            _ => None,
        };
        let sf = model.safety_factor(&cycles, self.target_repeats);
        let mut rows = model.table(&cycles);
        if rows.len() > MAX_ROWS {
            warnings.push(format!("{} rainflow rows, the {MAX_ROWS} most damaging kept in the table", rows.len()));
            rows.sort_by(|a, b| b.damage.total_cmp(&a.damage));
            rows.truncate(MAX_ROWS);
        }
        let max_eq = rows.iter().map(|r| r.equivalent).fold(0.0, f64::max);
        if max_eq > curve.s_1e3 {
            warnings.push(format!("equivalent amplitude {max_eq:.1} MPa above S(1e3) = {:.1} MPa: low-cycle regime, stress-life is optimistic there", curve.s_1e3));
        }
        let peak = max_stress * self.kf;
        if peak >= mat.sy {
            warnings.push(format!("peak stress {peak:.1} MPa reaches yield ({:.1} MPa)", mat.sy));
        }
        Ok(FatigueReport {
            material: mat.name.clone(),
            verified: mat.verified,
            source: mat.source.clone(),
            curve: curve.clone(),
            marin,
            reduction: self.reduction,
            plane_normal,
            cycle_count: cycles.iter().map(|c| c.count).sum(),
            cycles: rows,
            damage_per_repeat: damage,
            repeats_to_failure: repeats,
            seconds_to_failure: seconds,
            target_repeats: self.target_repeats,
            safety_factor: sf,
            max_stress: peak,
            yield_safety_factor: if peak > 0.0 { (mat.sy / peak).min(SF_CAP) } else { SF_CAP },
            warnings,
        })
    }
}
