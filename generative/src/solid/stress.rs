//! Stress tests of a finished part: its real mesh (an STL as printed) voxelised, a printed
//! (layer-aware) material, fixtures and load cases on faces, bores, patches or regions, solved
//! by the same voxel finite elements and multigrid as the generative studies ([`super::fem`],
//! [`super::mg`]), and read as von Mises stress, an interlayer index, a safety factor and the
//! largest displacement per case, with where each happens.
//!
//! The library entry point is [`stress_test`]: a mesh, a material and a [`Setup`] (explicit
//! cases, or [`Setup::Auto`]: fixtures and loads inferred from the part's bores and the assembly
//! data, [`super::stress_auto`]). [`run_study`] does the same from a JSON [`StressStudy`]. The
//! API, the JSON and the rules are documented in `docs/generative/STRESS.md`.
//!
//! Material: an FDM part is transversely isotropic about its build direction (the layers):
//! [`PrintMaterial`] holds the in-layer and through-layer moduli and strengths, rotated onto the
//! build direction (Bond transformation), so the stiffness follows the layers. Failure takes the
//! worse of two indices per element: von Mises over the in-layer yield (the strands), and the
//! quadratic interlayer traction index `sqrt((<σn>/Z)² + (τ/S)²)` on the layer plane (σn its
//! tensile normal stress, τ the shear on it; Camanho and Davila 2002, the usual delamination
//! criterion, applied to FDM layer bonds). The safety factor is one over the worse index.
//!
//! Voxel models put artificial peaks at the nodes loads and fixtures act on (a load spread over
//! a few nodes, a held edge). The governing figures leave out the elements touching those nodes
//! (`exclude_layers` rings, default one); the raw maxima are reported beside them.

use std::time::Instant;

use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use super::fem::{self, Operator};
use super::grid::unit;
use super::mg::Hierarchy;
use super::voxelize::{self, Bore, Voxels};
use super::{Grid, Mesh, Region};

// MARK: Material

/// A printed material, transversely isotropic about the build direction. MPa, g/mm³.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PrintMaterial {
    pub name: String,
    /// Young's modulus in the layer plane (along and across the strands, averaged).
    pub e_xy: f64,
    /// Young's modulus along the build direction (across the layers).
    pub e_z: f64,
    /// Poisson's ratio in the layer plane.
    pub nu_xy: f64,
    /// Poisson's ratio for a load along the build direction (in-plane contraction).
    pub nu_z: f64,
    /// Shear modulus on planes that contain the build direction.
    pub g_z: f64,
    pub density: f64,
    /// Yield (or design) strength in the layer plane.
    pub yield_xy: f64,
    /// Interlayer tensile strength (layer bond).
    pub yield_z: f64,
    /// Interlayer shear strength.
    pub shear_z: f64,
    /// Where the values come from.
    #[serde(default)]
    pub source: String,
    /// Critical distance L of the theory of critical distances, mm (point method: the index
    /// is read L / 2 under the surface at the hot spot); 0: the voxel peak is judged.
    #[serde(default)]
    pub critical_distance: f64,
}

impl PrintMaterial {
    /// The built-in printed materials: `PETG`, `PLA+`, `TPU 95A`, `TPU 85A`, `PETG isotropic`.
    pub fn presets() -> Vec<PrintMaterial> {
        vec![
            PrintMaterial {
                name: "PETG".into(),
                e_xy: 2000.0,
                e_z: 1700.0,
                nu_xy: 0.38,
                nu_z: 0.35,
                g_z: 650.0,
                density: 1.27e-3,
                yield_xy: 45.0,
                yield_z: 27.0,
                shear_z: 24.0,
                source: "PETG filament data sheets (Prusament PETG: tensile yield 47 MPa, modulus about 2.0 GPa, printed XY); interlayer tensile 0.6 x in-layer and modulus 0.85 x after Ahn et al. 2002 (Rapid Prototyping J. 8(4)) and Kovan et al. 2017 (FDM z-strength 50 to 70 % of XY); interlayer shear assumed 0.9 x interlayer tensile. Critical distance (static TCD, Susmel and Taylor): L = (1 / pi) (K_Ic / sigma_0)^2 with sigma_0 the in-layer strength (45 MPa, sigma_0 = UTS for a linear-elastic printed polymer, Ahmed and Susmel 2018) and K_Ic 1.9 MPa m^0.5 (printed PETG 1.81 to 2.09 MPa m^0.5, Polymers 11 (2019) 1220): 0.57 mm.".into(),
                critical_distance: 0.57,
            },
            PrintMaterial {
                name: "PLA+".into(),
                e_xy: 3300.0,
                e_z: 2800.0,
                nu_xy: 0.35,
                nu_z: 0.33,
                g_z: 1050.0,
                density: 1.24e-3,
                yield_xy: 52.0,
                yield_z: 30.0,
                shear_z: 26.0,
                source: "PLA+ filament data sheets (eSun PLA+: tensile 52 to 60 MPa, modulus 3.3 GPa printed); interlayer 0.58 x in-layer (Torre et al. 2020, PLA z-axis 40 to 60 % of XY; Ahn et al. 2002), shear assumed 0.85 x interlayer. Critical distance L = (1 / pi) (K_Ic / sigma_0)^2 with K_Ic 3.7 MPa m^0.5 for printed PLA and sigma_0 52 MPa: 1.6 mm (Ahmed and Susmel 2018, Fatigue Fract Eng Mater Struct 41: 2071, who fit L = 4.6 mm on their PLA notches).".into(),
                critical_distance: 1.6,
            },
            PrintMaterial {
                name: "TPU 95A".into(),
                e_xy: 26.0,
                e_z: 22.0,
                nu_xy: 0.45,
                nu_z: 0.45,
                g_z: 8.0,
                density: 1.21e-3,
                yield_xy: 8.0,
                yield_z: 5.5,
                shear_z: 5.0,
                source: "TPU 95A data sheets (Ninjatek Cheetah / Prusament TPU: secant modulus about 26 MPa, tensile 30 to 40 MPa at break); design stress taken at 30 % strain (about 8 MPa), interlayer 0.7 x. Linear elasticity on an elastomer: a screening figure only.".into(),
                critical_distance: 0.0,
            },
            PrintMaterial {
                name: "TPU 85A".into(),
                e_xy: 12.0,
                e_z: 10.0,
                nu_xy: 0.45,
                nu_z: 0.45,
                g_z: 3.5,
                density: 1.19e-3,
                yield_xy: 4.0,
                yield_z: 2.8,
                shear_z: 2.5,
                source: "TPU 85A data sheets (Ninjatek NinjaFlex 85A: tensile modulus 12 MPa, tensile 26 MPa at 660 % elongation); design stress taken at 30 % strain (about 4 MPa), interlayer 0.7 x. Linear elasticity on an elastomer: a screening figure only.".into(),
                critical_distance: 0.0,
            },
        ]
    }

    /// A preset by name (case and spaces ignored: "petg", "pla+", "tpu", "tpu 95a").
    pub fn preset(name: &str) -> Option<PrintMaterial> {
        let key: String = name.to_lowercase().chars().filter(|c| !c.is_whitespace()).collect();
        let all = Self::presets();
        all.iter().find(|m| m.name.to_lowercase().replace(' ', "") == key).cloned().or_else(|| {
            if key.starts_with("tpu") {
                all.into_iter().find(|m| m.name.starts_with("TPU"))
            } else if key.starts_with("pla") {
                all.into_iter().find(|m| m.name.starts_with("PLA"))
            } else if key.starts_with("petg") {
                all.into_iter().find(|m| m.name == "PETG")
            } else {
                None
            }
        })
    }

    /// The same values in every direction (a moulded or machined part).
    pub fn isotropic(name: &str, e: f64, nu: f64, density: f64, strength: f64) -> PrintMaterial {
        PrintMaterial {
            name: name.into(),
            e_xy: e,
            e_z: e,
            nu_xy: nu,
            nu_z: nu,
            g_z: e / (2.0 * (1.0 + nu)),
            density,
            yield_xy: strength,
            yield_z: strength,
            shear_z: strength / 3f64.sqrt(),
            source: String::new(),
            critical_distance: 0.0,
        }
    }

    /// Why the values cannot be used, if they cannot.
    pub fn check(&self) -> Result<(), String> {
        let pos = [self.e_xy, self.e_z, self.g_z, self.density, self.yield_xy, self.yield_z, self.shear_z];
        if pos.iter().any(|v| !(v.is_finite() && *v > 0.0)) {
            return Err(format!("material {}: moduli, density and strengths must be positive", self.name));
        }
        let d = self.local_elasticity();
        if !positive_definite(&d) {
            return Err(format!("material {}: the elastic constants are not physical (Poisson's ratios too high)", self.name));
        }
        Ok(())
    }

    /// Elasticity in the material frame (1, 2 in the layer, 3 the build direction), Voigt xx yy
    /// zz xy yz zx with engineering shears.
    pub fn local_elasticity(&self) -> [[f64; 6]; 6] {
        let (e1, e3, n12, n31) = (self.e_xy, self.e_z, self.nu_xy, self.nu_z);
        // Compliance of the normal block.
        let s = [[1.0 / e1, -n12 / e1, -n31 / e3], [-n12 / e1, 1.0 / e1, -n31 / e3], [-n31 / e3, -n31 / e3, 1.0 / e3]];
        let c = invert3(s);
        let mut d = [[0.0; 6]; 6];
        for i in 0..3 {
            for j in 0..3 {
                d[i][j] = c[i][j];
            }
        }
        d[3][3] = e1 / (2.0 * (1.0 + n12));
        d[4][4] = self.g_z;
        d[5][5] = self.g_z;
        d
    }

    /// Elasticity in the world frame for layers normal to `build`.
    pub fn elasticity(&self, build: [f64; 3]) -> [[f64; 6]; 6] {
        let r = material_frame(build);
        let t = strain_rotation(&r);
        let dl = self.local_elasticity();
        // σ_g = Tᵀ D_l T ε_g.
        let mut out = [[0.0; 6]; 6];
        for i in 0..6 {
            for j in 0..6 {
                let mut s = 0.0;
                for a in 0..6 {
                    for b in 0..6 {
                        s += t[a][i] * dl[a][b] * t[b][j];
                    }
                }
                out[i][j] = s;
            }
        }
        for i in 0..6 {
            for j in 0..i {
                let m = 0.5 * (out[i][j] + out[j][i]);
                out[i][j] = m;
                out[j][i] = m;
            }
        }
        out
    }

    /// Failure indices of a world-frame stress (Voigt, MPa) for layers normal to the material
    /// frame `r` ([`material_frame`]): (von Mises / in-layer yield, interlayer index).
    pub fn indices(&self, s: &[f64; 6], r: &[[f64; 3]; 3]) -> (f64, f64) {
        let vm = fem::von_mises_grad(s).0;
        // Traction on the layer plane: t = σ n, n = the build direction (row 2 of r).
        let n = r[2];
        let sig = [[s[0], s[3], s[5]], [s[3], s[1], s[4]], [s[5], s[4], s[2]]];
        let t: [f64; 3] = std::array::from_fn(|i| (0..3).map(|j| sig[i][j] * n[j]).sum());
        let sn = t[0] * n[0] + t[1] * n[1] + t[2] * n[2];
        let tau2 = (t[0] * t[0] + t[1] * t[1] + t[2] * t[2] - sn * sn).max(0.0);
        let inter = ((sn.max(0.0) / self.yield_z).powi(2) + tau2 / (self.shear_z * self.shear_z)).sqrt();
        (vm / self.yield_xy, inter)
    }
}

fn invert3(m: [[f64; 3]; 3]) -> [[f64; 3]; 3] {
    let det = m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1]) - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0]) + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0]);
    let mut o = [[0.0; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            let (a, b) = ((j + 1) % 3, (j + 2) % 3);
            let (c, d) = ((i + 1) % 3, (i + 2) % 3);
            o[i][j] = (m[a][c] * m[b][d] - m[a][d] * m[b][c]) / det;
        }
    }
    o
}

fn positive_definite(d: &[[f64; 6]; 6]) -> bool {
    // Cholesky.
    let mut l = [[0.0; 6]; 6];
    for i in 0..6 {
        for j in 0..=i {
            let s: f64 = (0..j).map(|k| l[i][k] * l[j][k]).sum();
            if i == j {
                let v = d[i][i] - s;
                if !(v > 0.0) {
                    return false;
                }
                l[i][i] = v.sqrt();
            } else {
                l[i][j] = (d[i][j] - s) / l[j][j];
            }
        }
    }
    true
}

/// Rows: the material axes in world coordinates; row 2 is the build direction.
pub fn material_frame(build: [f64; 3]) -> [[f64; 3]; 3] {
    let z = unit(build);
    let z = if z.iter().all(|v| v.is_finite()) && z != [0.0; 3] { z } else { [0.0, 0.0, 1.0] };
    // Keep x when it is not along the build direction.
    let pick = if z[0].abs() < 0.9 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
    let d = pick[0] * z[0] + pick[1] * z[1] + pick[2] * z[2];
    let x = unit([pick[0] - d * z[0], pick[1] - d * z[1], pick[2] - d * z[2]]);
    let y = [z[1] * x[2] - z[2] * x[1], z[2] * x[0] - z[0] * x[2], z[0] * x[1] - z[1] * x[0]];
    [x, y, z]
}

/// The engineering-strain rotation `ε_local = T ε_world` for the frame `r`.
fn strain_rotation(r: &[[f64; 3]; 3]) -> [[f64; 6]; 6] {
    // Voigt index to tensor pair.
    const P: [(usize, usize); 6] = [(0, 0), (1, 1), (2, 2), (0, 1), (1, 2), (2, 0)];
    let mut t = [[0.0; 6]; 6];
    for (col, &(a, b)) in P.iter().enumerate() {
        // Unit engineering strain in component `col`: tensor with 1 on (a, a), or 1/2 on (a, b)
        // and (b, a).
        let mut e = [[0.0; 3]; 3];
        if a == b {
            e[a][a] = 1.0;
        } else {
            e[a][b] = 0.5;
            e[b][a] = 0.5;
        }
        // e' = r e rᵀ
        let mut ep = [[0.0; 3]; 3];
        for i in 0..3 {
            for j in 0..3 {
                let mut s = 0.0;
                for k in 0..3 {
                    for l in 0..3 {
                        s += r[i][k] * e[k][l] * r[j][l];
                    }
                }
                ep[i][j] = s;
            }
        }
        for (row, &(i, j)) in P.iter().enumerate() {
            t[row][col] = if i == j { ep[i][i] } else { 2.0 * ep[i][j] };
        }
    }
    t
}

// MARK: Study

/// Where a fixture or load acts on the part, world mm.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Target {
    /// The part's surface inside a region.
    Region { region: Region },
    /// A round bore's wall: the material within one voxel of the circle of `radius` about the
    /// axis from `base` for `length`.
    Bore { base: [f64; 3], axis: [f64; 3], radius: f64, length: f64 },
    /// Faces of the input mesh picked by points on them: each grows over the connected
    /// triangles whose normal is within `angle` degrees of the picked one.
    Faces {
        seeds: Vec<[f64; 3]>,
        #[serde(default = "face_angle")]
        angle: f64,
    },
    /// The surface within `radius` of a point (a contact patch).
    Patch { center: [f64; 3], radius: f64 },
    /// The surface within `depth` of the plane through `point` facing `normal`, on its back
    /// side (the end of a part, held where it mounts).
    Slab { point: [f64; 3], normal: [f64; 3], depth: f64 },
    /// The surface within `reach` of any of `points`: the face another part rests on (a
    /// shell's inside on its core, sampled from the core's mesh in this part's frame).
    Near {
        points: Vec<[f64; 3]>,
        #[serde(default = "near_reach")]
        reach: f64,
    },
    /// The arc of contact of a cord wrapped on a drum: the outermost surface under the circle
    /// of `radius` about the axis through `center`, `width` wide along the axis, within
    /// `half_angle` degrees of `toward` (the side the cord lies on). When no surface lies within
    /// a voxel and a half of the circle the search widens to 3 mm inside it and 3 mm outside;
    /// past that the arc selects nothing (the load fails, it is not moved onto one node).
    Arc { center: [f64; 3], axis: [f64; 3], radius: f64, width: f64, toward: [f64; 3], half_angle: f64 },
}

fn face_angle() -> f64 {
    25.0
}

fn near_reach() -> f64 {
    0.6
}

impl Target {
    pub fn bore(b: &Bore) -> Target {
        Target::Bore { base: b.base, axis: b.axis, radius: b.radius, length: b.length }
    }

    /// A point that stands for the target (for reports and glyphs).
    pub fn center(&self) -> [f64; 3] {
        match self {
            Target::Region { region } => region.center(),
            Target::Bore { base, axis, length, .. } => {
                let a = unit(*axis);
                std::array::from_fn(|i| base[i] + a[i] * length / 2.0)
            }
            Target::Faces { seeds, .. } => {
                let n = seeds.len().max(1) as f64;
                std::array::from_fn(|i| seeds.iter().map(|s| s[i]).sum::<f64>() / n)
            }
            Target::Patch { center, .. } | Target::Slab { point: center, .. } => *center,
            Target::Near { points, .. } => {
                let n = points.len().max(1) as f64;
                std::array::from_fn(|i| points.iter().map(|s| s[i]).sum::<f64>() / n)
            }
            Target::Arc { center, axis, radius, toward, .. } => {
                let t = arc_frame(*axis, *toward).1;
                std::array::from_fn(|i| center[i] + radius * t[i])
            }
        }
    }
}

/// The true surface area a voxel surface node stands for, relative, on a face of unit normal
/// `n`: a face across the grid is a staircase whose node count per mm2 of true face grows as
/// |nx| + |ny| + |nz|, so a pressure spread node by node is weighted by its inverse.
fn stair_area(n: [f64; 3]) -> f64 {
    1.0 / (n[0].abs() + n[1].abs() + n[2].abs()).max(1.0)
}

