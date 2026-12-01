//! Serialisable mirrors of the generative engine's types.
//!
//! This crate does not depend on `viaform-generative` (its files are being edited by other
//! sessions, and the learning store must read old records after the engine changes). Each type
//! here copies the fields the store learns from, under the same units (mm, N, MPa, g/mm³, g, Hz),
//! and names the type it mirrors. The conversion from the engine's types lives with the caller
//! (bridge or app) once the crates are wired into the workspace.

use serde::{Deserialize, Serialize};

/// Mirrors `generative::solid::Method`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Method {
    #[default]
    Topology,
    Frame,
}

/// Mirrors `generative::solid::Objective`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Objective {
    /// Stiffest part for a volume fraction.
    #[default]
    Compliance,
    /// Lightest part under the limits.
    Mass,
}

/// Mirrors `generative::solid::Manufacturing` (directions dropped: the store compares processes,
/// the build direction stays with the study).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum Process {
    #[default]
    Free,
    /// Printing, steepest overhang allowed in degrees from the build plate.
    Additive { overhang_deg: f64 },
    Extrusion,
    Milling,
}

/// Mirrors `generative::spec::Material` (colour dropped).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Material {
    pub name: String,
    /// Young's modulus, MPa.
    pub e_mpa: f64,
    pub nu: f64,
    /// g/mm³.
    pub density_g_mm3: f64,
    /// Allowable stress, MPa.
    pub allowable_mpa: f64,
}

impl Default for Material {
    /// 6061-T6 aluminium, as `generative::spec::Material::default`.
    fn default() -> Self {
        Self { name: "Aluminum 6061".into(), e_mpa: 69_000.0, nu: 0.33, density_g_mm3: 2.7e-3, allowable_mpa: 180.0 }
    }
}

/// The cahier des charges: what the part must do. Mirrors the requirement side of
/// `generative::solid::Study` (design space, material, loads in summary, limits, process).
/// Loads and regions are summarised, not copied: the store compares briefs, it does not rerun
/// them (the full study stays in the project).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Brief {
    pub method: Method,
    pub objective: Objective,
    /// Design space, world mm (`Study::min`, `Study::max`).
    pub min: [f64; 3],
    pub max: [f64; 3],
    /// Voxel edge, mm (`Study::voxel`).
    pub voxel_mm: f64,
    pub material: Material,
    /// Load cases (`Study::cases.len()`).
    pub load_cases: usize,
    /// Largest resultant force over the load cases, N (sum of the force loads of a case).
    pub peak_force_n: f64,
    /// Stress limit, MPa (`Study::max_stress`); none: allowable over the safety factor.
    pub max_stress_mpa: Option<f64>,
    pub safety_factor: f64,
    /// Displacement limit at any node, mm (`Study::max_displacement`).
    pub max_displacement_mm: Option<f64>,
    /// First natural frequency floor, Hz (`Study::min_frequency`).
    pub min_frequency_hz: Option<f64>,
    /// Target part mass, g (`Study::mass_target_g`).
    pub mass_target_g: Option<f64>,
    /// Target share of the design space when no mass target is set; the result may sit within
    /// `mass_tolerance` of it.
    pub volume_target: Option<f64>,
    /// Relative tolerance on the mass or volume target (0.1: 10 %).
    pub mass_tolerance: f64,
    /// Thinnest wall allowed, mm (`checks::CheckRequest::min_wall`); none: `Study::min_member`.
    pub min_wall_mm: Option<f64>,
    /// Narrowest member, mm (`Study::min_member`).
    pub min_member_mm: f64,
    /// Largest share of the surface that may overhang beyond the process limit (additive).
    pub max_overhang_share: f64,
    /// Separate bodies allowed (`Study::max_bodies`).
    pub max_bodies: usize,
    pub process: Process,
    /// Mirror planes (`Study::symmetry`).
    pub symmetry: [bool; 3],
}

impl Default for Brief {
    /// The defaults of `generative::solid::Study::default`, with no loads.
    fn default() -> Self {
        Self {
            method: Method::Topology,
            objective: Objective::Compliance,
            min: [0.0; 3],
            max: [60.0, 20.0, 20.0],
            voxel_mm: 1.0,
            material: Material::default(),
            load_cases: 0,
            peak_force_n: 0.0,
            max_stress_mpa: None,
            safety_factor: 1.5,
            max_displacement_mm: None,
            min_frequency_hz: None,
            mass_target_g: None,
            volume_target: None,
            mass_tolerance: 0.1,
            min_wall_mm: None,
            min_member_mm: 2.0,
            max_overhang_share: 0.02,
            max_bodies: 1,
            process: Process::Free,
            symmetry: [false; 3],
        }
    }
}

impl Brief {
    /// Stress the part may reach, MPa: the explicit limit, else the allowable over the safety
    /// factor (as `Study` reads it).
    pub fn stress_limit(&self) -> f64 {
        self.max_stress_mpa.unwrap_or(self.material.allowable_mpa / self.safety_factor.max(1e-9))
    }

    /// Thinnest wall allowed, mm.
    pub fn wall_limit(&self) -> f64 {
        self.min_wall_mm.unwrap_or(self.min_member_mm)
    }

    /// Design space volume, mm³.
    pub fn space_mm3(&self) -> f64 {
        (0..3).map(|i| (self.max[i] - self.min[i]).abs()).product()
    }