/// The axis and the unit direction across it toward `toward`, for an arc target.
fn arc_frame(axis: [f64; 3], toward: [f64; 3]) -> ([f64; 3], [f64; 3]) {
    let a = unit(axis);
    let s = toward[0] * a[0] + toward[1] * a[1] + toward[2] * a[2];
    (a, unit([toward[0] - s * a[0], toward[1] - s * a[1], toward[2] - s * a[2]]))
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Fixture {
    #[serde(default)]
    pub name: String,
    pub target: Target,
    /// Held axes x, y, z.
    #[serde(default = "all_axes")]
    pub fix: [bool; 3],
    /// A secondary hold (another pin, a screw hole) that may miss the part: when it lands on no
    /// surface it holds nothing instead of failing the case.
    #[serde(default)]
    pub optional: bool,
}

fn all_axes() -> [bool; 3] {
    [true; 3]
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Load {
    /// A force spread evenly over the target's surface nodes, N.
    Force { target: Target, force: [f64; 3] },
    /// A pin pushing on a bore (or any target): the force spread over the nodes facing it,
    /// each in proportion to the cosine between the force and its direction from the axis (or
    /// target centre), N.
    Bearing { target: Target, force: [f64; 3] },
    /// A pressure on picked faces, along each triangle's inward normal, MPa.
    Pressure { target: Target, pressure: f64 },
    /// A cord wrapped on a drum (an [`Target::Arc`]): the resultant `force` spread as a uniform
    /// pressure over the arc of contact, each node pushed toward the axis, N. The forces meet
    /// on the axis, so the resultant acts through the drum's centre as the cord's does.
    Wrap { target: Target, force: [f64; 3] },
    /// A moment about `axis` as tangential nodal forces on the target, N mm: a pure couple
    /// (the forces sum to zero), taken about the axis through the loaded nodes' centroid, which
    /// is `center` on a whole bore; a target off to one side of `center` gets no net force.
    Torque { target: Target, center: [f64; 3], axis: [f64; 3], moment: f64 },
}

impl Load {
    pub fn target(&self) -> &Target {
        match self {
            Load::Force { target, .. } | Load::Bearing { target, .. } | Load::Pressure { target, .. } | Load::Torque { target, .. } | Load::Wrap { target, .. } => target,
        }
    }
}

/// Loads applied together, on the fixtures of the case (or the study's when it has none).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Case {
    pub name: String,
    /// Why this case, in words (an inferred case says which rule made it).
    pub note: String,
    pub fixtures: Vec<Fixture>,
    pub loads: Vec<Load>,
    /// Body acceleration, mm/s² (a drop's deceleration, gravity `[0, 0, -9810]`).
    pub acceleration: Option<[f64; 3]>,
}

/// What to load the part with.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum Setup {
    /// Cases given in full; `fixtures` hold every case that names none of its own.
    Cases {
        #[serde(default)]
        fixtures: Vec<Fixture>,
        cases: Vec<Case>,
    },
    /// Fixtures and loads inferred from the part's geometry and the assembly data.
    Auto(super::stress_auto::AutoInput),
}

/// How the part is modelled.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    /// Voxel edge, mm; none: from `target_elements`.
    pub voxel: Option<f64>,
    /// Solid voxels aimed for when the edge is chosen.
    pub target_elements: usize,
    /// Smallest voxel edge chosen, mm.
    pub min_voxel: f64,
    /// Build direction (layers normal to it), in the mesh frame.
    pub build: [f64; 3],
    /// Safety factor the part must keep.
    pub safety_target: f64,
    /// Element rings around loaded and held nodes left out of the governing figures.
    pub exclude_layers: usize,
    /// Relative residual of the solves.
    pub tolerance: f64,
    /// Smallest area a force acts on, mm²: a force whose target catches fewer surface nodes is
    /// spread over the nearest ones that cover it (a load on one voxel node is a point load, and
    /// its stress grows without bound as the voxels shrink).
    pub min_contact_mm2: f64,
    /// Sparse infill under a solid skin; none: the part is solid.
    pub infill: Option<Infill>,
    /// A case held on one pin only is ill posed when a turn about that pin's axis explains more
    /// than this share of its displacement field (1 - |u - u_turn|^2 / |u|^2): the part turns
    /// about a fixture that cannot hold a turn, and the stress there is the price of the turn,
    /// not of the walls carrying the load.
    pub pivot_share_limit: f64,
    /// Thin walls solved again in a box round the critical point at a finer voxel (a submodel
    /// driven by the part's displacements on the box's faces); none: off.
    pub refine: Option<Refine>,
    /// Only the cases whose name contains one of these (every case when empty).
    pub only_cases: Vec<String>,
    /// Judge the index by the theory of critical distances (the material's
    /// `critical_distance`) instead of the voxel peak; the peak is kept as
    /// `peak_safety_factor`.
    #[serde(default = "yes_tcd")]
    pub tcd: bool,
}

fn yes_tcd() -> bool {
    true
}

impl Default for Options {
    fn default() -> Self {
        Self { voxel: None, target_elements: 250_000, min_voxel: 0.3, build: [0.0, 0.0, 1.0], safety_target: 2.0, exclude_layers: 1, tolerance: 1e-6, min_contact_mm2: 4.0, infill: None, pivot_share_limit: 0.8, refine: None, only_cases: Vec::new(), tcd: true }
    }
}

/// When and how thin walls are solved again (see [`Options::refine`]). A case under `below`
/// times the safety target whose critical point sits in a wall fewer than `wall_voxels` voxels
/// thick (the shortest chord through the solid there, over 13 directions) is solved again in a
/// cube round that point, with voxels `wall_voxels` times finer than the wall. The cube's cut
/// faces take the part's displacements (trilinear from its grid); the case's own loads and
/// holds inside it are applied again on the fine voxels (a load partly inside is scaled by the
/// share of its nodes inside); the fine stresses are judged away from the cut faces. The case
/// keeps the lower of the fine figure and the coarse one outside the judged cubes; the next
/// cube goes where the coarse field still governs.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Refine {
    /// Voxels the wall must have through it.
    pub wall_voxels: f64,
    /// Cases under this many times the safety target are checked.
    pub below: f64,
    /// Smallest half side of the cube, mm.
    pub half_box: f64,
    /// Smallest half side of the cube, in walls.
    pub half_walls: f64,
    /// Most voxels in a cube.
    pub max_cells: usize,
    /// Smallest fine voxel, mm.
    pub min_voxel: f64,
    /// Cubes per case at most.
    pub boxes: usize,
    /// Also solve each cube at a second voxel, 1.5 times finer (down to half the smallest voxel,
    /// else 1.5 times coarser), and report both (a convergence check). A checked cube whose two
    /// figures differ by more than `agree` (a share) is not used: the stress there depends on
    /// the voxel (a sharp corner, a knife edge), and the part grid's figure stands.
    pub check: bool,
    pub agree: f64,
}

impl Default for Refine {
    fn default() -> Self {
        Self { wall_voxels: 6.0, below: 1.5, half_box: 6.0, half_walls: 3.0, max_cells: 2_000_000, min_voxel: 0.1, boxes: 2, check: false, agree: 0.10 }
    }
}

/// One cube solved again at a finer voxel.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Submodel {
    /// Centre (the coarse critical point) and half side, mm.
    pub center: [f64; 3],
    pub half: f64,
    /// Fine voxel, mm, and the judged box (the cube less a band at its cut faces; a face on
    /// the part's own surface keeps no band), with its smallest half side.
    pub voxel: f64,
    pub judged_half: f64,
    pub judged_min: [f64; 3],
    pub judged_max: [f64; 3],
    /// The wall at the centre on the part's grid, mm and voxels.
    pub wall_mm: f64,
    pub wall_voxels: f64,
    /// The coarse figure there.
    pub coarse_safety_factor: f64,
    /// The fine figures (`safety_factor` by the critical distance when the material has one,
    /// `peak_safety_factor` at the worst voxel).
    pub safety_factor: f64,
    #[serde(default)]
    pub peak_safety_factor: f64,
    pub mode: String,
    pub critical_at: [f64; 3],
    pub max_von_mises: f64,
    /// The same cube at the second voxel (1.5 times finer, or coarser at the smallest voxel),
    /// when checked.
    pub finer_voxel: Option<f64>,
    pub finer_safety_factor: Option<f64>,
    pub finer_critical_at: Option<[f64; 3]>,
    /// Checked: whether the two figures agree within `Refine::agree` (the cube is used only
    /// then); unchecked: none (the cube is used).
    pub converged: Option<bool>,
    /// Loads of the case inside the cube, and those only partly inside (scaled).
    pub loads_inside: usize,
    pub loads_scaled: Vec<String>,
    pub warnings: Vec<String>,
}

/// A printed part's sparse interior: material deeper than `skin` (walls, top and bottom layers)
/// is infill of relative `density`, modelled as a homogeneous solid whose stiffness and strength
/// fall as density to a power (cellular solids, Gibson and Ashby: 1 for stretch-dominated
/// lattices, 2 for bending-dominated foams; gyroid and grid infill fall between, about 1.5).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Infill {
    /// Solid skin depth, mm.
    pub skin: f64,
    /// Infill volume fraction, 0 to 1.
    pub density: f64,
    #[serde(default = "infill_exponent")]
    pub stiffness_exponent: f64,
    #[serde(default = "infill_exponent")]
    pub strength_exponent: f64,
}

fn infill_exponent() -> f64 {
    1.5
}

impl Infill {
    /// Relative stiffness and strength of the infill.
    pub fn factors(&self) -> (f64, f64) {
        let r = self.density.clamp(0.01, 1.0);
        (r.powf(self.stiffness_exponent), r.powf(self.strength_exponent))
    }
}

/// A stress test as JSON: the part (an STL path, or a mesh inline), its material (a preset name
/// or the values), the setup and the options.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StressStudy {
    #[serde(default)]
    pub name: String,
    /// STL file; relative paths read from the study file's folder (the CLI) or the working one.
    #[serde(default)]
    pub mesh_path: Option<String>,
    #[serde(default)]
    pub mesh: Option<Mesh>,
    pub material: MaterialSpec,
    pub setup: Setup,
    #[serde(default)]
    pub options: Options,
}

/// A preset by name, or the values.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum MaterialSpec {
    Preset(String),
    Values(PrintMaterial),
}

impl MaterialSpec {
    pub fn resolve(&self) -> Result<PrintMaterial, String> {
        match self {
            MaterialSpec::Preset(n) => PrintMaterial::preset(n).ok_or_else(|| format!("no material preset \"{n}\" (PETG, PLA+, TPU 95A)")),
            MaterialSpec::Values(m) => Ok(m.clone()),
        }
    }
}

// MARK: Results

/// The safety factor reported when a case leaves the part (nearly) unstressed: JSON has no
/// infinity.
pub const SF_CAP: f64 = 999.0;

/// One case solved.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CaseResult {
    pub name: String,
    pub note: String,
    /// Worst von Mises, MPa (elements next to loads and fixtures left out).
    pub max_von_mises: f64,
    /// Worst von Mises over every element, MPa.
    pub max_von_mises_raw: f64,
    /// Where the worst von Mises is (element centre, mesh frame mm).
    pub von_mises_at: [f64; 3],
    /// Worst interlayer index (1 = the layer bond fails).
    pub max_interlayer: f64,
    /// Worst of von Mises over the in-layer yield and the interlayer index.
    pub utilisation: f64,
    /// 1 / utilisation: the judged figure (the critical-distance figure when the material has
    /// a critical distance, else the voxel peak).
    pub safety_factor: f64,
    /// 1 / the voxel peak of the index (for information when the critical distance judges).
    #[serde(default)]
    pub peak_safety_factor: f64,
    /// Where the voxel peak is.
    #[serde(default)]
    pub peak_at: [f64; 3],
    /// The critical distance used, mm (0: the voxel peak judges).
    #[serde(default)]
    pub critical_distance: f64,
    /// "in_layer" or "interlayer": which index governs.
    pub mode: String,
    /// Where the governing index peaks.
    pub critical_at: [f64; 3],
    /// Largest nodal displacement, mm, and where.
    pub max_displacement: f64,
    pub displacement_at: [f64; 3],
    /// Net force applied on free nodes, N, and what was asked.
    pub applied: [f64; 3],
    pub requested: [f64; 3],
    pub iterations: usize,
    pub residual: f64,
    pub warnings: Vec<String>,
    /// Share of the displacement field a rigid motion (translation plus small rotation) fits.
    #[serde(default)]
    pub rigid_share: f64,
    /// The fitted rigid rotation, degrees.
    #[serde(default)]
    pub rigid_rotation_deg: f64,
    /// Held on one pin only: the share of the displacement field a turn about it explains.
    #[serde(default)]
    pub pivot_share: f64,
    /// Why the case is ill posed (a near-singular stiffness, a displacement field that is
    /// mostly a rigid rotation); none: the case is well posed. An ill-posed case fails.
    #[serde(default)]
    pub ill_posed: Option<String>,
    /// Thin walls solved again at a finer voxel (see [`Options::refine`]), in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub submodels: Vec<Submodel>,
    /// The safety factor on the part's own grid, before the submodels.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coarse_safety_factor: Option<f64>,
    /// How the refinement rule read the case (resolved wall, cubes solved, why it stopped).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refine_note: Option<String>,
}

/// A fixture or load the auto mode chose, for a person to check.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Inferred {
    pub case: String,
    /// "fixture" or "load".
    pub kind: String,
    /// What and where, in words with numbers.
    pub what: String,
    /// The rule that made it.
    pub rule: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct StressReport {
    pub name: String,
    pub material: String,
    pub build: [f64; 3],
    pub voxel: f64,
    pub grid: [usize; 3],
    /// Solid voxels analysed.
    pub elements: usize,
    /// Solid voxel volume over the mesh volume.
    pub fill: f64,
    pub mesh_mm3: f64,
    pub open_columns: usize,
    /// Solid pieces in the voxels, and the volume of those no fixture holds (left out).
    pub pieces: usize,
    pub floating_mm3: f64,
    pub bores: Vec<Bore>,
    pub inferred: Vec<Inferred>,
    pub cases: Vec<CaseResult>,
    pub min_safety_factor: f64,
    pub governing_case: String,
    pub safety_target: f64,
    /// Every case keeps the safety target.
    pub passed: bool,
    pub seconds: f64,
    pub warnings: Vec<String>,
    /// Share of the solid modelled as sparse infill (0 when solid).
    #[serde(default)]
    pub infill_fraction: f64,
}

/// The report plus the fields on the input mesh's vertices, per case.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StressResult {
    pub report: StressReport,
    pub mesh: Mesh,
    /// Per case, per vertex: von Mises, MPa.
    pub von_mises: Vec<Vec<f32>>,
    /// Per case, per vertex: utilisation (1 / safety factor).
    pub utilisation: Vec<Vec<f32>>,
}

impl StressResult {
    /// Per vertex, the worst over the cases.
    pub fn worst(field: &[Vec<f32>]) -> Vec<f32> {
        let n = field.first().map_or(0, |f| f.len());
        (0..n).map(|i| field.iter().map(|f| f[i]).fold(0.0, f32::max)).collect()
    }
}

/// Where a running test is.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct StressProgress {
    pub stage: String,
    pub case: usize,
    pub cases: usize,
    pub fraction: f64,
}

// MARK: Running

/// Runs a stress test on `mesh` (closed, mesh frame mm).
pub fn stress_test(mesh: &Mesh, material: &PrintMaterial, setup: &Setup, options: &Options) -> Result<StressResult, String> {
    stress_test_with(mesh, material, setup, options, &mut |_| true)
}

/// Runs a [`StressStudy`] (relative mesh paths from `dir`).
pub fn run_study(study: &StressStudy, dir: Option<&std::path::Path>) -> Result<StressResult, String> {
    let mesh = match (&study.mesh, &study.mesh_path) {
        (Some(m), _) => m.clone(),
        (None, Some(p)) => {
            let path = std::path::Path::new(p);
            let path = match dir {
                Some(d) if path.is_relative() => d.join(path),
                _ => path.to_path_buf(),
            };
            voxelize::load_stl(&path)?
        }
        (None, None) => return Err("the study names no mesh (mesh_path or mesh)".into()),
    };
    let material = study.material.resolve()?;
    let mut r = stress_test(&mesh, &material, &study.setup, &study.options)?;
    if !study.name.is_empty() {
        r.report.name = study.name.clone();
    }
    Ok(r)
}

/// [`stress_test`], reporting progress; when `report` answers false the run stops with
/// [`super::CANCELLED`].
pub fn stress_test_with(mesh: &Mesh, material: &PrintMaterial, setup: &Setup, options: &Options, report: &mut dyn FnMut(&StressProgress) -> bool) -> Result<StressResult, String> {
    let t0 = Instant::now();
    material.check()?;
    if !(options.safety_target.is_finite() && options.safety_target > 0.0) {
        return Err("the safety target must be positive".into());
    }
    let mut go = |stage: &str, case: usize, cases: usize, fraction: f64| -> Result<(), String> {
        if report(&StressProgress { stage: stage.into(), case, cases, fraction }) { Ok(()) } else { Err(super::CANCELLED.into()) }
    };
    go("voxelising", 0, 0, 0.0)?;
    let h = options.voxel.unwrap_or_else(|| voxelize::auto_voxel(mesh, options.target_elements, options.min_voxel));
    let vox = voxelize::voxelize(mesh, h)?;
    let grid = vox.grid;
    let mut warnings = Vec::new();
    if vox.open_columns > 0 {
        warnings.push(format!("the mesh is not closed: {} voxel columns skipped", vox.open_columns));
    }
    if vox.fill() < 0.9 || vox.fill() > 1.1 {
        warnings.push(format!("the voxels hold {:.0} % of the mesh volume at {:.2} mm: thin walls are lost; use a smaller voxel", 100.0 * vox.fill(), h));
    }
    let bores = voxelize::find_bores(&grid, &vox.solid, 0.6 * h.max(0.4), 8.0);
    let (fixtures, cases, inferred) = match setup {
        Setup::Cases { fixtures, cases } => (fixtures.clone(), cases.clone(), Vec::new()),
        Setup::Auto(input) => {
            let a = super::stress_auto::infer(mesh, &vox, &bores, input)?;
            (Vec::new(), a.cases, a.inferred)
        }
    };
    let cases: Vec<Case> = if options.only_cases.is_empty() { cases } else { cases.into_iter().filter(|c| options.only_cases.iter().any(|n| c.name.contains(n.as_str()))).collect() };
    if cases.is_empty() {
        return Err("no load case".into());
    }
    let ctx = Context::new(mesh, &vox, options, material, false);
    let ncases = cases.len();
    let mut results = Vec::with_capacity(ncases);
    let mut vm_fields = Vec::with_capacity(ncases);
    let mut ut_fields = Vec::with_capacity(ncases);
    let mut floating_mm3: f64 = 0.0;
    let (labels, npieces) = voxelize::pieces(&grid, &vox.solid);
    // Cases sharing fixtures share one factorisation.
    let mut cache: Option<(Vec<Fixture>, Prepared)> = None;
    for (ci, case) in cases.iter().enumerate() {
        go("solving", ci, ncases, ci as f64 / ncases as f64)?;
        let fx = if case.fixtures.is_empty() { fixtures.clone() } else { case.fixtures.clone() };
        if fx.is_empty() {
            return Err(format!("case \"{}\" has no fixture: nothing holds the part", case.name));
        }
        if cache.as_ref().is_none_or(|(f, _)| *f != fx) {
            match ctx.prepare(&fx, &labels, npieces) {
                Ok(p) => cache = Some((fx.clone(), p)),
                Err(why) => {
                    // A hold that lands nowhere: the case is not solved and fails as ill posed
                    // (it is not held on the nearest node instead).
                    cache = None;
                    let nv = mesh.positions.len() / 3;
                    let msg = format!("not solved: {why}");
                    results.push(CaseResult { name: case.name.clone(), note: case.note.clone(), safety_factor: SF_CAP, warnings: vec![format!("ill posed: {msg}")], ill_posed: Some(msg), ..Default::default() });
                    vm_fields.push(vec![0.0; nv]);
                    ut_fields.push(vec![0.0; nv]);
                    continue;
                }
            }
        }
        let prep = &cache.as_ref().ok_or("no fixtures")?.1;
        floating_mm3 = floating_mm3.max(prep.floating_mm3);
        let mut sv = ctx.solve_full(case, prep, None, None, true)?;
        if let Some(rf) = options.refine {
            if sv.res.ill_posed.is_none() && sv.res.safety_factor < rf.below * options.safety_target {
                go("refining", ci, ncases, ci as f64 / ncases as f64)?;
                ctx.refine(case, &fx, prep, &mut sv, &rf);
            }
        }
        let (res, vm, ut) = (sv.res, sv.vm_v, sv.ut_v);
        results.push(res);
        vm_fields.push(vm);
        ut_fields.push(ut);
    }
    go("mapping", ncases, ncases, 1.0)?;
    let (gi, worst) = results.iter().enumerate().min_by(|a, b| a.1.safety_factor.total_cmp(&b.1.safety_factor)).map(|(i, r)| (i, r.safety_factor)).unwrap_or((0, SF_CAP));
    if floating_mm3 > 0.0 {
        warnings.push(format!("{floating_mm3:.0} mm3 of solid is not joined to any fixture and was left out"));
    }
    let ill: Vec<&str> = results.iter().filter(|r| r.ill_posed.is_some()).map(|r| r.name.as_str()).collect();
    let ill_posed = !ill.is_empty();
    if ill_posed {
        warnings.push(format!("{} ill-posed case(s), failed: {}", ill.len(), ill.join(", ")));
    }
    let report = StressReport {
        name: String::new(),
        material: material.name.clone(),
        build: unit(options.build),
        voxel: h,
        grid: grid.n,
        elements: vox.solid.iter().filter(|&&s| s).count(),
        fill: vox.fill(),
        mesh_mm3: vox.mesh_mm3,
        open_columns: vox.open_columns,
        pieces: npieces,
        floating_mm3,
        bores,
        inferred,
        governing_case: results.get(gi).map(|r| r.name.clone()).unwrap_or_default(),
        min_safety_factor: worst,
        safety_target: options.safety_target,
        passed: worst >= options.safety_target && !ill_posed,
        cases: results,
        seconds: t0.elapsed().as_secs_f64(),
        warnings,
        infill_fraction: {
            let solid = vox.solid.iter().filter(|&&s| s).count().max(1) as f64;
            ctx.stiff.iter().zip(&vox.solid).filter(|(k, s)| **s && **k < 1.0).count() as f64 / solid
        },
    };
    Ok(StressResult { report, mesh: mesh.clone(), von_mises: vm_fields, utilisation: ut_fields })
}

/// What every case of one part shares.
/// Per element stiffness and strength factors: 1 within `skin` of the surface (by voxel faces
/// to the outside), the infill's below.
fn infill_factors(vox: &Voxels, infill: Option<Infill>, cut: bool) -> (Vec<f64>, Vec<f64>) {
    let g = vox.grid;
    let n = g.elements();
    let Some(inf) = infill.filter(|i| i.density < 1.0) else { return (vec![1.0; n], vec![1.0; n]) };
    let (ks, ss) = inf.factors();
    // Depth in voxels from the outside, breadth first over face neighbours.
    let mut depth = vec![u32::MAX; n];
    let mut queue = std::collections::VecDeque::new();
    let nb = |e: usize| -> Vec<Option<usize>> {
        let [i, j, k] = g.element_ijk(e);
        let mut out = Vec::with_capacity(6);
        for (di, dj, dk) in [(-1i64, 0i64, 0i64), (1, 0, 0), (0, -1, 0), (0, 1, 0), (0, 0, -1), (0, 0, 1)] {
            let (a, b, c) = (i as i64 + di, j as i64 + dj, k as i64 + dk);
            out.push(if a < 0 || b < 0 || c < 0 || a >= g.n[0] as i64 || b >= g.n[1] as i64 || c >= g.n[2] as i64 { None } else { Some(g.element(a as usize, b as usize, c as usize)) });
        }
        out
    };
    for e in (0..n).filter(|&e| vox.solid[e]) {
        // On a cube cut out of the part (cut), the grid's edge is more solid, not outside.
        if nb(e).iter().any(|x| match x { Some(x) => !vox.solid[*x], None => !cut }) {
            depth[e] = 1;
            queue.push_back(e);
        }
    }
    while let Some(e) = queue.pop_front() {
        for x in nb(e).into_iter().flatten() {
            if vox.solid[x] && depth[x] == u32::MAX {
                depth[x] = depth[e] + 1;
                queue.push_back(x);
            }
        }
    }
    let mut stiff = vec![1.0; n];
    let mut strong = vec![1.0; n];
    for e in (0..n).filter(|&e| vox.solid[e]) {
        // The element's centre lies (depth - 1/2) voxels in.
        if (depth[e] as f64 - 0.5) * g.h > inf.skin {
            stiff[e] = ks;
            strong[e] = ss;
        }
    }
    (stiff, strong)
}

/// The theory of critical distances, point method (Taylor 2007; Susmel and Taylor): the
/// index that judges a hot spot is the linear-elastic index L / 2 under the surface, along the
/// inward normal, not the peak at the surface, so a sharp corner (whose voxel peak grows as the
/// voxel shrinks) reads a value that no longer depends on the voxel once the voxel is finer
/// than L / 2. Every judged element on the surface (a void among its 26 neighbours) is read at
/// that depth (inward normal from the solid in its 5 x 5 x 5 neighbourhood, the index
/// interpolated between the element centres, solid ones only); an element deeper than L / 2
/// is read at its own centre. In a wall thinner than 4 L across the surface (along the
/// geometric inward normal) the depth is an eighth of that wall, so a thin wall in plain bending keeps at least three quarters of its
/// surface stress (the TCD is calibrated on bodies thicker than L; past that the relief it
/// would give a smooth bent wall is capped at 4 / 3). A surface element
/// whose element centre is already deeper than that point is read at its centre. Returns the
/// worst index, where, and whether the interlayer index governs there.
fn tcd_point(g: &Grid, young: &[f64], per: &[(f64, f64, f64)], judged: &(dyn Fn(usize) -> bool + Sync), l: f64) -> Option<(f64, [f64; 3], bool)> {
    let n = g.n;
    let h = g.h;
    let solid_ijk = |i: i64, j: i64, k: i64| -> bool {
        i >= 0 && j >= 0 && k >= 0 && (i as usize) < n[0] && (j as usize) < n[1] && (k as usize) < n[2] && young[g.element(i as usize, j as usize, k as usize)] > 0.0
    };
    let solid_at = |p: [f64; 3]| -> bool {
        let q: [f64; 3] = std::array::from_fn(|a| ((p[a] - g.origin[a]) / h).floor());
        solid_ijk(q[0] as i64, q[1] as i64, q[2] as i64)
    };
    let surface = |e: usize| -> bool {
        let [i, j, k] = g.element_ijk(e).map(|x| x as i64);
        (-1..=1).any(|a| (-1..=1).any(|b| (-1..=1).any(|c| !solid_ijk(i + a, j + b, k + c))))
    };
    // Interpolated (in-layer, interlayer) indices at p, over solid element centres.
    let sample = |p: [f64; 3]| -> Option<(f64, f64)> {
        let q: [f64; 3] = std::array::from_fn(|a| (p[a] - g.origin[a]) / h - 0.5);
        let i0: [i64; 3] = std::array::from_fn(|a| q[a].floor() as i64);
        let t: [f64; 3] = std::array::from_fn(|a| q[a] - i0[a] as f64);
        let (mut w, mut a, mut b) = (0.0, 0.0, 0.0);
        for c in 0..8 {
            let o = [c & 1, (c >> 1) & 1, (c >> 2) & 1];
            let (i, j, k) = (i0[0] + o[0] as i64, i0[1] + o[1] as i64, i0[2] + o[2] as i64);
            if !solid_ijk(i, j, k) {
                continue;
            }
            let wt: f64 = (0..3).map(|x| if o[x] == 1 { t[x] } else { 1.0 - t[x] }).product();
            let e = g.element(i as usize, j as usize, k as usize);
            w += wt;
            a += wt * per[e].1;
            b += wt * per[e].2;
        }
        (w > 1e-9).then(|| (a / w, b / w))
    };
    // Depth (steps of whole voxels, 26-connected) of every solid element under the surface.
    let ne = g.elements();
    let mut depth = vec![u32::MAX; ne];
    let mut queue = std::collections::VecDeque::new();
    for e in 0..ne {
        if young[e] > 0.0 && surface(e) {
            depth[e] = 0;
            queue.push_back(e);
        }
    }
    while let Some(e) = queue.pop_front() {
        let [i, j, k] = g.element_ijk(e).map(|x| x as i64);
        for a in -1..=1 {
            for b in -1..=1 {
                for c in -1..=1 {
                    if solid_ijk(i + a, j + b, k + c) {
                        let f = g.element((i + a) as usize, (j + b) as usize, (k + c) as usize);
                        if depth[f] == u32::MAX {
                            depth[f] = depth[e] + 1;
                            queue.push_back(f);
                        }
                    }
                }
            }
        }
    }
    let half = 0.5 * l;
    (0..ne)
        .into_par_iter()
        .filter(|&e| judged(e))
        .filter_map(|e| {
            let c = g.element_center(e);
            let own = (per[e].1, per[e].2);
            let read = if depth[e] > 0 {
                // An interior element: judged at its centre only when it lies deeper than L / 2.
                if (depth[e] as f64 + 0.5) * h < half {
                    return None;
                }
                own
            } else {
                let [i, j, k] = g.element_ijk(e).map(|x| x as i64);
                let mut nv = [0.0; 3];
                for a in -2..=2i64 {
                    for b in -2..=2i64 {
                        for cc in -2..=2i64 {
                            if solid_ijk(i + a, j + b, k + cc) {
                                nv[0] += a as f64;
                                nv[1] += b as f64;
                                nv[2] += cc as f64;
                            }
                        }
                    }
                }
                let len = (nv[0] * nv[0] + nv[1] * nv[1] + nv[2] * nv[2]).sqrt();
                // The focus path: of the 26 lattice directions and the geometric normal, the
                // one along which the index has fallen most at the critical distance (the
                // notch bisector at a notch, through the wall in bending, the radius at a
                // hole; along a notch's tip line the index does not fall, so that line is
                // never taken).
                let mut dirs: Vec<[f64; 3]> = Vec::with_capacity(27);
                if len > 1e-9 {
                    dirs.push(nv.map(|x| x / len));
                }
                for a in -1..=1i64 {
                    for b in -1..=1i64 {
                        for cc in -1..=1i64 {
                            if (a, b, cc) != (0, 0, 0) {
                                let v = [a as f64, b as f64, cc as f64];
                                let m = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
                                dirs.push(v.map(|x| x / m));
                            }
                        }
                    }
                }
                let step = 0.25 * h;
                // The wall along a path: from the element centre (half a voxel under the
                // surface) to the first void (up to 4 L).
                let wall_along = |nn: [f64; 3]| {
                    let mut run = 0.0;
                    while run < 4.0 * l + h && solid_at(std::array::from_fn(|a| c[a] + (run + step) * nn[a])) {
                        run += step;
                    }
                    run + 0.5 * h + 0.5 * step
                };
                // The depth: L / 2, or an eighth of the wall across the surface (along the
                // inward normal) when that wall is thinner than 4 L.
                let walls: Vec<f64> = dirs.iter().map(|&nn| wall_along(nn)).collect();
                let across = if len > 1e-9 { walls[0] } else { walls.iter().cloned().fold(f64::INFINITY, f64::min) };
                let d0 = half.min(0.125 * across);
                let mut best: Option<(f64, f64)> = None;
                for (nn, wall) in dirs.iter().zip(&walls) {
                    // An oblique path stays in the near half of the material it crosses.
                    let d = d0.min(0.5 * wall);
                    if d <= 0.5 * h {
                        continue;
                    }
                    let p: [f64; 3] = std::array::from_fn(|a| c[a] + (d - 0.5 * h) * nn[a]);
                    if !solid_at(p) {
                        continue;
                    }
                    if let Some(v) = sample(p)
                        && best.is_none_or(|b| v.0.max(v.1) < b.0.max(b.1))
                    {
                        best = Some(v);
                    }
                }
                best.unwrap_or(own)
            };
            Some((read.0.max(read.1), c, read.1 > read.0))
        })
        .reduce_with(|x, y| if y.0 > x.0 { y } else { x })
}

struct Context<'a> {
    mesh: &'a Mesh,
    vox: &'a Voxels,
    grid: Grid,
    surface: Vec<bool>,
    material_nodes: Vec<bool>,
    d: [[f64; 6]; 6],
    frame: [[f64; 3]; 3],
    smat: [[f64; 24]; 6],
    material: &'a PrintMaterial,
    options: &'a Options,
    /// Per element: relative stiffness, strength and mass (below 1 in the infill).
    stiff: Vec<f64>,
    strong: Vec<f64>,
}

/// One case solved: its result, the fields on the mesh's vertices, the displacements, per
/// element (von Mises, in-layer index, interlayer index), and which elements are judged.
struct Solved {
    res: CaseResult,
    vm_v: Vec<f32>,
    ut_v: Vec<f32>,
    u: Vec<f64>,
    per: Vec<(f64, f64, f64)>,
    judged: Vec<bool>,
}

/// One set of fixtures on the part.
struct Prepared {
    fixed: Vec<bool>,
    /// Per element: 1 solid and joined to a fixture, else 0.
    young: Vec<f64>,
    hier: Hierarchy,
    held_nodes: Vec<usize>,
    floating_mm3: f64,
    /// When everything held is one pin (bores on one axis): a point on that axis and its
    /// direction. A pin cannot hold a turn about its own axis.
    pivot: Option<([f64; 3], [f64; 3])>,
}

impl<'a> Context<'a> {
    /// `cut`: the grid is a cube cut out of the part (a submodel): its faces are not the
    /// part's surface and the material goes on past them.
    fn new(mesh: &'a Mesh, vox: &'a Voxels, options: &'a Options, material: &'a PrintMaterial, cut: bool) -> Self {
        let grid = vox.grid;
        let d = material.elasticity(options.build);
        let (stiff, strong) = infill_factors(vox, options.infill, cut);
        let mut surface = voxelize::surface_nodes(&grid, &vox.solid);
        if cut {
            for (v, s) in surface.iter_mut().enumerate() {
                let ijk = grid.node_ijk(v);
                if (0..3).any(|a| ijk[a] == 0 || ijk[a] == grid.n[a]) {
                    *s = false;
                }
            }
        }
        Context {
            mesh,
            vox,
            grid,
            surface,
            material_nodes: voxelize::material_nodes(&grid, &vox.solid),
            d,
            frame: material_frame(options.build),
            smat: fem::stress_matrix_d(&d, grid.h),
            material,
            options,
            stiff,
            strong,
        }
    }