    /// How far apart two briefs are, 0 for the same problem. Discrete differences (method,
    /// objective, process kind) cost 1 each; continuous ones are log ratios of the sorted box
    /// sides, voxel, stiffness, density, allowable and peak force, each scaled so a factor of 2
    /// costs about 0.25. Order of axes does not matter: a bracket turned on its side is near.
    pub fn distance(&self, other: &Brief) -> f64 {
        let mut d = 0.0;
        if self.method != other.method {
            d += 1.0;
        }
        if self.objective != other.objective {
            d += 1.0;
        }
        if std::mem::discriminant(&self.process) != std::mem::discriminant(&other.process) {
            d += 1.0;
        }
        let sides = |b: &Brief| {
            let mut s = [0.0; 3];
            for (i, v) in s.iter_mut().enumerate() {
                *v = (b.max[i] - b.min[i]).abs();
            }
            s.sort_by(f64::total_cmp);
            s
        };
        let (a, b) = (sides(self), sides(other));
        let scale = 0.25 / 2f64.ln();
        let lr = |x: f64, y: f64| {
            let (x, y) = (x.abs().max(1e-9), y.abs().max(1e-9));
            (x / y).ln().abs() * scale
        };
        let mut sq = 0.0;
        for i in 0..3 {
            sq += lr(a[i], b[i]).powi(2);
        }
        sq += lr(self.voxel_mm, other.voxel_mm).powi(2);
        sq += lr(self.material.e_mpa, other.material.e_mpa).powi(2);
        sq += lr(self.material.density_g_mm3, other.material.density_g_mm3).powi(2);
        sq += lr(self.material.allowable_mpa, other.material.allowable_mpa).powi(2);
        // Unloaded briefs compare by geometry alone.
        if self.peak_force_n > 0.0 && other.peak_force_n > 0.0 {
            sq += lr(self.peak_force_n, other.peak_force_n).powi(2);
        } else if (self.peak_force_n > 0.0) != (other.peak_force_n > 0.0) {
            sq += 1.0;
        }
        d + sq.sqrt()
    }
}

/// MMA knobs. Mirrors the constants of `generative::solid::mma` (`ASYINIT`, `ASYINCR`,
/// `ASYDECR`) plus the move limit, which the engine fixes today and the tuner may vary.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MmaSettings {
    pub asyinit: f64,
    pub asyincr: f64,
    pub asydecr: f64,
    /// Largest move of a design variable per iteration.
    pub move_limit: f64,
}

impl Default for MmaSettings {
    fn default() -> Self {
        Self { asyinit: 0.5, asyincr: 1.2, asydecr: 0.7, move_limit: 0.2 }
    }
}

/// The réglages: how the optimiser ran. Mirrors the solver side of
/// `generative::solid::Study` (`volume_fraction`, `min_member`, `max_beta`, `tolerance`,
/// `iterations`, `robust`, `seed`, `variants`) and the fixed choices of
/// `generative::solid::optimize` (SIMP penalty 3, filter radius `max(1.5 h, 0.6 min_member)`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub volume_fraction: f64,
    /// SIMP penalty exponent.
    pub penal: f64,
    /// Density filter radius, mm.
    pub filter_radius_mm: f64,
    /// Final Heaviside sharpness; 0: plain SIMP with a density filter.
    pub max_beta: f64,
    pub tolerance: f64,
    pub iterations: usize,
    /// Robust formulation threshold shift (`Robust::delta`), none: off.
    pub robust_delta: Option<f64>,
    pub mma: MmaSettings,
    pub variants: usize,
    pub seed: u64,
}

impl Default for Settings {
    /// The engine defaults for a 1 mm voxel and a 2 mm member.
    fn default() -> Self {
        Self {
            volume_fraction: 0.2,
            penal: 3.0,
            filter_radius_mm: 1.5,
            max_beta: 16.0,
            tolerance: 0.0,
            iterations: 80,
            robust_delta: None,
            mma: MmaSettings::default(),
            variants: 1,
            seed: 1,
        }
    }
}

impl Settings {
    /// The engine defaults for a brief: the filter radius follows the voxel and the member, the
    /// volume fraction follows the volume target.
    pub fn for_brief(brief: &Brief) -> Self {
        Self {
            filter_radius_mm: (1.5 * brief.voxel_mm).max(0.6 * brief.min_member_mm),
            volume_fraction: brief.volume_target.unwrap_or(0.2),
            ..Self::default()
        }
    }
}

/// What a generation came out as, the figures the judges read. Mirrors
/// `generative::solid::Candidate` and its `Analysis` (worst case over the load cases), plus
/// `checks::MeshChecks` for the printable surface.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ResultSummary {
    pub mass_g: f64,
    pub volume_fraction: f64,
    /// Worst weighted compliance over the cases, N·mm.
    pub compliance: f64,
    /// Worst von Mises over the cases (static or dynamic), MPa.
    pub max_stress_mpa: f64,
    /// Largest nodal displacement over the cases, mm.
    pub max_displacement_mm: f64,
    /// First natural frequency, Hz.
    pub first_frequency_hz: Option<f64>,
    /// Thinnest wall measured on the surface, mm (`MeshChecks::min_wall_mm`).
    pub min_wall_mm: Option<f64>,
    /// Share of the surface overhanging beyond the limit (`MeshChecks::overhang_share`).
    pub overhang_share: Option<f64>,
    /// Separate solid bodies (`Analysis::bodies`).
    pub bodies: usize,
    /// Loads with no material under them (`Analysis::unsupported`).
    pub unsupported_loads: usize,
    /// Every limit kept, as the engine reports it (`Candidate::feasible`).
    pub feasible: bool,
    pub converged: bool,
    /// Wall time of the run, s.
    pub seconds: f64,
}