    /// Nodes a target selects, with a weight direction helper for bearing loads.
    fn nodes(&self, t: &Target) -> Vec<usize> {
        let g = &self.grid;
        let h = g.h;
        let near_surface = |keep: &(dyn Fn([f64; 3]) -> bool + Sync)| -> Vec<usize> { (0..g.nodes()).into_par_iter().filter(|&v| self.surface[v] && keep(g.node_position(v))).collect() };
        // No target falls back to the one surface node nearest it: a force or a hold on one
        // voxel node is a point, whose stress grows without bound as the voxels shrink. A
        // target that finds no surface selects nothing, and the case says so.
        match t {
            Target::Region { region } => {
                let r = *region;
                near_surface(&|p| r.contains(p))
            }
            Target::Patch { center, radius } => {
                let (c, r) = (*center, radius.max(0.5 * h));
                let n = near_surface(&|p| d2(p, c) <= r * r);
                if !n.is_empty() {
                    return n;
                }
                // The patch slides onto the surface within 1.5 mm of its centre, keeping its
                // size (a point placed just off the part).
                let reach = r + 1.5;
                let q = near_surface(&|p| d2(p, c) <= reach * reach).into_iter().map(|v| g.node_position(v)).min_by(|a, b| d2(*a, c).total_cmp(&d2(*b, c)));
                match q {
                    Some(q) => near_surface(&|p| d2(p, q) <= r * r),
                    None => Vec::new(),
                }
            }
            Target::Slab { point, normal, depth } => {
                let (c, n, dp) = (*point, unit(*normal), depth.max(0.5 * h));
                let s = near_surface(&|p| {
                    let x = (p[0] - c[0]) * n[0] + (p[1] - c[1]) * n[1] + (p[2] - c[2]) * n[2];
                    x <= 0.0 && x >= -dp
                });
                s
            }
            Target::Bore { base, axis, radius, length } => {
                let a = unit(*axis);
                let (b, r, l) = (*base, *radius, *length);
                let n: Vec<usize> = (0..g.nodes())
                    .into_par_iter()
                    .filter(|&v| {
                        if !self.material_nodes[v] {
                            return false;
                        }
                        let p = g.node_position(v);
                        let dv = [p[0] - b[0], p[1] - b[1], p[2] - b[2]];
                        let s = dv[0] * a[0] + dv[1] * a[1] + dv[2] * a[2];
                        if s < -0.5 * h || s > l + 0.5 * h {
                            return false;
                        }
                        let rr = (dv[0] * dv[0] + dv[1] * dv[1] + dv[2] * dv[2] - s * s).max(0.0).sqrt();
                        rr <= r + 1.25 * h && self.surface[v]
                    })
                    .collect();
                if !n.is_empty() {
                    return n;
                }
                // No wall there (a shell over the pin, a bore closed in the voxels): the surface
                // within 4 mm of the axis segment, as a clamp round the pin.
                let clamp = near_surface(&|p| {
                    let dv = [p[0] - b[0], p[1] - b[1], p[2] - b[2]];
                    let s = dv[0] * a[0] + dv[1] * a[1] + dv[2] * a[2];
                    s >= -0.5 * h && s <= l + 0.5 * h && (dv[0] * dv[0] + dv[1] * dv[1] + dv[2] * dv[2] - s * s) <= (r + 4.0).powi(2)
                });
                clamp
            }
            Target::Faces { seeds, angle } => {
                let pts = face_samples(self.mesh, seeds, *angle, 0.5 * h);
                self.near_points(&pts, 0.9 * h)
            }
            Target::Near { points, reach } => self.near_points(points, reach.max(0.9 * h)),
            Target::Arc { center, axis, radius, width, toward, half_angle } => self.arc_nodes(*center, *axis, *radius, *width, *toward, *half_angle),
        }
    }

    /// The surface nodes of an arc of contact (see [`Target::Arc`]): within the axial band and
    /// the angle, near the circle, and per angle and axial step only the outermost layer (the
    /// face the cord rests on, not a bore wall further in).
    fn arc_nodes(&self, center: [f64; 3], axis: [f64; 3], radius: f64, width: f64, toward: [f64; 3], half_angle: f64) -> Vec<usize> {
        let g = &self.grid;
        let h = g.h;
        let (a, t) = arc_frame(axis, toward);
        let b = [a[1] * t[2] - a[2] * t[1], a[2] * t[0] - a[0] * t[2], a[0] * t[1] - a[1] * t[0]];
        let r = radius.max(h);
        let half = half_angle.to_radians().clamp(0.0, std::f64::consts::PI) + 0.5 * h / r;
        let hw = 0.5 * width.max(h) + 0.5 * h;
        let near = 1.5 * h;
        for (inside, outside) in [(near, near), (near.max(3.0), near), (near.max(3.0), near.max(3.0))] {
            let found: Vec<(usize, f64, f64, f64)> = (0..g.nodes())
                .into_par_iter()
                .filter_map(|v| {
                    if !self.surface[v] {
                        return None;
                    }
                    let p = g.node_position(v);
                    let d = [p[0] - center[0], p[1] - center[1], p[2] - center[2]];
                    let s = d[0] * a[0] + d[1] * a[1] + d[2] * a[2];
                    if s.abs() > hw {
                        return None;
                    }
                    let q = [d[0] - s * a[0], d[1] - s * a[1], d[2] - s * a[2]];
                    let rho = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2]).sqrt();
                    if rho < r - inside || rho > r + outside {
                        return None;
                    }
                    let th = (q[0] * b[0] + q[1] * b[1] + q[2] * b[2]).atan2(q[0] * t[0] + q[1] * t[1] + q[2] * t[2]);
                    (th.abs() <= half).then_some((v, rho, th, s))
                })
                .collect();
            if found.is_empty() {
                continue;
            }
            let key = |th: f64, s: f64| ((th * r / h).floor() as i64, (s / h).floor() as i64);
            let mut top: std::collections::HashMap<(i64, i64), f64> = std::collections::HashMap::new();
            for &(_, rho, th, s) in &found {
                let e = top.entry(key(th, s)).or_insert(rho);
                *e = e.max(rho);
            }
            return found.into_iter().filter(|&(_, rho, th, s)| rho >= top[&key(th, s)] - 1.25 * h).map(|x| x.0).collect();
        }
        Vec::new()
    }

    /// Surface nodes within `reach` of any of `pts` (points hashed by cells of `reach`).
    fn near_points(&self, pts: &[[f64; 3]], reach: f64) -> Vec<usize> {
        let g = &self.grid;
        if pts.is_empty() {
            return Vec::new();
        }
        let cell = reach.max(1e-6);
        let key = |p: [f64; 3]| [0, 1, 2].map(|a| ((p[a] - g.origin[a]) / cell).floor() as i64);
        let mut cells: std::collections::HashMap<[i64; 3], Vec<[f64; 3]>> = std::collections::HashMap::new();
        for p in pts {
            cells.entry(key(*p)).or_default().push(*p);
        }
        (0..g.nodes())
            .into_par_iter()
            .filter(|&v| {
                if !self.surface[v] {
                    return false;
                }
                let p = g.node_position(v);
                let k = key(p);
                for dz in -1..=1 {
                    for dy in -1..=1 {
                        for dx in -1..=1 {
                            if let Some(list) = cells.get(&[k[0] + dx, k[1] + dy, k[2] + dz]) {
                                if list.iter().any(|q| d2(*q, p) <= reach * reach) {
                                    return true;
                                }
                            }
                        }
                    }
                }
                false
            })
            .collect()
    }

    fn prepare(&self, fixtures: &[Fixture], labels: &[usize], npieces: usize) -> Result<Prepared, String> {
        self.prepare_with(fixtures, labels, npieces, &[])
    }

    /// `extra`: degrees of freedom held besides the fixtures (the 3-2-1 holds of a cube cut
    /// out of the part); they do not count toward the one-pin check.
    fn prepare_with(&self, fixtures: &[Fixture], labels: &[usize], npieces: usize, extra: &[usize]) -> Result<Prepared, String> {
        let g = &self.grid;
        let mut fixed = vec![false; g.dofs()];
        let mut held_nodes = Vec::new();
        let mut landed: Vec<&Target> = Vec::new();
        for f in fixtures {
            let nodes = self.nodes(&f.target);
            if nodes.is_empty() {
                // A contact the part does not reach (a neighbour near the box but not touching)
                // holds nothing; any other empty fixture is an error.
                if f.optional || matches!(f.target, Target::Near { .. }) {
                    continue;
                }
                return Err(format!("fixture \"{}\" lands on no surface of the part", f.name));
            }
            for &v in &nodes {
                for a in 0..3 {
                    if f.fix[a] {
                        fixed[3 * v + a] = true;
                    }
                }
            }
            held_nodes.extend(nodes);
            landed.push(&f.target);
        }
        let pivot = if extra.is_empty() { one_axis(&landed).or_else(|| held_line(g, &self.vox.solid, &held_nodes)) } else { None };
        for &d in extra {
            fixed[d] = true;
            held_nodes.push(d / 3);
        }
        // Pieces that touch a held node carry load; the rest are left out.
        let mut held_piece = vec![false; npieces];
        let mut node_held = vec![false; g.nodes()];
        for &v in &held_nodes {
            node_held[v] = true;
        }
        for e in 0..g.elements() {
            if labels[e] != usize::MAX && !held_piece[labels[e]] && g.element_nodes(e).iter().any(|&v| node_held[v]) {
                held_piece[labels[e]] = true;
            }
        }
        let young: Vec<f64> = (0..g.elements()).map(|e| if labels[e] != usize::MAX && held_piece[labels[e]] { self.stiff[e] } else { 0.0 }).collect();
        let floating = (0..g.elements()).filter(|&e| self.vox.solid[e] && young[e] == 0.0).count() as f64 * g.h.powi(3);
        let op = Operator::with_elasticity(*g, &self.d, self.material.nu_xy.clamp(-0.99, 0.499), fixed.clone());
        let hier = Hierarchy::new(&op, &young);
        if held_nodes.is_empty() {
            return Err("no fixture holds any part of the part".into());
        }
        held_nodes.sort_unstable();
        held_nodes.dedup();
        Ok(Prepared { fixed, young, hier, held_nodes, floating_mm3: floating, pivot })
    }

    /// Nodal forces of a case, the loaded nodes, the force asked for, warnings, and the loads
    /// that found no place on the part (each one makes the case ill posed).
    fn forces(&self, case: &Case, prep: &Prepared) -> (Vec<f64>, Vec<usize>, [f64; 3], Vec<String>, Vec<String>) {
        let g = &self.grid;
        let mut f = vec![0.0; g.dofs()];
        let mut loaded = Vec::new();
        let mut requested = [0.0; 3];
        let mut warnings = Vec::new();
        let mut unplaced = Vec::new();
        let live = |v: usize| -> bool {
            // A node some carrying element touches.
            let [i, j, k] = g.node_ijk(v);
            for dk in 0..2usize {
                for dj in 0..2usize {
                    for di in 0..2usize {
                        if i >= di && j >= dj && k >= dk && i - di < g.n[0] && j - dj < g.n[1] && k - dk < g.n[2] && prep.young[g.element(i - di, j - dj, k - dk)] > 0.0 {
                            return true;
                        }
                    }
                }
            }
            false
        };
        for (li, load) in case.loads.iter().enumerate() {
            let found = self.nodes(load.target());
            if found.is_empty() {
                let c = load.target().center();
                unplaced.push(format!("load {} finds no surface of the part within reach of ({:.1}, {:.1}, {:.1}) mm", li + 1, c[0], c[1], c[2]));
                continue;
            }
            let mut nodes: Vec<usize> = found.into_iter().filter(|&v| live(v)).collect();
            if let Load::Force { target, .. } = load {
                let want = (self.options.min_contact_mm2 / (g.h * g.h)).ceil() as usize;
                if !matches!(target, Target::Bore { .. }) && !nodes.is_empty() && nodes.len() < want {
                    // The nearest live surface nodes round the target's centre (or its nodes').
                    let c: [f64; 3] = {
                        let n = nodes.len() as f64;
                        std::array::from_fn(|a| nodes.iter().map(|&v| g.node_position(v)[a]).sum::<f64>() / n)
                    };
                    let mut all: Vec<(f64, usize)> = (0..g.nodes()).filter(|&v| self.surface[v] && live(v)).map(|v| (d2(g.node_position(v), c), v)).collect();
                    let k = want.min(all.len());
                    if k > 0 {
                        all.select_nth_unstable_by(k - 1, |a, b| a.0.total_cmp(&b.0));
                        nodes = all[..k].iter().map(|x| x.1).collect();
                    }
                }
            }
            if nodes.is_empty() {
                unplaced.push(format!("load {} lands on no material that a fixture holds", li + 1));
                continue;
            }
            match load {
                Load::Force { force, .. } => {
                    let each = 1.0 / nodes.len() as f64;
                    for &v in &nodes {
                        for a in 0..3 {
                            f[3 * v + a] += force[a] * each;
                        }
                    }
                    add(&mut requested, *force);
                }
                Load::Bearing { target, force } => {
                    let fd = unit(*force);
                    let (base, axis) = match target {
                        Target::Bore { base, axis, .. } => (*base, unit(*axis)),
                        t => (t.center(), [0.0; 3]),
                    };
                    if matches!(target, Target::Bore { .. }) {
                        // A pin bears on the bore's wall, not on the rim of the faces it crosses:
                        // keep the nodes with material a voxel either way along the axis.
                        let material_at = |p: [f64; 3]| -> bool {
                            let mut ijk = [0usize; 3];
                            for k in 0..3 {
                                let x = ((p[k] - g.origin[k]) / g.h).round();
                                if x < 0.0 || x > g.n[k] as f64 {
                                    return false;
                                }
                                ijk[k] = x as usize;
                            }
                            self.material_nodes[g.node(ijk[0], ijk[1], ijk[2])]
                        };
                        let wall: Vec<usize> = nodes
                            .iter()
                            .copied()
                            .filter(|&v| {
                                let p = g.node_position(v);
                                [1.0, -1.0].iter().all(|sg| material_at(std::array::from_fn(|k| p[k] + sg * g.h * axis[k])))
                            })
                            .collect();
                        if !wall.is_empty() {
                            nodes = wall;
                        }
                    }
                    let w: Vec<f64> = nodes
                        .iter()
                        .map(|&v| {
                            let p = g.node_position(v);
                            let mut r = [p[0] - base[0], p[1] - base[1], p[2] - base[2]];
                            let s = r[0] * axis[0] + r[1] * axis[1] + r[2] * axis[2];
                            for a in 0..3 {
                                r[a] -= s * axis[a];
                            }
                            let r = unit(r);
                            (r[0] * fd[0] + r[1] * fd[1] + r[2] * fd[2]).max(0.0) * stair_area(r)
                        })
                        .collect();
                    let sum: f64 = w.iter().sum();
                    if sum <= 0.0 {
                        unplaced.push(format!("bearing load {} finds no wall facing it", li + 1));
                        continue;
                    }
                    for (&v, &wv) in nodes.iter().zip(&w) {
                        for a in 0..3 {
                            f[3 * v + a] += force[a] * wv / sum;
                        }
                    }
                    add(&mut requested, *force);
                }
                Load::Wrap { target, force } => {
                    // A uniform pressure over the arc: every node the same push toward the axis,
                    // scaled so the resultant along the force is the force; what is left across
                    // it (an arc cut unevenly by the voxels) is spread evenly.
                    let (c, a) = match target {
                        Target::Arc { center, axis, .. } => (*center, unit(*axis)),
                        t => (t.center(), [0.0; 3]),
                    };
                    let fd = unit(*force);
                    let inward: Vec<[f64; 3]> = nodes
                        .iter()
                        .map(|&v| {
                            let p = g.node_position(v);
                            let mut r = [c[0] - p[0], c[1] - p[1], c[2] - p[2]];
                            let s = r[0] * a[0] + r[1] * a[1] + r[2] * a[2];
                            for k in 0..3 {
                                r[k] -= s * a[k];
                            }
                            if r[0] * r[0] + r[1] * r[1] + r[2] * r[2] > 1e-18 { unit(r) } else { fd }
                        })
                        .collect();
                    // Each node's share of the true surface (a curved face in voxels has more
                    // nodes per mm2 where it runs across the grid).
                    let share: Vec<f64> = inward.iter().map(|d| stair_area(*d)).collect();
                    let sum: [f64; 3] = std::array::from_fn(|k| inward.iter().zip(&share).map(|(d, w)| d[k] * w).sum::<f64>());
                    let along = sum[0] * fd[0] + sum[1] * fd[1] + sum[2] * fd[2];
                    let mag = (force[0] * force[0] + force[1] * force[1] + force[2] * force[2]).sqrt();
                    if along <= 1e-6 * nodes.len() as f64 {
                        unplaced.push(format!("wrap load {} finds no surface facing its force", li + 1));
                        continue;
                    }
                    let k = mag / along;
                    let rest: [f64; 3] = std::array::from_fn(|i| (force[i] - k * sum[i]) / nodes.len() as f64);
                    for ((&v, d), w) in nodes.iter().zip(&inward).zip(&share) {
                        for i in 0..3 {
                            f[3 * v + i] += k * w * d[i] + rest[i];
                        }
                    }
                    add(&mut requested, *force);
                }
                Load::Pressure { target, pressure } => {
                    // Each picked triangle's area times the pressure, along its inward normal,
                    // on the nearest selected node.
                    let tris = match target {
                        Target::Faces { seeds, angle } => face_triangles(self.mesh, seeds, *angle),
                        _ => Vec::new(),
                    };
                    if tris.is_empty() {
                        warnings.push(format!("pressure load {} needs picked faces", li + 1));
                        continue;
                    }
                    for t in tris {
                        let (c, n, area) = tri_geom(self.mesh, t);
                        let v = *nodes.iter().min_by(|&&a, &&b| d2(g.node_position(a), c).total_cmp(&d2(g.node_position(b), c))).unwrap_or(&nodes[0]);
                        for a in 0..3 {
                            let fa = -n[a] * area * pressure;
                            f[3 * v + a] += fa;
                            requested[a] += fa;
                        }
                    }
                }
                Load::Torque { axis, moment, .. } => {
                    // A pure couple: the arms run from the axis moved onto the loaded nodes'
                    // centroid (the axis direction kept), so the forces sum to zero and their
                    // moment is the torque whatever side of the centre the nodes lie on.
                    let a = unit(*axis);
                    let nn = nodes.len().max(1) as f64;
                    let mean: [f64; 3] = std::array::from_fn(|k| nodes.iter().map(|&v| g.node_position(v)[k]).sum::<f64>() / nn);
                    let center = &mean;
                    let arms: Vec<([f64; 3], f64)> = nodes
                        .iter()
                        .map(|&v| {
                            let p = g.node_position(v);
                            let r = [p[0] - center[0], p[1] - center[1], p[2] - center[2]];
                            let s = r[0] * a[0] + r[1] * a[1] + r[2] * a[2];
                            let rp = [r[0] - s * a[0], r[1] - s * a[1], r[2] - s * a[2]];
                            let t = [a[1] * rp[2] - a[2] * rp[1], a[2] * rp[0] - a[0] * rp[2], a[0] * rp[1] - a[1] * rp[0]];
                            (t, rp[0] * rp[0] + rp[1] * rp[1] + rp[2] * rp[2])
                        })
                        .collect();
                    let sum: f64 = arms.iter().map(|x| x.1).sum();
                    if sum <= 0.0 {
                        warnings.push(format!("torque {} has no arm about its axis", li + 1));
                        continue;
                    }
                    for (&v, (t, _)) in nodes.iter().zip(&arms) {
                        for k in 0..3 {
                            f[3 * v + k] += moment * t[k] / sum;
                        }
                    }
                }
            }
            loaded.extend(nodes);
        }
        if let Some(acc) = case.acceleration {
            // Inertia: each element's mass (t) times minus the acceleration... the load is the
            // body force rho a on the material, as gravity is.
            let rho = self.material.density * 1e-6;
            let share = g.h.powi(3) / 8.0 * rho;
            let dens = self.options.infill.map(|i| i.density.clamp(0.01, 1.0)).unwrap_or(1.0);
            let mass = |e: usize| if self.stiff[e] < 1.0 { dens } else { 1.0 };
            for e in (0..g.elements()).filter(|&e| prep.young[e] > 0.0) {
                for v in g.element_nodes(e) {
                    for a in 0..3 {
                        f[3 * v + a] += acc[a] * share * mass(e);
                    }
                }
            }
            let m = (0..g.elements()).filter(|&e| prep.young[e] > 0.0).map(mass).sum::<f64>() * g.h.powi(3) * rho;
            for a in 0..3 {
                requested[a] += acc[a] * m;
            }
        }
        (f, loaded, requested, warnings, unplaced)
    }

    /// Solves a case. `extra`: nodal forces added to the case's (a cube's cut-face forces);
    /// `judge`: only elements within this box (min, max) are judged; `vertices`: map
    /// the fields onto the mesh.
    fn solve_full(&self, case: &Case, prep: &Prepared, extra: Option<&[f64]>, judge: Option<([f64; 3], [f64; 3])>, vertices: bool) -> Result<Solved, String> {
        let g = &self.grid;
        let (mut f, loaded, requested, mut warnings, unplaced) = self.forces(case, prep);
        if let Some(x) = extra {
            for (a, b) in f.iter_mut().zip(x) {
                *a += b;
            }
        }
        let applied: [f64; 3] = std::array::from_fn(|a| (0..g.nodes()).map(|v| if prep.fixed[3 * v + a] { 0.0 } else { f[3 * v + a] }).sum());
        let lost = (0..g.dofs()).filter(|&d| prep.fixed[d]).map(|d| f[d].abs()).sum::<f64>();
        let total = f.iter().map(|x| x.abs()).sum::<f64>();
        if total > 0.0 && lost > 0.05 * total {
            warnings.push(format!("{:.0} % of the load lands on held nodes and is carried straight to the fixture", 100.0 * lost / total));
        }
        let mut free_f = f.clone();
        for d in 0..g.dofs() {
            if prep.fixed[d] {
                free_f[d] = 0.0;
            }
        }
        let mut u = vec![0.0; g.dofs()];
        let stats = if free_f.iter().any(|&x| x != 0.0) { prep.hier.solve(&free_f, &mut u, self.options.tolerance, 4000)? } else { fem::SolveStats::default() };
        if stats.residual > 1e-3 {
            warnings.push(format!("the solve stopped at a relative residual of {:.1e}", stats.residual));
        }
        // Elements next to loads and fixtures.
        let mut near = vec![false; g.nodes()];
        for &v in loaded.iter().chain(&prep.held_nodes) {
            near[v] = true;
        }
        let mut excluded: Vec<bool> = (0..g.elements()).map(|e| g.element_nodes(e).iter().any(|&v| near[v])).collect();
        for _ in 1..self.options.exclude_layers {
            let mut grow = vec![false; g.nodes()];
            for e in (0..g.elements()).filter(|&e| excluded[e]) {
                for v in g.element_nodes(e) {
                    grow[v] = true;
                }
            }
            excluded = (0..g.elements()).map(|e| excluded[e] || g.element_nodes(e).iter().any(|&v| grow[v])).collect();
        }
        let per: Vec<(f64, f64, f64)> = (0..g.elements())
            .into_par_iter()
            .map(|e| {
                if prep.young[e] <= 0.0 {
                    return (0.0, 0.0, 0.0);
                }
                let dofs = fem::lex_dofs(g, e);
                // The element's stress (its stiffness scales it); its strength scales the indices.
                let k = self.stiff[e];
                let s: [f64; 6] = std::array::from_fn(|i| k * (0..24).map(|j| self.smat[i][j] * u[dofs[j]]).sum::<f64>());
                let (a, b) = self.material.indices(&s, &self.frame);
                (fem::von_mises_grad(&s).0, a / self.strong[e], b / self.strong[e])
            })
            .collect();
        if let Some((bmin, bmax)) = judge {
            for (e, x) in excluded.iter_mut().enumerate() {
                let p = g.element_center(e);
                if (0..3).any(|a| p[a] < bmin[a] || p[a] > bmax[a]) {
                    *x = true;
                }
            }
        }
        let mut r = CaseResult { name: case.name.clone(), note: case.note.clone(), requested, applied, iterations: stats.iterations, residual: stats.residual, ..Default::default() };
        let (mut best_vm, mut best_ut) = (-1.0, -1.0);
        let all_excluded = judge.is_none() && (0..g.elements()).filter(|&e| prep.young[e] > 0.0).all(|e| excluded[e]);
        for e in 0..g.elements() {
            if prep.young[e] <= 0.0 {
                continue;
            }
            let (vm, iy, il) = per[e];
            r.max_von_mises_raw = r.max_von_mises_raw.max(vm);
            if excluded[e] && !all_excluded {
                continue;
            }
            if vm > best_vm {
                best_vm = vm;
                r.von_mises_at = g.element_center(e);
            }
            r.max_interlayer = r.max_interlayer.max(il);
            let ut = iy.max(il);
            if ut > best_ut {
                best_ut = ut;
                r.critical_at = g.element_center(e);
                r.mode = if il > iy { "interlayer".into() } else { "in_layer".into() };
            }
        }
        r.max_von_mises = best_vm.max(0.0);
        r.utilisation = best_ut.max(0.0);
        r.safety_factor = if r.utilisation > 1.0 / SF_CAP { 1.0 / r.utilisation } else { SF_CAP };
        r.peak_safety_factor = r.safety_factor;
        r.peak_at = r.critical_at;
        let l = self.material.critical_distance;
        if self.options.tcd && l > 0.0 && best_ut > 0.0 {
            let judged = |e: usize| prep.young[e] > 0.0 && (!excluded[e] || all_excluded);
            if let Some((ut, at, inter)) = tcd_point(g, &prep.young, &per, &judged, l) {
                r.utilisation = ut;
                r.safety_factor = if ut > 1.0 / SF_CAP { 1.0 / ut } else { SF_CAP };
                r.critical_at = at;
                r.mode = if inter { "interlayer".into() } else { "in_layer".into() };
                r.critical_distance = l;
            }
        }
        let (dm, dv) = u.par_chunks(3).enumerate().map(|(v, p)| ((p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt(), v)).reduce(|| (0.0, 0), |a, b| if b.0 > a.0 { b } else { a });
        r.max_displacement = dm;
        r.displacement_at = g.node_position(dv);
        // Well posed: a converged solve, and, on one pin, a field that is not mostly a turn
        // about that pin (a pin cannot hold one: the stress at its wall would judge the turn).
        let (share, turn) = rigid_fit(g, &prep.young, &u);
        r.rigid_share = share;
        r.rigid_rotation_deg = turn.to_degrees();
        if let Some((c, a)) = prep.pivot {
            let (ps, pt) = pivot_fit(g, &prep.young, &u, c, a);
            r.pivot_share = ps;
            if ps > self.options.pivot_share_limit {
                r.ill_posed = Some(format!(
                    "rigid rotation: the part is held on one pin or one line only (axis {:.2}, {:.2}, {:.2}) and {:.0} % of its displacement field is a turn about it ({:.2} deg, {dm:.2} mm): a pin cannot hold that turn, so the stress at its wall judges the turn, not the walls; the part needs a second support",
                    a[0],
                    a[1],
                    a[2],
                    100.0 * ps,
                    pt.to_degrees()
                ));
            }
        }
        if stats.residual > 1e-3 || (stats.iterations >= 4000 && stats.residual > 10.0 * self.options.tolerance) {
            r.ill_posed = Some(format!("near-singular stiffness: the solve stopped at a relative residual of {:.1e} after {} iterations (something can move freely)", stats.residual, stats.iterations));
        }
        if !unplaced.is_empty() {
            r.ill_posed = Some(format!("a load has no place on the part ({}): it is not moved onto the nearest node, the case is not judged", unplaced.join("; ")));
        }
        // A load (nearly) all on held nodes never reaches the walls: the part reads no stress,
        // which is not a pass (a screw head on a face a contact hold also covers).
        if r.ill_posed.is_none() && total > 0.0 && lost > 0.95 * total {
            r.ill_posed = Some(format!("{:.0} % of the load lands on held nodes and goes straight into the fixture: the case is not judged (move the hold off the loaded face)", 100.0 * lost / total));
        }
        if let Some(why) = &r.ill_posed {
            warnings.push(format!("ill posed: {why}"));
        }
        r.warnings = warnings;
        let vm_e: Vec<f64> = per.iter().map(|p| p.0).collect();
        let ut_e: Vec<f64> = per.iter().map(|p| p.1.max(p.2)).collect();
        let (vm_v, ut_v) = if vertices { (self.to_vertices(&vm_e, &prep.young), self.to_vertices(&ut_e, &prep.young)) } else { (Vec::new(), Vec::new()) };
        let judged: Vec<bool> = (0..g.elements()).map(|e| prep.young[e] > 0.0 && (!excluded[e] || all_excluded)).collect();
        Ok(Solved { res: r, vm_v, ut_v, u, per, judged })
    }

    /// The shortest chord through the solid at `p` over 13 directions (axes, face and body
    /// diagonals), mm.
    fn wall_at(&self, p: [f64; 3]) -> f64 {
        let g = &self.grid;
        let solid = |q: [f64; 3]| -> bool {
            let ijk: [i64; 3] = std::array::from_fn(|a| ((q[a] - g.origin[a]) / g.h).floor() as i64);
            (0..3).all(|a| ijk[a] >= 0 && ijk[a] < g.n[a] as i64) && self.vox.solid[g.element(ijk[0] as usize, ijk[1] as usize, ijk[2] as usize)]
        };
        let mut dirs: Vec<[f64; 3]> = Vec::new();
        for d in [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [1.0, 1.0, 0.0], [1.0, -1.0, 0.0], [1.0, 0.0, 1.0], [1.0, 0.0, -1.0], [0.0, 1.0, 1.0], [0.0, 1.0, -1.0], [1.0, 1.0, 1.0], [1.0, 1.0, -1.0], [1.0, -1.0, 1.0], [-1.0, 1.0, 1.0]] {
            dirs.push(unit(d));
        }
        let step = 0.25 * g.h;
        let run = |d: [f64; 3]| -> f64 {
            let mut t = 0.0;
            while t < 40.0 && solid(std::array::from_fn(|a| p[a] + (t + step) * d[a])) {
                t += step;
            }
            t + 0.5 * step
        };
        dirs.iter().map(|&d| run(d) + run(d.map(|x| -x))).fold(f64::INFINITY, f64::min)
    }

    /// Thin walls of one solved case, solved again in cubes at a finer voxel (see [`Refine`]).
    fn refine(&self, case: &Case, fixtures: &[Fixture], prep: &Prepared, sv: &mut Solved, rf: &Refine) {
        let g = &self.grid;
        let target = self.options.safety_target;
        let coarse = sv.res.safety_factor;
        // Boxes the cubes judged (their figure replaces the part grid's there) and boxes tried
        // (the next cube goes elsewhere).
        let mut judged_boxes: Vec<([f64; 3], [f64; 3])> = Vec::new();
        let mut tried: Vec<([f64; 3], [f64; 3])> = Vec::new();
        let mut subs: Vec<Submodel> = Vec::new();
        let mut note = String::new();
        let outside = |boxes: &[([f64; 3], [f64; 3])], e: usize| {
            let p = g.element_center(e);
            boxes.iter().all(|(bmin, bmax)| (0..3).any(|a| p[a] < bmin[a] || p[a] > bmax[a]))
        };
        // The worst judged element outside the judged cubes.
        let worst = |boxes: &[([f64; 3], [f64; 3])]| -> Option<(usize, f64)> {
            (0..g.elements()).filter(|&e| sv.judged[e] && outside(boxes, e)).map(|e| (e, sv.per[e].1.max(sv.per[e].2))).max_by(|a, b| a.1.total_cmp(&b.1))
        };
        for _ in 0..rf.boxes.max(1) {
            let Some((e, ut)) = worst(&tried) else { break };
            let sf_c = if ut > 1.0 / SF_CAP { 1.0 / ut } else { SF_CAP };
            if sf_c >= rf.below * target {
                break;
            }
            let c = g.element_center(e);
            let wall = self.wall_at(c);
            let nv = wall / g.h;
            if nv >= rf.wall_voxels {
                if subs.is_empty() {
                    note = format!("wall {wall:.2} mm at the critical point, {nv:.1} voxels of {:.2} mm: resolved", g.h);
                }
                break;
            }
            let span = (rf.max_cells as f64).cbrt();
            let mut hf = (wall / rf.wall_voxels).max(rf.min_voxel).min(g.h / 1.5);
            let half = rf.half_box.max(rf.half_walls * wall);
            hf = hf.max(2.0 * half / span);
            match self.submodel(case, fixtures, prep, &sv.u, c, half, hf, rf) {
                Ok(mut sm) => {
                    sm.wall_mm = wall;
                    sm.wall_voxels = nv;
                    sm.coarse_safety_factor = sf_c;
                    if rf.check {
                        // The second resolution: 1.5 times finer (the check may go down to half
                        // the smallest voxel), or 1.5 times coarser past that (the cube's voxel
                        // is the part's over a whole number m).
                        let m1 = (g.h / sm.voxel).round().max(1.0);
                        let up = (1.5 * m1).ceil();
                        let m2 = if g.h / up >= 0.5 * rf.min_voxel - 1e-9 { up } else { (m1 / 1.5).floor().max(2.0).min(m1 - 1.0) };
                        let hf2 = g.h / m2;
                        if m2 >= 2.0 && (m2 - m1).abs() >= 1.0 {
                            match self.submodel(case, fixtures, prep, &sv.u, c, half, hf2, rf) {
                                Ok(s2) => {
                                    sm.finer_voxel = Some(hf2);
                                    sm.finer_safety_factor = Some(s2.safety_factor);
                                    sm.finer_critical_at = Some(s2.critical_at);
                                    let ok = (s2.safety_factor / sm.safety_factor - 1.0).abs() <= rf.agree;
                                    sm.converged = Some(ok);
                                    if ok {
                                        sm.safety_factor = sm.safety_factor.min(s2.safety_factor);
                                    }
                                }
                                Err(why) => {
                                    sm.converged = Some(false);
                                    sm.warnings.push(format!("finer check not solved: {why}"));
                                }
                            }
                        }
                    }
                    tried.push((sm.judged_min, sm.judged_max));
                    if sm.converged != Some(false) {
                        judged_boxes.push((sm.judged_min, sm.judged_max));
                    }
                    subs.push(sm);
                }
                Err(why) => {
                    note = format!("wall {wall:.2} mm ({nv:.1} voxels) at ({:.1}, {:.1}, {:.1}): the cube was not solved ({why}); the coarse figure stands", c[0], c[1], c[2]);
                    break;
                }
            }
        }
        let used = subs.iter().filter(|s| s.converged != Some(false)).count();
        if used == 0 {
            if !subs.is_empty() {
                note = format!(
                    "{} cube(s) at {}: SF {} not converged (second voxel {}); the coarse figure {:.2} stands",
                    subs.len(),
                    subs.iter().map(|s| format!("{:.2} mm", s.voxel)).collect::<Vec<_>>().join(", "),
                    subs.iter().map(|s| format!("{:.2}", s.safety_factor)).collect::<Vec<_>>().join(", "),
                    subs.iter().map(|s| s.finer_safety_factor.map(|f| format!("{f:.2}")).unwrap_or_else(|| "not solved".into())).collect::<Vec<_>>().join(", "),
                    coarse
                );
                sv.res.submodels = subs;
            }
            if !note.is_empty() {
                sv.res.refine_note = Some(note);
            }
            return;
        }
        // The case: the lowest of the fine figures and the coarse one outside the cubes.
        let rest = worst(&judged_boxes);
        let mut sf = SF_CAP;
        let mut peak = SF_CAP;
        let mut peak_at = sv.res.peak_at;
        let (mut at, mut mode, mut vm) = (sv.res.critical_at, sv.res.mode.clone(), 0.0f64);
        if let Some((e, ut)) = rest {
            let s = if ut > 1.0 / SF_CAP { 1.0 / ut } else { SF_CAP };
            sf = s;
            peak = s;
            at = g.element_center(e);
            peak_at = at;
            mode = if sv.per[e].2 > sv.per[e].1 { "interlayer".into() } else { "in_layer".into() };
            // Outside the cubes, the part grid by the critical distance, as without cubes.
            let l = self.material.critical_distance;
            if self.options.tcd && l > 0.0 {
                let judged = |e: usize| sv.judged[e] && outside(&judged_boxes, e);
                if let Some((ut, p, inter)) = tcd_point(g, &prep.young, &sv.per, &judged, l) {
                    sf = if ut > 1.0 / SF_CAP { 1.0 / ut } else { SF_CAP };
                    at = p;
                    mode = if inter { "interlayer".into() } else { "in_layer".into() };
                }
            }
        }
        let vm_rest = (0..g.elements()).filter(|&e| sv.judged[e] && outside(&judged_boxes, e)).map(|e| sv.per[e].0).fold(0.0, f64::max);
        vm = vm.max(vm_rest);
        for sm in subs.iter().filter(|s| s.converged != Some(false)) {
            vm = vm.max(sm.max_von_mises);
            let sp = if sm.peak_safety_factor > 0.0 { sm.peak_safety_factor } else { sm.safety_factor };
            if sp < peak {
                // The cube's worst voxel lies near its judged point (its own TCD point).
                peak = sp;
                peak_at = sm.critical_at;
            }
            if sm.safety_factor < sf {
                sf = sm.safety_factor;
                at = sm.critical_at;
                mode = sm.mode.clone();
            }
        }
        let r = &mut sv.res;
        r.coarse_safety_factor = Some(coarse);
        r.safety_factor = sf;
        r.peak_safety_factor = peak.min(sf);
        r.peak_at = peak_at;
        r.utilisation = 1.0 / sf;
        r.critical_at = at;
        r.mode = mode;
        r.max_von_mises = vm;
        r.refine_note = Some(format!(
            "{} cube(s) at {}: SF {} (coarse {:.2} on {:.2} mm voxels){}",
            subs.len(),
            subs.iter().map(|s| format!("{:.2} mm", s.voxel)).collect::<Vec<_>>().join(", "),
            subs.iter().map(|s| if s.converged == Some(false) { format!("{:.2} (not converged, not used)", s.safety_factor) } else { format!("{:.2}", s.safety_factor) }).collect::<Vec<_>>().join(", "),
            coarse,
            g.h,
            if note.is_empty() { String::new() } else { format!("; {note}") }
        ));
        r.submodels = subs;
    }

    /// One cube of a case round `c` (half side about `half`, on the part's grid, grown to take
    /// in a load that is partly inside when the cell budget allows), at a voxel about `hf` (the
    /// part's voxel over a whole number). Force driven: the part's elements outside the cube
    /// act on it through the cut-face nodes; each piece of material crossing a cut face takes
    /// that force and moment as a linear traction on its fine cut-face nodes, so a wall too thin
    /// for the part's grid carries what it really carries, not the coarse wall's stiffness. A
    /// piece no fixture of the case holds is held 3-2-1 on its cut face (statically
    /// determinate: the holds take only what the transfer does not balance).
    #[allow(clippy::too_many_arguments)]
    fn submodel(&self, case: &Case, fixtures: &[Fixture], prep: &Prepared, u: &[f64], c: [f64; 3], half: f64, hf: f64, rf: &Refine) -> Result<Submodel, String> {
        let g = &self.grid;
        let hc = g.h;
        let m = ((hc / hf).ceil() as usize).max(2);
        let hf = hc / m as f64;
        let kmax = ((0.5 * (rf.max_cells as f64).cbrt() / m as f64).floor() as i64).max(2);
        let live = |v: usize| -> bool {
            let [i, j, k] = g.node_ijk(v);
            (0..8usize).any(|o| {
                let (di, dj, dk) = (o & 1, (o >> 1) & 1, (o >> 2) & 1);
                i >= di && j >= dj && k >= dk && i - di < g.n[0] && j - dj < g.n[1] && k - dk < g.n[2] && prep.young[g.element(i - di, j - dj, k - dk)] > 0.0
            })
        };
        // The cube in elements of the part's grid: [lo, hi] per axis.
        let ce: [i64; 3] = std::array::from_fn(|a| ((c[a] - g.origin[a]) / hc).floor() as i64);
        let mut k = ((half / hc).ceil() as i64).clamp(2, kmax);
        let range = |k: i64| -> ([i64; 3], [i64; 3]) { (std::array::from_fn(|a| (ce[a] - k).max(0)), std::array::from_fn(|a| (ce[a] + k).min(g.n[a] as i64 - 1))) };
        let pts: Vec<Vec<[f64; 3]>> = case.loads.iter().map(|l| self.nodes(l.target()).into_iter().filter(|&v| live(v)).map(|v| g.node_position(v)).collect()).collect();
        let inside_of = |k: i64, p: &[f64; 3]| {
            let (lo, hi) = range(k);
            (0..3).all(|a| p[a] >= g.origin[a] + lo[a] as f64 * hc - 1e-9 && p[a] <= g.origin[a] + (hi[a] + 1) as f64 * hc + 1e-9)
        };
        for _ in 0..4 {
            let mut grow = k;
            for q in &pts {
                let n_in = q.iter().filter(|p| inside_of(k, p)).count();
                if n_in > 0 && n_in < q.len() {
                    let need = q.iter().map(|p| (0..3).map(|a| (((p[a] - g.origin[a]) / hc).round() as i64 - ce[a]).abs()).max().unwrap_or(0)).max().unwrap_or(0) + 1;
                    if need <= kmax {
                        grow = grow.max(need);
                    }
                }
            }
            if grow <= k {
                break;
            }
            k = grow;
        }
        let (lo, hi) = range(k);
        let in_box = |e: usize| {
            let ijk = g.element_ijk(e);
            (0..3).all(|a| ijk[a] as i64 >= lo[a] && ijk[a] as i64 <= hi[a])
        };
        let mut loads = Vec::new();
        let mut scaled = Vec::new();
        for (li, (l, q)) in case.loads.iter().zip(&pts).enumerate() {
            let n_in = q.iter().filter(|p| inside_of(k, p)).count();
            if q.is_empty() || n_in == 0 {
                continue;
            }
            let share = n_in as f64 / q.len() as f64;
            let l = if share < 0.999 {
                scaled.push(format!("load {} scaled by {:.2} (its share inside the cube)", li + 1, share));
                match l {
                    Load::Force { target, force } => Load::Force { target: target.clone(), force: force.map(|x| x * share) },
                    Load::Bearing { target, force } => Load::Bearing { target: target.clone(), force: force.map(|x| x * share) },
                    Load::Wrap { target, force } => Load::Wrap { target: target.clone(), force: force.map(|x| x * share) },
                    Load::Torque { target, center, axis, moment } => Load::Torque { target: target.clone(), center: *center, axis: *axis, moment: moment * share },
                    Load::Pressure { .. } => return Err(format!("load {} (a pressure) is only partly inside the cube", li + 1)),
                }
            } else {
                l.clone()
            };
            loads.push(l);
        }
        // What the outside does to the cube: minus the outside elements' internal forces at the
        // shared nodes.
        let young_out: Vec<f64> = (0..g.elements()).map(|e| if in_box(e) { 0.0 } else { prep.young[e] }).collect();
        let op = Operator::with_elasticity(*g, &self.d, self.material.nu_xy.clamp(-0.99, 0.499), vec![false; g.dofs()]);
        let mut f_out = vec![0.0; g.dofs()];
        op.apply(&young_out, u, &mut f_out);
        let young_in: Vec<f64> = (0..g.elements()).map(|e| if in_box(e) { prep.young[e] } else { 0.0 }).collect();
        let shared: Vec<usize> = (0..g.nodes()).filter(|&v| {
            let [i, j, kk] = g.node_ijk(v);
            let (mut a_in, mut a_out) = (false, false);
            for o in 0..8usize {
                let (di, dj, dk) = (o & 1, (o >> 1) & 1, (o >> 2) & 1);
                if i >= di && j >= dj && kk >= dk && i - di < g.n[0] && j - dj < g.n[1] && kk - dk < g.n[2] {
                    let e = g.element(i - di, j - dj, kk - dk);
                    a_in |= young_in[e] > 0.0;
                    a_out |= young_out[e] > 0.0;
                }
            }
            a_in && a_out
        }).collect();
        // The fine grid on the same cube.
        let n: [usize; 3] = std::array::from_fn(|a| (hi[a] - lo[a] + 1) as usize * m);
        let origin: [f64; 3] = std::array::from_fn(|a| g.origin[a] + lo[a] as f64 * hc);
        let grid = Grid { n, h: hf, origin };
        let vox = voxelize::voxelize_on(self.mesh, grid)?;
        // The band left unjudged round loads and holds keeps the part grid's width (its rings
        // of part voxels in fine voxels): the contact under a cord or a pin is not what the
        // cube is for, and a one-fine-voxel band would read its nodal forces as stress.
        let local = Options { exclude_layers: self.options.exclude_layers.max(1) * m, ..self.options.clone() };
        let ctx = Context::new(self.mesh, &vox, &local, self.material, true);
        // Pieces joined through faces: a bit hanging on an edge is a hinge on the fine grid, held
        // on its own cut face or left out, never a mechanism.
        let (labels, npieces) = voxelize::pieces_by_face(&grid, &vox.solid);
        let mat = voxelize::material_nodes(&grid, &vox.solid);
        // A cut node: a fine node on a face of the cube with part material just across that
        // face (a face of the cube that lies on the part's own surface is free, not cut).
        let on_face = |v: usize| -> Option<usize> {
            let ijk = grid.node_ijk(v);
            let p = grid.node_position(v);
            let ce: [i64; 3] = std::array::from_fn(|a| (((p[a] - g.origin[a]) / hc).floor() as i64).clamp(lo[a], hi[a]));
            (0..3).flat_map(|a| [(a, 0usize), (a, 1)]).find(|&(a, sd)| {
                let side = match (sd, ijk[a]) {
                    (0, 0) => lo[a] - 1,
                    (1, x) if x == grid.n[a] => hi[a] + 1,
                    _ => return false,
                };
                if side < 0 || side >= g.n[a] as i64 {
                    return false;
                }
                // The coarse elements across the face that touch this node (one, or two to four
                // when the node sits on a coarse edge or corner).
                let mut cells: Vec<[i64; 3]> = vec![ce];
                for b in (0..3).filter(|&b| b != a) {
                    let off = (p[b] - g.origin[b]) / hc;
                    if (off - off.round()).abs() < 1e-6 {
                        let r = off.round() as i64;
                        let more: Vec<[i64; 3]> = cells.iter().flat_map(|c| [r - 1, r].into_iter().map(move |x| {
                            let mut c = *c;
                            c[b] = x;
                            c
                        })).collect();
                        cells = more;
                    }
                }
                cells.into_iter().any(|mut c| {
                    c[a] = side;
                    (0..3).all(|b| c[b] >= 0 && c[b] < g.n[b] as i64) && prep.young[g.element(c[0] as usize, c[1] as usize, c[2] as usize)] > 0.0
                })
            })
            .map(|(a, sd)| 2 * a + sd)
        };
        let face_of: std::collections::HashMap<usize, usize> = (0..grid.nodes()).filter(|&v| mat[v]).filter_map(|v| on_face(v).map(|f| (v, f))).collect();
        let mut cut: Vec<usize> = face_of.keys().copied().collect();
        cut.sort_unstable();
        let mut cut_face = [false; 6];
        for &f in face_of.values() {
            cut_face[f] = true;
        }
        if cut.is_empty() {
            return Err("the cube cuts no material".into());
        }
        // Patches: cut-face nodes of one face joined through a solid element (each face of the
        // cube carries its own resultant, so a face cut along a wall stays apart from the
        // faces cut across it).
        let mut parent: std::collections::HashMap<usize, usize> = cut.iter().map(|&v| (v, v)).collect();
        fn root(p: &mut std::collections::HashMap<usize, usize>, v: usize) -> usize {
            let mut r = v;
            while p[&r] != r {
                r = p[&r];
            }
            let mut x = v;
            while p[&x] != r {
                let nx = p[&x];
                p.insert(x, r);
                x = nx;
            }
            r
        }
        for e in (0..grid.elements()).filter(|&e| vox.solid[e]) {
            let ns: Vec<usize> = grid.element_nodes(e).into_iter().filter(|v| parent.contains_key(v)).collect();
            for (i, &x) in ns.iter().enumerate() {
                let Some(&y) = ns[..i].iter().find(|&&y| face_of[&y] == face_of[&x]) else { continue };
                let (a, b) = (root(&mut parent, x), root(&mut parent, y));
                if a != b {
                    parent.insert(a, b);
                }
            }
        }
        let mut patch_of: std::collections::HashMap<usize, usize> = std::collections::HashMap::new();
        let mut patches: Vec<Vec<usize>> = Vec::new();
        let mut ids: std::collections::HashMap<usize, usize> = std::collections::HashMap::new();
        for &v in &cut {
            let r = root(&mut parent, v);
            let id = *ids.entry(r).or_insert_with(|| {
                patches.push(Vec::new());
                patches.len() - 1
            });
            patches[id].push(v);
            patch_of.insert(v, id);
        }
        // Each shared coarse node's force goes to the patch of the nearest fine cut node.
        let cell = hc;
        let key = |p: [f64; 3]| -> [i64; 3] { std::array::from_fn(|a| ((p[a] - origin[a]) / cell).floor() as i64) };
        let mut hash: std::collections::HashMap<[i64; 3], Vec<usize>> = std::collections::HashMap::new();
        for &v in &cut {
            hash.entry(key(grid.node_position(v))).or_default().push(v);
        }
        let mut res: Vec<([f64; 3], Vec<([f64; 3], [f64; 3])>)> = vec![([0.0; 3], Vec::new()); patches.len()];
        let mut lost = 0.0f64;
        let mut moved = 0.0f64;
        for &v in &shared {
            let t = [-f_out[3 * v], -f_out[3 * v + 1], -f_out[3 * v + 2]];
            let mag = (t[0] * t[0] + t[1] * t[1] + t[2] * t[2]).sqrt();
            if mag == 0.0 {
                continue;
            }
            moved += mag;
            let p = g.node_position(v);
            let kq = key(p);
            let mut best: Option<(f64, usize)> = None;
            for dz in -2..=2 {
                for dy in -2..=2 {
                    for dx in -2..=2 {
                        if let Some(list) = hash.get(&[kq[0] + dx, kq[1] + dy, kq[2] + dz]) {
                            for &w in list {
                                let d = d2(grid.node_position(w), p);
                                if best.is_none_or(|b| d < b.0) {
                                    best = Some((d, w));
                                }
                            }
                        }
                    }
                }
            }
            match best {
                Some((_, w)) => {
                    let id = patch_of[&w];
                    for a in 0..3 {
                        res[id].0[a] += t[a];
                    }
                    res[id].1.push((p, t));
                }
                None => lost += mag,
            }
        }
        let mut f_cut = vec![0.0; grid.dofs()];
        for (id, nodes) in patches.iter().enumerate() {
            let (fsum, items) = &res[id];
            if items.is_empty() {
                continue;
            }
            let nn = nodes.len() as f64;
            let cen: [f64; 3] = std::array::from_fn(|a| nodes.iter().map(|&v| grid.node_position(v)[a]).sum::<f64>() / nn);
            // The moment about the patch's centre.
            let mut mo = [0.0; 3];
            for (p, t) in items {
                let r = [p[0] - cen[0], p[1] - cen[1], p[2] - cen[2]];
                mo[0] += r[1] * t[2] - r[2] * t[1];
                mo[1] += r[2] * t[0] - r[0] * t[2];
                mo[2] += r[0] * t[1] - r[1] * t[0];
            }
            // f_i = F / n + w x r_i, with I w = M (I = sum |r|^2 1 - r r^T).
            let mut inertia = [[0.0; 3]; 3];
            for &v in nodes {
                let q = grid.node_position(v);
                let r = [q[0] - cen[0], q[1] - cen[1], q[2] - cen[2]];
                let rr = r[0] * r[0] + r[1] * r[1] + r[2] * r[2];
                for a in 0..3 {
                    for b in 0..3 {
                        inertia[a][b] += if a == b { rr } else { 0.0 } - r[a] * r[b];
                    }
                }
            }
            let tr = inertia[0][0] + inertia[1][1] + inertia[2][2];
            for (a, row) in inertia.iter_mut().enumerate() {
                row[a] += 1e-6 * tr.max(1e-12);
            }
            let inv = invert3(inertia);
            let w: [f64; 3] = std::array::from_fn(|a| (0..3).map(|b| inv[a][b] * mo[b]).sum());
            for &v in nodes {
                let q = grid.node_position(v);
                let r = [q[0] - cen[0], q[1] - cen[1], q[2] - cen[2]];
                let wr = [w[1] * r[2] - w[2] * r[1], w[2] * r[0] - w[0] * r[2], w[0] * r[1] - w[1] * r[0]];
                for a in 0..3 {
                    f_cut[3 * v + a] += fsum[a] / nn + wr[a];
                }
            }
        }
        let fx: Vec<Fixture> = fixtures.iter().map(|f| Fixture { optional: true, ..f.clone() }).collect();
        // Pieces the case's fixtures hold inside the cube; the others are held 3-2-1.
        let mut held_piece = vec![false; npieces];
        for f in &fx {
            for v in ctx.nodes(&f.target) {
                let [i, j, kk] = grid.node_ijk(v);
                for o in 0..8usize {
                    let (di, dj, dk) = (o & 1, (o >> 1) & 1, (o >> 2) & 1);
                    if i >= di && j >= dj && kk >= dk && i - di < grid.n[0] && j - dj < grid.n[1] && kk - dk < grid.n[2] {
                        let l = labels[grid.element(i - di, j - dj, kk - dk)];
                        if l != usize::MAX {
                            held_piece[l] = true;
                        }
                    }
                }
            }
        }
        let piece_of = |v: usize| -> Option<usize> {
            let [i, j, kk] = grid.node_ijk(v);
            (0..8usize).find_map(|o| {
                let (di, dj, dk) = (o & 1, (o >> 1) & 1, (o >> 2) & 1);
                (i >= di && j >= dj && kk >= dk && i - di < grid.n[0] && j - dj < grid.n[1] && kk - dk < grid.n[2]).then(|| labels[grid.element(i - di, j - dj, kk - dk)]).filter(|&l| l != usize::MAX)
            })
        };
        let mut by_piece: std::collections::HashMap<usize, Vec<usize>> = std::collections::HashMap::new();
        for &v in &cut {
            if let Some(l) = piece_of(v) {
                if !held_piece[l] {
                    by_piece.entry(l).or_default().push(v);
                }
            }
        }
        let mut extra = Vec::new();
        for nodes in by_piece.values() {
            let pos = |v: usize| grid.node_position(v);
            let a = nodes[0];
            let b = *nodes.iter().max_by(|x, y| d2(pos(**x), pos(a)).total_cmp(&d2(pos(**y), pos(a)))).unwrap_or(&a);
            let ab = unit([pos(b)[0] - pos(a)[0], pos(b)[1] - pos(a)[1], pos(b)[2] - pos(a)[2]]);
            let off = |v: usize| {
                let r = [pos(v)[0] - pos(a)[0], pos(v)[1] - pos(a)[1], pos(v)[2] - pos(a)[2]];
                let s = r[0] * ab[0] + r[1] * ab[1] + r[2] * ab[2];
                (r[0] * r[0] + r[1] * r[1] + r[2] * r[2] - s * s).max(0.0)
            };
            let cc = *nodes.iter().max_by(|x, y| off(**x).total_cmp(&off(**y))).unwrap_or(&a);
            extra.extend([3 * a, 3 * a + 1, 3 * a + 2]);
            if b != a {
                let dom = (0..3).max_by(|&x, &y| ab[x].abs().total_cmp(&ab[y].abs())).unwrap_or(0);
                extra.extend((0..3).filter(|&x| x != dom).map(|x| 3 * b + x));
            }
            if cc != a && cc != b {
                let r1 = [pos(b)[0] - pos(a)[0], pos(b)[1] - pos(a)[1], pos(b)[2] - pos(a)[2]];
                let r2 = [pos(cc)[0] - pos(a)[0], pos(cc)[1] - pos(a)[1], pos(cc)[2] - pos(a)[2]];
                let nrm = [r1[1] * r2[2] - r1[2] * r2[1], r1[2] * r2[0] - r1[0] * r2[2], r1[0] * r2[1] - r1[1] * r2[0]];
                let dom = (0..3).max_by(|&x, &y| nrm[x].abs().total_cmp(&nrm[y].abs())).unwrap_or(2);
                extra.push(3 * cc + dom);
            }
        }
        let prep_f = ctx.prepare_with(&fx, &labels, npieces, &extra)?;
        let case_f = Case { loads, fixtures: fx, ..case.clone() };
        let cen: [f64; 3] = std::array::from_fn(|a| origin[a] + 0.5 * n[a] as f64 * hf);
        let band = |a: usize| {
            let hh = 0.5 * n[a] as f64 * hf;
            (1.5 * hc).max(0.25 * hh).min(0.45 * hh)
        };
        let jmin: [f64; 3] = std::array::from_fn(|a| origin[a] + if cut_face[2 * a] { band(a) } else { 0.0 });
        let jmax: [f64; 3] = std::array::from_fn(|a| origin[a] + n[a] as f64 * hf - if cut_face[2 * a + 1] { band(a) } else { 0.0 });
        let jh = (0..3).map(|a| 0.5 * (jmax[a] - jmin[a])).fold(f64::INFINITY, f64::min);
        let sv = ctx.solve_full(&case_f, &prep_f, Some(&f_cut), Some((jmin, jmax)), false)?;
        let mut warnings = sv.res.warnings.clone();
        // The 3-2-1 holds are statically determinate: when the cut faces and the loads inside
        // balance, they take nothing. A cube whose holds take a fair share of the load (its cut
        // faces do not carry what the part carries there, for example a flap cut off from the
        // patch that holds its load) is not judged: the part grid's figure stands.
        if !extra.is_empty() {
            let mut f = ctx.forces(&case_f, &prep_f).0;
            for (a, b) in f.iter_mut().zip(&f_cut) {
                *a += b;
            }
            let op_f = Operator::with_elasticity(grid, &ctx.d, self.material.nu_xy.clamp(-0.99, 0.499), vec![false; grid.dofs()]);
            let mut ku = vec![0.0; grid.dofs()];
            op_f.apply(&prep_f.young, &sv.u, &mut ku);
            let held: f64 = extra.iter().map(|&d| (ku[d] - f[d]).abs()).sum();
            let total: f64 = f.iter().map(|x| x.abs()).sum();
            if total > 0.0 && held > 0.25 * total {
                return Err(format!("the cube's holds take {:.0} % of its load (its cut faces do not balance it)", 100.0 * held / total));
            }
        }
        if lost > 0.01 * moved {
            warnings.push(format!("{:.0} % of the cut-face force found no fine material near it", 100.0 * lost / moved));
        }
        if let Some(why) = &sv.res.ill_posed {
            if !why.starts_with("rigid rotation") {
                return Err(why.clone());
            }
            warnings.push(why.clone());
        }
        Ok(Submodel {
            center: cen,
            half: (0..3).map(|a| 0.5 * n[a] as f64 * hf).fold(f64::INFINITY, f64::min),
            voxel: hf,
            judged_half: jh,
            judged_min: jmin,
            judged_max: jmax,
            safety_factor: sv.res.safety_factor,
            peak_safety_factor: sv.res.peak_safety_factor,
            mode: sv.res.mode.clone(),
            critical_at: sv.res.critical_at,
            max_von_mises: sv.res.max_von_mises,
            loads_inside: case_f.loads.len(),
            loads_scaled: scaled,
            warnings,
            ..Default::default()
        })
    }

    /// An element field on the input mesh's vertices: the mean over the carrying elements
    /// around each vertex's nearest node (a ring further out when none).
    fn to_vertices(&self, field: &[f64], young: &[f64]) -> Vec<f32> {
        let g = &self.grid;
        self.mesh
            .positions
            .par_chunks_exact(3)
            .map(|p| {
                let ijk: [usize; 3] = std::array::from_fn(|a| (((p[a] as f64 - g.origin[a]) / g.h).round().max(0.0) as usize).min(g.n[a]));
                for ring in 1..=3usize {
                    let (mut sum, mut count) = (0.0, 0usize);
                    let range = |a: usize| ijk[a].saturating_sub(ring)..=(ijk[a] + ring - 1).min(g.n[a] - 1);
                    for k in range(2) {
                        for j in range(1) {
                            for i in range(0) {
                                let e = g.element(i, j, k);
                                if young[e] > 0.0 {
                                    sum += field[e];
                                    count += 1;
                                }
                            }
                        }
                    }
                    if count > 0 {
                        return (sum / count as f64) as f32;
                    }
                }
                0.0
            })
            .collect()
    }
}

/// The nodes of carrying elements.
fn live_nodes(g: &Grid, young: &[f64]) -> Vec<usize> {
    let mut live = vec![false; g.nodes()];
    for e in (0..g.elements()).filter(|&e| young[e] > 0.0) {
        for v in g.element_nodes(e) {
            live[v] = true;
        }
    }
    (0..g.nodes()).filter(|&v| live[v]).collect()
}

/// When every landed fixture is a bore (or a tube or cylinder region) on one common axis: a
/// point on it and its direction.
fn one_axis(targets: &[&Target]) -> Option<([f64; 3], [f64; 3])> {
    let mut axis: Option<([f64; 3], [f64; 3], f64)> = None;
    for t in targets {
        let (b, a, r) = match t {
            Target::Bore { base, axis, radius, .. } => (*base, unit(*axis), *radius),
            Target::Region { region: Region::Tube { base, axis, outer, .. } } | Target::Region { region: Region::Cylinder { base, axis, radius: outer, .. } } => (*base, unit(*axis), *outer),
            _ => return None,
        };
        match axis {
            None => axis = Some((b, a, r)),
            Some((b0, a0, r0)) => {
                let along = a[0] * a0[0] + a[1] * a0[1] + a[2] * a0[2];
                let d: [f64; 3] = std::array::from_fn(|i| b[i] - b0[i]);
                let t = d[0] * a0[0] + d[1] * a0[1] + d[2] * a0[2];
                let off = (0..3).map(|i| (d[i] - t * a0[i]).powi(2)).sum::<f64>().sqrt();
                if along.abs() < 0.98 || off > r.max(r0) {
                    return None;
                }
            }
        }
    }
    axis.map(|(b, a, _)| (b, a))
}

/// When the held nodes lie along a line (their second spread under 4 % of the part's diagonal
/// and under a third of the first): a point on it and its direction. Several holds on one line
/// cannot stop a turn about it any more than one pin can.
fn held_line(g: &Grid, solid: &[bool], held: &[usize]) -> Option<([f64; 3], [f64; 3])> {
    if held.len() < 3 {
        return None;
    }
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for e in (0..g.elements()).filter(|&e| solid[e]) {
        let c = g.element_center(e);
        for a in 0..3 {
            lo[a] = lo[a].min(c[a]);
            hi[a] = hi[a].max(c[a]);
        }
    }
    let diag = (0..3).map(|a| (hi[a] - lo[a]).powi(2)).sum::<f64>().sqrt();
    let n = held.len() as f64;
    let mut c = [0.0; 3];
    for &v in held {
        let x = g.node_position(v);
        for a in 0..3 {
            c[a] += x[a] / n;
        }
    }
    let mut m = [[0.0; 3]; 3];
    for &v in held {
        let x = g.node_position(v);
        let d: [f64; 3] = std::array::from_fn(|a| x[a] - c[a]);
        for a in 0..3 {
            for b in 0..3 {
                m[a][b] += d[a] * d[b] / n;
            }
        }
    }
    // Largest spread direction by power iteration, then the spread across it.
    let mut v = [1.0, 0.7, 0.4];
    for _ in 0..100 {
        let w: [f64; 3] = std::array::from_fn(|a| (0..3).map(|b| m[a][b] * v[b]).sum::<f64>());
        let l = (w[0] * w[0] + w[1] * w[1] + w[2] * w[2]).sqrt();
        if l <= 0.0 {
            return None;
        }
        v = w.map(|x| x / l);
    }
    let l1: f64 = (0..3).map(|a| v[a] * (0..3).map(|b| m[a][b] * v[b]).sum::<f64>()).sum();
    let trace = m[0][0] + m[1][1] + m[2][2];
    // Second spread: at most the rest of the trace.
    let l2 = (trace - l1).max(0.0);
    (l2.sqrt() < 0.04 * diag && l2.sqrt() < l1.sqrt() / 3.0).then_some((c, v))
}

/// The turn about the axis through `c` along `a` fitted to a displacement field: the share of
/// the field it explains and its angle, radians.
fn pivot_fit(g: &Grid, young: &[f64], u: &[f64], c: [f64; 3], a: [f64; 3]) -> (f64, f64) {
    let nodes = live_nodes(g, young);
    let (mut num, mut den, mut total) = (0.0, 0.0, 0.0);
    let arm = |v: usize| -> [f64; 3] {
        let x = g.node_position(v);
        let r: [f64; 3] = std::array::from_fn(|i| x[i] - c[i]);
        [a[1] * r[2] - a[2] * r[1], a[2] * r[0] - a[0] * r[2], a[0] * r[1] - a[1] * r[0]]
    };
    for &v in &nodes {
        let w = arm(v);
        num += (0..3).map(|i| w[i] * u[3 * v + i]).sum::<f64>();
        den += (0..3).map(|i| w[i] * w[i]).sum::<f64>();
        total += (0..3).map(|i| u[3 * v + i].powi(2)).sum::<f64>();
    }
    if den <= 0.0 || total <= 0.0 {
        return (0.0, 0.0);
    }
    let theta = num / den;
    let miss: f64 = nodes.iter().map(|&v| {
        let w = arm(v);
        (0..3).map(|i| (u[3 * v + i] - theta * w[i]).powi(2)).sum::<f64>()
    }).sum();
    ((1.0 - miss / total).clamp(0.0, 1.0), theta.abs())
}

/// The best rigid motion (translation plus small rotation) fitted to a displacement field over
/// the nodes of carrying elements: the share of the field it explains (1 - |u - u_rigid|^2 /
/// |u|^2) and its rotation, radians.
fn rigid_fit(g: &Grid, young: &[f64], u: &[f64]) -> (f64, f64) {
    let nodes = live_nodes(g, young);
    if nodes.is_empty() {
        return (0.0, 0.0);
    }
    let n = nodes.len() as f64;
    let (mut c, mut t) = ([0.0; 3], [0.0; 3]);
    for &v in &nodes {
        let x = g.node_position(v);
        for a in 0..3 {
            c[a] += x[a] / n;
            t[a] += u[3 * v + a] / n;
        }
    }
    // Rotation w: (sum |r|^2 I - r r^T) w = sum r x (u - t).
    let mut j = [[0.0; 3]; 3];
    let mut rhs = [0.0; 3];
    let mut total = 0.0;
    for &v in &nodes {
        let x = g.node_position(v);
        let r: [f64; 3] = std::array::from_fn(|a| x[a] - c[a]);
        let du: [f64; 3] = std::array::from_fn(|a| u[3 * v + a] - t[a]);
        let rr = r[0] * r[0] + r[1] * r[1] + r[2] * r[2];
        for a in 0..3 {
            for b in 0..3 {
                j[a][b] += if a == b { rr } else { 0.0 } - r[a] * r[b];
            }
        }
        let cr = [r[1] * du[2] - r[2] * du[1], r[2] * du[0] - r[0] * du[2], r[0] * du[1] - r[1] * du[0]];
        for a in 0..3 {
            rhs[a] += cr[a];
        }
        total += (0..3).map(|a| u[3 * v + a].powi(2)).sum::<f64>();
    }
    if total <= 0.0 {
        return (0.0, 0.0);
    }
    let det = j[0][0] * (j[1][1] * j[2][2] - j[1][2] * j[2][1]) - j[0][1] * (j[1][0] * j[2][2] - j[1][2] * j[2][0]) + j[0][2] * (j[1][0] * j[2][1] - j[1][1] * j[2][0]);
    let w: [f64; 3] = if det.abs() > 1e-12 {
        let col = |k: usize| -> f64 {
            let mut m = j;
            for a in 0..3 {
                m[a][k] = rhs[a];
            }
            m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1]) - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0]) + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0])
        };
        [col(0) / det, col(1) / det, col(2) / det]
    } else {
        [0.0; 3]
    };
    let mut miss = 0.0;
    for &v in &nodes {
        let x = g.node_position(v);
        let r: [f64; 3] = std::array::from_fn(|a| x[a] - c[a]);
        let wr = [w[1] * r[2] - w[2] * r[1], w[2] * r[0] - w[0] * r[2], w[0] * r[1] - w[1] * r[0]];
        miss += (0..3).map(|a| (u[3 * v + a] - t[a] - wr[a]).powi(2)).sum::<f64>();
    }
    let turn = (w[0] * w[0] + w[1] * w[1] + w[2] * w[2]).sqrt();
    ((1.0 - miss / total).clamp(0.0, 1.0), turn)
}

fn add(a: &mut [f64; 3], b: [f64; 3]) {
    for i in 0..3 {
        a[i] += b[i];
    }
}

fn d2(a: [f64; 3], b: [f64; 3]) -> f64 {
    (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)
}

/// Centre, unit normal and area of triangle `t`.
fn tri_geom(mesh: &Mesh, t: usize) -> ([f64; 3], [f64; 3], f64) {
    let p = &mesh.positions;
    let v = |k: usize| -> [f64; 3] {
        let i = 3 * mesh.indices[3 * t + k] as usize;
        [p[i] as f64, p[i + 1] as f64, p[i + 2] as f64]
    };
    let (a, b, c) = (v(0), v(1), v(2));
    let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let w = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
    let n = [u[1] * w[2] - u[2] * w[1], u[2] * w[0] - u[0] * w[2], u[0] * w[1] - u[1] * w[0]];
    let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    let centre = [0, 1, 2].map(|i| (a[i] + b[i] + c[i]) / 3.0);
    if l > 0.0 { (centre, [n[0] / l, n[1] / l, n[2] / l], l / 2.0) } else { (centre, [0.0; 3], 0.0) }
}

/// The triangles of the faces picked at `seeds`: from the triangle nearest each seed, the
/// connected ones whose normal is within `angle` degrees of the seed triangle's.
pub fn face_triangles(mesh: &Mesh, seeds: &[[f64; 3]], angle: f64) -> Vec<usize> {
    let nt = mesh.indices.len() / 3;
    if nt == 0 {
        return Vec::new();
    }
    let geo: Vec<([f64; 3], [f64; 3], f64)> = (0..nt).into_par_iter().map(|t| tri_geom(mesh, t)).collect();
    // Triangles sharing an edge.
    let mut edges: std::collections::HashMap<(u32, u32), Vec<usize>> = std::collections::HashMap::new();
    for t in 0..nt {
        for k in 0..3 {
            let (a, b) = (mesh.indices[3 * t + k], mesh.indices[3 * t + (k + 1) % 3]);
            edges.entry((a.min(b), a.max(b))).or_default().push(t);
        }
    }
    let cos = angle.to_radians().cos();
    let mut picked = vec![false; nt];
    for s in seeds {
        let seed = (0..nt).min_by(|&a, &b| point_tri_d2(mesh, a, *s).total_cmp(&point_tri_d2(mesh, b, *s))).unwrap_or(0);
        let n0 = geo[seed].1;
        let mut stack = vec![seed];
        picked[seed] = true;
        while let Some(t) = stack.pop() {
            for k in 0..3 {
                let (a, b) = (mesh.indices[3 * t + k], mesh.indices[3 * t + (k + 1) % 3]);
                for &o in &edges[&(a.min(b), a.max(b))] {
                    let n = geo[o].1;
                    if !picked[o] && n[0] * n0[0] + n[1] * n0[1] + n[2] * n0[2] >= cos {
                        picked[o] = true;
                        stack.push(o);
                    }
                }
            }
        }
    }
    (0..nt).filter(|&t| picked[t]).collect()
}

/// Points over the picked faces, about `spacing` apart.
pub fn face_samples(mesh: &Mesh, seeds: &[[f64; 3]], angle: f64, spacing: f64) -> Vec<[f64; 3]> {
    let p = &mesh.positions;
    let mut out = Vec::new();
    for t in face_triangles(mesh, seeds, angle) {
        let v = |k: usize| -> [f64; 3] {
            let i = 3 * mesh.indices[3 * t + k] as usize;
            [p[i] as f64, p[i + 1] as f64, p[i + 2] as f64]
        };
        let (a, b, c) = (v(0), v(1), v(2));
        let longest = d2(a, b).max(d2(b, c)).max(d2(c, a)).sqrt();
        let n = ((longest / spacing.max(1e-6)).ceil() as usize).clamp(1, 200);
        for i in 0..=n {
            for j in 0..=n - i {
                let (u, w) = (i as f64 / n as f64, j as f64 / n as f64);
                out.push(std::array::from_fn(|k| a[k] + u * (b[k] - a[k]) + w * (c[k] - a[k])));
            }
        }
    }
    out
}

/// Squared distance from a point to a triangle (closest point by regions, Ericson 5.1.5).
fn point_tri_d2(mesh: &Mesh, t: usize, q: [f64; 3]) -> f64 {
    let p = &mesh.positions;
    let v = |k: usize| -> [f64; 3] {
        let i = 3 * mesh.indices[3 * t + k] as usize;
        [p[i] as f64, p[i + 1] as f64, p[i + 2] as f64]
    };
    let (a, b, c) = (v(0), v(1), v(2));
    let sub = |x: [f64; 3], y: [f64; 3]| [x[0] - y[0], x[1] - y[1], x[2] - y[2]];
    let dot = |x: [f64; 3], y: [f64; 3]| x[0] * y[0] + x[1] * y[1] + x[2] * y[2];
    let (ab, ac, ap) = (sub(b, a), sub(c, a), sub(q, a));
    let (d1, d2v) = (dot(ab, ap), dot(ac, ap));
    let at = |s: f64, u: f64| -> [f64; 3] { std::array::from_fn(|i| a[i] + s * ab[i] + u * ac[i]) };
    let closest = if d1 <= 0.0 && d2v <= 0.0 {
        a
    } else {
        let bp = sub(q, b);
        let (d3, d4) = (dot(ab, bp), dot(ac, bp));
        if d3 >= 0.0 && d4 <= d3 {
            b
        } else {
            let vc = d1 * d4 - d3 * d2v;
            if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
                at(d1 / (d1 - d3), 0.0)
            } else {
                let cp = sub(q, c);
                let (d5, d6) = (dot(ab, cp), dot(ac, cp));
                if d6 >= 0.0 && d5 <= d6 {
                    c
                } else {
                    let vb = d5 * d2v - d1 * d6;
                    if vb <= 0.0 && d2v >= 0.0 && d6 <= 0.0 {
                        at(0.0, d2v / (d2v - d6))
                    } else {
                        let va = d3 * d6 - d5 * d4;
                        if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
                            let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
                            std::array::from_fn(|i| b[i] + w * (c[i] - b[i]))
                        } else {
                            let den = 1.0 / (va + vb + vc);
                            at(vb * den, vc * den)
                        }
                    }
                }
            }
        }
    };
    d2(closest, q)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::solid::voxelize::{block_with_hole, box_mesh};

    fn beam_setup(force: f64) -> Setup {
        // A 40 x 4 x 4 bar held on its x = 0 face, pushed down on its x = 40 face.
        Setup::Cases {
            fixtures: vec![Fixture { name: "root".into(), target: Target::Region { region: Region::Box { min: [-0.1, -1.0, -1.0], max: [0.1, 5.0, 5.0] } }, fix: [true; 3], optional: false }],
            cases: vec![Case { name: "tip".into(), loads: vec![Load::Force { target: Target::Region { region: Region::Box { min: [39.9, -1.0, -1.0], max: [40.1, 5.0, 5.0] } }, force: [0.0, 0.0, -force] }], ..Default::default() }],
        }
    }

    #[test]
    fn an_isotropic_cantilever_matches_beam_theory() {
        let mesh = box_mesh([0.0; 3], [40.0, 4.0, 4.0]);
        let m = PrintMaterial::isotropic("test", 2000.0, 0.3, 1e-3, 50.0);
        let opts = Options { voxel: Some(0.5), exclude_layers: 2, ..Options::default() };
        let r = stress_test(&mesh, &m, &beam_setup(10.0), &opts).unwrap();
        let c = &r.report.cases[0];
        // δ = F L³ / (3 E I), I = b h³ / 12 = 21.33: 10 × 64000 / (3 × 2000 × 21.33) = 5.0 mm.
        assert!((c.max_displacement - 5.0).abs() / 5.0 < 0.12, "{}", c.max_displacement);
        // σ = M c / I at the root = 10 × 40 × 2 / 21.33 = 37.5 MPa; away from the held face it
        // reads a little lower (one ring left out).
        assert!(c.max_von_mises > 25.0 && c.max_von_mises < 50.0, "{}", c.max_von_mises);
        assert!((c.applied[2] + 10.0).abs() < 1e-6);
        assert_eq!(r.von_mises[0].len(), mesh.positions.len() / 3);
        assert!(r.report.fill > 0.99);
        assert!((c.safety_factor - 50.0 / c.max_von_mises).abs() < 1e-9 || c.mode == "interlayer");
    }

    /// A sparse core under a 1 mm skin: a quarter of the section is infill, the beam is a little
    /// softer (the skin carries most of the bending), the mass falls.
    #[test]
    fn infill_under_a_skin_softens_the_beam() {
        let mesh = box_mesh([0.0; 3], [40.0, 4.0, 4.0]);
        let m = PrintMaterial::isotropic("test", 2000.0, 0.3, 1e-3, 50.0);
        let solid = Options { voxel: Some(0.5), exclude_layers: 2, ..Options::default() };
        let sparse = Options { infill: Some(Infill { skin: 1.0, density: 0.2, stiffness_exponent: 1.5, strength_exponent: 1.5 }), ..solid.clone() };
        let a = stress_test(&mesh, &m, &beam_setup(10.0), &solid).unwrap();
        let b = stress_test(&mesh, &m, &beam_setup(10.0), &sparse).unwrap();
        assert_eq!(a.report.infill_fraction, 0.0);
        assert!((b.report.infill_fraction - 0.25).abs() < 0.05, "{}", b.report.infill_fraction);
        // EI: (21.33 - 1.33) E + 0.2^1.5 x 1.33 E = 20.12 E against 21.33 E: 6 % softer.
        let ratio = b.report.cases[0].max_displacement / a.report.cases[0].max_displacement;
        assert!(ratio > 1.02 && ratio < 1.12, "{ratio}");
        assert!(b.report.cases[0].safety_factor <= a.report.cases[0].safety_factor * 1.01);
    }

    #[test]
    fn layers_across_the_bending_weaken_the_part() {
        let mesh = box_mesh([0.0; 3], [40.0, 4.0, 4.0]);
        let petg = PrintMaterial::preset("petg").unwrap();
        let flat = Options { voxel: Some(0.5), build: [0.0, 0.0, 1.0], ..Options::default() };
        let upright = Options { build: [1.0, 0.0, 0.0], ..flat.clone() };
        let a = stress_test(&mesh, &petg, &beam_setup(5.0), &flat).unwrap();
        let b = stress_test(&mesh, &petg, &beam_setup(5.0), &upright).unwrap();
        let (ca, cb) = (&a.report.cases[0], &b.report.cases[0]);
        // Printed upright the bending stress pulls the layers apart: lower safety factor,
        // governed by the layer bond, and a softer beam.
        assert!(cb.safety_factor < 0.8 * ca.safety_factor, "{} vs {}", cb.safety_factor, ca.safety_factor);
        assert_eq!(cb.mode, "interlayer");
        assert!(cb.max_displacement > ca.max_displacement);
    }

    #[test]
    fn rotated_elasticity_is_the_same_material() {
        let petg = PrintMaterial::preset("PETG").unwrap();
        let dz = petg.elasticity([0.0, 0.0, 1.0]);
        let dl = petg.local_elasticity();
        for i in 0..6 {
            for j in 0..6 {
                assert!((dz[i][j] - dl[i][j]).abs() < 1e-9);
            }
        }
        // Built along x: the x modulus is the through-layer one.
        let dx = petg.elasticity([1.0, 0.0, 0.0]);
        assert!((dx[0][0] - dl[2][2]).abs() < 1e-6, "{} {}", dx[0][0], dl[2][2]);
        // An isotropic material is the same in any frame.
        let iso = PrintMaterial::isotropic("i", 1000.0, 0.3, 1e-3, 10.0);
        let a = iso.elasticity([0.3, -0.5, 0.8]);
        let b = iso.local_elasticity();
        for i in 0..6 {
            for j in 0..6 {
                assert!((a[i][j] - b[i][j]).abs() < 1e-6, "{i} {j}");
            }
        }
        assert!(petg.check().is_ok());
        assert!(PrintMaterial::preset("tpu").is_some() && PrintMaterial::preset("PLA+").is_some());
    }

    #[test]
    fn a_pin_bearing_load_and_a_picked_face() {
        // A lug: block with a hole, held on its far face (picked by a point on it), the pin
        // pulling along +x.
        let mesh = block_with_hole([0.0; 3], [24.0, 12.0, 4.0], 6.0, 6.0, 2.0, 40);
        let petg = PrintMaterial::preset("PETG").unwrap();
        let setup = Setup::Cases {
            fixtures: vec![Fixture { name: "end".into(), target: Target::Faces { seeds: vec![[24.0, 6.0, 2.0]], angle: 20.0 }, fix: [true; 3], optional: false }],
            cases: vec![Case {
                name: "pin".into(),
                loads: vec![Load::Bearing { target: Target::Bore { base: [6.0, 6.0, 0.0], axis: [0.0, 0.0, 1.0], radius: 2.0, length: 4.0 }, force: [-60.0, 0.0, 0.0] }],
                ..Default::default()
            }],
        };
        let r = stress_test(&mesh, &petg, &setup, &Options { voxel: Some(0.4), ..Options::default() }).unwrap();
        let c = &r.report.cases[0];
        assert!((c.applied[0] + 60.0).abs() < 1e-6, "{:?}", c.applied);
        assert!(c.max_von_mises > 1.0 && c.safety_factor.is_finite());
        // The peak sits beside the hole, not at the held face.
        assert!(c.critical_at[0] < 14.0, "{:?}", c.critical_at);
        assert!(r.report.bores.iter().any(|b| (b.radius - 2.0).abs() < 0.5));
    }

    #[test]
    fn a_case_without_fixture_is_an_error_and_cancel_stops() {
        let mesh = box_mesh([0.0; 3], [10.0, 4.0, 4.0]);
        let petg = PrintMaterial::preset("PETG").unwrap();
        let setup = Setup::Cases { fixtures: vec![], cases: vec![Case { name: "x".into(), ..Default::default() }] };
        assert!(stress_test(&mesh, &petg, &setup, &Options { voxel: Some(1.0), ..Options::default() }).is_err());
        let e = stress_test_with(&mesh, &petg, &beam_setup(1.0), &Options { voxel: Some(1.0), ..Options::default() }, &mut |_| false).unwrap_err();
        assert_eq!(e, crate::solid::CANCELLED);
    }

    #[test]
    fn a_study_reads_from_json() {
        let j = serde_json::json!({
            "name": "bar",
            "mesh": box_mesh([0.0; 3], [20.0, 4.0, 4.0]),
            "material": "PLA+",
            "setup": {"mode": "cases",
                "fixtures": [{"target": {"kind": "region", "region": {"shape": "box", "min": [-0.1, -1, -1], "max": [0.1, 5, 5]}}}],
                "cases": [{"name": "pull", "loads": [{"type": "force", "target": {"kind": "patch", "center": [20, 2, 2], "radius": 1.5}, "force": [100, 0, 0]}]}]},
            "options": {"voxel": 1.0}
        });
        let s: StressStudy = serde_json::from_value(j).unwrap();
        let r = run_study(&s, None).unwrap();
        assert_eq!(r.report.name, "bar");
        assert_eq!(r.report.material, "PLA+");
        assert!(r.report.cases[0].max_von_mises > 0.0);
        assert!(r.report.passed);
    }

    #[test]
    fn a_load_that_lands_only_on_held_nodes_is_ill_posed() {
        // A screw head seated on a face that a contact hold also covers: the whole preload goes
        // straight into the fixture, the part sees no stress, and SF 999 must not pass as a
        // judged case.
        let mesh = box_mesh([0.0; 3], [40.0, 4.0, 4.0]);
        let petg = PrintMaterial::preset("PETG").unwrap();
        let root = Fixture { name: "root".into(), target: Target::Region { region: Region::Box { min: [-0.1, -1.0, -1.0], max: [0.1, 5.0, 5.0] } }, fix: [true; 3], optional: false };
        let on_root = Case { name: "on the hold".into(), loads: vec![Load::Force { target: Target::Region { region: Region::Box { min: [-0.1, -1.0, -1.0], max: [0.1, 5.0, 5.0] } }, force: [-300.0, 0.0, 0.0] }], ..Default::default() };
        let r = stress_test(&mesh, &petg, &Setup::Cases { fixtures: vec![root], cases: vec![on_root] }, &Options { voxel: Some(0.5), ..Options::default() }).unwrap();
        let c = &r.report.cases[0];
        assert!(c.ill_posed.as_deref().is_some_and(|w| w.contains("held nodes")), "{:?} {:?}", c.ill_posed, c.warnings);
        assert!(!r.report.passed);
    }

    #[test]
    fn a_part_turning_about_one_small_pin_is_ill_posed() {
        // A 40 mm bar on one 1.2 mm pin near its end, pushed across at its far end: the bar
        // turns about the pin (the pin's wall carries the moment) and the case must fail as ill
        // posed. Held on that pin and its far face, the same bar is well posed.
        // 128 sides: the outer outline is sampled at the hole's angles, and 32 cut the bar's
        // far end to a spike (a push there found no surface).
        let mesh = block_with_hole([0.0; 3], [40.0, 8.0, 4.0], 4.0, 4.0, 1.2, 128);
        let petg = PrintMaterial::preset("PETG").unwrap();
        let pin = Fixture { name: "pin".into(), target: Target::Bore { base: [4.0, 4.0, 0.0], axis: [0.0, 0.0, 1.0], radius: 1.2, length: 4.0 }, fix: [true; 3], optional: false };
        let push = |at: f64| Case { name: "push".into(), loads: vec![Load::Force { target: Target::Patch { center: [at, 8.0, 2.0], radius: 1.5 }, force: [0.0, -20.0, 0.0] }], ..Default::default() };
        let opts = Options { voxel: Some(0.4), ..Options::default() };
        let one = stress_test(&mesh, &petg, &Setup::Cases { fixtures: vec![pin.clone()], cases: vec![push(38.0)] }, &opts).unwrap();
        let c = &one.report.cases[0];
        assert!(c.ill_posed.as_deref().is_some_and(|w| w.contains("rigid rotation")), "share {} turn {} disp {} {:?}", c.rigid_share, c.rigid_rotation_deg, c.max_displacement, c.ill_posed);
        assert!(!one.report.passed);
        // A second hold that misses the part (optional) is skipped, not an error.
        let miss = Fixture { name: "elsewhere".into(), target: Target::Bore { base: [100.0, 4.0, 0.0], axis: [0.0, 0.0, 1.0], radius: 1.0, length: 4.0 }, fix: [true; 3], optional: true };
        let end = Fixture { name: "end".into(), target: Target::Region { region: Region::Box { min: [39.9, -1.0, -1.0], max: [40.1, 9.0, 5.0] } }, fix: [true; 3], optional: false };
        let two = stress_test(&mesh, &petg, &Setup::Cases { fixtures: vec![pin, end, miss], cases: vec![push(22.0)] }, &opts).unwrap();
        let c2 = &two.report.cases[0];
        assert!(c2.ill_posed.is_none() && c2.max_displacement > 0.0 && c2.warnings.is_empty(), "{:?} {:?}", c2.ill_posed, c2.warnings);
        assert!(c2.max_displacement < 0.2 * c.max_displacement);
        // A plain cantilever (a whole face held) is well posed too.
        let beam = stress_test(&box_mesh([0.0; 3], [40.0, 4.0, 4.0]), &petg, &beam_setup(5.0), &Options { voxel: Some(0.5), ..Options::default() }).unwrap();
        let b = &beam.report.cases[0];
        assert!(b.ill_posed.is_none(), "share {} turn {}", b.rigid_share, b.rigid_rotation_deg);
    }
}
