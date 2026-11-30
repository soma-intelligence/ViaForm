//! The general fluid case: one JSON document describes any simulation the engine can run
//! (fluid, domain and faces, optional grid refinement, bodies with their motion and the loads
//! wanted, far-field acoustics, probes, run control), [`validate`] checks it with stable error
//! codes, [`estimate`] sizes it before running, [`run_case`] runs it with progress and
//! cancellation, and [`Job`] runs it on its own thread for the app to poll.
//!
//! Units: lengths in the case's `units` (`"mm"` by default, or `"m"`), everything else SI
//! (m/s, s, Pa, kg/m3, rpm for rotation speeds, degrees for angles, C for temperatures).
//! The full contract is in `docs/fluid/CASE.md`.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::EngineError;
use crate::acoustics as ac;
use crate::geometry::{Shape, voxelize};
use crate::motion::{Body, Motion, Sample, WallModel, shape_bounds};
use crate::solver::{BodyLoad, Collision, Config, Face, Profile, Solver};
use crate::thermal::{Thermal, ThermalConfig, ThermalFace};
use crate::units::Units;

// ------------------------------------------------------------------------------------------
// Schema.

/// Length unit of every position and size in a case.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LengthUnit {
    #[default]
    Mm,
    M,
}

impl LengthUnit {
    /// Metres per unit.
    pub fn metres(self) -> f64 {
        match self {
            LengthUnit::Mm => 1e-3,
            LengthUnit::M => 1.0,
        }
    }
}

/// One simulation.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Case {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Template the case was built from (`propeller_bench`, ...); informative, results echo it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template: Option<String>,
    /// Length unit of the case (`"mm"` or `"m"`).
    #[serde(default)]
    pub units: LengthUnit,
    #[serde(default)]
    pub fluid: FluidSpec,
    pub domain: DomainSpec,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refinement: Option<RefinementSpec>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bodies: Vec<BodySpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub acoustics: Option<AcousticsSpec>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub probes: Vec<ProbeSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thermal: Option<ThermalSpec>,
    #[serde(default)]
    pub run: RunSpec,
}

/// The fluid: a preset name, a preset at a temperature, or explicit properties.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum FluidSpec {
    /// `"air"` or `"water"` at 20 C.
    Name(String),
    /// `{"preset": "air", "temperature_c": 35}`.
    Preset {
        preset: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        temperature_c: Option<f64>,
    },
    /// Explicit properties: density kg/m3, kinematic viscosity m2/s, speed of sound m/s,
    /// heat capacity J/(kg K), thermal conductivity W/(m K).
    Custom {
        rho: f64,
        nu: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        c: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cp: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        k: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        temperature_c: Option<f64>,
    },
}

impl Default for FluidSpec {
    fn default() -> FluidSpec {
        FluidSpec::Name("air".into())
    }
}

/// Resolved fluid properties (SI).
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct FluidProps {
    pub rho: f64,
    pub nu: f64,
    pub c: f64,
    pub cp: f64,
    pub k: f64,
    pub temperature_c: f64,
}

impl FluidProps {
    /// Dynamic viscosity, Pa s.
    pub fn mu(&self) -> f64 {
        self.rho * self.nu
    }
    /// Thermal diffusivity, m2/s.
    pub fn alpha(&self) -> f64 {
        self.k / (self.rho * self.cp)
    }

    /// Dry air at 1 atm: ideal gas density, Sutherland viscosity, `c = sqrt(1.4 R T)`.
    pub fn air(t_c: f64) -> FluidProps {
        let t = t_c + 273.15;
        let rho = 101_325.0 / (287.05 * t);
        let mu = 1.716e-5 * (t / 273.15).powf(1.5) * (273.15 + 110.4) / (t + 110.4);
        FluidProps {
            rho,
            nu: mu / rho,
            c: (1.4 * 287.05 * t).sqrt(),
            cp: 1005.0,
            k: 0.0241 * (t / 273.15).powf(0.81),
            temperature_c: t_c,
        }
    }

    /// Fresh water: Tanaka et al. (2001) density, Vogel viscosity, the Marczak (1997) speed of
    /// sound (0 to 95 C).
    pub fn water(t_c: f64) -> FluidProps {
        let rho = 1000.0
            * (1.0 - (t_c + 288.9414) / (508_929.2 * (t_c + 68.129_63)) * (t_c - 3.9863).powi(2));
        let mu = 2.414e-5 * 10f64.powf(247.8 / (t_c + 273.15 - 140.0));
        FluidProps {
            rho,
            nu: mu / rho,
            c: 1402.385 + t_c * (5.038813 + t_c * (-5.799136e-2 + t_c * (3.287156e-4 + t_c * (-1.398845e-6 + t_c * 2.78786e-9)))),
            cp: 4182.0,
            k: 0.5562 + 0.0021 * t_c,
            temperature_c: t_c,
        }
    }
}

/// The box.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DomainSpec {
    /// Edge lengths `[x, y, z]`.
    pub size: [f64; 3],
    /// Low corner; default `-size / 2` (the box centred on the origin).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<[f64; 3]>,
    /// Finest cell edge. Give this or `target_cells`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cell: Option<f64>,
    /// Total cells wanted (all levels); the finest cell edge follows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_cells: Option<f64>,
    #[serde(default)]
    pub faces: FacesSpec,
    /// Velocity of the fluid at the start, m/s.
    #[serde(default)]
    pub initial_velocity: [f64; 3],
    /// Absorbing layer in front of the outlet and far-field faces (on by default).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sponge: Option<SpongeSpec>,
}

/// Absorbing layer (sponge) in front of the outlet and far-field faces: after every collision
/// the cells of the layer are relaxed toward the face's density and a target velocity,
/// `f += sigma(d) (f_eq(rho_t, u_t) - f_eq(rho, u))` (Xu and Sagaut 2013), with `sigma` rising
/// quadratically from zero at the inner edge to `strength` at the face. With `velocity: "mean"`
/// the target is the cell's own velocity averaged in time over `filter_s` (an exponential
/// filter, the target of selective frequency damping, Akervik et al. 2006): sound waves and
/// eddies that reach the face are absorbed while the mean outflow (a jet, a wake) passes
/// unblocked. `velocity: "none"` relaxes the density only.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpongeSpec {
    /// A length in case units, or a percentage of the shortest non-periodic domain edge
    /// (`"10%"`). Default `min(n / 8, 24)` level 0 cells; 0 turns the layer off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thickness: Option<Thickness>,
    /// Relaxation rate per step at the face (0 to 1, default 0.1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strength: Option<f64>,
    #[serde(default)]
    pub velocity: SpongeVelocity,
    /// Time constant `T` of the velocity average, s. Default `10 / strength` level 0 steps
    /// ([`SPONGE_INERTIA`]): the layer dissipates a fluctuation of angular frequency `w` at
    /// `sigma (w T)^2 / (1 + (w T)^2)` per step and, for the slow part (`w T << 1`), adds inertia
    /// `sigma T` instead. Keeping `sigma T` near 10 leaves a developing jet unblocked (2 % in
    /// `tests/sponge.rs`; 30 % low at 40, 45 % at 200), while sound (`w T > 1`) is absorbed at
    /// the full rate and eddies that take hundreds of steps to cross the layer still lose most
    /// of their energy on the way.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filter_s: Option<f64>,
}

/// Default `strength x filter steps` of the sponge's velocity average (see
/// [`SpongeSpec::filter_s`]).
pub const SPONGE_INERTIA: f64 = 10.0;

/// A sponge thickness: a length, or a percentage string.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Thickness {
    Length(f64),
    Percent(String),
}

/// Target velocity of the sponge.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpongeVelocity {
    /// The cell's velocity averaged in time.
    #[default]
    Mean,
    /// The cell's own velocity: only the density relaxes.
    None,
}

/// Level 0 layer of a plan.
#[derive(Clone, Copy, Debug, Default)]
struct SpongePlan {
    cells: usize,
    strength: f64,
    /// Filter time, level 0 steps (`None`: density only).
    filter_steps: Option<f64>,
}

/// Conditions on the six faces; a face left out takes `default` (slip when none).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FacesSpec {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<FaceSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x_min: Option<FaceSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x_max: Option<FaceSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y_min: Option<FaceSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y_max: Option<FaceSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub z_min: Option<FaceSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub z_max: Option<FaceSpec>,
}

impl FacesSpec {
    /// Faces in the solver's order `-x, +x, -y, +y, -z, +z`.
    pub fn resolved(&self) -> [FaceSpec; 6] {
        let d = self.default.clone().unwrap_or(FaceSpec::Slip);
        [
            &self.x_min,
            &self.x_max,
            &self.y_min,
            &self.y_max,
            &self.z_min,
            &self.z_max,
        ]
        .map(|f| f.clone().unwrap_or_else(|| d.clone()))
    }
}

/// One face. A bare string (`"slip"`, `"wall"`, `"periodic"`, `"far_field"`, `"outlet"`) is
/// accepted for the forms without parameters.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum FaceSpec {
    /// Velocity inlet, m/s; `profile` `"uniform"` or `"parabolic"` (then `velocity` is the peak).
    Inlet {
        velocity: [f64; 3],
        #[serde(default)]
        profile: Profile,
    },
    /// Pressure outlet at a gauge pressure, Pa.
    Outlet {
        #[serde(default)]
        pressure: f64,
    },
    /// Open boundary for a body in still or slowly moving fluid: a pressure face at the
    /// reference pressure with an absorbing sponge in front of it.
    FarField,
    /// Free slip.
    Slip,
    /// No-slip wall, optionally moving tangentially, m/s.
    Wall {
        #[serde(default)]
        velocity: [f64; 3],
    },
    /// Wraps to the opposite face (both faces of the axis).
    Periodic,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum FaceTagged {
    Inlet {
        velocity: [f64; 3],
        #[serde(default)]
        profile: Profile,
    },
    Outlet {
        #[serde(default)]
        pressure: f64,
    },
    FarField,
    Slip,
    Wall {
        #[serde(default)]
        velocity: [f64; 3],
    },
    Periodic,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum FaceArg {
    Name(String),
    Tagged(FaceTagged),
}

impl<'de> Deserialize<'de> for FaceSpec {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<FaceSpec, D::Error> {
        use serde::de::Error;
        Ok(match FaceArg::deserialize(d)? {
            FaceArg::Name(n) => match n.as_str() {
                "slip" => FaceSpec::Slip,
                "wall" => FaceSpec::Wall { velocity: [0.0; 3] },
                "periodic" => FaceSpec::Periodic,
                "far_field" => FaceSpec::FarField,
                "outlet" => FaceSpec::Outlet { pressure: 0.0 },
                _ => {
                    return Err(D::Error::custom(format!(
                        "unknown face {n} (inlet, outlet, far_field, slip, wall, periodic)"
                    )));
                }
            },
            FaceArg::Tagged(t) => match t {
                FaceTagged::Inlet { velocity, profile } => FaceSpec::Inlet { velocity, profile },
                FaceTagged::Outlet { pressure } => FaceSpec::Outlet { pressure },
                FaceTagged::FarField => FaceSpec::FarField,
                FaceTagged::Slip => FaceSpec::Slip,
                FaceTagged::Wall { velocity } => FaceSpec::Wall { velocity },
                FaceTagged::Periodic => FaceSpec::Periodic,
            },
        })
    }
}

/// Static nested refinement (ratio 2 per level), `viaform_fluid::multigrid`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RefinementSpec {
    /// Nested boxes `[min, max]`, coarsest first; the last one gets the finest cells
    /// (`domain.cell`).
    Boxes { boxes: Vec<[[f64; 3]; 2]> },
    /// `levels` boxes around the swept envelope of every body, each `margin_cells` cells of
    /// its own level larger than the next finer one.
    Auto {
        #[serde(default = "two")]
        levels: usize,
        #[serde(default = "twelve")]
        margin_cells: f64,
    },
}

fn two() -> usize {
    2
}
fn twelve() -> f64 {
    12.0
}
fn yes() -> bool {
    true
}
fn z_axis() -> [f64; 3] {
    [0.0, 0.0, 1.0]
}

/// One shape or a list of shapes (their union).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Geometry {
    One(Shape),
    Many(Vec<Shape>),
}

impl Geometry {
    pub fn shapes(&self) -> Vec<Shape> {
        match self {
            Geometry::One(s) => vec![s.clone()],
            Geometry::Many(v) => v.clone(),
        }
    }
}

/// A rigid body.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BodySpec {
    pub name: String,
    /// Primitives (`box`, `sphere`, `cylinder`) or meshes (`{"type": "mesh", "mesh": {"path"
    /// | "stl_ascii" | "vertices" + "triangles"}, "transform": {...}}`), in case units.
    pub geometry: Geometry,
    /// Solid outside the geometry and fluid inside it (a pipe, a duct, an enclosure).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub inside_out: bool,
    #[serde(default)]
    pub motion: MotionSpec,
    #[serde(default)]
    pub outputs: OutputsSpec,
    /// Held at this temperature when `thermal` is on (fixed bodies only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temperature_c: Option<f64>,
}

/// Prescribed rigid motion in physical units.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum MotionSpec {
    #[default]
    Fixed,
    /// Steady rotation at `rpm` (right-handed about `axis`) about the axis through `center`,
    /// optionally translating at `velocity` (m/s), with a smooth spin-up over `spin_up_s`
    /// seconds or `spin_up_revolutions` revolutions (default one revolution).
    Rotation {
        rpm: f64,
        #[serde(default = "z_axis")]
        axis: [f64; 3],
        #[serde(default)]
        center: [f64; 3],
        #[serde(default)]
        velocity: [f64; 3],
        #[serde(default, skip_serializing_if = "Option::is_none")]
        spin_up_s: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        spin_up_revolutions: Option<f64>,
        /// Wall model: `bounce_back` [default] or `psm` (partially saturated cells, CPU only).
        #[serde(default, skip_serializing_if = "is_bounce_back")]
        wall: WallModel,
    },
    /// Steady translation at `velocity` (m/s), ramped over `ramp_s`; `center` is the torque
    /// reference point (default the body's centre).
    Translation {
        velocity: [f64; 3],
        #[serde(default)]
        ramp_s: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        center: Option<[f64; 3]>,
        #[serde(default, skip_serializing_if = "is_bounce_back")]
        wall: WallModel,
    },
    /// Sampled schedule about `axis` through `center`: `samples` of angle (degrees) and
    /// displacement of the centre (case units) at times (s), or `rpm` samples `[t_s, rpm]`
    /// integrated to angles. Cubic Hermite between samples.
    Schedule {
        #[serde(default = "z_axis")]
        axis: [f64; 3],
        #[serde(default)]
        center: [f64; 3],
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        samples: Vec<ScheduleSample>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        rpm: Vec<[f64; 2]>,
        #[serde(default, skip_serializing_if = "is_bounce_back")]
        wall: WallModel,
    },
}

fn is_bounce_back(w: &WallModel) -> bool {
    *w == WallModel::BounceBack
}

impl MotionSpec {
    /// Wall model of the body (bounce-back for a fixed body).
    pub fn wall(&self) -> WallModel {
        match self {
            MotionSpec::Fixed => WallModel::BounceBack,
            MotionSpec::Rotation { wall, .. }
            | MotionSpec::Translation { wall, .. }
            | MotionSpec::Schedule { wall, .. } => *wall,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScheduleSample {
    pub t_s: f64,
    #[serde(default)]
    pub angle_deg: f64,
    #[serde(default)]
    pub displacement: [f64; 3],
}

/// What to report for a body. Force and torque are always reported; the axis torque, power
/// and thrust when the motion has an axis; rotor coefficients with `rotor`; drag and lift
/// coefficients with `reference`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OutputsSpec {
    /// `false`: no loads at all (a fixed body then joins the static solids).
    #[serde(default = "yes")]
    pub loads: bool,
    /// Torque reference point for a fixed or translating body (default the envelope centre).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub torque_about: Option<[f64; 3]>,
    /// Thrust is the force along this direction (default the motion axis).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thrust_direction: Option<[f64; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rotor: Option<RotorSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference: Option<ReferenceSpec>,
}

impl Default for OutputsSpec {
    fn default() -> OutputsSpec {
        OutputsSpec {
            loads: true,
            torque_about: None,
            thrust_direction: None,
            rotor: None,
            reference: None,
        }
    }
}

/// Rotor data for CT, CP and FM (case units) and the blade count for blade harmonics.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RotorSpec {
    pub diameter: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blades: Option<usize>,
}

/// Reference area (case units squared), length (case units) and speed (m/s) for cD, cL.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReferenceSpec {
    pub area: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub length: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub velocity: Option<f64>,
    /// Drag direction (default the free stream direction, else +x).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drag_direction: Option<[f64; 3]>,
    /// Lift direction (default +z, made normal to the drag direction).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lift_direction: Option<[f64; 3]>,
}

/// Far-field noise by FW-H (`viaform_fluid::acoustics`).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AcousticsSpec {
    pub surfaces: Vec<SurfaceSpec>,
    pub observers: Vec<ObserverSpec>,
    /// Source sample spacing, steps (default: as often as memory allows, at most 4096 samples).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sample_every: Option<u64>,
    /// Recording start, s (default: the start of the averaging window).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_s: Option<f64>,
    /// Body whose blade-passing harmonics are fitted (default the first body with
    /// `outputs.rotor.blades`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rotor: Option<String>,
    /// Blade harmonics fitted (default 5).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub harmonics: Option<usize>,
    /// Loudness, sharpness, tonality and annoyance (default true).
    #[serde(default = "yes")]
    pub psychoacoustics: bool,
    /// Return the observer pressure histories (f32 base64, default true).
    #[serde(default = "yes")]
    pub signals: bool,
    /// With several surfaces: `false` (default) adds them up at each observer (surfaces that
    /// enclose different sources); `true` reports each surface on its own, observer entries
    /// tagged `surface` (one run comparing FW-H surfaces around the same source).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub separate: bool,
}

/// An FW-H surface.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SurfaceSpec {
    /// Closed box, `panels[a]` panels along axis `a` (default from the cell size, at most 24).
    PermeableBox {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default)]
        center: [f64; 3],
        half: [f64; 3],
        #[serde(default, skip_serializing_if = "Option::is_none")]
        panels: Option<[usize; 3]>,
    },
    /// Closed cylinder.
    PermeableCylinder {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default)]
        center: [f64; 3],
        #[serde(default = "z_axis")]
        axis: [f64; 3],
        radius: f64,
        length: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        n_theta: Option<usize>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        n_axial: Option<usize>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        n_rings: Option<usize>,
        /// End caps kept: `both` (closed, the default), `end` (only the `+axis` cap, open on
        /// the `-axis` side), `start` (only the `-axis` cap) or `none`. Open the side a wake
        /// or jet leaves through.
        #[serde(default, skip_serializing_if = "CylinderCaps::is_both")]
        caps: CylinderCaps,
    },
    /// The wall of a body (loading noise and the thickness noise of its motion).
    Solid {
        body: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max_panels: Option<usize>,
    },
}

/// End caps of a permeable cylinder.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CylinderCaps {
    #[default]
    Both,
    /// Only the cap on the `+axis` side.
    End,
    /// Only the cap on the `-axis` side.
    Start,
    None,
}

impl CylinderCaps {
    fn is_both(&self) -> bool {
        *self == CylinderCaps::Both
    }
    /// `[-axis cap, +axis cap]` kept.
    pub fn kept(self) -> [bool; 2] {
        match self {
            CylinderCaps::Both => [true, true],
            CylinderCaps::End => [false, true],
            CylinderCaps::Start => [true, false],
            CylinderCaps::None => [false, false],
        }
    }
}

/// Where an observer is fixed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ObserverFrame {
    /// Fixed in the domain (a bench microphone, a wind tunnel microphone).
    #[default]
    Domain,
    /// Fixed in the still fluid, which moves against the domain's free stream (a ground
    /// microphone under a flying vehicle): hears the Doppler shift.
    Medium,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ObserverSpec {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub position: [f64; 3],
    #[serde(default)]
    pub frame: ObserverFrame,
}

/// A sampled quantity.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Quantity {
    Velocity,
    Pressure,
    Vorticity,
}

fn all_quantities() -> Vec<Quantity> {
    vec![Quantity::Velocity, Quantity::Pressure, Quantity::Vorticity]
}

/// Axis name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Axis {
    X,
    Y,
    Z,
}

impl Axis {
    fn index(self) -> usize {
        self as usize
    }
}

/// A probe: a point or a line recorded as time series, or a plane recorded as slices.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ProbeSpec {
    Point {
        name: String,
        position: [f64; 3],
        #[serde(default, skip_serializing_if = "Option::is_none")]
        every: Option<u64>,
        #[serde(default = "all_quantities")]
        quantities: Vec<Quantity>,
    },
    Line {
        name: String,
        from: [f64; 3],
        to: [f64; 3],
        points: usize,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        every: Option<u64>,
        #[serde(default = "all_quantities")]
        quantities: Vec<Quantity>,
    },
    /// Plane normal to `axis` at `at`, over `[min, max]` of the two other axes in order
    /// (default the whole domain), every `spacing` (default the finest cell, at most 512
    /// points a side). One slice at the end, or one every `every` steps.
    Plane {
        name: String,
        axis: Axis,
        at: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        min: Option<[f64; 2]>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max: Option<[f64; 2]>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        spacing: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        every: Option<u64>,
        #[serde(default = "all_quantities")]
        quantities: Vec<Quantity>,
    },
}

/// Forced convection (D3Q7 passive temperature): bodies with `temperature_c` are held there.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ThermalSpec {
    /// Inflow and initial temperature, C (default the fluid's).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inlet_c: Option<f64>,
}

/// Turbulence model.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum LesSpec {
    /// `"auto"` (Smagorinsky 0.14 when the relaxation time is under 0.55), `"on"`, `"off"`.
    Mode(LesMode),
    /// Smagorinsky constant.
    Constant(f64),
    #[default]
    #[serde(skip)]
    Default,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LesMode {
    Auto,
    On,
    Off,
}

/// Where to run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackendSpec {
    /// The GPU when it is built in, found and supports the case; else the CPU.
    #[default]
    Auto,
    Cpu,
    Gpu,
}

/// Run length: exactly one of the fields.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DurationSpec {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seconds: Option<f64>,
    /// Revolutions of the reference rotor (`body`, default the first rotating body).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revolutions: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub steps: Option<u64>,
    /// Domain lengths travelled by the free stream along its direction.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flow_throughs: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
}

/// Averaging window of the means: one of the fields (default the last half of the run).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AveragingSpec {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_fraction: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_s: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_revolutions: Option<f64>,
}

/// Stop early when the relative velocity change between two checks falls under `tolerance`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConvergenceSpec {
    pub tolerance: f64,
    /// Steps between checks (default 100).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub check_every: Option<u64>,
}

/// Run control.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RunSpec {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration: Option<DurationSpec>,
    /// Lattice Mach number of the fastest characteristic speed (sets the time step).
    #[serde(default = "mach_default")]
    pub mach: f64,
    #[serde(default, skip_serializing_if = "is_default_les")]
    pub les: LesSpec,
    #[serde(default)]
    pub collision: Collision,
    #[serde(default)]
    pub backend: BackendSpec,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub convergence: Option<ConvergenceSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub averaging: Option<AveragingSpec>,
    /// Load time series spacing, steps (default: about 2000 points over the run).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub record_every: Option<u64>,
    /// Progress callback spacing, steps (default: about 200 reports, at most 500 steps apart).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress_every: Option<u64>,
    /// Guards: total cells (default 50 M) and memory (default 24 GB).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_cells: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_memory_gb: Option<f64>,
    /// Inlet ramp from rest, s (default the smaller of one flow-through and a quarter of the run).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inlet_ramp_s: Option<f64>,
    /// Sponge cells in front of outlets and far-field faces (default `min(n / 8, 24)`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sponge_cells: Option<usize>,
    /// Live field during the run: the latest slices and probe values, read by `poll`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub live: Option<LiveSpec>,
    /// Low-pass load series in the results: `"passage"` [default] (means per blade passage of
    /// every rotor, per revolution without `blades`), or `"none"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub series_filter: Option<SeriesFilter>,
}

/// Cadence and content of the live field. With neither `every_steps` nor `every_s`, one
/// snapshot every 2 s of wall time.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LiveSpec {
    /// A snapshot every this many steps.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub every_steps: Option<u64>,
    /// A snapshot every this many seconds of wall time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub every_s: Option<f64>,
    /// Probe names to include (default every probe).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub probes: Vec<String>,
    /// Slice quantities (default `["velocity"]`; points and lines keep their own).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quantities: Option<Vec<Quantity>>,
}

/// Low-pass filter of the load series.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SeriesFilter {
    #[default]
    Passage,
    None,
}

fn mach_default() -> f64 {
    0.1
}
fn is_default_les(l: &LesSpec) -> bool {
    *l == LesSpec::Default
}

impl Default for RunSpec {
    fn default() -> RunSpec {
        RunSpec {
            duration: None,
            mach: 0.1,
            les: LesSpec::Default,
            collision: Collision::Regularized,
            backend: BackendSpec::Auto,
            convergence: None,
            averaging: None,
            record_every: None,
            progress_every: None,
            max_cells: None,
            max_memory_gb: None,
            inlet_ramp_s: None,
            sponge_cells: None,
            live: None,
            series_filter: None,
        }
    }
}

impl Case {
    /// Reads a case (meshes given by path are loaded here).
    pub fn from_json(v: &Value) -> Result<Case, EngineError> {
        serde_json::from_value(v.clone()).map_err(|e| EngineError::new("bad_case", e.to_string()))
    }

    /// The case as JSON (meshes loaded from a file serialise as their path).
    pub fn to_json(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }

    /// FNV-1a 64 of the canonical JSON (`to_json`), as 16 hex digits. Meshes keep their
    /// triangles in load order, so a case and its reloaded copy serialise and hash the same.
    pub fn hash(&self) -> String {
        let s = serde_json::to_string(&self.to_json()).unwrap_or_default();
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for b in s.bytes() {
            h ^= b as u64;
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
        format!("{h:016x}")
    }
}

// ------------------------------------------------------------------------------------------
// Validation.

/// An error or a warning with a stable `code`, a user-facing `message` and, when it concerns
/// one item, its `path` in the case (`bodies[1]`, `domain.faces`).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Issue {
    pub code: &'static str,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// The numbers behind the message, for the app (`under_resolved` on a blade,
    /// `short_acoustic_record`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

impl Issue {
    fn new(code: &'static str, message: impl Into<String>) -> Issue {
        Issue {
            code,
            message: message.into(),
            path: None,
            data: None,
        }
    }
    fn at(mut self, path: impl Into<String>) -> Issue {
        self.path = Some(path.into());
        self
    }
    fn with(mut self, data: Value) -> Issue {
        self.data = Some(data);
        self
    }
}

/// What [`validate`] found.
#[derive(Clone, Debug, Serialize)]
pub struct Validation {
    pub ok: bool,
    pub errors: Vec<Issue>,
    pub warnings: Vec<Issue>,
    /// Resolved set-up when there is no error: fluid, cell sizes, time step, steps, relaxation
    /// time, LES, backend, Mach numbers.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub summary: Option<Value>,
}

/// Checks a case; never fails (problems are in `errors`).
pub fn validate(case: &Case) -> Validation {
    match resolve(case) {
        Ok(p) => Validation {
            ok: true,
            errors: vec![],
            warnings: p.warnings.clone(),
            summary: Some(p.summary()),
        },
        Err((errors, warnings)) => Validation {
            ok: false,
            errors,
            warnings,
            summary: None,
        },
    }
}

fn first_error(errors: Vec<Issue>) -> EngineError {
    let code = errors.first().map_or("bad_case", |e| e.code);
    let msg = errors
        .iter()
        .map(|e| match &e.path {
            Some(p) => format!("{p}: {}", e.message),
            None => e.message.clone(),
        })
        .collect::<Vec<_>>()
        .join("; ");
    EngineError::new(code, msg)
}

// ------------------------------------------------------------------------------------------
// Resolved plan.

#[derive(Clone, Debug)]
struct BodyPlan {
    name: String,
    shapes: Vec<Shape>,
    inside_out: bool,
    /// Motion in case units and seconds.
    motion: Motion,
    fixed: bool,
    /// Geometry bounds (case units).
    bounds: Option<([f64; 3], [f64; 3])>,
    /// Box the body stays inside over the run.
    envelope: Option<[[f64; 3]; 2]>,
    axis: Option<[f64; 3]>,
    /// Torque reference point (motion centre), case units.
    center: [f64; 3],
    /// Full-speed angular velocity, rad/s (0 when not rotating).
    omega: f64,
    thrust_dir: Option<[f64; 3]>,
    rotor: Option<RotorSpec>,
    reference: Option<ReferenceSpec>,
    loads: bool,
    temperature_c: Option<f64>,
    /// Voxelised once as a static solid (fixed, and loads not needed per body or a heated
    /// body).
    static_solid: bool,
    /// Wall model of a moving body.
    wall: WallModel,
}

#[derive(Clone, Debug)]
struct AcPlan {
    surfaces: Vec<(String, Vec<ac::Panel>, Option<usize>)>,
    observers: Vec<(String, [f64; 3], ObserverFrame)>,
    every: u64,
    start: u64,
    bpf: Option<f64>,
    harmonics: usize,
    psycho: bool,
    signals: bool,
    separate: bool,
    /// Why no far-field signal can be computed (record too short), found before the run.
    skip: Option<String>,
}

/// Live field of a run.
#[derive(Clone, Debug)]
struct LivePlan {
    every_steps: Option<u64>,
    every_s: Option<f64>,
    /// Indices into `case.probes`.
    probes: Vec<usize>,
    quantities: Vec<Quantity>,
}

#[derive(Clone, Debug)]
struct Plan {
    case: Case,
    ls: f64,
    fluid: FluidProps,
    origin: [f64; 3],
    size: [f64; 3],
    /// Level 0 cell (case units) and finest cell.
    h0: f64,
    finest: f64,
    units: Units,
    u_ref: f64,
    cfg: Config,
    faces: [FaceSpec; 6],
    periodic: [bool; 3],
    refinement: Option<crate::multigrid::RefinementPlan>,
    level_cells: Vec<usize>,
    bodies: Vec<BodyPlan>,
    steps: u64,
    avg_start: u64,
    record_every: u64,
    progress_every: u64,
    ramp: u64,
    sponge: SpongePlan,
    convergence: Option<(f64, u64)>,
    backend: BackendChoice,
    acoustics: Option<AcPlan>,
    thermal: Option<f64>,
    free_stream: [f64; 3],
    warnings: Vec<Issue>,
    smagorinsky: Option<f64>,
    live: Option<LivePlan>,
    series_filter: SeriesFilter,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum BackendChoice {
    Cpu,
    CpuRefined,
    Gpu,
    GpuRefined,
}

impl BackendChoice {
    fn name(self) -> &'static str {
        match self {
            BackendChoice::Cpu => "cpu",
            BackendChoice::CpuRefined => "cpu_refined",
            BackendChoice::Gpu => "gpu",
            BackendChoice::GpuRefined => "gpu_refined",
        }
    }
}

fn norm(v: [f64; 3]) -> f64 {
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}
fn unit(v: [f64; 3]) -> [f64; 3] {
    let n = norm(v);
    if n == 0.0 {
        v
    } else {
        [v[0] / n, v[1] / n, v[2] / n]
    }
}
fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn finite(v: &[f64]) -> bool {
    v.iter().all(|x| x.is_finite())
}

/// Bounding box of a shape (meshes through their transform).
fn bounds_of(s: &Shape) -> Option<([f64; 3], [f64; 3])> {
    match s {
        Shape::Mesh { mesh, transform } => Some(mesh.mesh.bbox_transformed(transform)),
        _ => shape_bounds(s),
    }
}

fn union_bounds(shapes: &[Shape]) -> Option<([f64; 3], [f64; 3])> {
    let mut out: Option<([f64; 3], [f64; 3])> = None;
    for s in shapes {
        let (a, b) = bounds_of(s)?;
        out = Some(match out {
            None => (a, b),
            Some((lo, hi)) => (
                [lo[0].min(a[0]), lo[1].min(a[1]), lo[2].min(a[2])],
                [hi[0].max(b[0]), hi[1].max(b[1]), hi[2].max(b[2])],
            ),
        });
    }
    out
}

/// Box swept by `lo..hi` turning about `axis` through `center`.
fn rotation_envelope(lo: [f64; 3], hi: [f64; 3], center: [f64; 3], axis: [f64; 3]) -> [[f64; 3]; 2] {
    rotation_envelope_r(lo, hi, center, axis, None)
}

/// Box swept by `lo..hi` turning about the axis; `r` caps the swept radius when the shapes
/// give a tighter one than the box corners.
fn rotation_envelope_r(lo: [f64; 3], hi: [f64; 3], center: [f64; 3], axis: [f64; 3], r_cap: Option<f64>) -> [[f64; 3]; 2] {
    let a = unit(axis);
    let (mut r, mut h0, mut h1) = (0.0f64, f64::INFINITY, f64::NEG_INFINITY);
    for corner in 0..8 {
        let p = [
            if corner & 1 == 0 { lo[0] } else { hi[0] },
            if corner & 2 == 0 { lo[1] } else { hi[1] },
            if corner & 4 == 0 { lo[2] } else { hi[2] },
        ];
        let d = [p[0] - center[0], p[1] - center[1], p[2] - center[2]];
        let h = dot(d, a);
        let perp = [d[0] - h * a[0], d[1] - h * a[1], d[2] - h * a[2]];
        r = r.max(norm(perp));
        h0 = h0.min(h);
        h1 = h1.max(h);
    }
    if let Some(c) = r_cap {
        r = r.min(c);
    }
    let mut out = [[0.0; 3]; 2];
    for k in 0..3 {
        let e = r * (1.0 - a[k] * a[k]).max(0.0).sqrt();
        let (x0, x1) = (a[k] * h0, a[k] * h1);
        out[0][k] = center[k] + x0.min(x1) - e;
        out[1][k] = center[k] + x0.max(x1) + e;
    }
    out
}

/// Largest distance of the shapes from the axis through `center`: exact for meshes (vertices),
/// spheres and coaxial cylinders, the box corners otherwise.
fn shapes_radius(shapes: &[Shape], center: [f64; 3], axis: [f64; 3]) -> Option<f64> {
    let a = unit(axis);
    let perp = |p: [f64; 3]| {
        let d = [p[0] - center[0], p[1] - center[1], p[2] - center[2]];
        let h = dot(d, a);
        norm([d[0] - h * a[0], d[1] - h * a[1], d[2] - h * a[2]])
    };
    let mut r = 0.0f64;
    for s in shapes {
        let rs = match s {
            Shape::Mesh { mesh, transform } => mesh.mesh.vertices().iter().map(|v| perp(transform.apply(*v))).fold(0.0, f64::max),
            Shape::Sphere { center: c, radius } => perp(*c) + radius,
            Shape::Cylinder { center: c, axis: ca, radius, .. } if (dot(unit(*ca), a).abs() - 1.0).abs() < 1e-12 => perp(*c) + radius,
            _ => {
                let (lo, hi) = bounds_of(s)?;
                let mut m = 0.0f64;
                for corner in 0..8 {
                    let p = [0, 1, 2].map(|k| if corner >> k & 1 == 0 { lo[k] } else { hi[k] });
                    m = m.max(perp(p));
                }
                m
            }
        };
        r = r.max(rs);
    }
    Some(r)
}

/// Swept box of a body turning about the axis.
fn spin_envelope(shapes: &[Shape], lo: [f64; 3], hi: [f64; 3], center: [f64; 3], axis: [f64; 3]) -> [[f64; 3]; 2] {
    rotation_envelope_r(lo, hi, center, axis, shapes_radius(shapes, center, axis))
}

fn grow(env: [[f64; 3]; 2], lo: [f64; 3], hi: [f64; 3]) -> [[f64; 3]; 2] {
    [
        [env[0][0].min(lo[0]), env[0][1].min(lo[1]), env[0][2].min(lo[2])],
        [env[1][0].max(hi[0]), env[1][1].max(hi[1]), env[1][2].max(hi[2])],
    ]
}

/// Physical motion (case units, seconds) and its full-speed angular velocity, rpm, axis,
/// centre, translation speed.
struct MotionInfo {
    motion: Motion,
    omega: f64,
    axis: Option<[f64; 3]>,
    center: Option<[f64; 3]>,
    /// Largest translation speed, m/s.
    speed: f64,
    /// Largest angular speed, rad/s.
    max_omega: f64,
}

fn motion_info(m: &MotionSpec, ls: f64) -> Result<MotionInfo, String> {
    let two_pi = 2.0 * std::f64::consts::PI;
    Ok(match m {
        MotionSpec::Fixed => MotionInfo {
            motion: Motion::Fixed,
            omega: 0.0,
            axis: None,
            center: None,
            speed: 0.0,
            max_omega: 0.0,
        },
        MotionSpec::Rotation {
            rpm,
            axis,
            center,
            velocity,
            spin_up_s,
            spin_up_revolutions,
            ..
        } => {
            if !rpm.is_finite() || !finite(axis) || !finite(center) || !finite(velocity) {
                return Err("rotation values must be finite".into());
            }
            if norm(*axis) == 0.0 {
                return Err("rotation axis must not be zero".into());
            }
            let omega = rpm * two_pi / 60.0;
            let ramp = match (spin_up_s, spin_up_revolutions) {
                (Some(s), _) => *s,
                (None, Some(r)) if *rpm != 0.0 => r * 60.0 / rpm.abs(),
                (None, None) if *rpm != 0.0 => 60.0 / rpm.abs(),
                _ => 0.0,
            };
            if !(ramp.is_finite() && ramp >= 0.0) {
                return Err("spin-up must be zero or positive".into());
            }
            MotionInfo {
                motion: Motion::Steady {
                    center: *center,
                    axis: unit(*axis),
                    omega,
                    velocity: velocity.map(|v| v / ls),
                    ramp,
                },
                omega,
                axis: Some(unit(*axis)),
                center: Some(*center),
                speed: norm(*velocity),
                max_omega: omega.abs(),
            }
        }
        MotionSpec::Translation {
            velocity,
            ramp_s,
            center,
            ..
        } => {
            if !finite(velocity) || !ramp_s.is_finite() || *ramp_s < 0.0 {
                return Err("translation values must be finite, ramp zero or positive".into());
            }
            MotionInfo {
                motion: Motion::Steady {
                    center: center.unwrap_or([0.0; 3]),
                    axis: z_axis(),
                    omega: 0.0,
                    velocity: velocity.map(|v| v / ls),
                    ramp: *ramp_s,
                },
                omega: 0.0,
                axis: None,
                center: *center,
                speed: norm(*velocity),
                max_omega: 0.0,
            }
        }
        MotionSpec::Schedule {
            axis,
            center,
            samples,
            rpm,
            ..
        } => {
            if norm(*axis) == 0.0 || !finite(axis) || !finite(center) {
                return Err("schedule axis must be finite and not zero".into());
            }
            let motion = if !rpm.is_empty() {
                let rates: Vec<(f64, f64)> =
                    rpm.iter().map(|r| (r[0], r[1] * two_pi / 60.0)).collect();
                Motion::from_rates(*center, unit(*axis), &rates)
            } else {
                Motion::Schedule {
                    center: *center,
                    axis: unit(*axis),
                    samples: samples
                        .iter()
                        .map(|s| Sample {
                            t: s.t_s,
                            angle: s.angle_deg.to_radians(),
                            displacement: s.displacement,
                        })
                        .collect(),
                }
            };
            motion.validate().map_err(|e| e.message)?;
            let (mut max_omega, mut speed, mut omega) = (0.0f64, 0.0f64, 0.0);
            if let Motion::Schedule { samples, .. } = &motion {
                for w in samples.windows(2) {
                    let dt = w[1].t - w[0].t;
                    let wv = (w[1].angle - w[0].angle) / dt;
                    max_omega = max_omega.max(wv.abs());
                    let d = [0, 1, 2].map(|a| w[1].displacement[a] - w[0].displacement[a]);
                    speed = speed.max(norm(d) * ls / dt);
                    omega = wv;
                }
            }
            // Catmull-Rom tangents may overshoot the secant speeds a little.
            MotionInfo {
                motion,
                omega,
                axis: Some(unit(*axis)),
                center: Some(*center),
                speed: speed * 1.25,
                max_omega: max_omega * 1.25,
            }
        }
    })
}

/// The run's reference revolution time, s, from the named or first rotating body.
fn revolution_s(bodies: &[BodyPlan], name: Option<&str>) -> Option<f64> {
    bodies
        .iter()
        .filter(|b| name.is_none_or(|n| b.name == n))
        .find(|b| b.omega != 0.0)
        .map(|b| 2.0 * std::f64::consts::PI / b.omega.abs())
}

/// Bytes per cell, CPU uniform grid (two f64 population buffers, macroscopic, bookkeeping).
pub const CPU_BYTES_PER_CELL: f64 = 336.0;
/// Bytes per cell on the GPU (f32 populations, 172 moved per update plus boundary slots).
pub const GPU_BYTES_PER_CELL: f64 = 180.0;
/// Measured throughput used by [`estimate`] (docs/fluid/ENGINE.md, Performance): the CPU at
/// 18 threads on the loaded machine of 2026-11-29, the GPU without and with moving mesh bodies
/// (the host re-voxelization bounds the latter).
pub const CPU_MLUPS: f64 = 20.0;
pub const GPU_MLUPS: f64 = 1250.0;
pub const GPU_MLUPS_MOVING: f64 = 150.0;
/// The GPU hierarchy (`gpu::GpuHierarchy`, measured on the prop5 hover plans of a898f92):
/// cell updates without a moving body (the coupling costs about 20 % against one grid), and
/// the host re-voxelization of a moving body, seconds per cell of the body's level per
/// substep of that level (191 ms per level 0 step over 16 substeps of 3.15 M cells at 0.5 mm,
/// 660 ms over 16 of 10.34 M at 0.3 mm).
pub const GPU_MLUPS_REFINED: f64 = 1200.0;
pub const GPU_BODY_S_PER_CELL_SUBSTEP: f64 = 3.9e-9;
/// Bytes per cell of the GPU hierarchy as allocated (populations plus moments, coupling lists
/// and boundary slots: 1.26 GB for 5.6 M cells, 3.53 GB for 16.5 M).
pub const GPU_REFINED_BYTES_PER_CELL: f64 = 225.0;
/// Auto refinement around a rotating body keeps at least this many cells of each level
/// between the swept disk and the next interface (8 let the prop5 disk cross one).
pub const MIN_ROTOR_MARGIN_CELLS: f64 = 12.0;
/// Blade passages an acoustic record should hold (after spin-up) for tones and levels.
pub const MIN_ACOUSTIC_PASSAGES: f64 = 4.0;
/// Source samples below which the FW-H gives no signal (stencils and an observer window).
pub const FWH_MIN_SAMPLES: u64 = 20;
/// Finest cells a blade section (thickness, chord at 75 % radius) should span.
pub const MIN_BLADE_CELLS: f64 = 4.0;

fn gpu_built() -> bool {
    cfg!(feature = "gpu")
}

fn resolve(case: &Case) -> Result<Plan, (Vec<Issue>, Vec<Issue>)> {
    let mut errs: Vec<Issue> = vec![];
    let mut warns: Vec<Issue> = vec![];
    let ls = case.units.metres();
    let d = &case.domain;

    // Fluid.
    let fluid = match &case.fluid {
        FluidSpec::Name(n) | FluidSpec::Preset { preset: n, .. } => {
            let t = match &case.fluid {
                FluidSpec::Preset { temperature_c, .. } => temperature_c.unwrap_or(20.0),
                _ => 20.0,
            };
            match n.as_str() {
                "air" => Some(FluidProps::air(t)),
                "water" => Some(FluidProps::water(t)),
                _ => {
                    errs.push(
                        Issue::new("bad_fluid", format!("unknown fluid {n} (air, water or {{rho, nu}})"))
                            .at("fluid"),
                    );
                    None
                }
            }
        }
        FluidSpec::Custom {
            rho,
            nu,
            c,
            cp,
            k,
            temperature_c,
        } => {
            if !(*rho > 0.0 && *nu > 0.0 && rho.is_finite() && nu.is_finite()) {
                errs.push(Issue::new("bad_fluid", "fluid rho and nu must be positive").at("fluid"));
                None
            } else {
                let cp = cp.unwrap_or(1005.0);
                Some(FluidProps {
                    rho: *rho,
                    nu: *nu,
                    c: c.unwrap_or(343.0),
                    cp,
                    k: k.unwrap_or(rho * cp * nu / 0.71),
                    temperature_c: temperature_c.unwrap_or(20.0),
                })
            }
        }
    };

    // Domain.
    let size = d.size;
    let origin = d.origin.unwrap_or([-0.5 * size[0], -0.5 * size[1], -0.5 * size[2]]);
    if !finite(&size) || size.iter().any(|s| *s <= 0.0) || !finite(&origin) {
        errs.push(Issue::new("bad_domain", "domain size must be positive and finite").at("domain.size"));
        return Err((errs, warns));
    }
    let faces = d.faces.resolved();
    let mut periodic = [false; 3];
    for a in 0..3 {
        let (lo, hi) = (&faces[2 * a], &faces[2 * a + 1]);
        let (pl, ph) = (*lo == FaceSpec::Periodic, *hi == FaceSpec::Periodic);
        if pl != ph {
            errs.push(
                Issue::new(
                    "bad_face",
                    format!("axis {}: both faces must be periodic or neither", ["x", "y", "z"][a]),
                )
                .at("domain.faces"),
            );
        }
        periodic[a] = pl && ph;
    }
    for (i, f) in faces.iter().enumerate() {
        let v = match f {
            FaceSpec::Inlet { velocity, .. } | FaceSpec::Wall { velocity } => *velocity,
            FaceSpec::Outlet { pressure } => [*pressure, 0.0, 0.0],
            _ => [0.0; 3],
        };
        if !finite(&v) {
            errs.push(Issue::new("bad_face", "face values must be finite").at(format!("domain.faces[{i}]")));
        }
        if let FaceSpec::Inlet { velocity, .. } = f {
            let n = [0.0, 0.0, 0.0];
            let mut inward = n;
            inward[i / 2] = if i % 2 == 0 { 1.0 } else { -1.0 };
            if dot(*velocity, inward) <= 0.0 {
                warns.push(
                    Issue::new("inlet_outflow", "this inlet's velocity does not point into the domain")
                        .at(format!("domain.faces[{i}]")),
                );
            }
        }
    }
    if !finite(&d.initial_velocity) {
        errs.push(Issue::new("bad_domain", "initial velocity must be finite").at("domain.initial_velocity"));
    }

    // Bodies.
    let mut bodies: Vec<BodyPlan> = vec![];
    let mut max_body_speed = 0.0f64;
    let mut names = std::collections::HashSet::new();
    for (bi, b) in case.bodies.iter().enumerate() {
        let path = format!("bodies[{bi}]");
        if !names.insert(b.name.clone()) {
            errs.push(Issue::new("duplicate_body", format!("two bodies are named {}", b.name)).at(&path));
        }
        let shapes = b.geometry.shapes();
        if shapes.is_empty() {
            errs.push(Issue::new("bad_geometry", "a body needs at least one shape").at(&path));
            continue;
        }
        let mi = match motion_info(&b.motion, ls) {
            Ok(m) => m,
            Err(e) => {
                errs.push(Issue::new("bad_motion", e).at(format!("{path}.motion")));
                continue;
            }
        };
        let bounds = union_bounds(&shapes);
        if b.inside_out && !matches!(b.motion, MotionSpec::Fixed) {
            errs.push(
                Issue::new("not_available", "an inside-out body (a duct, a pipe) must be fixed")
                    .at(format!("{path}.motion")),
            );
        }
        let bc = bounds.map(|(lo, hi)| [0, 1, 2].map(|a| 0.5 * (lo[a] + hi[a])));
        let center = mi
            .center
            .or(b.outputs.torque_about)
            .or(bc)
            .unwrap_or([0.0; 3]);
        let center = if matches!(b.motion, MotionSpec::Fixed | MotionSpec::Translation { .. }) {
            b.outputs.torque_about.or(mi.center).or(bc).unwrap_or([0.0; 3])
        } else {
            center
        };
        // Rebuild steady translations about the resolved centre (torque reference).
        let motion = match (&b.motion, mi.motion.clone()) {
            (
                MotionSpec::Translation { .. },
                Motion::Steady {
                    axis,
                    omega,
                    velocity,
                    ramp,
                    ..
                },
            ) => Motion::Steady {
                center,
                axis,
                omega,
                velocity,
                ramp,
            },
            (_, m) => m,
        };
        // Envelope over the run (needs the duration; refined below for translations).
        let mut speed = mi.speed;
        if let Some((lo, hi)) = bounds
            && mi.max_omega > 0.0
        {
            let r = shapes_radius(&shapes, center, mi.axis.unwrap_or(z_axis())).unwrap_or(0.0).max(0.0) * ls;
            let _ = (lo, hi);
            speed += mi.max_omega * r;
        }
        max_body_speed = max_body_speed.max(speed);
        if let Some(r) = &b.outputs.rotor
            && !(r.diameter > 0.0 && r.diameter.is_finite())
        {
            errs.push(Issue::new("bad_outputs", "rotor diameter must be positive").at(format!("{path}.outputs.rotor")));
        }
        if let Some(r) = &b.outputs.reference
            && !(r.area > 0.0 && r.area.is_finite())
        {
            errs.push(Issue::new("bad_outputs", "reference area must be positive").at(format!("{path}.outputs.reference")));
        }
        if b.temperature_c.is_some() && !matches!(b.motion, MotionSpec::Fixed) {
            errs.push(
                Issue::new("not_available", "only fixed bodies can be held at a temperature")
                    .at(format!("{path}.temperature_c")),
            );
        }
        bodies.push(BodyPlan {
            name: b.name.clone(),
            shapes,
            inside_out: b.inside_out,
            motion,
            fixed: matches!(b.motion, MotionSpec::Fixed),
            bounds,
            envelope: None,
            axis: mi.axis,
            center,
            omega: mi.omega,
            thrust_dir: b.outputs.thrust_direction.map(unit).or(mi.axis),
            rotor: b.outputs.rotor,
            reference: b.outputs.reference,
            loads: b.outputs.loads,
            temperature_c: b.temperature_c,
            static_solid: false,
            wall: b.motion.wall(),
        });
    }

    // Velocity scale.
    let mut u_inlet = 0.0f64;
    let mut free_stream = d.initial_velocity;
    for f in &faces {
        match f {
            FaceSpec::Inlet { velocity, .. } => {
                u_inlet = u_inlet.max(norm(*velocity));
                if norm(free_stream) == 0.0 {
                    free_stream = *velocity;
                }
            }
            FaceSpec::Wall { velocity } => u_inlet = u_inlet.max(norm(*velocity)),
            _ => {}
        }
    }
    let u_ref = u_inlet.max(norm(d.initial_velocity)).max(max_body_speed);
    let Some(fluid) = fluid else {
        return Err((errs, warns));
    };
    if u_ref <= 0.0 || !u_ref.is_finite() {
        errs.push(Issue::new(
            "no_velocity_scale",
            "nothing moves: give an inlet, an initial velocity, a moving wall or a moving body",
        ));
        return Err((errs, warns));
    }
    let mach = case.run.mach;
    if !(mach > 0.0 && mach.is_finite()) {
        errs.push(Issue::new("bad_run", "run.mach must be positive").at("run.mach"));
        return Err((errs, warns));
    }
    if mach > 0.3 {
        errs.push(
            Issue::new(
                "mach_too_high",
                format!("lattice Mach {mach} is above 0.3: the lattice Boltzmann method is weakly compressible (use 0.05 to 0.15)"),
            )
            .at("run.mach"),
        );
    }
    let phys_mach = u_ref / fluid.c;
    if phys_mach >= 0.9 {
        errs.push(Issue::new(
            "supersonic",
            format!("the fastest speed, {u_ref:.1} m/s, is Mach {phys_mach:.2} in this fluid: transonic and supersonic flow are out of scope"),
        ));
    } else if phys_mach > 0.3 {
        warns.push(Issue::new(
            "compressibility",
            format!("the fastest speed (a blade tip, an inlet), {u_ref:.1} m/s, is Mach {phys_mach:.2}: above 0.3 the real flow is compressible and the results lose accuracy"),
        ));
    }

    // Cells.
    let ref_boxes: Option<Vec<[[f64; 3]; 2]>> = match &case.refinement {
        None => None,
        Some(RefinementSpec::Boxes { boxes }) => {
            if boxes.is_empty() || boxes.iter().any(|b| !finite(&b[0]) || !finite(&b[1]) || (0..3).any(|a| b[0][a] >= b[1][a])) {
                errs.push(Issue::new("bad_refinement", "each refinement box needs min < max").at("refinement.boxes"));
            }
            Some(boxes.clone())
        }
        Some(RefinementSpec::Auto { levels, margin_cells }) => {
            if *levels == 0 || *levels > 6 || margin_cells.is_nan() || *margin_cells < 0.0 {
                errs.push(Issue::new("bad_refinement", "auto refinement takes 1 to 6 levels and a margin of zero or more cells").at("refinement"));
            }
            // Boxes are built once the finest cell is known.
            Some(vec![])
        }
    };
    let env_all = {
        let mut e: Option<[[f64; 3]; 2]> = None;
        for b in &bodies {
            if b.inside_out {
                continue;
            }
            if let Some((lo, hi)) = b.bounds {
                let be = match b.axis {
                    Some(ax) if b.omega != 0.0 || matches!(b.motion, Motion::Schedule { .. }) => {
                        spin_envelope(&b.shapes, lo, hi, b.center, ax)
                    }
                    _ => [lo, hi],
                };
                e = Some(match e {
                    None => be,
                    Some(x) => grow(x, be[0], be[1]),
                });
            }
        }
        e
    };
    let rotating = bodies.iter().any(|b| b.omega != 0.0 || matches!(b.motion, Motion::Schedule { .. }));
    let auto_levels = match &case.refinement {
        Some(RefinementSpec::Auto { levels, margin_cells }) => {
            Some((*levels, if rotating { margin_cells.max(MIN_ROTOR_MARGIN_CELLS) } else { *margin_cells }))
        }
        _ => None,
    };
    if auto_levels.is_some() && env_all.is_none() {
        errs.push(Issue::new("bad_refinement", "auto refinement needs at least one bounded body").at("refinement"));
    }
    let build_boxes = |finest: f64| -> Vec<[[f64; 3]; 2]> {
        match (auto_levels, env_all, &ref_boxes) {
            (Some((levels, margin)), Some(e), _) => {
                crate::multigrid::boxes_around(e[0], e[1], finest, levels, margin)
            }
            (_, _, Some(b)) => b.clone(),
            _ => vec![],
        }
    };
    let plan_cells = |finest: f64| -> Result<(Vec<usize>, Option<crate::multigrid::RefinementPlan>), EngineError> {
        if ref_boxes.is_some() {
            let boxes = build_boxes(finest);
            let p = crate::multigrid::RefinementPlan::new(size, origin, finest, &boxes, periodic)?;
            Ok((p.cells(), Some(p)))
        } else {
            let dims = [0, 1, 2].map(|a| ((size[a] / finest).round() as usize).max(1));
            Ok((vec![dims[0] * dims[1] * dims[2]], None))
        }
    };
    let finest = match (d.cell, d.target_cells) {
        (Some(c), None) if c > 0.0 && c.is_finite() => c,
        (None, Some(t)) if t >= 8.0 && t.is_finite() => {
            let vol = size[0] * size[1] * size[2];
            let mut c = (vol / t).cbrt();
            for _ in 0..6 {
                match plan_cells(c) {
                    Ok((cells, _)) => {
                        let tot: usize = cells.iter().sum();
                        c *= (tot as f64 / t).cbrt();
                    }
                    Err(_) => break,
                }
            }
            c
        }
        _ => {
            errs.push(Issue::new("bad_domain", "give domain.cell (positive) or domain.target_cells (at least 8), not both").at("domain"));
            return Err((errs, warns));
        }
    };
    let (level_cells, refinement) = match plan_cells(finest) {
        Ok(x) => x,
        Err(e) => {
            errs.push(Issue::new("bad_refinement", e.message).at("refinement"));
            return Err((errs, warns));
        }
    };
    let h0 = refinement.as_ref().map_or(finest, |p| p.dx0);
    let dims = refinement
        .as_ref()
        .map_or([0, 1, 2].map(|a| ((size[a] / finest).round() as usize).max(1)), |p| p.base_dims);
    let total: usize = level_cells.iter().sum();
    let max_cells = case.run.max_cells.unwrap_or(50e6);
    let bytes = total as f64 * CPU_BYTES_PER_CELL;
    if total as f64 > max_cells {
        errs.push(Issue::new(
            "cell_budget",
            format!(
                "{total} cells is more than the budget of {max_cells:.0} (about {:.1} GB on the CPU, {:.1} GB on the GPU): use a coarser cell, a smaller domain or refinement",
                bytes / 1e9,
                total as f64 * GPU_BYTES_PER_CELL / 1e9
            ),
        ).at("domain"));
    }
    let max_mem = case.run.max_memory_gb.unwrap_or(24.0) * 1e9;
    if bytes > max_mem {
        errs.push(Issue::new(
            "memory_budget",
            format!("the case needs about {:.1} GB, more than the {:.1} GB allowed", bytes / 1e9, max_mem / 1e9),
        ).at("domain"));
    }
    for a in 0..3 {
        if dims[a] < 3 && !periodic[a] {
            warns.push(Issue::new(
                "thin_axis",
                format!("only {} cells along {}: make it periodic for a 2D run", dims[a], ["x", "y", "z"][a]),
            ).at("domain"));
        }
    }

    let units = match Units::from_mach(h0 * ls, u_ref, fluid.rho, mach.min(0.3)) {
        Ok(u) => u,
        Err(e) => {
            errs.push(Issue::new("bad_units", e.message));
            return Err((errs, warns));
        }
    };
    let tau = units.tau(fluid.nu);
    let smagorinsky = match case.run.les {
        LesSpec::Default | LesSpec::Mode(LesMode::Auto) => (tau < 0.55).then_some(0.14),
        LesSpec::Mode(LesMode::On) => Some(0.14),
        LesSpec::Mode(LesMode::Off) => None,
        LesSpec::Constant(c) if c >= 0.0 && c.is_finite() => (c > 0.0).then_some(c),
        LesSpec::Constant(_) => {
            errs.push(Issue::new("bad_run", "les constant must be zero or positive").at("run.les"));
            None
        }
    };
    if smagorinsky.is_none() && tau < 0.505 {
        warns.push(Issue::new(
            "under_resolved",
            format!("relaxation time {tau:.5} is very close to 1/2 without LES: the run may diverge (turn les on, or use finer cells)"),
        ).at("run.les"));
    }
    if tau - 0.5 < 1e-6 {
        warns.push(Issue::new(
            "under_resolved",
            format!("relaxation time {tau:.8}: the molecular viscosity is far below what the grid resolves, results rest on the LES model"),
        ));
    }

    // Duration.
    let dt = units.dt;
    let rev = case
        .run
        .duration
        .as_ref()
        .and_then(|d| d.body.clone())
        .map(|n| revolution_s(&bodies, Some(&n)))
        .unwrap_or_else(|| revolution_s(&bodies, None));
    let stream = norm(free_stream);
    let flow_len = if stream > 0.0 {
        let dir = unit(free_stream);
        (0..3).map(|a| (dir[a] * size[a]).abs()).sum::<f64>() * ls
    } else {
        0.0
    };
    let duration_s = match &case.run.duration {
        Some(du) => {
            let given = [du.seconds.is_some(), du.revolutions.is_some(), du.steps.is_some(), du.flow_throughs.is_some()]
                .iter()
                .filter(|x| **x)
                .count();
            if given != 1 {
                errs.push(Issue::new("bad_duration", "give exactly one of seconds, revolutions, steps, flow_throughs").at("run.duration"));
                None
            } else if let Some(s) = du.seconds {
                Some(s)
            } else if let Some(n) = du.steps {
                Some(n as f64 * dt)
            } else if let Some(r) = du.revolutions {
                match rev {
                    Some(t) => Some(r * t),
                    None => {
                        errs.push(Issue::new("bad_duration", "revolutions need a rotating body").at("run.duration"));
                        None
                    }
                }
            } else if let Some(f) = du.flow_throughs {
                if stream > 0.0 {
                    Some(f * flow_len / stream)
                } else {
                    errs.push(Issue::new("bad_duration", "flow_throughs need an inlet or an initial velocity").at("run.duration"));
                    None
                }
            } else {
                None
            }
        }
        None => match (rev, stream > 0.0) {
            (Some(t), _) => Some(3.0 * t),
            (None, true) => Some(2.0 * flow_len / stream),
            (None, false) => {
                errs.push(Issue::new("no_duration", "give run.duration (seconds, steps, revolutions or flow_throughs)").at("run"));
                None
            }
        },
    };
    let Some(duration_s) = duration_s else {
        return Err((errs, warns));
    };
    if !(duration_s > 0.0 && duration_s.is_finite()) {
        errs.push(Issue::new("bad_duration", "the duration must be positive").at("run.duration"));
        return Err((errs, warns));
    }
    let steps = (duration_s / dt).round().max(1.0) as u64;

    // Envelopes and placement checks.
    let t_end = steps as f64 * dt;
    for (bi, b) in bodies.iter_mut().enumerate() {
        if b.inside_out {
            continue;
        }
        let Some((lo, hi)) = b.bounds else { continue };
        let mut env = match b.axis {
            Some(ax) if b.omega != 0.0 || matches!(b.motion, Motion::Schedule { .. }) => spin_envelope(&b.shapes, lo, hi, b.center, ax),
            _ => [lo, hi],
        };
        // Translation: sweep the envelope at the start and the end (and schedule samples).
        let mut ts = vec![0.0, t_end];
        if let Motion::Schedule { samples, .. } = &b.motion {
            ts.extend(samples.iter().map(|s| s.t.clamp(0.0, t_end)));
        }
        let base = env;
        for t in ts {
            let s = b.motion.state(t);
            let d = [0, 1, 2].map(|a| s.position[a] - s.reference[a]);
            env = grow(env, [0, 1, 2].map(|a| base[0][a] + d[a]), [0, 1, 2].map(|a| base[1][a] + d[a]));
        }
        b.envelope = Some(env);
        let mut outside = false;
        let mut crosses = false;
        for a in 0..3 {
            if periodic[a] {
                continue;
            }
            let (dlo, dhi) = (origin[a], origin[a] + size[a]);
            if env[1][a] <= dlo || env[0][a] >= dhi {
                outside = true;
            } else if env[0][a] < dlo + finest || env[1][a] > dhi - finest {
                crosses = true;
            }
        }
        if outside {
            errs.push(Issue::new("body_outside_domain", format!("{} is outside the domain", b.name)).at(format!("bodies[{bi}]")));
        } else if crosses {
            errs.push(Issue::new(
                "body_crosses_domain",
                format!("{} (swept box {:?} to {:?}) reaches the domain faces: enlarge the domain or move the body", b.name, env[0], env[1]),
            ).at(format!("bodies[{bi}]")));
        }
    }
    // Static solids: fixed bodies whose loads are not needed separately.
    let thermal_on = case.thermal.is_some();
    let fixed_with_loads = bodies.iter().filter(|b| b.fixed && b.loads && !b.inside_out).count();
    for b in &mut bodies {
        b.static_solid = b.fixed && (b.inside_out || !b.loads || thermal_on || fixed_with_loads <= 1);
    }
    if thermal_on && bodies.iter().any(|b| !b.fixed) {
        errs.push(Issue::new("not_available", "thermal runs take fixed bodies only (the temperature solver does not know moving bodies)").at("thermal"));
    }
    if thermal_on && refinement.is_some() {
        errs.push(Issue::new("not_available", "thermal runs on a refined grid are not available yet").at("thermal"));
    }
    if refinement.is_some() && bodies.iter().any(|b| b.inside_out) {
        errs.push(Issue::new("not_available", "inside-out bodies on a refined grid are not available yet (refine with boxes inside the duct instead of a body)").at("refinement"));
    }

    // Backend.
    let psm_on = bodies.iter().any(|b| b.wall == WallModel::Psm);
    let gpu_supported = !thermal_on && !psm_on;
    let on_gpu = if refinement.is_some() { BackendChoice::GpuRefined } else { BackendChoice::Gpu };
    let backend = match case.run.backend {
        BackendSpec::Cpu => {
            if refinement.is_some() { BackendChoice::CpuRefined } else { BackendChoice::Cpu }
        }
        BackendSpec::Gpu | BackendSpec::Auto => {
            let explicit = case.run.backend == BackendSpec::Gpu;
            if !gpu_built() {
                if explicit {
                    warns.push(Issue::new("gpu_unavailable", "this build has no GPU backend: running on the CPU").at("run.backend"));
                }
                if refinement.is_some() { BackendChoice::CpuRefined } else { BackendChoice::Cpu }
            } else if !gpu_supported {
                if thermal_on && explicit {
                    warns.push(Issue::new(
                        "gpu_unsupported",
                        "the GPU backend has no temperature yet: running on the CPU",
                    ).at("run.backend"));
                } else if psm_on {
                    warns.push(Issue::new(
                        "gpu_unsupported",
                        "a body uses motion.wall \"psm\", which runs on the CPU only: running on the CPU",
                    ).at("run.backend"));
                }
                if refinement.is_some() { BackendChoice::CpuRefined } else { BackendChoice::Cpu }
            } else {
                on_gpu
            }
        }
    };

    // Averaging, recording.
    let avg_start = match case.run.averaging {
        None => steps / 2,
        Some(a) => {
            let given = [a.last_fraction.is_some(), a.from_s.is_some(), a.last_revolutions.is_some()].iter().filter(|x| **x).count();
            if given != 1 {
                errs.push(Issue::new("bad_averaging", "give exactly one of last_fraction, from_s, last_revolutions").at("run.averaging"));
                steps / 2
            } else if let Some(f) = a.last_fraction {
                if !(f > 0.0 && f <= 1.0) {
                    errs.push(Issue::new("bad_averaging", "last_fraction must be in (0, 1]").at("run.averaging"));
                }
                ((1.0 - f.clamp(0.0, 1.0)) * steps as f64).round() as u64
            } else if let Some(s) = a.from_s {
                (s / dt).round().max(0.0) as u64
            } else {
                let r = a.last_revolutions.unwrap_or(0.0);
                match rev {
                    Some(t) => steps.saturating_sub((r * t / dt).round() as u64),
                    None => {
                        errs.push(Issue::new("bad_averaging", "last_revolutions needs a rotating body").at("run.averaging"));
                        steps / 2
                    }
                }
            }
        }
    }
    .min(steps.saturating_sub(1));
    let record_every = case.run.record_every.unwrap_or((steps / 2000).max(1)).max(1);
    let progress_every = case.run.progress_every.unwrap_or((steps / 200).clamp(1, 500)).max(1);
    let convergence = case.run.convergence.map(|c| (c.tolerance, c.check_every.unwrap_or(100).max(1)));
    if let Some((tol, _)) = convergence
        && (tol.is_nan() || tol <= 0.0)
    {
        errs.push(Issue::new("bad_run", "convergence tolerance must be positive").at("run.convergence"));
    }
    let has_inlet = faces.iter().any(|f| matches!(f, FaceSpec::Inlet { .. }));
    let ramp = if has_inlet && norm(d.initial_velocity) == 0.0 {
        let r = case.run.inlet_ramp_s.unwrap_or_else(|| {
            let ft = if stream > 0.0 { flow_len / stream } else { duration_s };
            ft.min(0.25 * duration_s)
        });
        (r / dt).round().max(0.0) as u64
    } else {
        0
    };
    let sponge = {
        let sp = d.sponge.clone().unwrap_or(SpongeSpec { thickness: None, strength: None, velocity: SpongeVelocity::Mean, filter_s: None });
        let default_cells = (dims.iter().copied().max().unwrap_or(8) / 8).min(24);
        let shortest = (0..3).filter(|&a| !periodic[a]).map(|a| size[a]).fold(f64::INFINITY, f64::min);
        let cells = match (&case.run.sponge_cells, &sp.thickness) {
            (Some(c), _) => *c,
            (None, None) => default_cells,
            (None, Some(Thickness::Length(l))) if *l >= 0.0 && l.is_finite() => (l / h0).round() as usize,
            (None, Some(Thickness::Percent(t))) => match t.trim().strip_suffix('%').and_then(|v| v.trim().parse::<f64>().ok()) {
                Some(p) if (0.0..=50.0).contains(&p) && shortest.is_finite() => (p / 100.0 * shortest / h0).round() as usize,
                _ => {
                    errs.push(Issue::new("bad_domain", "sponge thickness: a length, or a percentage from 0% to 50% such as \"10%\"").at("domain.sponge.thickness"));
                    default_cells
                }
            },
            (None, Some(_)) => {
                errs.push(Issue::new("bad_domain", "sponge thickness must be zero or positive").at("domain.sponge.thickness"));
                default_cells
            }
        };
        let strength = sp.strength.unwrap_or(0.1);
        if !(strength > 0.0 && strength <= 1.0) {
            errs.push(Issue::new("bad_domain", "sponge strength must be in (0, 1]").at("domain.sponge.strength"));
        }
        if sp.filter_s.is_some_and(|t| !(t > 0.0 && t.is_finite())) {
            errs.push(Issue::new("bad_domain", "sponge filter_s must be positive").at("domain.sponge.filter_s"));
        }
        let filter_steps = match sp.velocity {
            SpongeVelocity::None => None,
            SpongeVelocity::Mean => Some(match sp.filter_s {
                Some(t) => (t / dt).max(1.0),
                None => SPONGE_INERTIA / strength.max(1e-6),
            }),
        };
        SpongePlan { cells, strength: strength.clamp(0.0, 1.0), filter_steps }
    };

    // Lattice config (level 0).
    let lat_faces: Vec<Face> = faces
        .iter()
        .map(|f| match f {
            FaceSpec::Inlet { velocity, profile } => Face::Velocity {
                velocity: velocity.map(|v| units.velocity_to_lattice(v)),
                profile: *profile,
            },
            FaceSpec::Outlet { pressure } => Face::Pressure { density: units.pressure_to_lattice(*pressure) },
            FaceSpec::FarField => Face::Pressure { density: 1.0 },
            FaceSpec::Slip => Face::Slip,
            FaceSpec::Wall { velocity } => Face::Wall { velocity: velocity.map(|v| units.velocity_to_lattice(v)) },
            FaceSpec::Periodic => Face::Periodic,
        })
        .collect();
    let cfg = Config {
        dims,
        tau,
        collision: case.run.collision,
        smagorinsky,
        body_force: [0.0; 3],
        faces: [lat_faces[0], lat_faces[1], lat_faces[2], lat_faces[3], lat_faces[4], lat_faces[5]],
    };

    // Probes.
    let inside = |p: [f64; 3]| (0..3).all(|a| p[a] >= origin[a] - 1e-9 && p[a] <= origin[a] + size[a] + 1e-9);
    for (pi, p) in case.probes.iter().enumerate() {
        let path = format!("probes[{pi}]");
        match p {
            ProbeSpec::Point { position, .. } => {
                if !inside(*position) {
                    errs.push(Issue::new("probe_outside_domain", "the probe point is outside the domain").at(path));
                }
            }
            ProbeSpec::Line { from, to, points, .. } => {
                if !inside(*from) || !inside(*to) {
                    errs.push(Issue::new("probe_outside_domain", "the probe line leaves the domain").at(&path));
                }
                if *points < 2 {
                    errs.push(Issue::new("bad_probe", "a line takes at least 2 points").at(path));
                }
            }
            ProbeSpec::Plane { axis, at, spacing, .. } => {
                let a = axis.index();
                if *at < origin[a] || *at > origin[a] + size[a] {
                    errs.push(Issue::new("probe_outside_domain", "the plane is outside the domain").at(&path));
                }
                if let Some(s) = spacing
                    && (s.is_nan() || *s <= 0.0)
                {
                    errs.push(Issue::new("bad_probe", "plane spacing must be positive").at(path));
                }
            }
        }
    }

    // Acoustics.
    let acoustics = case.acoustics.as_ref().map(|a| {
        let mut surfaces = vec![];
        for (si, s) in a.surfaces.iter().enumerate() {
            let path = format!("acoustics.surfaces[{si}]");
            match s {
                SurfaceSpec::PermeableBox { name, center, half, panels } => {
                    let n = panels.unwrap_or([0, 1, 2].map(|k| ((2.0 * half[k] / finest).round() as usize).clamp(2, 24)));
                    let lo = [0, 1, 2].map(|k| center[k] - half[k]);
                    let hi = [0, 1, 2].map(|k| center[k] + half[k]);
                    if !inside(lo) || !inside(hi) || half.iter().any(|h| *h <= 0.0) {
                        errs.push(Issue::new("surface_outside_domain", "the permeable box must lie inside the domain").at(&path));
                    }
                    let p = ac::permeable_box(center.map(|v| v * ls), half.map(|v| v * ls), n);
                    surfaces.push((name.clone().unwrap_or(format!("surface {si}")), p, None));
                }
                SurfaceSpec::PermeableCylinder { name, center, axis, radius, length, n_theta, n_axial, n_rings, caps } => {
                    if !(*radius > 0.0 && *length > 0.0) || norm(*axis) == 0.0 {
                        errs.push(Issue::new("bad_surface", "cylinder radius, length and axis must be positive").at(&path));
                        continue;
                    }
                    let env = rotation_envelope(
                        [0, 1, 2].map(|k| center[k] - 0.5 * length * unit(*axis)[k]),
                        [0, 1, 2].map(|k| center[k] + 0.5 * length * unit(*axis)[k]),
                        *center,
                        *axis,
                    );
                    let env = [[0, 1, 2].map(|k| env[0][k].min(center[k] - radius)), [0, 1, 2].map(|k| env[1][k].max(center[k] + radius))];
                    let ax = unit(*axis);
                    let lo = [0, 1, 2].map(|k| center[k] - (radius * (1.0 - ax[k] * ax[k]).max(0.0).sqrt() + 0.5 * length * ax[k].abs()));
                    let hi = [0, 1, 2].map(|k| center[k] + (radius * (1.0 - ax[k] * ax[k]).max(0.0).sqrt() + 0.5 * length * ax[k].abs()));
                    let _ = env;
                    if !inside(lo) || !inside(hi) {
                        errs.push(Issue::new("surface_outside_domain", "the permeable cylinder must lie inside the domain").at(&path));
                    }
                    let nt = n_theta.unwrap_or(((2.0 * std::f64::consts::PI * radius / finest).round() as usize).clamp(12, 96));
                    let na = n_axial.unwrap_or(((length / finest).round() as usize).clamp(2, 32));
                    let nr = n_rings.unwrap_or(((radius / finest).round() as usize).clamp(2, 16));
                    let p = ac::permeable_cylinder_caps(center.map(|v| v * ls), *axis, radius * ls, length * ls, nt, na, nr, caps.kept());
                    surfaces.push((name.clone().unwrap_or(format!("surface {si}")), p, None));
                }
                SurfaceSpec::Solid { body, max_panels } => match bodies.iter().position(|b| &b.name == body) {
                    None => errs.push(Issue::new("unknown_body", format!("no body named {body}")).at(&path)),
                    Some(bi) => {
                        let p = solid_panels(&bodies[bi].shapes, finest, max_panels.unwrap_or(20_000));
                        let p: Vec<ac::Panel> = p
                            .into_iter()
                            .map(|q| ac::Panel { centroid: q.centroid.map(|v| v * ls), normal: q.normal, area: q.area * ls * ls })
                            .collect();
                        if p.is_empty() {
                            errs.push(Issue::new("bad_surface", "the body has no surface panels").at(&path));
                        }
                        surfaces.push((format!("{body} wall"), p, Some(bi)));
                    }
                },
            }
        }
        if a.observers.is_empty() {
            errs.push(Issue::new("no_observers", "acoustics needs at least one observer").at("acoustics.observers"));
        }
        if a.surfaces.is_empty() {
            errs.push(Issue::new("no_surfaces", "acoustics needs at least one surface").at("acoustics.surfaces"));
        }
        let observers = a
            .observers
            .iter()
            .enumerate()
            .map(|(i, o)| (o.name.clone().unwrap_or(format!("observer {i}")), o.position.map(|v| v * ls), o.frame))
            .collect();
        let rotor = match &a.rotor {
            Some(n) => {
                let b = bodies.iter().find(|b| &b.name == n);
                if b.is_none() {
                    errs.push(Issue::new("unknown_body", format!("no body named {n}")).at("acoustics.rotor"));
                }
                b
            }
            None => bodies.iter().find(|b| b.rotor.is_some_and(|r| r.blades.is_some()) && b.omega != 0.0),
        };
        let bpf = rotor.and_then(|b| {
            let blades = b.rotor.and_then(|r| r.blades).unwrap_or(1) as f64;
            (b.omega != 0.0).then(|| blades * b.omega.abs() / (2.0 * std::f64::consts::PI))
        });
        // Record length: by default from the averaging start, pulled earlier (never before the
        // rotor's spin-up ends) when that leaves fewer than MIN_ACOUSTIC_PASSAGES blade passages.
        let spin_steps = rotor.map_or(0, |b| match &b.motion {
            Motion::Steady { ramp, .. } => (ramp / dt).ceil() as u64,
            _ => 0,
        });
        let pass_steps = bpf.map(|f| 1.0 / (f * dt));
        let start = match a.start_s {
            Some(s) => (s / dt).round().max(0.0) as u64,
            None => match pass_steps {
                Some(ps) => {
                    let need = (MIN_ACOUSTIC_PASSAGES * ps).ceil() as u64;
                    if steps.saturating_sub(avg_start) < need { steps.saturating_sub(need).max(spin_steps).min(avg_start) } else { avg_start }
                }
                None => avg_start,
            },
        }
        .min(steps.saturating_sub(1));
        let harmonics = a.harmonics.unwrap_or(5).max(1);
        let n_rec = steps.saturating_sub(start).max(1);
        let mut every = a.sample_every.unwrap_or_else(|| n_rec.div_ceil(4096).max(1)).max(1);
        if let Some(f) = bpf {
            let fmax = f * harmonics as f64;
            let limit = (1.0 / (4.0 * fmax * dt)).floor().max(1.0) as u64;
            if a.sample_every.is_none() {
                every = every.min(limit);
            } else if every > limit {
                warns.push(Issue::new("acoustic_aliasing", format!("sampling every {every} steps is under 4 samples per period of harmonic {harmonics} of the blade-passing frequency")).at("acoustics.sample_every"));
            }
        }
        let samples = n_rec / every;
        let record_s = n_rec as f64 * dt;
        // Sound crosses the surface in `spread` s; the observer window is the record minus that.
        let spread = surfaces
            .iter()
            .filter_map(|(_, p, _): &(String, Vec<ac::Panel>, Option<usize>)| {
                let lo = [0, 1, 2].map(|k| p.iter().map(|q| q.centroid[k]).fold(f64::INFINITY, f64::min));
                let hi = [0, 1, 2].map(|k| p.iter().map(|q| q.centroid[k]).fold(f64::NEG_INFINITY, f64::max));
                p.first().map(|_| norm([0, 1, 2].map(|k| hi[k] - lo[k])) / fluid.c)
            })
            .fold(0.0, f64::max);
        let rev_of = |s: u64| rotor.map_or(0.0, |b| s as f64 * dt * b.omega.abs() / (2.0 * std::f64::consts::PI));
        let mut skip = None;
        if samples < FWH_MIN_SAMPLES || record_s <= spread + 4.0 * every as f64 * dt {
            let why = format!(
                "the acoustic record is {} samples over {:.3e} s: the FW-H needs at least {FWH_MIN_SAMPLES} samples and more than the {:.2e} s sound takes to cross the surface",
                samples, record_s, spread
            );
            warns.push(
                Issue::new("short_acoustic_record", format!("{why}; no far-field signal will be computed (loads and surfaces are kept): lengthen the run"))
                    .at("acoustics")
                    .with(json!({"samples": samples, "record_s": record_s, "minimum_samples": FWH_MIN_SAMPLES, "crossing_s": spread, "skipped": true})),
            );
            skip = Some(why);
        } else if let (Some(ps), Some(f)) = (pass_steps, bpf) {
            let passages = n_rec as f64 / ps;
            if passages < MIN_ACOUSTIC_PASSAGES {
                let from = if a.start_s.is_some() { start } else { spin_steps.min(start) };
                let need_revs = rev_of(from) + MIN_ACOUSTIC_PASSAGES / f * rotor.map_or(0.0, |b| b.omega.abs() / (2.0 * std::f64::consts::PI));
                warns.push(
                    Issue::new(
                        "short_acoustic_record",
                        format!(
                            "the acoustic record holds {passages:.1} blade passages (from revolution {:.2} to {:.2}); at least {MIN_ACOUSTIC_PASSAGES} are wanted for the tones and levels: run at least {need_revs:.2} revolutions",
                            rev_of(start),
                            rev_of(steps)
                        ),
                    )
                    .at("acoustics")
                    .with(json!({"passages": passages, "record_s": record_s, "minimum_passages": MIN_ACOUSTIC_PASSAGES, "revolutions_needed": need_revs})),
                );
            }
        } else if samples < 64 {
            warns.push(Issue::new("short_acoustic_record", format!("only {samples} acoustic samples: lengthen the run or sample more often")).at("acoustics").with(json!({"samples": samples})));
        }
        AcPlan { surfaces, observers, every, start, bpf, harmonics, psycho: a.psychoacoustics, signals: a.signals, separate: a.separate, skip }
    });

    // Thermal.
    let thermal = case.thermal.map(|t| t.inlet_c.unwrap_or(fluid.temperature_c));
    if thermal.is_some() {
        let pe = u_ref * h0 * ls / fluid.alpha();
        if pe > 10.0 {
            warns.push(Issue::new(
                "thermal_peclet",
                format!("the cell Peclet number u dx / alpha is {pe:.0} (above 10): temperature fronts stay bounded (no overshoot, the limiter) but are under-resolved, about 2 cells wide; use finer cells or a lower speed for sharper fronts"),
            ).at("thermal"));
        }
    }
    if thermal.is_some() && !bodies.iter().any(|b| b.temperature_c.is_some()) {
        warns.push(Issue::new("thermal_no_source", "thermal is on but no body has a temperature").at("thermal"));
    }

    // Blade resolution: thickness and chord at 75 % radius of every rotating body, from its
    // geometry, against the finest cell.
    for (bi, b) in bodies.iter().enumerate() {
        if b.inside_out || b.omega == 0.0 {
            continue;
        }
        let Some(ax) = b.axis else { continue };
        let Some(sec) = blade_section(&b.shapes, b.center, ax, finest) else { continue };
        let (tc, cc) = (sec.thickness / finest, sec.chord / finest);
        if tc < MIN_BLADE_CELLS || cc < MIN_BLADE_CELLS {
            let fix_t = sec.thickness / MIN_BLADE_CELLS;
            let fix_c = sec.chord / MIN_BLADE_CELLS;
            let unit = if ls == 1.0 { "m" } else { "mm" };
            let per_d = b.rotor.map(|r| r.diameter);
            let cpd = |c: f64| per_d.map_or(String::new(), |d| format!(" ({:.0} cells per diameter)", (d / c).ceil()));
            warns.push(
                Issue::new(
                    "under_resolved",
                    format!(
                        "{}: at 75 % radius ({:.4} {unit}) the blade is {:.3} {unit} thick ({tc:.1} finest cells) with a {:.3} {unit} chord ({cc:.1} cells); under about {MIN_BLADE_CELLS} cells the blade loads are unreliable: a finest cell of {:.3} {unit}{} resolves the thickness, {:.3} {unit}{} the chord",
                        b.name, sec.radius, sec.thickness, sec.chord, fix_t, cpd(fix_t), fix_c, cpd(fix_c)
                    ),
                )
                .at(format!("bodies[{bi}]"))
                .with(json!({
                    "feature": "blade", "radius": sec.radius, "blades_found": sec.count,
                    "thickness": sec.thickness, "chord": sec.chord, "thickness_cells": tc, "chord_cells": cc,
                    "finest_cell": finest, "minimum_cells": MIN_BLADE_CELLS,
                    "cell_for_thickness": fix_t, "cell_for_chord": fix_c, "suggested_cell": fix_t.min(fix_c),
                })),
            );
        }
    }

    // Live field.
    let live = case.run.live.as_ref().map(|l| {
        if l.every_steps == Some(0) || l.every_s.is_some_and(|s| !(s > 0.0 && s.is_finite())) {
            errs.push(Issue::new("bad_run", "live cadence must be positive").at("run.live"));
        }
        let mut idx = vec![];
        for n in &l.probes {
            match case.probes.iter().position(|p| probe_name(p) == n) {
                Some(i) => idx.push(i),
                None => errs.push(Issue::new("bad_probe", format!("no probe named {n}")).at("run.live.probes")),
            }
        }
        if l.probes.is_empty() {
            idx = (0..case.probes.len()).collect();
        }
        LivePlan {
            every_steps: l.every_steps,
            every_s: if l.every_steps.is_none() && l.every_s.is_none() { Some(2.0) } else { l.every_s },
            probes: idx,
            quantities: l.quantities.clone().unwrap_or(vec![Quantity::Velocity]),
        }
    });

    if !errs.is_empty() {
        return Err((errs, warns));
    }
    Ok(Plan {
        case: case.clone(),
        ls,
        fluid,
        origin,
        size,
        h0,
        finest,
        units,
        u_ref,
        cfg,
        faces,
        periodic,
        refinement,
        level_cells,
        bodies,
        steps,
        avg_start,
        record_every,
        progress_every,
        ramp,
        sponge,
        convergence,
        backend,
        acoustics,
        thermal,
        free_stream,
        warnings: warns,
        smagorinsky,
        live,
        series_filter: case.run.series_filter.unwrap_or_default(),
    })
}

fn probe_name(p: &ProbeSpec) -> &str {
    match p {
        ProbeSpec::Point { name, .. } | ProbeSpec::Line { name, .. } | ProbeSpec::Plane { name, .. } => name,
    }
}

/// Section of a rotor's blades on the cylinder of 75 % of its largest radius.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct BladeSection {
    /// Radius of the section (case units).
    pub radius: f64,
    /// Thinnest blade: the smaller of its extent across its principal axis and 1.5 times its
    /// mean thickness (section area over chord), case units.
    pub thickness: f64,
    /// Shortest chord (extent along the section's principal axis), case units.
    pub chord: f64,
    /// Blades found (connected regions of the section).
    pub count: usize,
}

/// Cuts the shapes with the cylinder of radius `0.75 R` about the axis (R the largest radius)
/// by rays along the axis, unrolls it, and measures each connected region (a blade) by its
/// principal axes. `None` when nothing is cut.
pub fn blade_section(shapes: &[Shape], center: [f64; 3], axis: [f64; 3], finest: f64) -> Option<BladeSection> {
    let a = unit(axis);
    let r = 0.75 * shapes_radius(shapes, center, a)?;
    if !(r > 0.0 && r.is_finite()) {
        return None;
    }
    let (lo, hi) = union_bounds(shapes)?;
    let (mut z0, mut z1) = (f64::INFINITY, f64::NEG_INFINITY);
    for corner in 0..8 {
        let p = [0, 1, 2].map(|k| if corner >> k & 1 == 0 { lo[k] } else { hi[k] });
        let h = dot([0, 1, 2].map(|k| p[k] - center[k]), a);
        z0 = z0.min(h);
        z1 = z1.max(h);
    }
    let pad = 0.01 * (z1 - z0).max(r) + 1e-9;
    let (z0, len) = (z0 - pad, z1 - z0 + 2.0 * pad);
    // Two directions normal to the axis.
    let t = if a[0].abs() < 0.9 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
    let k = dot(t, a);
    let e1 = unit([0, 1, 2].map(|i| t[i] - k * a[i]));
    let e2 = [a[1] * e1[2] - a[2] * e1[1], a[2] * e1[0] - a[0] * e1[2], a[0] * e1[1] - a[1] * e1[0]];
    let n = ((2.0 * std::f64::consts::PI * r / (finest / 8.0)).ceil() as usize).clamp(720, 8192);
    let ds = 2.0 * std::f64::consts::PI * r / n as f64;
    let eps = 1e-7 * len;
    // Per column, the inside intervals along the axis: hits found by rays, classified at the
    // midpoints between hits (robust to either-side or entry-only hit conventions).
    let columns: Vec<Vec<(f64, f64)>> = (0..n)
        .map(|i| {
            let th = 2.0 * std::f64::consts::PI * (i as f64 + 0.5) / n as f64;
            let (c, sn) = (th.cos(), th.sin());
            let p0 = [0, 1, 2].map(|q| center[q] + r * (c * e1[q] + sn * e2[q]) + z0 * a[q]);
            let at = |t: f64| [0, 1, 2].map(|q| p0[q] + t * a[q]);
            let mut ts = vec![0.0, len];
            for sh in shapes {
                let mut t = 0.0;
                for _ in 0..64 {
                    match sh.ray_hit(at(t), a) {
                        Some(h) if t + h < len => {
                            t += h;
                            ts.push(t);
                            t += eps;
                        }
                        _ => break,
                    }
                }
            }
            ts.sort_by(f64::total_cmp);
            let mut out: Vec<(f64, f64)> = vec![];
            for w in ts.windows(2) {
                if w[1] - w[0] <= eps {
                    continue;
                }
                let m = at(0.5 * (w[0] + w[1]));
                if shapes.iter().any(|sh| sh.contains(m)) {
                    match out.last_mut() {
                        Some(l) if (l.1 - w[0]).abs() <= 2.0 * eps => l.1 = w[1],
                        _ => out.push((w[0], w[1])),
                    }
                }
            }
            out
        })
        .collect();
    // Connected runs of non-empty columns, wrapping around.
    let filled: Vec<bool> = columns.iter().map(|c| !c.is_empty()).collect();
    if filled.iter().all(|f| !*f) {
        return None;
    }
    if filled.iter().all(|f| *f) {
        // A ring (a shroud or a disc) cut all round: no blade to measure.
        return None;
    }
    let first_empty = filled.iter().position(|f| !*f).unwrap_or(0);
    let mut regions: Vec<Vec<usize>> = vec![];
    let mut cur: Vec<usize> = vec![];
    for j in 1..=n {
        let i = (first_empty + j) % n;
        if filled[i] {
            cur.push(i);
        } else if !cur.is_empty() {
            regions.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        regions.push(cur);
    }
    let (mut thick, mut chord) = (f64::INFINITY, f64::INFINITY);
    let mut count = 0;
    for reg in &regions {
        // Unrolled coordinates: s along the circumference (continuous over the run), z along
        // the axis. Moments of the column segments.
        let (mut area, mut ms, mut mz) = (0.0, 0.0, 0.0);
        let segs: Vec<(f64, f64, f64)> = reg
            .iter()
            .enumerate()
            .flat_map(|(j, &i)| columns[i].iter().map(move |&(za, zb)| (j as f64 * ds, za, zb)))
            .collect();
        for &(s0, za, zb) in &segs {
            let w = ds * (zb - za);
            area += w;
            ms += w * s0;
            mz += w * 0.5 * (za + zb);
        }
        if area <= 0.0 {
            continue;
        }
        let (cs, cz) = (ms / area, mz / area);
        let (mut sss, mut szz, mut ssz) = (0.0, 0.0, 0.0);
        for &(s0, za, zb) in &segs {
            let w = ds * (zb - za);
            let (ds0, dz) = (s0 - cs, 0.5 * (za + zb) - cz);
            sss += w * (ds0 * ds0 + ds * ds / 12.0);
            szz += w * (dz * dz + (zb - za) * (zb - za) / 12.0);
            ssz += w * ds0 * dz;
        }
        let ang = 0.5 * (2.0 * ssz).atan2(sss - szz);
        let (u, v) = ([ang.cos(), ang.sin()], [-ang.sin(), ang.cos()]);
        let (mut u0, mut u1, mut v0, mut v1) = (f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY);
        for &(s0, za, zb) in &segs {
            for (sx, zx) in [(s0 - 0.5 * ds, za), (s0 + 0.5 * ds, za), (s0 - 0.5 * ds, zb), (s0 + 0.5 * ds, zb)] {
                let (pu, pv) = (sx * u[0] + zx * u[1], sx * v[0] + zx * v[1]);
                u0 = u0.min(pu);
                u1 = u1.max(pu);
                v0 = v0.min(pv);
                v1 = v1.max(pv);
            }
        }
        let c = u1 - u0;
        let t = (v1 - v0).min(1.5 * area / c.max(1e-300));
        chord = chord.min(c);
        thick = thick.min(t);
        count += 1;
    }
    (count > 0).then_some(BladeSection { radius: r, thickness: thick, chord, count })
}

impl Plan {
    fn summary(&self) -> Value {
        let levels = self.level_cells.len();
        json!({
            "fluid": self.fluid,
            "cells": self.level_cells.iter().sum::<usize>(),
            "cells_per_level": self.level_cells,
            "grid": self.cfg.dims,
            "periodic": self.periodic,
            "levels": levels,
            "cell": self.finest,
            "coarsest_cell": self.h0,
            "dt_s": self.units.dt,
            "finest_dt_s": self.units.dt / (1u64 << (levels - 1)) as f64,
            "steps": self.steps,
            "duration_s": self.steps as f64 * self.units.dt,
            "averaging_from_step": self.avg_start,
            "reference_speed_ms": self.u_ref,
            "lattice_mach": self.case.run.mach,
            "physical_mach": self.u_ref / self.fluid.c,
            "tau": self.cfg.tau,
            "smagorinsky": self.smagorinsky,
            "collision": self.cfg.collision,
            "backend": self.backend.name(),
            "static_bodies": self.bodies.iter().filter(|b| b.static_solid).map(|b| b.name.clone()).collect::<Vec<_>>(),
            "acoustic_sample_every": self.acoustics.as_ref().map(|a| a.every),
            "sponge": (self.sponge.cells > 0 && self.faces.iter().any(|f| matches!(f, FaceSpec::Outlet { .. } | FaceSpec::FarField))).then(|| json!({
                "cells": self.sponge.cells,
                "thickness": self.sponge.cells as f64 * self.h0,
                "strength": self.sponge.strength,
                "filter_s": self.sponge.filter_steps.map(|t| t * self.units.dt),
            })),
            "blade_passing_hz": self.acoustics.as_ref().and_then(|a| a.bpf),
        })
    }

    /// Cell updates of the whole run (level `l` runs `2^l` steps per level 0 step).
    fn updates(&self) -> f64 {
        let per: f64 = self.level_cells.iter().enumerate().map(|(l, c)| *c as f64 * (1u64 << l) as f64).sum();
        per * self.steps as f64
    }
}

// ------------------------------------------------------------------------------------------
// Estimate.

/// Size and cost of a case before running it.
#[derive(Clone, Debug, Serialize)]
pub struct Estimate {
    pub cells: usize,
    pub cells_per_level: Vec<usize>,
    pub grid: [usize; 3],
    pub cell: f64,
    pub steps: u64,
    pub dt_s: f64,
    pub duration_s: f64,
    /// Cell updates over the run (finer levels counted `2^l` times).
    pub updates: f64,
    pub memory_cpu_gb: f64,
    pub memory_gpu_gb: f64,
    /// At [`CPU_MLUPS`] and [`GPU_MLUPS`] (or the given rates).
    pub wall_cpu_s: f64,
    pub wall_gpu_s: Option<f64>,
    pub mlups_cpu: f64,
    pub mlups_gpu: f64,
    pub backend: &'static str,
    pub warnings: Vec<Issue>,
}

/// Estimates a case; `mlups` overrides the throughputs `(cpu, gpu)`.
pub fn estimate(case: &Case, mlups: Option<(f64, f64)>) -> Result<Estimate, EngineError> {
    let p = resolve(case).map_err(|(e, _)| first_error(e))?;
    let moving = p.bodies.iter().any(|b| !b.static_solid);
    let refined = p.refinement.is_some();
    let (cpu, gpu) = mlups.unwrap_or((
        CPU_MLUPS,
        match (refined, moving) {
            (true, _) => GPU_MLUPS_REFINED,
            (false, true) => GPU_MLUPS_MOVING,
            (false, false) => GPU_MLUPS,
        },
    ));
    let updates = p.updates();
    let cells: usize = p.level_cells.iter().sum();
    let gpu_ok = p.thermal.is_none();
    // The GPU hierarchy re-voxelizes a moving body on the host at every substep of its level
    // (the finest): measured per cell of that level.
    let levels = p.level_cells.len();
    let body_s = if refined && moving && mlups.is_none() {
        let finest = *p.level_cells.last().unwrap_or(&0) as f64;
        finest * (1u64 << (levels - 1)) as f64 * GPU_BODY_S_PER_CELL_SUBSTEP * p.steps as f64
    } else {
        0.0
    };
    let gpu_bytes = if refined { GPU_REFINED_BYTES_PER_CELL } else { GPU_BYTES_PER_CELL };
    Ok(Estimate {
        cells,
        cells_per_level: p.level_cells.clone(),
        grid: p.cfg.dims,
        cell: p.finest,
        steps: p.steps,
        dt_s: p.units.dt,
        duration_s: p.steps as f64 * p.units.dt,
        updates,
        memory_cpu_gb: cells as f64 * CPU_BYTES_PER_CELL / 1e9,
        memory_gpu_gb: cells as f64 * gpu_bytes / 1e9,
        wall_cpu_s: updates / (cpu * 1e6),
        wall_gpu_s: gpu_ok.then(|| updates / (gpu * 1e6) + body_s),
        mlups_cpu: cpu,
        mlups_gpu: gpu,
        backend: p.backend.name(),
        warnings: p.warnings.clone(),
    })
}

// ------------------------------------------------------------------------------------------
// Geometry helpers.

/// Solid outside a union of shapes (fluid inside them).
struct InsideOut(Vec<Shape>);

impl InsideOut {
    fn contains(&self, p: [f64; 3]) -> bool {
        !self.0.iter().any(|s| s.contains(p))
    }
    /// From a point inside the union, the first crossing of its boundary along `d`.
    fn exit_hit(&self, p: [f64; 3], d: [f64; 3]) -> Option<f64> {
        self.0
            .iter()
            .filter(|s| s.contains(p))
            .filter_map(|s| match s {
                Shape::Box { min, max } => {
                    let mut t1 = f64::INFINITY;
                    for a in 0..3 {
                        if d[a] != 0.0 {
                            let (u, v) = ((min[a] - p[a]) / d[a], (max[a] - p[a]) / d[a]);
                            t1 = t1.min(u.max(v));
                        }
                    }
                    t1.is_finite().then_some(t1.max(0.0))
                }
                _ => s.ray_hit(p, d),
            })
            .max_by(f64::total_cmp)
    }
}

/// Mesh panel clustering: cell and dominant normal direction; area-weighted sums.
type ClusterKey = (i64, i64, i64, u8);
type ClusterSum = ([f64; 3], [f64; 3], f64);

/// A flat panel in case units.
struct RawPanel {
    centroid: [f64; 3],
    normal: [f64; 3],
    area: f64,
}

/// Wall panels of a body: boxes and cylinders as closed panel sets, spheres as latitude and
/// longitude panels, meshes clustered per cell and per dominant normal direction (so a thin
/// blade's two faces stay apart) when they have more triangles than `max`.
fn solid_panels(shapes: &[Shape], h: f64, max: usize) -> Vec<RawPanel> {
    let mut out = vec![];
    let from_ac = |v: Vec<ac::Panel>, out: &mut Vec<RawPanel>| {
        for p in v {
            out.push(RawPanel { centroid: p.centroid, normal: p.normal, area: p.area });
        }
    };
    for s in shapes {
        match s {
            Shape::Box { min, max } => {
                let c = [0, 1, 2].map(|a| 0.5 * (min[a] + max[a]));
                let half = [0, 1, 2].map(|a| 0.5 * (max[a] - min[a]));
                let n = [0, 1, 2].map(|a| ((2.0 * half[a] / h).round() as usize).clamp(1, 32));
                from_ac(ac::permeable_box(c, half, n), &mut out);
            }
            Shape::Cylinder { center, axis, radius, length } => {
                let l = length.unwrap_or(4.0 * radius);
                let nt = ((2.0 * std::f64::consts::PI * radius / h).round() as usize).clamp(12, 128);
                let na = ((l / h).round() as usize).clamp(1, 64);
                let nr = ((radius / h).round() as usize).clamp(1, 16);
                from_ac(ac::permeable_cylinder(*center, *axis, *radius, l, nt, na, nr), &mut out);
            }
            Shape::Sphere { center, radius } => {
                let nlat = ((std::f64::consts::PI * radius / h).round() as usize).clamp(6, 64);
                let nlon = 2 * nlat;
                for i in 0..nlat {
                    let (t0, t1) = (std::f64::consts::PI * i as f64 / nlat as f64, std::f64::consts::PI * (i + 1) as f64 / nlat as f64);
                    let tm = 0.5 * (t0 + t1);
                    for j in 0..nlon {
                        let pm = 2.0 * std::f64::consts::PI * (j as f64 + 0.5) / nlon as f64;
                        let n = [tm.sin() * pm.cos(), tm.sin() * pm.sin(), tm.cos()];
                        let area = radius * radius * (t0.cos() - t1.cos()) * 2.0 * std::f64::consts::PI / nlon as f64;
                        out.push(RawPanel { centroid: [0, 1, 2].map(|a| center[a] + radius * n[a]), normal: n, area });
                    }
                }
            }
            Shape::Mesh { mesh, transform } => {
                let m = &mesh.mesh;
                let v: Vec<[f64; 3]> = m.vertices().iter().map(|p| transform.apply(*p)).collect();
                let tris = m.triangles();
                let mut raw: Vec<([f64; 3], [f64; 3], f64)> = Vec::with_capacity(tris.len());
                for t in tris {
                    let (a, b, c) = (v[t[0] as usize], v[t[1] as usize], v[t[2] as usize]);
                    let e1 = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
                    let e2 = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
                    let cr = [e1[1] * e2[2] - e1[2] * e2[1], e1[2] * e2[0] - e1[0] * e2[2], e1[0] * e2[1] - e1[1] * e2[0]];
                    let area = 0.5 * norm(cr);
                    if area <= 0.0 {
                        continue;
                    }
                    // Triangles are stored outward (the mesh flips inward input at load).
                    let n = unit(cr);
                    raw.push(([0, 1, 2].map(|k| (a[k] + b[k] + c[k]) / 3.0), n, area));
                }
                if raw.len() <= max {
                    out.extend(raw.into_iter().map(|(c, n, a)| RawPanel { centroid: c, normal: n, area: a }));
                } else {
                    // Cluster: key = (cell, dominant normal axis and sign).
                    let mut map: std::collections::BTreeMap<ClusterKey, ClusterSum> = Default::default();
                    for (c, n, a) in raw {
                        let mut ax = 0;
                        for k in 1..3 {
                            if n[k].abs() > n[ax].abs() {
                                ax = k;
                            }
                        }
                        let dir = (2 * ax + usize::from(n[ax] < 0.0)) as u8;
                        let key = ((c[0] / h).floor() as i64, (c[1] / h).floor() as i64, (c[2] / h).floor() as i64, dir);
                        let e = map.entry(key).or_insert(([0.0; 3], [0.0; 3], 0.0));
                        for k in 0..3 {
                            e.0[k] += c[k] * a;
                            e.1[k] += n[k] * a;
                        }
                        e.2 += a;
                    }
                    for (_, (cw, nw, a)) in map {
                        let vn = norm(nw);
                        if vn <= 0.0 {
                            continue;
                        }
                        out.push(RawPanel { centroid: cw.map(|x| x / a), normal: nw.map(|x| x / vn), area: vn });
                    }
                }
            }
        }
    }
    out
}

/// Physical motion (case units, s) seen from a uniform lattice of edge `h` and corner
/// `origin` with time step `dt`.
fn lattice_motion(m: &Motion, h: f64, origin: [f64; 3], dt: f64) -> Motion {
    let map = move |p: [f64; 3]| [0, 1, 2].map(|a| (p[a] - origin[a]) / h - 0.5);
    match m {
        Motion::Fixed => Motion::Fixed,
        Motion::Steady { center, axis, omega, velocity, ramp } => Motion::Steady {
            center: map(*center),
            axis: *axis,
            omega: omega * dt,
            velocity: velocity.map(|v| v * dt / h),
            ramp: ramp / dt,
        },
        Motion::Schedule { center, axis, samples } => Motion::Schedule {
            center: map(*center),
            axis: *axis,
            samples: samples
                .iter()
                .map(|s| Sample { t: s.t / dt, angle: s.angle, displacement: s.displacement.map(|v| v / h) })
                .collect(),
        },
        Motion::Function(f) => {
            let f = f.clone();
            Motion::function(move |t| {
                let s = (f.0)(t * dt);
                crate::motion::RigidState {
                    rotation: s.rotation,
                    reference: map(s.reference),
                    position: map(s.position),
                    omega: s.omega.map(|w| w * dt),
                    velocity: s.velocity.map(|v| v * dt / h),
                }
            })
        }
    }
}

/// The motion a body runs with: a fixed body moves on the solver's body path with zero speed
/// about its torque reference point.
fn run_motion(b: &BodyPlan) -> Motion {
    if b.fixed {
        Motion::Steady { center: b.center, axis: z_axis(), omega: 0.0, velocity: [0.0; 3], ramp: 0.0 }
    } else {
        b.motion.clone()
    }
}

// ------------------------------------------------------------------------------------------
// Backends.

/// Loads of one step, lattice units of level 0.
#[derive(Clone, Debug, Default)]
struct StepLoads {
    bodies: Vec<BodyLoad>,
    static_force: [f64; 3],
    static_torque: [f64; 3],
}

trait Backend {
    /// Runs `n` steps (with `inlet` set before each when given) and returns the loads of each.
    fn advance(&mut self, n: u64, inlet: &mut dyn FnMut(u64) -> Vec<(usize, Face)>) -> Result<Vec<StepLoads>, EngineError>;
    fn steps(&self) -> u64;
    /// Makes the field readable by `sample` (a GPU readback).
    fn refresh(&mut self) -> Result<(), EngineError>;
    /// `[rho, ux, uy, uz]` (lattice) at a point in case units.
    fn sample(&self, p: [f64; 3]) -> [f64; 4];
    fn solid_at(&self, p: [f64; 3]) -> bool;
    fn relative_change(&mut self) -> Result<f64, EngineError>;
    fn max_velocity(&self) -> f64;
    /// Mean lattice density on a domain face plane (level 0).
    fn face_density(&self, face: usize) -> f64;
    /// Heat given to the fluid by the heated bodies in the last step, W.
    fn heat_w(&self) -> Option<f64> {
        None
    }
    fn thermal_summary(&self) -> Option<Value> {
        None
    }
}

/// Static solid mask and wall distance closure for a uniform grid.
fn static_geometry(plan: &Plan) -> (Vec<bool>, Vec<Shape>, Vec<InsideOut>) {
    let dims = plan.cfg.dims;
    let (h, o) = (plan.h0, plan.origin);
    let normal: Vec<Shape> = plan.bodies.iter().filter(|b| b.static_solid && !b.inside_out).flat_map(|b| b.shapes.clone()).collect();
    let inv: Vec<InsideOut> = plan.bodies.iter().filter(|b| b.static_solid && b.inside_out).map(|b| InsideOut(b.shapes.clone())).collect();
    let mut mask = voxelize(&normal, dims, h, o);
    if !inv.is_empty() {
        for k in 0..dims[2] {
            for j in 0..dims[1] {
                for i in 0..dims[0] {
                    let p = [o[0] + (i as f64 + 0.5) * h, o[1] + (j as f64 + 0.5) * h, o[2] + (k as f64 + 0.5) * h];
                    if inv.iter().any(|g| g.contains(p)) {
                        mask[(k * dims[1] + j) * dims[0] + i] = true;
                    }
                }
            }
        }
    }
    (mask, normal, inv)
}

fn wall_distance_fn<'a>(normal: &'a [Shape], inv: &'a [InsideOut], h: f64, o: [f64; 3]) -> impl Fn([f64; 3], [f64; 3]) -> Option<f64> + 'a {
    move |p, d| {
        let pp = [o[0] + (p[0] + 0.5) * h, o[1] + (p[1] + 0.5) * h, o[2] + (p[2] + 0.5) * h];
        let dd = [d[0] * h, d[1] * h, d[2] * h];
        normal
            .iter()
            .filter_map(|s| s.ray_hit(pp, dd))
            .chain(inv.iter().filter_map(|g| g.exit_hit(pp, dd)))
            .filter(|t| *t <= 1.0 + 1e-9)
            .min_by(f64::total_cmp)
    }
}

fn cell_of(plan_origin: [f64; 3], h: f64, p: [f64; 3]) -> [f64; 3] {
    [0, 1, 2].map(|a| (p[a] - plan_origin[a]) / h - 0.5)
}

fn lattice_body(b: &BodyPlan, plan: &Plan) -> Body {
    let mut body = Body::shapes(b.shapes.clone(), lattice_motion(&run_motion(b), plan.h0, plan.origin, plan.units.dt)).on_grid(plan.h0, plan.origin).with_wall(b.wall);
    if let Some((lo, hi)) = b.bounds {
        body = body.with_bounds(lo, hi);
    }
    body
}

struct CpuUniform {
    s: Solver,
    origin: [f64; 3],
    h: f64,
    nbodies: usize,
    thermal: Option<(Thermal, Vec<bool>)>,
    heat_units: f64,
    /// Outlet and far-field faces (for the mean outlet temperature).
    outlets: Vec<usize>,
}

impl CpuUniform {
    fn new(plan: &Plan) -> Result<CpuUniform, EngineError> {
        let mut s = Solver::new(plan.cfg.clone())?;
        s.set_absorbing_layer(plan.sponge.cells, plan.sponge.strength, plan.sponge.filter_steps);
        let (mask, normal, inv) = static_geometry(plan);
        s.set_solid_mask(&mask)?;
        if !normal.is_empty() || !inv.is_empty() {
            s.set_wall_distance(wall_distance_fn(&normal, &inv, plan.h0, plan.origin));
        }
        if let Some(b) = plan.bodies.iter().find(|b| b.static_solid && b.loads && !b.inside_out) {
            s.torque_center = cell_of(plan.origin, plan.h0, b.center);
        }
        let u0 = plan.case.domain.initial_velocity.map(|v| plan.units.velocity_to_lattice(v));
        s.init(|_, _, _| (1.0, u0));
        let mut nbodies = 0;
        for b in plan.bodies.iter().filter(|b| !b.static_solid) {
            s.add_body(lattice_body(b, plan))?;
            nbodies += 1;
        }
        let thermal = match plan.thermal {
            None => None,
            Some(t_in) => {
                let tau_g = 4.0 * plan.units.viscosity_to_lattice(plan.fluid.alpha()) + 0.5;
                let fixed_face = |f: &FaceSpec| match f {
                    FaceSpec::Inlet { .. } => ThermalFace::Fixed { temperature: t_in },
                    FaceSpec::Outlet { .. } | FaceSpec::FarField => ThermalFace::Outflow,
                    FaceSpec::Periodic => ThermalFace::Periodic,
                    _ => ThermalFace::Adiabatic,
                };
                let f = &plan.faces;
                let mut th = Thermal::new(
                    ThermalConfig {
                        dims: plan.cfg.dims,
                        tau: tau_g,
                        faces: [fixed_face(&f[0]), fixed_face(&f[1]), fixed_face(&f[2]), fixed_face(&f[3]), fixed_face(&f[4]), fixed_face(&f[5])],
                    },
                    t_in,
                )?;
                // Per-cell temperature of the heated bodies; other solids adiabatic (NaN).
                let dims = plan.cfg.dims;
                let mut fixed = vec![f64::NAN; mask.len()];
                for b in plan.bodies.iter().filter(|b| b.temperature_c.is_some()) {
                    let m = if b.inside_out {
                        let g = InsideOut(b.shapes.clone());
                        let mut m = vec![false; mask.len()];
                        for k in 0..dims[2] {
                            for j in 0..dims[1] {
                                for i in 0..dims[0] {
                                    let p = [0, 1, 2].map(|a| plan.origin[a] + ([i, j, k][a] as f64 + 0.5) * plan.h0);
                                    m[(k * dims[1] + j) * dims[0] + i] = g.contains(p);
                                }
                            }
                        }
                        m
                    } else {
                        voxelize(&b.shapes, dims, plan.h0, plan.origin)
                    };
                    for (i, v) in m.iter().enumerate() {
                        if *v {
                            fixed[i] = b.temperature_c.unwrap_or(t_in);
                        }
                    }
                }
                th.set_solids(&mask, &fixed)?;
                Some((th, mask.clone()))
            }
        };
        let h = plan.h0 * plan.ls;
        let outlets = (0..6).filter(|&i| matches!(plan.faces[i], FaceSpec::Outlet { .. } | FaceSpec::FarField)).collect();
        Ok(CpuUniform {
            s,
            origin: plan.origin,
            h: plan.h0,
            nbodies,
            thermal,
            heat_units: plan.fluid.rho * plan.fluid.cp * h * h * h / plan.units.dt,
            outlets,
        })
    }
}

impl Backend for CpuUniform {
    fn advance(&mut self, n: u64, inlet: &mut dyn FnMut(u64) -> Vec<(usize, Face)>) -> Result<Vec<StepLoads>, EngineError> {
        let mut out = Vec::with_capacity(n as usize);
        for _ in 0..n {
            for (i, f) in inlet(self.s.steps()) {
                self.s.set_face(i, f)?;
            }
            self.s.step();
            if let Some((th, _)) = self.thermal.as_mut() {
                th.step(Some(self.s.macroscopic()));
            }
            out.push(StepLoads {
                bodies: (0..self.nbodies).map(|i| self.s.body_load(i)).collect(),
                static_force: self.s.force(),
                static_torque: self.s.torque(),
            });
        }
        Ok(out)
    }
    fn steps(&self) -> u64 {
        self.s.steps()
    }
    fn refresh(&mut self) -> Result<(), EngineError> {
        Ok(())
    }
    fn sample(&self, p: [f64; 3]) -> [f64; 4] {
        self.s.sample(cell_of(self.origin, self.h, p))
    }
    fn solid_at(&self, p: [f64; 3]) -> bool {
        let c = cell_of(self.origin, self.h, p);
        let d = self.s.dims();
        let k = [0, 1, 2].map(|a| (c[a].round().max(0.0) as usize).min(d[a] - 1));
        self.s.is_solid(k[0], k[1], k[2])
    }
    fn relative_change(&mut self) -> Result<f64, EngineError> {
        Ok(self.s.relative_change())
    }
    fn max_velocity(&self) -> f64 {
        self.s.max_velocity()
    }
    fn face_density(&self, face: usize) -> f64 {
        let a = face / 2;
        let idx = if face.is_multiple_of(2) { 0 } else { self.s.dims()[a] - 1 };
        self.s.plane_mean_density(a, idx)
    }
    fn heat_w(&self) -> Option<f64> {
        self.thermal.as_ref().map(|(th, _)| th.heat_from_solids() * self.heat_units)
    }
    fn thermal_summary(&self) -> Option<Value> {
        let (th, solid) = self.thermal.as_ref()?;
        let temps = th.temperature();
        let tmax = temps.iter().zip(solid).filter(|(_, s)| !**s).map(|(t, _)| *t).fold(f64::MIN, f64::max);
        let tmin = temps.iter().zip(solid).filter(|(_, s)| !**s).map(|(t, _)| *t).fold(f64::MAX, f64::min);
        let d = self.s.dims();
        let (mut sum, mut n) = (0.0, 0usize);
        for &f in &self.outlets {
            let a = f / 2;
            let idx = if f % 2 == 0 { 0 } else { d[a] - 1 };
            for z in 0..d[2] {
                for y in 0..d[1] {
                    for x in 0..d[0] {
                        let c = [x, y, z];
                        let i = (z * d[1] + y) * d[0] + x;
                        if c[a] == idx && !solid[i] {
                            sum += th.at(x, y, z);
                            n += 1;
                        }
                    }
                }
            }
        }
        let outlet = if n > 0 { Some(sum / n as f64) } else { None };
        Some(json!({"max_fluid_c": tmax, "min_fluid_c": tmin, "outlet_mean_c": outlet}))
    }
}

struct CpuRefined {
    hi: crate::multigrid::Hierarchy,
    nbodies: usize,
}

impl CpuRefined {
    fn new(plan: &Plan) -> Result<CpuRefined, EngineError> {
        let rp = plan.refinement.as_ref().ok_or_else(|| EngineError::new("bad_refinement", "no refinement plan"))?;
        let mut hi = crate::multigrid::Hierarchy::from_plan(rp, plan.cfg.clone(), plan.units.dt)?;
        hi.set_absorbing_layer(plan.sponge.cells, plan.sponge.strength, plan.sponge.filter_steps);
        let u0 = plan.case.domain.initial_velocity.map(|v| plan.units.velocity_to_lattice(v));
        hi.init(|_| (1.0, u0));
        if let Some(b) = plan.bodies.iter().find(|b| b.static_solid && b.loads) {
            hi.set_torque_center(b.center);
        }
        for b in plan.bodies.iter().filter(|b| b.static_solid) {
            for s in &b.shapes {
                hi.add_solid(s.clone(), bounds_of(s).map(|(a, c)| [a, c]), true)?;
            }
        }
        let mut nbodies = 0;
        for b in plan.bodies.iter().filter(|b| !b.static_solid) {
            let mut body = Body::shapes(b.shapes.clone(), run_motion(b)).with_wall(b.wall);
            if let Some((lo, hi)) = b.bounds {
                body = body.with_bounds(lo, hi);
            }
            hi.add_body(body, b.envelope)?;
            nbodies += 1;
        }
        Ok(CpuRefined { hi, nbodies })
    }
}

impl Backend for CpuRefined {
    fn advance(&mut self, n: u64, inlet: &mut dyn FnMut(u64) -> Vec<(usize, Face)>) -> Result<Vec<StepLoads>, EngineError> {
        let mut out = Vec::with_capacity(n as usize);
        for _ in 0..n {
            for (i, f) in inlet(self.hi.steps()) {
                // The inlet lives on every level that touches the face; lattice velocities are
                // the same on every level (acoustic scaling).
                for l in 0..self.hi.levels() {
                    let g = self.hi.geometry(l).clone();
                    if !g.interface[i] {
                        self.hi.level_mut(l).set_face(i, f)?;
                    }
                }
            }
            self.hi.step();
            out.push(StepLoads {
                bodies: (0..self.nbodies).map(|i| self.hi.body_load(i)).collect(),
                static_force: self.hi.force(),
                static_torque: self.hi.torque(),
            });
        }
        Ok(out)
    }
    fn steps(&self) -> u64 {
        self.hi.steps()
    }
    fn refresh(&mut self) -> Result<(), EngineError> {
        Ok(())
    }
    fn sample(&self, p: [f64; 3]) -> [f64; 4] {
        self.hi.sample(p).unwrap_or([1.0, 0.0, 0.0, 0.0])
    }
    fn solid_at(&self, p: [f64; 3]) -> bool {
        self.hi.locate(p).is_some_and(|(l, i)| self.hi.level(l).is_solid_cell(i))
    }
    fn relative_change(&mut self) -> Result<f64, EngineError> {
        Ok(self.hi.relative_change())
    }
    fn max_velocity(&self) -> f64 {
        (0..self.hi.levels()).map(|l| self.hi.level(l).max_velocity()).fold(0.0, f64::max)
    }
    fn face_density(&self, face: usize) -> f64 {
        let s = self.hi.level(0);
        let a = face / 2;
        let idx = if face.is_multiple_of(2) { 0 } else { s.dims()[a] - 1 };
        s.plane_mean_density(a, idx)
    }
}

#[cfg(feature = "gpu")]
struct Gpu {
    s: crate::gpu::GpuSolver,
    origin: [f64; 3],
    h: f64,
    nbodies: usize,
    mac: Vec<[f64; 4]>,
    dims: [usize; 3],
}

#[cfg(feature = "gpu")]
impl Gpu {
    fn new(plan: &Plan) -> Result<Gpu, EngineError> {
        use crate::gpu::{GpuSolver, MeshBody};
        let mut s = GpuSolver::new(plan.cfg.clone())?;
        s.set_absorbing_layer(plan.sponge.cells, plan.sponge.strength, plan.sponge.filter_steps);
        let (mask, normal, inv) = static_geometry(plan);
        s.set_solid_mask(&mask)?;
        if !normal.is_empty() || !inv.is_empty() {
            s.set_wall_distance(wall_distance_fn(&normal, &inv, plan.h0, plan.origin));
        }
        if let Some(b) = plan.bodies.iter().find(|b| b.static_solid && b.loads && !b.inside_out) {
            s.torque_center = cell_of(plan.origin, plan.h0, b.center);
        }
        let u0 = plan.case.domain.initial_velocity.map(|v| plan.units.velocity_to_lattice(v));
        s.init(|_, _, _| (1.0, u0));
        let mut nbodies = 0;
        for b in plan.bodies.iter().filter(|b| !b.static_solid) {
            let motion = lattice_motion(&run_motion(b), plan.h0, plan.origin, plan.units.dt);
            match b.shapes.as_slice() {
                [Shape::Mesh { mesh, transform }] => {
                    s.add_mesh_body(&MeshBody { mesh: mesh.clone(), transform: *transform, motion, h: plan.h0, origin: plan.origin })?;
                }
                _ => {
                    s.add_body(lattice_body(b, plan))?;
                }
            }
            nbodies += 1;
        }
        let dims = plan.cfg.dims;
        Ok(Gpu { s, origin: plan.origin, h: plan.h0, nbodies, mac: vec![], dims })
    }

    fn idx(&self, k: [usize; 3]) -> usize {
        (k[2] * self.dims[1] + k[1]) * self.dims[0] + k[0]
    }
}

#[cfg(feature = "gpu")]
impl Backend for Gpu {
    fn advance(&mut self, n: u64, inlet: &mut dyn FnMut(u64) -> Vec<(usize, Face)>) -> Result<Vec<StepLoads>, EngineError> {
        let mut out = Vec::with_capacity(n as usize);
        let mut left = n;
        while left > 0 {
            // During an inlet ramp, one step at a time; otherwise one batch.
            let set = inlet(self.s.steps());
            let k = if set.is_empty() { left } else { 1 };
            for (i, f) in set {
                self.s.set_face(i, f)?;
            }
            let loads = self.s.run_with_loads(k)?;
            let (sf, st) = (self.s.force()?, self.s.torque()?);
            for l in loads {
                let mut b = l;
                b.truncate(self.nbodies);
                out.push(StepLoads { bodies: b, static_force: sf, static_torque: st });
            }
            left -= k;
        }
        Ok(out)
    }
    fn steps(&self) -> u64 {
        self.s.steps()
    }
    fn refresh(&mut self) -> Result<(), EngineError> {
        self.mac = self.s.macroscopic()?;
        Ok(())
    }
    fn sample(&self, p: [f64; 3]) -> [f64; 4] {
        if self.mac.is_empty() {
            return [1.0, 0.0, 0.0, 0.0];
        }
        let c = cell_of(self.origin, self.h, p);
        let d = self.dims;
        let mut i0 = [0usize; 3];
        let mut t = [0.0; 3];
        for a in 0..3 {
            let v = c[a].clamp(0.0, (d[a] - 1) as f64);
            let fl = v.floor().min((d[a].max(2) - 2) as f64).max(0.0);
            i0[a] = fl as usize;
            t[a] = if d[a] == 1 { 0.0 } else { v - fl };
        }
        let mut out = [0.0; 4];
        for corner in 0..8 {
            let mut w = 1.0;
            let mut k = [0usize; 3];
            for a in 0..3 {
                let hi = corner >> a & 1 == 1;
                k[a] = if hi { (i0[a] + 1).min(d[a] - 1) } else { i0[a] };
                w *= if hi { t[a] } else { 1.0 - t[a] };
            }
            if w == 0.0 {
                continue;
            }
            let m = self.mac[self.idx(k)];
            for q in 0..4 {
                out[q] += w * m[q];
            }
        }
        out
    }
    fn solid_at(&self, p: [f64; 3]) -> bool {
        let c = cell_of(self.origin, self.h, p);
        let k = [0, 1, 2].map(|a| (c[a].round().max(0.0) as usize).min(self.dims[a] - 1));
        self.s.is_solid(k[0], k[1], k[2])
    }
    fn relative_change(&mut self) -> Result<f64, EngineError> {
        self.s.relative_change()
    }
    fn max_velocity(&self) -> f64 {
        self.mac.iter().map(|m| (m[1] * m[1] + m[2] * m[2] + m[3] * m[3]).sqrt()).fold(0.0, f64::max)
    }
    fn face_density(&self, face: usize) -> f64 {
        if self.mac.is_empty() {
            return 1.0;
        }
        let a = face / 2;
        let idx = if face.is_multiple_of(2) { 0 } else { self.dims[a] - 1 };
        let (mut s, mut n) = (0.0, 0usize);
        for z in 0..self.dims[2] {
            for y in 0..self.dims[1] {
                for x in 0..self.dims[0] {
                    if [x, y, z][a] == idx && !self.s.is_solid(x, y, z) {
                        s += self.mac[self.idx([x, y, z])][0];
                        n += 1;
                    }
                }
            }
        }
        if n == 0 { 1.0 } else { s / n as f64 }
    }
}

/// The GPU hierarchy (`gpu::GpuHierarchy`): one `GpuSolver` per level. Fields are read
/// back per level on `refresh`; `sample` takes the nearest owned cell of the finest level
/// holding the point (the CPU hierarchy interpolates).
#[cfg(feature = "gpu")]
struct GpuRefined {
    hi: crate::gpu::GpuHierarchy,
    nbodies: usize,
    mac: Vec<Vec<[f64; 4]>>,
    dims0: [usize; 3],
}

#[cfg(feature = "gpu")]
impl GpuRefined {
    fn new(plan: &Plan) -> Result<GpuRefined, EngineError> {
        let rp = plan.refinement.as_ref().ok_or_else(|| EngineError::new("bad_refinement", "no refinement plan"))?;
        let ctx = crate::gpu::GpuContext::new()?;
        let mut hi = crate::gpu::GpuHierarchy::from_plan(&ctx, rp, plan.cfg.clone(), plan.units.dt)?;
        hi.set_absorbing_layer(plan.sponge.cells, plan.sponge.strength, plan.sponge.filter_steps);
        let u0 = plan.case.domain.initial_velocity.map(|v| plan.units.velocity_to_lattice(v));
        hi.init(|_| (1.0, u0));
        if let Some(b) = plan.bodies.iter().find(|b| b.static_solid && b.loads) {
            hi.set_torque_center(b.center);
        }
        for b in plan.bodies.iter().filter(|b| b.static_solid) {
            for s in &b.shapes {
                hi.add_solid(s.clone(), bounds_of(s).map(|(a, c)| [a, c]), true)?;
            }
        }
        let mut nbodies = 0;
        for b in plan.bodies.iter().filter(|b| !b.static_solid) {
            match b.shapes.as_slice() {
                [Shape::Mesh { mesh, transform }] => {
                    hi.add_mesh_body(mesh.clone(), *transform, run_motion(b), b.envelope)?;
                }
                _ => {
                    let mut body = Body::shapes(b.shapes.clone(), run_motion(b));
                    if let Some((lo, h)) = b.bounds {
                        body = body.with_bounds(lo, h);
                    }
                    hi.add_body(body, b.envelope)?;
                }
            }
            nbodies += 1;
        }
        Ok(GpuRefined { hi, nbodies, mac: vec![], dims0: plan.cfg.dims })
    }
}

#[cfg(feature = "gpu")]
impl Backend for GpuRefined {
    fn advance(&mut self, n: u64, inlet: &mut dyn FnMut(u64) -> Vec<(usize, Face)>) -> Result<Vec<StepLoads>, EngineError> {
        let mut out = Vec::with_capacity(n as usize);
        let mut left = n;
        while left > 0 {
            let set = inlet(self.hi.steps());
            let k = if set.is_empty() { left } else { 1 };
            for (i, f) in set {
                for l in 0..self.hi.levels() {
                    if !self.hi.geometry(l).interface[i] {
                        self.hi.level_mut(l).set_face(i, f)?;
                    }
                }
            }
            let loads = self.hi.run_with_loads(k)?;
            let (sf, st) = (self.hi.force()?, self.hi.torque()?);
            for mut b in loads {
                b.truncate(self.nbodies);
                out.push(StepLoads { bodies: b, static_force: sf, static_torque: st });
            }
            left -= k;
        }
        Ok(out)
    }
    fn steps(&self) -> u64 {
        self.hi.steps()
    }
    fn refresh(&mut self) -> Result<(), EngineError> {
        self.mac = (0..self.hi.levels()).map(|l| self.hi.macroscopic(l)).collect::<Result<_, _>>()?;
        Ok(())
    }
    fn sample(&self, p: [f64; 3]) -> [f64; 4] {
        match self.hi.locate(p) {
            Some((l, i)) if l < self.mac.len() => self.mac[l][i],
            _ => [1.0, 0.0, 0.0, 0.0],
        }
    }
    fn solid_at(&self, p: [f64; 3]) -> bool {
        self.hi.locate(p).is_some_and(|(l, i)| {
            let c = self.hi.cell_coords(l, i);
            self.hi.level(l).is_solid(c[0], c[1], c[2])
        })
    }
    fn relative_change(&mut self) -> Result<f64, EngineError> {
        self.hi.relative_change()
    }
    fn max_velocity(&self) -> f64 {
        self.mac.iter().flatten().map(|m| (m[1] * m[1] + m[2] * m[2] + m[3] * m[3]).sqrt()).fold(0.0, f64::max)
    }
    fn face_density(&self, face: usize) -> f64 {
        let Some(mac) = self.mac.first() else { return 1.0 };
        let d = self.dims0;
        let a = face / 2;
        let idx = if face.is_multiple_of(2) { 0 } else { d[a] - 1 };
        let s0 = self.hi.level(0);
        let (mut s, mut n) = (0.0, 0usize);
        for z in 0..d[2] {
            for y in 0..d[1] {
                for x in 0..d[0] {
                    if [x, y, z][a] == idx && !s0.is_solid(x, y, z) {
                        s += mac[(z * d[1] + y) * d[0] + x][0];
                        n += 1;
                    }
                }
            }
        }
        if n == 0 { 1.0 } else { s / n as f64 }
    }
}

fn make_backend(plan: &Plan) -> Result<Box<dyn Backend>, EngineError> {
    match plan.backend {
        BackendChoice::Cpu => Ok(Box::new(CpuUniform::new(plan)?)),
        BackendChoice::CpuRefined => Ok(Box::new(CpuRefined::new(plan)?)),
        #[cfg(feature = "gpu")]
        BackendChoice::Gpu => Ok(Box::new(Gpu::new(plan)?)),
        #[cfg(feature = "gpu")]
        BackendChoice::GpuRefined => Ok(Box::new(GpuRefined::new(plan)?)),
        #[cfg(not(feature = "gpu"))]
        BackendChoice::Gpu | BackendChoice::GpuRefined => Err(EngineError::new("gpu_unavailable", "no GPU backend in this build")),
    }
}

// ------------------------------------------------------------------------------------------
// Results.

/// Loads on one body at one instant, SI.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct LoadSample {
    pub force_n: [f64; 3],
    pub torque_nm: [f64; 3],
    /// Torque of the fluid about the body's own axis (negative when it resists the rotation).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub axis_torque_nm: Option<f64>,
    /// Force along the thrust direction.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thrust_n: Option<f64>,
    /// Shaft power the motion delivers to the fluid, `-axis torque * omega`, W.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub power_w: Option<f64>,
}

/// One progress report.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Progress {
    pub step: u64,
    pub steps: u64,
    pub time_s: f64,
    pub fraction: f64,
    /// Relative velocity change since the previous report.
    pub residual: f64,
    pub wall_s: f64,
    pub eta_s: f64,
    /// Current loads per reported body.
    pub loads: Vec<(String, LoadSample)>,
    pub phase: &'static str,
    /// Live field snapshot taken with this report (`run.live`); not kept in the history,
    /// `poll` returns the latest one.
    #[serde(skip)]
    pub live: Option<Arc<Value>>,
}

/// Mean and standard deviation over the averaging window, and the standard error of the
/// mean over its blocks (blade passages for a rotor) when there are at least two.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct Stat {
    pub mean: f64,
    pub std: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sem: Option<f64>,
}

#[derive(Clone, Debug, Default)]
struct Acc {
    n: f64,
    sum: Vec<f64>,
    sq: Vec<f64>,
}

impl Acc {
    fn add(&mut self, v: &[f64]) {
        if self.sum.len() != v.len() {
            self.sum = vec![0.0; v.len()];
            self.sq = vec![0.0; v.len()];
        }
        for (i, x) in v.iter().enumerate() {
            self.sum[i] += x;
            self.sq[i] += x * x;
        }
        self.n += 1.0;
    }
    fn stat(&self, i: usize) -> Stat {
        if self.n == 0.0 || i >= self.sum.len() {
            return Stat::default();
        }
        let m = self.sum[i] / self.n;
        Stat { mean: m, std: (self.sq[i] / self.n - m * m).max(0.0).sqrt(), sem: None }
    }
}

/// Block means of a load vector: blocks of `len` steps counted from step `origin`.
#[derive(Clone, Debug, Default)]
struct Blocks {
    len: u64,
    origin: u64,
    cur: Acc,
    means: Vec<Vec<f64>>,
    /// Block centre times, s.
    t: Vec<f64>,
}

impl Blocks {
    fn new(len: u64, origin: u64) -> Blocks {
        Blocks { len: len.max(1), origin, ..Default::default() }
    }
    fn add(&mut self, step: u64, v: &[f64], dt: f64) {
        if step <= self.origin {
            return;
        }
        self.cur.add(v);
        if (step - self.origin).is_multiple_of(self.len) {
            let n = self.cur.n.max(1.0);
            self.means.push(self.cur.sum.iter().map(|x| x / n).collect());
            self.t.push((step as f64 - 0.5 * self.len as f64) * dt);
            self.cur = Acc::default();
        }
    }
    /// Standard error of the mean of component `i` over the complete blocks.
    fn sem(&self, i: usize) -> Option<f64> {
        let nb = self.means.len();
        if nb < 2 {
            return None;
        }
        let m = self.means.iter().map(|b| b[i]).sum::<f64>() / nb as f64;
        let var = self.means.iter().map(|b| (b[i] - m).powi(2)).sum::<f64>() / (nb - 1) as f64;
        Some((var / nb as f64).sqrt())
    }
    fn column(&self, i: usize) -> Vec<f64> {
        self.means.iter().map(|b| b[i]).collect()
    }
    /// Means of component `i` over the first and second halves of the complete blocks, and
    /// the standard error of their difference (from the block scatter in each half). `None`
    /// under 4 blocks.
    fn halves(&self, i: usize) -> Option<(f64, f64, f64)> {
        let nb = self.means.len();
        if nb < 4 {
            return None;
        }
        let h = nb / 2;
        let part = |b: &[Vec<f64>]| {
            let n = b.len() as f64;
            let m = b.iter().map(|x| x[i]).sum::<f64>() / n;
            let var = b.iter().map(|x| (x[i] - m).powi(2)).sum::<f64>() / (n - 1.0);
            (m, var / n)
        };
        let ((m1, v1), (m2, v2)) = (part(&self.means[..h]), part(&self.means[nb - h..]));
        Some((m1, m2, (v1 + v2).sqrt()))
    }
}

/// A mean whose two halves of the averaging window differ by more than this many standard
/// errors of the difference, and by more than [`DRIFT_FLOOR`] of the mean, is flagged
/// `not_stationary`: the flow was still settling (a hover wake takes several revolutions).
pub const DRIFT_SIGMAS: f64 = 3.0;
/// Relative drift under which a mean is never flagged.
pub const DRIFT_FLOOR: f64 = 0.02;

/// Everything a run returns.
#[derive(Clone, Debug, Serialize)]
pub struct CaseResult {
    pub name: Option<String>,
    /// Template the case came from (`case.template`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub template: Option<String>,
    /// The case as run (`Case::to_json`), so a stored result can be drawn alone.
    pub case: Value,
    /// Meshes the case loads from a file, inline (vertices f32 and triangles u32,
    /// little-endian base64, mesh frame, case units): a result opened where the file is not.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub meshes: Vec<Value>,
    pub summary: Value,
    pub steps: u64,
    pub time_s: f64,
    pub converged: Option<bool>,
    pub cancelled: bool,
    pub residual: f64,
    /// `t` (s) and per body the recorded loads.
    pub series: Value,
    /// Per body: means and spreads over the averaging window, coefficients.
    pub bodies: Vec<Value>,
    pub averaging: Value,
    /// Mean gauge pressure on inlet, outlet and far-field faces, and the drop across them.
    pub faces: Value,
    pub probes: Vec<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub acoustics: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thermal: Option<Value>,
    pub warnings: Vec<Issue>,
    pub provenance: Value,
}

// ------------------------------------------------------------------------------------------
// Base64 (standard alphabet, padded) for f32 arrays, little-endian.

const AXES: [&str; 3] = ["x", "y", "z"];
const FACE_NAMES: [&str; 6] = ["x_min", "x_max", "y_min", "y_max", "z_min", "z_max"];

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Encodes bytes as standard base64.
pub fn base64(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for c in bytes.chunks(3) {
        let b = [c[0], *c.get(1).unwrap_or(&0), *c.get(2).unwrap_or(&0)];
        let n = (b[0] as u32) << 16 | (b[1] as u32) << 8 | b[2] as u32;
        s.push(B64[(n >> 18) as usize & 63] as char);
        s.push(B64[(n >> 12) as usize & 63] as char);
        s.push(if c.len() > 1 { B64[(n >> 6) as usize & 63] as char } else { '=' });
        s.push(if c.len() > 2 { B64[n as usize & 63] as char } else { '=' });
    }
    s
}

/// Decodes standard base64 (padding optional); `None` on a bad character.
pub fn base64_decode(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() / 4 * 3);
    let mut acc = 0u32;
    let mut bits = 0;
    for ch in s.bytes() {
        if ch == b'=' {
            break;
        }
        let v = B64.iter().position(|c| *c == ch)? as u32;
        acc = acc << 6 | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

/// f32 little-endian base64 of an array.
pub fn f32_base64(v: impl IntoIterator<Item = f64>) -> String {
    let mut b = vec![];
    for x in v {
        b.extend_from_slice(&(x as f32).to_le_bytes());
    }
    base64(&b)
}

/// u32 little-endian base64 of an array.
pub fn u32_base64(v: impl IntoIterator<Item = u32>) -> String {
    let mut b = vec![];
    for x in v {
        b.extend_from_slice(&x.to_le_bytes());
    }
    base64(&b)
}

/// Decodes [`f32_base64`].
pub fn f32_from_base64(s: &str) -> Option<Vec<f32>> {
    let b = base64_decode(s)?;
    Some(b.as_chunks::<4>().0.iter().map(|c| f32::from_le_bytes(*c)).collect())
}

// ------------------------------------------------------------------------------------------
// Run.

/// Cancellation flag and progress callback of a run.
pub struct RunControl<'a> {
    pub cancel: Option<&'a AtomicBool>,
    pub progress: Option<&'a mut dyn FnMut(&Progress)>,
}

impl RunControl<'_> {
    pub fn none() -> RunControl<'static> {
        RunControl { cancel: None, progress: None }
    }
}

struct ProbeState {
    spec: ProbeSpec,
    every: u64,
    t: Vec<f64>,
    /// Per time: per point, the requested values.
    data: Vec<Vec<f64>>,
    points: Vec<[f64; 3]>,
    slices: Vec<Value>,
}

/// Sampled flow at a point, SI: velocity m/s, gauge pressure Pa, density kg/m3.
fn sample_si(b: &dyn Backend, plan: &Plan, p: [f64; 3]) -> ([f64; 3], f64, f64) {
    let m = b.sample(p);
    let u = [m[1], m[2], m[3]].map(|v| plan.units.velocity_to_physical(v));
    let pr = plan.units.pressure_to_physical(m[0]);
    (u, pr, plan.fluid.rho * m[0])
}

fn vorticity(b: &dyn Backend, plan: &Plan, p: [f64; 3], h: f64) -> f64 {
    let mut g = [[0.0; 3]; 3];
    for a in 0..3 {
        if plan.cfg.dims[a] == 1 {
            continue;
        }
        let mut q = p;
        q[a] += h;
        let up = sample_si(b, plan, q).0;
        q[a] -= 2.0 * h;
        let dn = sample_si(b, plan, q).0;
        for c in 0..3 {
            g[c][a] = (up[c] - dn[c]) / (2.0 * h * plan.ls);
        }
    }
    let w = [g[2][1] - g[1][2], g[0][2] - g[2][0], g[1][0] - g[0][1]];
    norm(w)
}

fn probe_values(b: &dyn Backend, plan: &Plan, p: [f64; 3], q: &[Quantity], out: &mut Vec<f64>) {
    let (u, pr, _) = sample_si(b, plan, p);
    for qq in q {
        match qq {
            Quantity::Velocity => out.extend_from_slice(&u),
            Quantity::Pressure => out.push(pr),
            Quantity::Vorticity => out.push(vorticity(b, plan, p, plan.finest)),
        }
    }
}

/// Slice points, point counts, in-plane axes, first point and spacing.
type PlaneGrid = (Vec<[f64; 3]>, [usize; 2], [usize; 2], [f64; 3], f64);

fn plane_grid(plan: &Plan, axis: Axis, at: f64, min: Option<[f64; 2]>, max: Option<[f64; 2]>, spacing: Option<f64>) -> PlaneGrid {
    let a = axis.index();
    let (u, v) = ((a + 1) % 3, (a + 2) % 3);
    let (u, v) = (u.min(v), u.max(v));
    let lo = min.unwrap_or([plan.origin[u], plan.origin[v]]);
    let hi = max.unwrap_or([plan.origin[u] + plan.size[u], plan.origin[v] + plan.size[v]]);
    let mut sp = spacing.unwrap_or(plan.finest);
    let ext = (hi[0] - lo[0]).max(hi[1] - lo[1]);
    if ext / sp > 512.0 {
        sp = ext / 512.0;
    }
    let nu = (((hi[0] - lo[0]) / sp).floor() as usize).max(1);
    let nv = (((hi[1] - lo[1]) / sp).floor() as usize).max(1);
    let mut origin = [0.0; 3];
    origin[a] = at;
    origin[u] = lo[0] + 0.5 * sp;
    origin[v] = lo[1] + 0.5 * sp;
    let mut pts = Vec::with_capacity(nu * nv);
    for j in 0..nv {
        for i in 0..nu {
            let mut p = origin;
            p[u] += i as f64 * sp;
            p[v] += j as f64 * sp;
            pts.push(p);
        }
    }
    (pts, [nu, nv], [u, v], origin, sp)
}

fn take_slice(b: &dyn Backend, plan: &Plan, spec: &ProbeSpec, t: f64, only: Option<&[Quantity]>) -> Value {
    let ProbeSpec::Plane { axis, at, min, max, spacing, quantities, .. } = spec else { return Value::Null };
    let quantities = only.unwrap_or(quantities);
    let (pts, n, axes, origin, sp) = plane_grid(plan, *axis, *at, *min, *max, *spacing);
    let mut out = json!({
        "t_s": t, "axis": axis, "at": at, "origin": origin, "spacing": sp, "dims": n,
        "axes": [AXES[axes[0]], AXES[axes[1]]], "layout": "first axis fastest, f32 little-endian base64, NaN in solids",
    });
    let solid: Vec<bool> = pts.iter().map(|p| b.solid_at(*p)).collect();
    for q in quantities {
        match q {
            Quantity::Velocity => {
                let mut v = Vec::with_capacity(pts.len() * 3);
                for (p, s) in pts.iter().zip(&solid) {
                    if *s {
                        v.extend_from_slice(&[f64::NAN; 3]);
                    } else {
                        v.extend_from_slice(&sample_si(b, plan, *p).0);
                    }
                }
                out["velocity"] = json!(f32_base64(v));
            }
            Quantity::Pressure => {
                out["pressure"] = json!(f32_base64(pts.iter().zip(&solid).map(|(p, s)| if *s { f64::NAN } else { sample_si(b, plan, *p).1 })));
            }
            Quantity::Vorticity => {
                out["vorticity"] = json!(f32_base64(pts.iter().zip(&solid).map(|(p, s)| if *s { f64::NAN } else { vorticity(b, plan, *p, plan.finest) })));
            }
        }
    }
    out
}

/// The live field: slices of the plane probes (live quantities) and the current values of
/// the point and line probes.
fn live_snapshot(b: &dyn Backend, plan: &Plan, l: &LivePlan, probes: &[ProbeState], seq: u64, step: u64, t: f64) -> Value {
    let (mut slices, mut points) = (vec![], vec![]);
    for &i in &l.probes {
        let Some(ps) = probes.get(i) else { continue };
        match &ps.spec {
            ProbeSpec::Plane { name, .. } => {
                let mut s = take_slice(b, plan, &ps.spec, t, Some(&l.quantities));
                s["probe"] = json!(name);
                slices.push(s);
            }
            ProbeSpec::Point { name, quantities, .. } | ProbeSpec::Line { name, quantities, .. } => {
                let mut row = vec![];
                for pt in &ps.points {
                    probe_values(b, plan, *pt, quantities, &mut row);
                }
                let width: usize = quantities.iter().map(|q| if *q == Quantity::Velocity { 3 } else { 1 }).sum();
                points.push(json!({"probe": name, "type": if matches!(ps.spec, ProbeSpec::Point { .. }) { "point" } else { "line" },
                    "points": ps.points, "quantities": quantities, "values_per_point": width, "data": f32_base64(row)}));
            }
        }
    }
    json!({"seq": seq, "step": step, "t_s": t, "slices": slices, "points": points})
}

struct AcRec {
    surfaces: Vec<ac::Surface>,
    t0: Option<f64>,
}

/// Loads of a body in SI from lattice loads, at time `t`.
fn physical_load(plan: &Plan, b: &BodyPlan, f: [f64; 3], t: [f64; 3], time: f64) -> LoadSample {
    let force = f.map(|v| plan.units.force_to_physical(v));
    let torque = t.map(|v| plan.units.torque_to_physical(v));
    let axis_torque = b.axis.map(|a| dot(torque, a));
    let omega_now = if b.fixed { 0.0 } else { b.axis.map_or(0.0, |a| dot(b.motion.state(time).omega, a)) };
    LoadSample {
        force_n: force,
        torque_nm: torque,
        axis_torque_nm: axis_torque,
        thrust_n: b.thrust_dir.map(|d| dot(force, d)),
        power_w: axis_torque.filter(|_| b.omega != 0.0).map(|q| -q * omega_now),
    }
}

/// Runs a case to the end (or the cancel flag), calling `progress` every `run.progress_every`
/// steps. A cancelled run returns its results so far with `cancelled` true.
pub fn run_case(case: &Case, ctl: RunControl<'_>) -> Result<CaseResult, EngineError> {
    let plan = resolve(case).map_err(|(e, _)| first_error(e))?;
    run_plan(&plan, ctl)
}

fn run_plan(plan: &Plan, mut ctl: RunControl<'_>) -> Result<CaseResult, EngineError> {
    let start = Instant::now();
    let mut warnings = plan.warnings.clone();
    let (mut backend, used) = match make_backend(plan) {
        Ok(b) => (b, plan.backend),
        Err(e) if plan.backend == BackendChoice::Gpu && matches!(e.code, "no_gpu" | "gpu_failed" | "gpu_unavailable") => {
            warnings.push(Issue::new("gpu_unavailable", format!("{}: running on the CPU", e.message)).at("run.backend"));
            (Box::new(CpuUniform::new(plan)?) as Box<dyn Backend>, BackendChoice::Cpu)
        }
        Err(e) if plan.backend == BackendChoice::GpuRefined && matches!(e.code, "no_gpu" | "gpu_failed" | "gpu_unavailable") => {
            warnings.push(Issue::new("gpu_unavailable", format!("{}: running on the CPU", e.message)).at("run.backend"));
            (Box::new(CpuRefined::new(plan)?) as Box<dyn Backend>, BackendChoice::CpuRefined)
        }
        Err(e) => return Err(e),
    };
    let dt = plan.units.dt;
    let total = plan.steps;

    // Which entries report loads: moving bodies in order, then the static group.
    let moving: Vec<usize> = (0..plan.bodies.len()).filter(|&i| !plan.bodies[i].static_solid).collect();
    let static_loaded: Vec<usize> = (0..plan.bodies.len()).filter(|&i| plan.bodies[i].static_solid && plan.bodies[i].loads && !plan.bodies[i].inside_out).collect();
    let mut reported: Vec<usize> = moving.iter().copied().filter(|&i| plan.bodies[i].loads).collect();
    if static_loaded.len() == 1 {
        reported.push(static_loaded[0]);
    } else if static_loaded.len() > 1 {
        warnings.push(Issue::new("combined_static_loads", "several fixed bodies share the static solid path under thermal: their loads are reported together on the first"));
        reported.push(static_loaded[0]);
    }
    reported.sort();
    let load_of = |sl: &StepLoads, bi: usize| -> ([f64; 3], [f64; 3]) {
        match moving.iter().position(|&m| m == bi) {
            Some(k) => {
                let l = sl.bodies.get(k).copied().unwrap_or_default();
                (l.force, l.torque)
            }
            None => (sl.static_force, sl.static_torque),
        }
    };

    // Inlet ramp.
    let ramp = plan.ramp;
    let inlet_faces: Vec<(usize, Face)> = plan.cfg.faces.iter().enumerate().filter(|(_, f)| matches!(f, Face::Velocity { .. })).map(|(i, f)| (i, *f)).collect();
    let mut inlet = |step: u64| -> Vec<(usize, Face)> {
        if ramp == 0 || step > ramp {
            return vec![];
        }
        let a = (0.5 * std::f64::consts::PI * step as f64 / ramp as f64).sin().powi(2);
        inlet_faces
            .iter()
            .filter_map(|&(i, f)| match f {
                Face::Velocity { velocity, profile } => Some((i, Face::Velocity { velocity: velocity.map(|v| v * a), profile })),
                _ => None,
            })
            .collect()
    };

    // Probes.
    let mut probes: Vec<ProbeState> = plan
        .case
        .probes
        .iter()
        .map(|p| {
            let (every, points) = match p {
                ProbeSpec::Point { every, position, .. } => (every.unwrap_or(plan.record_every), vec![*position]),
                ProbeSpec::Line { every, from, to, points, .. } => (
                    every.unwrap_or(plan.record_every),
                    (0..*points).map(|k| {
                        let s = k as f64 / (*points - 1).max(1) as f64;
                        [0, 1, 2].map(|a| from[a] + s * (to[a] - from[a]))
                    }).collect(),
                ),
                ProbeSpec::Plane { every, .. } => (every.unwrap_or(0), vec![]),
            };
            ProbeState { spec: p.clone(), every, t: vec![], data: vec![], points, slices: vec![] }
        })
        .collect();

    // Acoustics.
    let mut ac_rec = plan.acoustics.as_ref().map(|a| AcRec {
        surfaces: a
            .surfaces
            .iter()
            .map(|(_, panels, body)| {
                let kind = if body.is_some() { ac::Kind::Solid } else { ac::Kind::Permeable };
                let motion = if body.is_some() { ac::Motion::Poses(vec![]) } else { ac::Motion::Fixed };
                ac::Surface::new(panels.clone(), motion, kind, 0.0, a.every as f64 * dt)
            })
            .collect(),
        t0: None,
    });

    // Accumulators.
    let nrep = reported.len();
    let mut series_t: Vec<f64> = vec![];
    let mut series: Vec<Vec<LoadSample>> = vec![vec![]; nrep];
    let mut win: Vec<Acc> = vec![Acc::default(); nrep];
    let mut recent: Vec<Acc> = vec![Acc::default(); nrep];
    let mut heat = Acc::default();
    let mut last: Vec<LoadSample> = vec![LoadSample::default(); nrep];
    // Blocks for the standard error of the means (blade passages of a rotor, else 16 batches
    // of the window) and for the low-pass series (blade passages from the start).
    let block_kind = |bi: usize| -> Option<(u64, &'static str)> {
        let b = &plan.bodies[bi];
        (b.omega != 0.0).then(|| {
            let blades = b.rotor.and_then(|r| r.blades);
            let period = 2.0 * std::f64::consts::PI / (b.omega.abs() * blades.unwrap_or(1) as f64);
            (((period / dt).round() as u64).max(1), if blades.is_some() { "blade_passage" } else { "revolution" })
        })
    };
    let batch = (total.saturating_sub(plan.avg_start) / 16).max(1);
    let mut wblk: Vec<Blocks> = reported.iter().map(|&bi| Blocks::new(block_kind(bi).map_or(batch, |k| k.0), plan.avg_start)).collect();
    let mut sblk: Vec<Option<Blocks>> = reported
        .iter()
        .map(|&bi| block_kind(bi).filter(|_| plan.series_filter == SeriesFilter::Passage).map(|k| Blocks::new(k.0, 0)))
        .collect();
    let mut live_seq = 0u64;
    let mut live_last = Instant::now();
    let mut residual = f64::NAN;
    let mut converged: Option<bool> = plan.convergence.map(|_| false);
    let mut cancelled = false;
    let check_every = plan.convergence.map_or(u64::MAX, |c| c.1);
    let flat = |l: &LoadSample| -> Vec<f64> {
        let mut v = vec![];
        v.extend_from_slice(&l.force_n);
        v.extend_from_slice(&l.torque_nm);
        v.push(l.axis_torque_nm.unwrap_or(0.0));
        v.push(l.thrust_n.unwrap_or(0.0));
        v.push(l.power_w.unwrap_or(0.0));
        v
    };
    backend.relative_change()?;

    while backend.steps() < total {
        let now = backend.steps();
        // Next event.
        let mut next = total;
        let up = |e: u64| if e == 0 || e == u64::MAX { u64::MAX } else { (now / e + 1) * e };
        next = next.min(up(plan.progress_every));
        next = next.min(up(plan.record_every));
        if check_every != u64::MAX {
            next = next.min(up(check_every));
        }
        for p in &probes {
            if p.every > 0 {
                next = next.min(up(p.every));
            }
        }
        if let Some(a) = plan.acoustics.as_ref().filter(|a| a.skip.is_none()) {
            if now < a.start {
                next = next.min(a.start);
            } else {
                next = next.min(up(a.every));
            }
        }
        if now < plan.avg_start {
            next = next.min(plan.avg_start);
        }
        if let Some(e) = plan.live.as_ref().and_then(|l| l.every_steps) {
            next = next.min(up(e));
        }
        let n = next.saturating_sub(now).max(1);
        let loads = backend.advance(n, &mut inlet)?;
        for (k, sl) in loads.iter().enumerate() {
            let step = now + k as u64 + 1;
            let time = step as f64 * dt;
            for (r, &bi) in reported.iter().enumerate() {
                let (f, t) = load_of(sl, bi);
                let l = physical_load(plan, &plan.bodies[bi], f, t, time);
                let v = flat(&l);
                if step > plan.avg_start {
                    win[r].add(&v);
                }
                wblk[r].add(step, &v, dt);
                if let Some(b) = sblk[r].as_mut() {
                    b.add(step, &v, dt);
                }
                recent[r].add(&v);
                last[r] = l;
            }
        }
        let step = backend.steps();
        let time = step as f64 * dt;
        if let Some(w) = backend.heat_w()
            && step > plan.avg_start
        {
            heat.add(&[w]);
        }
        let needs_field = step.is_multiple_of(plan.record_every)
            || probes.iter().any(|p| p.every > 0 && step.is_multiple_of(p.every))
            || plan.acoustics.as_ref().is_some_and(|a| a.skip.is_none() && step >= a.start && step.is_multiple_of(a.every));
        if needs_field {
            backend.refresh()?;
        }
        if step.is_multiple_of(plan.record_every) || step == total {
            series_t.push(time);
            for r in 0..nrep {
                series[r].push(last[r].clone());
            }
        }
        for p in probes.iter_mut() {
            if p.every == 0 || !step.is_multiple_of(p.every) {
                continue;
            }
            match &p.spec {
                ProbeSpec::Plane { .. } => {
                    let s = take_slice(backend.as_ref(), plan, &p.spec, time, None);
                    p.slices.push(s);
                }
                ProbeSpec::Point { quantities, .. } | ProbeSpec::Line { quantities, .. } => {
                    let mut row = vec![];
                    for pt in &p.points {
                        probe_values(backend.as_ref(), plan, *pt, quantities, &mut row);
                    }
                    p.t.push(time);
                    p.data.push(row);
                }
            }
        }
        if let (Some(a), Some(rec)) = (&plan.acoustics, ac_rec.as_mut())
            && a.skip.is_none()
            && step >= a.start
            && step.is_multiple_of(a.every)
        {
            if rec.t0.is_none() {
                rec.t0 = Some(time);
                for s in rec.surfaces.iter_mut() {
                    s.t0 = time;
                }
            }
            let rho0 = plan.fluid.rho;
            let c2 = plan.fluid.c * plan.fluid.c;
            for (si, s) in rec.surfaces.iter_mut().enumerate() {
                let body = a.surfaces[si].2;
                let ls = plan.ls;
                match body {
                    None => {
                        let bk = backend.as_ref();
                        s.record_permeable(|y| {
                            let (u, p, _) = sample_si(bk, plan, y.map(|v| v / ls));
                            (rho0 + p / c2, u, p)
                        });
                    }
                    Some(bi) => {
                        let st = plan.bodies[bi].motion.state(time);
                        // Pose in metres: x = R g + (p - R c).
                        let rc = [0, 1, 2].map(|r| dot(st.rotation[r], st.reference));
                        let tr = [0, 1, 2].map(|r| (st.position[r] - rc[r]) * ls);
                        if let ac::Motion::Poses(ps) = &mut s.motion {
                            ps.push(ac::Pose { rotation: st.rotation, translation: tr });
                        }
                        let bk = backend.as_ref();
                        let off = plan.finest * 1.0;
                        // Pressure one cell off the wall along the panel normal.
                        let normals: Vec<[f64; 3]> = (0..s.panels.len()).map(|i| s.panel_at(i, s.steps()).1).collect();
                        let k = std::cell::Cell::new(0usize);
                        let mut ps = Vec::with_capacity(s.panels.len());
                        for i in 0..s.panels.len() {
                            let (y, _) = s.panel_at(i, s.steps());
                            let q = [0, 1, 2].map(|c| y[c] / ls + off * normals[i][c]);
                            ps.push(sample_si(bk, plan, q).1);
                        }
                        s.record_solid(|_| {
                            let v = ps[k.get()];
                            k.set(k.get() + 1);
                            v
                        });
                    }
                }
            }
        }
        let mut report = step.is_multiple_of(plan.progress_every) || step == total;
        let check = check_every != u64::MAX && step.is_multiple_of(check_every);
        if report || check {
            residual = backend.relative_change()?;
            if !residual.is_finite() || backend.max_velocity() > 0.5 {
                return Err(EngineError::new("diverged", format!("the run diverged after {step} steps (try finer cells, a lower run.mach, or les on)")));
            }
        }
        if check && step > plan.ramp {
            if let Some((tol, _)) = plan.convergence
                && residual < tol
            {
                converged = Some(true);
                report = true;
            }
            if converged != Some(true) {
                for r in recent.iter_mut() {
                    *r = Acc::default();
                }
            }
        }
        if ctl.cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
            cancelled = true;
            report = true;
        }
        let mut live = None;
        if let Some(l) = &plan.live
            && ctl.progress.is_some()
            && (l.every_steps.is_some_and(|e| step.is_multiple_of(e))
                || l.every_s.is_some_and(|s| live_last.elapsed().as_secs_f64() >= s)
                || step == total
                || cancelled
                || converged == Some(true))
        {
            backend.refresh()?;
            live_seq += 1;
            live_last = Instant::now();
            live = Some(Arc::new(live_snapshot(backend.as_ref(), plan, l, &probes, live_seq, step, time)));
            report = true;
        }
        if report && let Some(cb) = ctl.progress.as_mut() {
            let wall = start.elapsed().as_secs_f64();
            let frac = step as f64 / total as f64;
            cb(&Progress {
                step,
                steps: total,
                time_s: time,
                fraction: frac,
                residual,
                wall_s: wall,
                eta_s: if frac > 0.0 { wall * (1.0 - frac) / frac } else { 0.0 },
                loads: reported.iter().zip(&last).map(|(&bi, l)| (plan.bodies[bi].name.clone(), l.clone())).collect(),
                phase: if step <= plan.avg_start { "developing" } else { "averaging" },
                live,
            });
        }
        if cancelled || converged == Some(true) {
            break;
        }
    }
    let end_step = backend.steps();
    if series_t.last().is_none_or(|t| *t < end_step as f64 * dt - 0.5 * dt) {
        series_t.push(end_step as f64 * dt);
        for r in 0..nrep {
            series[r].push(last[r].clone());
        }
    }
    backend.refresh()?;
    // Final slices for planes without `every`.
    for p in probes.iter_mut() {
        if matches!(p.spec, ProbeSpec::Plane { .. }) && p.every == 0 {
            let s = take_slice(backend.as_ref(), plan, &p.spec, end_step as f64 * dt, None);
            p.slices.push(s);
        }
    }

    // Means.
    let use_win = |r: usize| if win[r].n > 0.0 { &win[r] } else { &recent[r] };
    let q = 0.5 * plan.fluid.rho;
    let mut bodies_out = vec![];
    for (r, &bi) in reported.iter().enumerate() {
        let b = &plan.bodies[bi];
        let a = use_win(r);
        let in_window = win[r].n > 0.0;
        let sem = |i: usize| if in_window { wblk[r].sem(i) } else { None };
        let st: Vec<Stat> = (0..9).map(|i| Stat { sem: sem(i), ..a.stat(i) }).collect();
        let mut o = json!({
            "name": b.name,
            "samples": a.n,
            "force_n": [st[0].mean, st[1].mean, st[2].mean],
            "force_std_n": [st[0].std, st[1].std, st[2].std],
            "force_sem_n": [st[0].sem, st[1].sem, st[2].sem],
            "torque_nm": [st[3].mean, st[4].mean, st[5].mean],
            "torque_std_nm": [st[3].std, st[4].std, st[5].std],
            "torque_sem_nm": [st[3].sem, st[4].sem, st[5].sem],
            "torque_about": b.center,
            "blocks": {"kind": block_kind(bi).map_or("batch", |k| k.1), "steps": wblk[r].len, "period_s": wblk[r].len as f64 * dt,
                       "count": if in_window { wblk[r].means.len() } else { 0 }},
        });
        if b.axis.is_some() {
            o["axis"] = json!(b.axis);
            o["axis_torque_nm"] = json!(st[6]);
        }
        if b.thrust_dir.is_some() {
            o["thrust_n"] = json!(st[7]);
            o["thrust_direction"] = json!(b.thrust_dir);
        }
        if b.omega != 0.0 {
            o["power_w"] = json!(st[8]);
            o["rpm"] = json!(b.omega * 60.0 / (2.0 * std::f64::consts::PI));
            if let Some(rot) = &b.rotor {
                let n = b.omega.abs() / (2.0 * std::f64::consts::PI);
                let dm = rot.diameter * plan.ls;
                let ct = st[7].mean / (plan.fluid.rho * n * n * dm.powi(4));
                let cp = st[8].mean / (plan.fluid.rho * n.powi(3) * dm.powi(5));
                let fm = if cp > 0.0 && ct > 0.0 { ct.powf(1.5) / (2f64.sqrt() * cp) } else { f64::NAN };
                o["rotor"] = json!({
                    "diameter": rot.diameter, "blades": rot.blades, "ct": ct, "cp": cp, "fm": fm,
                    "tip_speed_ms": b.omega.abs() * 0.5 * dm, "tip_mach": b.omega.abs() * 0.5 * dm / plan.fluid.c,
                    "advance_ratio": norm(plan.free_stream) / (n * dm),
                });
            }
        }
        // Stationarity: thrust, power and axis torque when given, else the force components.
        if in_window {
            let mut picks: Vec<(usize, &str)> = vec![];
            if b.thrust_dir.is_some() {
                picks.push((7, "thrust_n"));
            }
            if b.omega != 0.0 {
                picks.push((8, "power_w"));
            }
            if picks.is_empty() {
                picks = vec![(0, "force_x_n"), (1, "force_y_n"), (2, "force_z_n")];
            }
            let mut drift = serde_json::Map::new();
            let mut moving = vec![];
            for (i, key) in picks {
                let Some((m1, m2, se)) = wblk[r].halves(i) else { continue };
                let mean = st[i].mean;
                let rel = if mean != 0.0 { (m2 - m1) / mean.abs() } else { 0.0 };
                let flagged = (m2 - m1).abs() > DRIFT_SIGMAS * se && rel.abs() > DRIFT_FLOOR;
                drift.insert(key.into(), json!({"first_half": m1, "second_half": m2, "sem_difference": se, "relative": rel, "stationary": !flagged}));
                if flagged {
                    moving.push(format!("{key} {:+.1} %", 100.0 * rel));
                }
            }
            if !drift.is_empty() {
                o["stationarity"] = Value::Object(drift.clone());
            }
            if !moving.is_empty() {
                warnings.push(
                    Issue::new(
                        "not_stationary",
                        format!(
                            "{}: the second half of the averaging window differs from the first ({}): the flow was still settling; run longer or average a later window",
                            b.name,
                            moving.join(", ")
                        ),
                    )
                    .at(&format!("bodies[{bi}]"))
                    .with(Value::Object(drift)),
                );
            }
        }
        if let Some(rf) = &b.reference {
            let v = rf.velocity.unwrap_or(norm(plan.free_stream).max(1e-30));
            let area = rf.area * plan.ls * plan.ls;
            let dd = unit(rf.drag_direction.unwrap_or(if norm(plan.free_stream) > 0.0 { plan.free_stream } else { [1.0, 0.0, 0.0] }));
            let mut ld = rf.lift_direction.unwrap_or([0.0, 0.0, 1.0]);
            let k = dot(ld, dd);
            ld = unit([0, 1, 2].map(|i| ld[i] - k * dd[i]));
            let f = [st[0].mean, st[1].mean, st[2].mean];
            let (drag, lift) = (dot(f, dd), dot(f, ld));
            o["drag_n"] = json!(drag);
            o["lift_n"] = json!(lift);
            o["cd"] = json!(drag / (q * v * v * area));
            o["cl"] = json!(lift / (q * v * v * area));
            o["reynolds"] = json!(v * rf.length.unwrap_or((rf.area / std::f64::consts::PI).sqrt() * 2.0) * plan.ls / plan.fluid.nu);
        }
        bodies_out.push(o);
    }
    let series_json = json!({
        "t_s": series_t,
        "bodies": reported.iter().enumerate().map(|(r, &bi)| {
            let s = &series[r];
            let mut o = json!({
                "name": plan.bodies[bi].name,
                "force_n": s.iter().map(|l| l.force_n).collect::<Vec<_>>(),
                "torque_nm": s.iter().map(|l| l.torque_nm).collect::<Vec<_>>(),
            });
            if plan.bodies[bi].axis.is_some() {
                o["axis_torque_nm"] = json!(s.iter().map(|l| l.axis_torque_nm).collect::<Vec<_>>());
            }
            if plan.bodies[bi].thrust_dir.is_some() {
                o["thrust_n"] = json!(s.iter().map(|l| l.thrust_n).collect::<Vec<_>>());
            }
            if plan.bodies[bi].omega != 0.0 {
                o["power_w"] = json!(s.iter().map(|l| l.power_w).collect::<Vec<_>>());
            }
            if let Some(bk) = &sblk[r] {
                let b = &plan.bodies[bi];
                let mut f = json!({
                    "kind": block_kind(bi).map_or("batch", |k| k.1), "period_s": bk.len as f64 * dt, "t_s": bk.t,
                    "force_n": bk.means.iter().map(|m| [m[0], m[1], m[2]]).collect::<Vec<_>>(),
                    "torque_nm": bk.means.iter().map(|m| [m[3], m[4], m[5]]).collect::<Vec<_>>(),
                    "power_w": bk.column(8),
                });
                if b.axis.is_some() {
                    f["axis_torque_nm"] = json!(bk.column(6));
                }
                if b.thrust_dir.is_some() {
                    f["thrust_n"] = json!(bk.column(7));
                }
                o["filtered"] = f;
            }
            o
        }).collect::<Vec<_>>(),
    });

    // Faces.
    let mut faces = vec![];
    let mut p_in: Option<f64> = None;
    let mut p_out: Option<f64> = None;
    for (i, f) in plan.faces.iter().enumerate() {
        let kind = match f {
            FaceSpec::Inlet { .. } => "inlet",
            FaceSpec::Outlet { .. } => "outlet",
            FaceSpec::FarField => "far_field",
            _ => continue,
        };
        let p = plan.units.pressure_to_physical(backend.face_density(i));
        if kind == "inlet" && p_in.is_none() {
            p_in = Some(p);
        }
        if kind == "outlet" && p_out.is_none() {
            p_out = Some(p);
        }
        faces.push(json!({"face": FACE_NAMES[i], "type": kind, "mean_pressure_pa": p}));
    }
    let faces_json = json!({"faces": faces, "pressure_drop_pa": p_in.zip(p_out).map(|(a, b)| a - b)});

    // Probes out.
    let probes_out: Vec<Value> = probes
        .iter()
        .map(|p| match &p.spec {
            ProbeSpec::Plane { name, .. } => json!({"name": name, "type": "plane", "slices": p.slices}),
            ProbeSpec::Point { name, quantities, .. } | ProbeSpec::Line { name, quantities, .. } => {
                let kind = if matches!(p.spec, ProbeSpec::Point { .. }) { "point" } else { "line" };
                let width: usize = quantities.iter().map(|q| if *q == Quantity::Velocity { 3 } else { 1 }).sum();
                let mut o = json!({"name": name, "type": kind, "t_s": p.t, "points": p.points, "quantities": quantities,
                    "layout": "per time, per point, the quantities in order (velocity 3 values), f32 little-endian base64",
                    "values_per_point": width});
                o["data"] = json!(f32_base64(p.data.iter().flatten().copied()));
                o
            }
        })
        .collect();

    // Acoustics out.
    let acoustics = match (&plan.acoustics, ac_rec) {
        (Some(a), Some(rec)) => Some(acoustics_results(plan, a, rec, &mut warnings)),
        _ => None,
    };
    let thermal = plan.thermal.map(|t_in| {
        let mut v = backend.thermal_summary().unwrap_or(json!({}));
        v["inlet_c"] = json!(t_in);
        v["heat_w"] = json!(heat.stat(0));
        let p = &plan.case;
        v["bodies_c"] = json!(p.bodies.iter().filter_map(|b| b.temperature_c.map(|t| json!({"name": b.name, "temperature_c": t}))).collect::<Vec<_>>());
        v
    });

    let wall = start.elapsed().as_secs_f64();
    let mut meshes = vec![];
    for b in &plan.case.bodies {
        for (si, sh) in b.geometry.shapes().iter().enumerate() {
            if let Shape::Mesh { mesh, .. } = sh
                && let Some(path) = &mesh.path
            {
                let m = &mesh.mesh;
                meshes.push(json!({
                    "body": b.name, "shape": si, "path": path,
                    "vertex_count": m.vertices().len(), "triangle_count": m.triangles().len(),
                    "vertices": f32_base64(m.vertices().iter().flatten().copied()),
                    "triangles": u32_base64(m.triangles().iter().flatten().copied()),
                    "layout": "vertices x y z f32, triangles 3 u32 each, little-endian base64, mesh frame before the shape's transform",
                }));
            }
        }
    }
    Ok(CaseResult {
        name: plan.case.name.clone(),
        template: plan.case.template.clone(),
        case: plan.case.to_json(),
        meshes,
        summary: plan.summary(),
        steps: end_step,
        time_s: end_step as f64 * dt,
        converged,
        cancelled,
        residual,
        series: series_json,
        bodies: bodies_out,
        averaging: json!({"from_step": plan.avg_start, "from_s": plan.avg_start as f64 * dt, "to_s": end_step as f64 * dt, "window_used": if reported.iter().enumerate().all(|(r, _)| win[r].n > 0.0) { "averaging" } else { "last_check" }}),
        faces: faces_json,
        probes: probes_out,
        acoustics,
        thermal,
        warnings,
        provenance: json!({
            "engine": "viaform-fluid",
            "version": env!("CARGO_PKG_VERSION"),
            "case_hash": plan.case.hash(),
            "backend": used.name(),
            "gpu_built": gpu_built(),
            "wall_s": wall,
            "threads": rayon::current_num_threads(),
            "mlups": plan.updates() * (end_step as f64 / total as f64) / wall.max(1e-9) / 1e6,
        }),
    })
}

fn acoustics_results(plan: &Plan, a: &AcPlan, rec: AcRec, warnings: &mut Vec<Issue>) -> Value {
    let medium = ac::Medium {
        rho0: plan.fluid.rho,
        c0: plan.fluid.c,
        p0: 0.0,
        flight: plan.free_stream.map(|v| -v),
    };
    let observers: Vec<ac::Observer> = a
        .observers
        .iter()
        .map(|(_, p, f)| match f {
            ObserverFrame::Domain => ac::Observer::body(*p),
            ObserverFrame::Medium => ac::Observer::medium(*p),
        })
        .collect();
    let mut per_obs: Vec<Option<ac::Signal>> = vec![None; observers.len()];
    let mut per_surface: Vec<(String, Vec<Option<ac::Signal>>)> = vec![];
    let mut surfaces_out = vec![];
    let medium_json = json!({"rho0": medium.rho0, "c0": medium.c0, "flight_ms": medium.flight});
    let note = "density on permeable surfaces is rho0 + p'/c0^2 (the lattice's own sound speed differs from the fluid's)";
    if let Some(why) = &a.skip {
        // Found before the run (warning `short_acoustic_record`): the surfaces, no signal.
        for (si, s) in rec.surfaces.iter().enumerate() {
            surfaces_out.push(json!({"name": a.surfaces[si].0, "panels": s.panels.len(), "samples": 0, "kind": if a.surfaces[si].2.is_some() { "solid" } else { "permeable" }}));
        }
        let obs: Vec<Value> = a.observers.iter().map(|(name, pos, frame)| json!({"name": name, "position": pos.map(|v| v / plan.ls), "frame": frame, "error": "record too short"})).collect();
        return json!({"surfaces": surfaces_out, "observers": obs, "sample_every": a.every, "start_s": Value::Null, "medium": medium_json, "skipped": why, "note": note});
    }
    for (si, s) in rec.surfaces.iter().enumerate() {
        surfaces_out.push(json!({"name": a.surfaces[si].0, "panels": s.panels.len(), "samples": s.steps(), "kind": if a.surfaces[si].2.is_some() { "solid" } else { "permeable" }}));
        if (s.steps() as u64) < FWH_MIN_SAMPLES {
            // The run stopped early (cancelled or converged).
            warnings.push(
                Issue::new("short_acoustic_record", format!("{}: the run stopped with {} acoustic samples (at least {FWH_MIN_SAMPLES} give a far-field signal)", a.surfaces[si].0, s.steps()))
                    .at("acoustics")
                    .with(json!({"samples": s.steps(), "minimum_samples": FWH_MIN_SAMPLES, "skipped": true})),
            );
            continue;
        }
        match ac::fwh(s, &medium, &observers, None) {
            Ok(sig) => {
                if a.separate {
                    per_surface.push((a.surfaces[si].0.clone(), sig.into_iter().map(Some).collect()));
                    continue;
                }
                for (o, g) in sig.into_iter().enumerate() {
                    per_obs[o] = Some(match per_obs[o].take() {
                        None => g,
                        Some(prev) => add_signals(prev, g),
                    });
                }
            }
            Err(e) => warnings.push(Issue::new("acoustics_failed", format!("{}: {e}", a.surfaces[si].0)).at("acoustics")),
        }
    }
    let groups: Vec<(Option<String>, Vec<Option<ac::Signal>>)> =
        if a.separate { per_surface.into_iter().map(|(n, v)| (Some(n), v)).collect() } else { vec![(None, per_obs)] };
    let obs_out: Vec<Value> = groups
        .into_iter()
        .flat_map(|(surface, sigs)| a.observers.iter().zip(sigs).map(move |(o, sig)| (surface.clone(), o, sig)))
        .map(|(surface, (name, pos, frame), sig)| {
            let Some(sig) = sig else { return json!({"name": name, "error": "no signal"}) };
            let p = sig.total();
            let fs = sig.fs();
            let mut o = json!({
                "name": name, "position": pos.map(|v| v / plan.ls), "frame": frame,
                "oaspl_db": ac::oaspl(&p),
                "thickness_oaspl_db": ac::oaspl(&sig.thickness),
                "loading_oaspl_db": ac::oaspl(&sig.loading),
                "samples": p.len(), "fs_hz": fs, "t0_s": sig.t0,
            });
            if let Some(sn) = &surface {
                o["surface"] = json!(sn);
            }
            // Spectra need a few segments' worth of samples; a short signal keeps the levels.
            if p.len() >= 32 {
                let nseg = p.len().clamp(16, 1 << 12);
                let psd = ac::welch(&p, fs, nseg, 0.5);
                let bands = ac::third_octaves(&psd, -20, 13, ac::BandFilter::Ideal);
                let mut nb = psd.narrowband();
                if nb.len() > 1024 {
                    let k = nb.len().div_ceil(1024);
                    nb = nb.into_iter().step_by(k).collect();
                }
                o["dba"] = json!(ac::overall_dba(&bands));
                o["spectrum"] = json!({"f_hz": nb.iter().map(|x| x.0).collect::<Vec<_>>(), "level_db": nb.iter().map(|x| x.1).collect::<Vec<_>>(), "df_hz": psd.df});
                o["third_octaves"] = json!({"centre_hz": bands.iter().map(|b| b.nominal).collect::<Vec<_>>(), "level_db": bands.iter().map(|b| b.level).collect::<Vec<_>>()});
            } else {
                o["dba"] = Value::Null;
                o["short"] = json!("signal too short for spectra and dB(A)");
            }
            if let Some(bpf) = a.bpf {
                let freqs: Vec<f64> = (1..=a.harmonics).map(|m| m as f64 * bpf).collect();
                let t = ac::tones(&p, sig.t0, sig.dt, &freqs);
                o["tones"] = json!(t.iter().enumerate().map(|(m, t)| json!({"harmonic": m + 1, "f_hz": t.f, "spl_db": t.spl, "amplitude_pa": t.amplitude, "phase_rad": t.phase})).collect::<Vec<_>>());
                o["blade_passing_hz"] = json!(bpf);
            }
            if a.psycho && p.len() >= 64 {
                let ps = ac::psychoacoustics(&p, fs, ac::SoundField::Free);
                o["psychoacoustics"] = json!({
                    "loudness_sone": ps.loudness.sone, "loudness_phon": ps.loudness.phon, "sharpness_acum": ps.sharpness,
                    "tonality_tu": ps.tonality.value, "annoyance": ps.annoyance,
                });
            }
            if a.signals {
                o["signal"] = json!({"t0_s": sig.t0, "dt_s": sig.dt, "pressure_pa": f32_base64(p.iter().copied())});
            }
            o
        })
        .collect();
    json!({"surfaces": surfaces_out, "observers": obs_out, "sample_every": a.every, "start_s": rec.t0, "medium": medium_json, "note": note})
}

/// Sum of two observer signals on their common time window (nearest sample alignment).
fn add_signals(a: ac::Signal, b: ac::Signal) -> ac::Signal {
    let t0 = a.t0.max(b.t0);
    let t1 = (a.t0 + a.dt * a.thickness.len() as f64).min(b.t0 + b.dt * b.thickness.len() as f64);
    let n = (((t1 - t0) / a.dt).floor().max(0.0)) as usize;
    let at = |s: &ac::Signal, v: &[f64], t: f64| {
        let x = (t - s.t0) / s.dt;
        let i = (x.floor().max(0.0) as usize).min(v.len().saturating_sub(2));
        let f = (x - i as f64).clamp(0.0, 1.0);
        v.get(i).copied().unwrap_or(0.0) * (1.0 - f) + v.get(i + 1).copied().unwrap_or(0.0) * f
    };
    let mut th = Vec::with_capacity(n);
    let mut lo = Vec::with_capacity(n);
    for j in 0..n {
        let t = t0 + j as f64 * a.dt;
        th.push(at(&a, &a.thickness, t) + at(&b, &b.thickness, t));
        lo.push(at(&a, &a.loading, t) + at(&b, &b.loading, t));
    }
    ac::Signal { t0, dt: a.dt, thickness: th, loading: lo }
}

// ------------------------------------------------------------------------------------------
// Jobs.

/// State of a [`Job`].
#[derive(Default)]
struct JobState {
    history: Vec<Progress>,
    result: Option<Result<CaseResult, EngineError>>,
    /// Latest live field snapshot.
    live: Option<Arc<Value>>,
    live_seq: u64,
}

/// A case running on its own thread: poll its progress, cancel it, take its result.
pub struct Job {
    cancel: Arc<AtomicBool>,
    state: Arc<Mutex<JobState>>,
    handle: Mutex<Option<std::thread::JoinHandle<()>>>,
    pub case_hash: String,
}

impl Job {
    /// Validates the case, then starts it. Errors of the case come back here at once.
    pub fn start(case: Case) -> Result<Job, EngineError> {
        let plan = resolve(&case).map_err(|(e, _)| first_error(e))?;
        let cancel = Arc::new(AtomicBool::new(false));
        let state = Arc::new(Mutex::new(JobState::default()));
        let (c2, s2) = (cancel.clone(), state.clone());
        let handle = std::thread::Builder::new()
            .name("viaform-fluid-case".into())
            .spawn(move || {
                let s3 = s2.clone();
                let mut cb = move |p: &Progress| {
                    if let Ok(mut g) = s3.lock() {
                        let mut q = p.clone();
                        if let Some(l) = q.live.take() {
                            g.live_seq = l["seq"].as_u64().unwrap_or(g.live_seq + 1);
                            g.live = Some(l);
                        }
                        g.history.push(q);
                    }
                };
                let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    run_plan(&plan, RunControl { cancel: Some(&c2), progress: Some(&mut cb) })
                }))
                .unwrap_or_else(|_| Err(EngineError::new("panic", "the fluid engine stopped on this case")));
                if let Ok(mut g) = s2.lock() {
                    g.result = Some(r);
                }
            })
            .map_err(|e| EngineError::new("thread", e.to_string()))?;
        Ok(Job { cancel, state, handle: Mutex::new(Some(handle)), case_hash: case.hash() })
    }

    /// Asks the run to stop at its next progress report (results so far are kept).
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    /// Whether the run has ended (finished, failed or cancelled).
    pub fn done(&self) -> bool {
        self.state.lock().map(|g| g.result.is_some()).unwrap_or(true)
    }

    /// `{state, progress, history}` with the reports from index `since` on.
    pub fn poll(&self, since: usize) -> Value {
        self.poll_live(since, None)
    }

    /// [`Job::poll`] plus `live_seq` (the number of the latest live snapshot, 0 for none) and,
    /// when `live_since` is given and older, `live`: the latest snapshot itself.
    pub fn poll_live(&self, since: usize, live_since: Option<u64>) -> Value {
        let g = match self.state.lock() {
            Ok(g) => g,
            Err(_) => return json!({"state": "failed"}),
        };
        let st = match &g.result {
            None => {
                if self.cancel.load(Ordering::Relaxed) { "cancelling" } else { "running" }
            }
            Some(Ok(r)) if r.cancelled => "cancelled",
            Some(Ok(_)) => "done",
            Some(Err(_)) => "failed",
        };
        let mut v = json!({
            "state": st,
            "progress": g.history.last(),
            "history": g.history.get(since.min(g.history.len())..).unwrap_or(&[]),
            "next": g.history.len(),
        });
        if let Some(Err(e)) = &g.result {
            v["error"] = json!(e);
        }
        v["live_seq"] = json!(g.live_seq);
        if let (Some(ls), Some(l)) = (live_since, &g.live)
            && g.live_seq > ls
        {
            v["live"] = (**l).clone();
        }
        v
    }

    /// The result once done (`None` while running).
    pub fn result(&self) -> Option<Result<CaseResult, EngineError>> {
        self.state.lock().ok()?.result.clone()
    }

    /// Waits for the end and returns the result.
    pub fn wait(&self) -> Result<CaseResult, EngineError> {
        if let Ok(mut h) = self.handle.lock()
            && let Some(h) = h.take()
        {
            let _ = h.join();
        }
        self.result().unwrap_or_else(|| Err(EngineError::new("job_lost", "the job ended without a result")))
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        self.cancel();
    }
}

// ------------------------------------------------------------------------------------------
// Sweeps.

/// An rpm sweep of one body: every case runs once per point.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SweepSpec {
    /// Absolute speeds, rpm (every case's body runs at each).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rpm: Vec<f64>,
    /// Factors on each case's own rpm (two propellers compared at their own speeds).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub factors: Vec<f64>,
    /// The swept body (default the first rotating body of each case).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    /// `"auto"` [default], `"sequential"`, `"parallel"`, or how many runs at once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parallel: Option<SweepParallel>,
    /// Also return every point's full result (default false: loads and acoustic levels).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub full: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum SweepParallel {
    Mode(SweepMode),
    Slots(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SweepMode {
    Auto,
    Sequential,
    Parallel,
}

/// At most this many points in one sweep.
pub const SWEEP_MAX_POINTS: usize = 64;
/// Under this many cells a case does not keep every core busy, so `auto` runs several at once.
pub const SWEEP_SMALL_CELLS: usize = 300_000;

/// One point of a sweep: the case with the body at `rpm`.
#[derive(Clone, Debug)]
pub struct SweepPoint {
    pub index: usize,
    pub case_index: usize,
    pub body: String,
    pub rpm: f64,
    pub factor: Option<f64>,
    pub case: Case,
}

impl SweepPoint {
    fn info(&self) -> Value {
        json!({"index": self.index, "case_index": self.case_index, "body": self.body, "rpm": self.rpm, "factor": self.factor,
               "name": self.case.name, "case_hash": self.case.hash()})
    }
}

/// The case with body `body` (default the first rotating one) at `rpm`; times tied to the
/// rotation (spin-up in seconds, acoustic start, averaging start in seconds) scale with the
/// revolution time so they keep their place in revolutions.
fn at_rpm(case: &Case, body: Option<&str>, rpm: Option<f64>, factor: Option<f64>) -> Result<(Case, String, f64), EngineError> {
    let bi = match body {
        Some(n) => case.bodies.iter().position(|b| b.name == n).ok_or_else(|| EngineError::new("unknown_body", format!("sweep: no body named {n}")))?,
        None => case
            .bodies
            .iter()
            .position(|b| matches!(b.motion, MotionSpec::Rotation { .. }))
            .ok_or_else(|| EngineError::new("bad_sweep", "sweep: the case has no rotating body"))?,
    };
    let MotionSpec::Rotation { rpm: base, .. } = case.bodies[bi].motion else {
        return Err(EngineError::new("bad_sweep", format!("sweep: {} does not turn at a steady rpm", case.bodies[bi].name)));
    };
    let new = match (rpm, factor) {
        (Some(r), _) => r,
        (None, Some(f)) => base * f,
        _ => base,
    };
    if !(new.is_finite() && new != 0.0) || (factor.is_some() && base == 0.0) {
        return Err(EngineError::new("bad_sweep", "sweep: every point needs a non-zero rpm"));
    }
    let k = if base != 0.0 { (base / new).abs() } else { 1.0 };
    let mut c = case.clone();
    if let MotionSpec::Rotation { rpm, spin_up_s, .. } = &mut c.bodies[bi].motion {
        *rpm = new;
        if let Some(s) = spin_up_s.as_mut() {
            *s *= k;
        }
    }
    if let Some(a) = c.acoustics.as_mut()
        && let Some(s) = a.start_s.as_mut()
    {
        *s *= k;
    }
    if let Some(a) = c.run.averaging.as_mut()
        && let Some(s) = a.from_s.as_mut()
    {
        *s *= k;
    }
    c.name = Some(format!("{} at {:.0} rpm", case.name.clone().unwrap_or_else(|| case.bodies[bi].name.clone()), new));
    Ok((c, case.bodies[bi].name.clone(), new))
}

/// The points of a sweep over `cases` (one or two, a comparison), in order: per case, per value.
pub fn sweep_points(cases: &[Case], spec: &SweepSpec) -> Result<Vec<SweepPoint>, EngineError> {
    let (abs, fac) = (!spec.rpm.is_empty(), !spec.factors.is_empty());
    if abs == fac {
        return Err(EngineError::new("bad_sweep", "sweep: give rpm or factors (one list, not both)"));
    }
    if spec.factors.iter().any(|f| !(f.is_finite() && *f > 0.0)) {
        return Err(EngineError::new("bad_sweep", "sweep: factors must be positive"));
    }
    if cases.is_empty() {
        return Err(EngineError::new("bad_params", "sweep: no case"));
    }
    let n = cases.len() * spec.rpm.len().max(spec.factors.len());
    if n > SWEEP_MAX_POINTS {
        return Err(EngineError::new("bad_sweep", format!("sweep: {n} points, at most {SWEEP_MAX_POINTS}")));
    }
    let mut out = vec![];
    for (ci, c) in cases.iter().enumerate() {
        let vals: Vec<(Option<f64>, Option<f64>)> = if abs { spec.rpm.iter().map(|r| (Some(*r), None)).collect() } else { spec.factors.iter().map(|f| (None, Some(*f))).collect() };
        for (r, f) in vals {
            let (case, body, rpm) = at_rpm(c, spec.body.as_deref(), r, f)?;
            out.push(SweepPoint { index: out.len(), case_index: ci, body, rpm, factor: f, case });
        }
    }
    Ok(out)
}

/// How many points run at once. `auto`: one at a time on the GPU (one device) and for large
/// CPU cases (each already uses every core); for small CPU cases (under [`SWEEP_SMALL_CELLS`])
/// a quarter of the cores' worth of runs share the thread pool. Never more than the memory
/// budget of the largest point allows.
fn sweep_slots(plans: &[Plan], spec: &SweepSpec) -> usize {
    let n = plans.len().max(1);
    let threads = rayon::current_num_threads().max(1);
    let cells = plans.iter().map(|p| p.level_cells.iter().sum::<usize>()).max().unwrap_or(0);
    let mem = plans.iter().map(|p| p.level_cells.iter().sum::<usize>() as f64 * CPU_BYTES_PER_CELL).fold(1.0, f64::max);
    let budget = plans.iter().map(|p| p.case.run.max_memory_gb.unwrap_or(24.0) * 1e9).fold(f64::INFINITY, f64::min);
    let gpu = plans.iter().any(|p| matches!(p.backend, BackendChoice::Gpu | BackendChoice::GpuRefined));
    let want = match spec.parallel.unwrap_or(SweepParallel::Mode(SweepMode::Auto)) {
        SweepParallel::Slots(k) => k,
        SweepParallel::Mode(SweepMode::Sequential) => 1,
        SweepParallel::Mode(SweepMode::Parallel) => (threads / 2).max(2),
        SweepParallel::Mode(SweepMode::Auto) => {
            if gpu || cells > SWEEP_SMALL_CELLS { 1 } else { (threads / 4).max(1) }
        }
    };
    want.min(n).min(((budget / mem).floor() as usize).max(1)).max(1)
}

#[derive(Clone, Default)]
struct PointRun {
    state: &'static str,
    progress: Option<Progress>,
    result: Option<Result<CaseResult, EngineError>>,
}

struct SweepState {
    runs: Vec<PointRun>,
    finished: bool,
}

/// An rpm sweep running on its own threads: poll it, cancel it, take its result.
pub struct SweepJob {
    cancel: Arc<AtomicBool>,
    state: Arc<Mutex<SweepState>>,
    handle: Mutex<Option<std::thread::JoinHandle<()>>>,
    points: Vec<Value>,
    pub slots: usize,
    full: bool,
    started: Instant,
}

impl SweepJob {
    /// Builds and validates every point (the first bad one comes back at once), then starts.
    pub fn start(cases: Vec<Case>, spec: SweepSpec) -> Result<SweepJob, EngineError> {
        let points = sweep_points(&cases, &spec)?;
        let mut plans = Vec::with_capacity(points.len());
        for p in &points {
            let plan = resolve(&p.case).map_err(|(e, _)| {
                let mut e = first_error(e);
                e.message = format!("sweep point {} ({:.0} rpm): {}", p.index, p.rpm, e.message);
                e
            })?;
            plans.push(plan);
        }
        let slots = sweep_slots(&plans, &spec);
        let n = plans.len();
        let cancel = Arc::new(AtomicBool::new(false));
        let state = Arc::new(Mutex::new(SweepState { runs: vec![PointRun { state: "queued", ..Default::default() }; n], finished: false }));
        let (c2, s2) = (cancel.clone(), state.clone());
        let handle = std::thread::Builder::new()
            .name("viaform-fluid-sweep".into())
            .spawn(move || {
                let next = std::sync::atomic::AtomicUsize::new(0);
                std::thread::scope(|sc| {
                    for _ in 0..slots {
                        sc.spawn(|| {
                            loop {
                                let i = next.fetch_add(1, Ordering::Relaxed);
                                if i >= n {
                                    break;
                                }
                                if c2.load(Ordering::Relaxed) {
                                    if let Ok(mut g) = s2.lock() {
                                        g.runs[i].state = "cancelled";
                                    }
                                    continue;
                                }
                                if let Ok(mut g) = s2.lock() {
                                    g.runs[i].state = "running";
                                }
                                let s3 = s2.clone();
                                let mut cb = move |p: &Progress| {
                                    if let Ok(mut g) = s3.lock() {
                                        let mut q = p.clone();
                                        q.live = None;
                                        g.runs[i].progress = Some(q);
                                    }
                                };
                                let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                                    run_plan(&plans[i], RunControl { cancel: Some(&c2), progress: Some(&mut cb) })
                                }))
                                .unwrap_or_else(|_| Err(EngineError::new("panic", "the fluid engine stopped on this case")));
                                if let Ok(mut g) = s2.lock() {
                                    g.runs[i].state = match &r {
                                        Ok(x) if x.cancelled => "cancelled",
                                        Ok(_) => "done",
                                        Err(_) => "failed",
                                    };
                                    g.runs[i].result = Some(r);
                                }
                            }
                        });
                    }
                });
                if let Ok(mut g) = s2.lock() {
                    g.finished = true;
                }
            })
            .map_err(|e| EngineError::new("thread", e.to_string()))?;
        Ok(SweepJob {
            cancel,
            state,
            handle: Mutex::new(Some(handle)),
            points: points.iter().map(SweepPoint::info).collect(),
            slots,
            full: spec.full,
            started: Instant::now(),
        })
    }

    /// The points (index, case index, body, rpm, factor, name, case hash).
    pub fn points(&self) -> &[Value] {
        &self.points
    }

    /// Stops the running points at their next report and skips the queued ones.
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    pub fn done(&self) -> bool {
        self.state.lock().map(|g| g.finished).unwrap_or(true)
    }

    fn overall(&self, g: &SweepState) -> &'static str {
        if !g.finished {
            return if self.cancel.load(Ordering::Relaxed) { "cancelling" } else { "running" };
        }
        if self.cancel.load(Ordering::Relaxed) {
            "cancelled"
        } else if g.runs.iter().all(|r| r.state == "failed") {
            "failed"
        } else {
            "done"
        }
    }

    /// `{state, kind: "sweep", fraction, slots, points: [{.., state, progress}], progress}`.
    pub fn poll(&self) -> Value {
        let g = match self.state.lock() {
            Ok(g) => g,
            Err(_) => return json!({"state": "failed", "kind": "sweep"}),
        };
        let frac: f64 = g
            .runs
            .iter()
            .map(|r| match r.state {
                "done" | "failed" | "cancelled" => 1.0,
                _ => r.progress.as_ref().map_or(0.0, |p| p.fraction),
            })
            .sum::<f64>()
            / g.runs.len().max(1) as f64;
        let wall = self.started.elapsed().as_secs_f64();
        let pts: Vec<Value> = self
            .points
            .iter()
            .zip(&g.runs)
            .map(|(info, r)| {
                let mut o = info.clone();
                o["state"] = json!(r.state);
                o["progress"] = json!(r.progress);
                if let Some(Err(e)) = &r.result {
                    o["error"] = json!(e);
                }
                o
            })
            .collect();
        json!({
            "state": self.overall(&g), "kind": "sweep", "slots": self.slots,
            "total": g.runs.len(), "finished": g.runs.iter().filter(|r| r.result.is_some()).count(),
            "fraction": frac,
            "progress": {"fraction": frac, "wall_s": wall, "eta_s": if frac > 0.0 { wall * (1.0 - frac) / frac } else { 0.0 }},
            "points": pts, "history": [], "next": 0, "live_seq": 0,
        })
    }

    /// The sweep result once every point has ended (`None` while running).
    pub fn result(&self) -> Option<Value> {
        let g = self.state.lock().ok()?;
        if !g.finished {
            return None;
        }
        Some(sweep_result(&self.points, &g.runs, self.slots, self.full, self.overall(&g)))
    }

    /// Waits for the end and returns the result.
    pub fn wait(&self) -> Value {
        if let Ok(mut h) = self.handle.lock()
            && let Some(h) = h.take()
        {
            let _ = h.join();
        }
        self.result().unwrap_or(json!({"state": "failed", "kind": "sweep"}))
    }
}

impl Drop for SweepJob {
    fn drop(&mut self) {
        self.cancel();
    }
}

/// Per point: loads (the full `bodies` block) and per observer the levels and tones; per case:
/// curves of the swept body's loads and levels against rpm, sorted by rpm.
fn sweep_result(points: &[Value], runs: &[PointRun], slots: usize, full: bool, state: &str) -> Value {
    let mut out = vec![];
    for (info, r) in points.iter().zip(runs) {
        let mut o = info.clone();
        o["state"] = json!(r.state);
        match &r.result {
            Some(Ok(res)) => {
                o["steps"] = json!(res.steps);
                o["cancelled"] = json!(res.cancelled);
                o["bodies"] = json!(res.bodies);
                o["warnings"] = json!(res.warnings);
                o["acoustics"] = json!(res.acoustics.as_ref().map(|a| {
                    a["observers"]
                        .as_array()
                        .map(|obs| {
                            obs.iter()
                                .map(|x| {
                                    json!({"name": x["name"], "oaspl_db": x["oaspl_db"], "dba": x["dba"],
                                           "loudness_sone": x["psychoacoustics"]["loudness_sone"], "sharpness_acum": x["psychoacoustics"]["sharpness_acum"],
                                           "tones": x["tones"].as_array().map(|t| t.iter().map(|t| json!({"harmonic": t["harmonic"], "f_hz": t["f_hz"], "spl_db": t["spl_db"]})).collect::<Vec<_>>()),
                                           "error": x.get("error")})
                                })
                                .collect::<Vec<_>>()
                        })
                        .unwrap_or_default()
                }));
                if full {
                    o["result"] = json!(res);
                }
            }
            Some(Err(e)) => o["error"] = json!(e),
            None => {}
        }
        out.push(o);
    }
    // Curves per case.
    let ncases = points.iter().filter_map(|p| p["case_index"].as_u64()).max().map_or(0, |m| m as usize + 1);
    let mut curves = vec![];
    for ci in 0..ncases {
        let mut pts: Vec<&Value> = out.iter().filter(|p| p["case_index"].as_u64() == Some(ci as u64) && p["bodies"].is_array()).collect();
        pts.sort_by(|a, b| a["rpm"].as_f64().unwrap_or(0.0).total_cmp(&b["rpm"].as_f64().unwrap_or(0.0)));
        let body = points.iter().find(|p| p["case_index"].as_u64() == Some(ci as u64)).map(|p| p["body"].clone()).unwrap_or(Value::Null);
        let of = |p: &Value| p["bodies"].as_array().and_then(|bs| bs.iter().find(|b| b["name"] == body).cloned()).unwrap_or(Value::Null);
        let col = |f: &dyn Fn(&Value) -> Value| pts.iter().map(|p| f(&of(p))).collect::<Vec<_>>();
        let mut obs: Vec<Value> = vec![];
        if let Some(first) = pts.first()
            && let Some(list) = first["acoustics"].as_array()
        {
            for (k, x) in list.iter().enumerate() {
                obs.push(json!({
                    "name": x["name"],
                    "dba": pts.iter().map(|p| p["acoustics"][k]["dba"].clone()).collect::<Vec<_>>(),
                    "oaspl_db": pts.iter().map(|p| p["acoustics"][k]["oaspl_db"].clone()).collect::<Vec<_>>(),
                    "loudness_sone": pts.iter().map(|p| p["acoustics"][k]["loudness_sone"].clone()).collect::<Vec<_>>(),
                }));
            }
        }
        curves.push(json!({
            "case_index": ci, "body": body,
            "rpm": pts.iter().map(|p| p["rpm"].clone()).collect::<Vec<_>>(),
            "points": pts.iter().map(|p| p["index"].clone()).collect::<Vec<_>>(),
            "thrust_n": col(&|b| b["thrust_n"]["mean"].clone()),
            "thrust_sem_n": col(&|b| b["thrust_n"]["sem"].clone()),
            "power_w": col(&|b| b["power_w"]["mean"].clone()),
            "power_sem_w": col(&|b| b["power_w"]["sem"].clone()),
            "axis_torque_nm": col(&|b| b["axis_torque_nm"]["mean"].clone()),
            "ct": col(&|b| b["rotor"]["ct"].clone()),
            "cp": col(&|b| b["rotor"]["cp"].clone()),
            "fm": col(&|b| b["rotor"]["fm"].clone()),
            "observers": obs,
        }));
    }
    json!({"kind": "sweep", "state": state, "slots": slots, "points": out, "curves": curves})
}

/// Estimate of a sweep: per point, and the total wall time run one after the other (an upper
/// bound when several small points share the cores).
pub fn estimate_sweep(cases: &[Case], spec: &SweepSpec, mlups: Option<(f64, f64)>) -> Result<Value, EngineError> {
    let points = sweep_points(cases, spec)?;
    let mut plans = vec![];
    let mut per = vec![];
    for p in &points {
        let e = estimate(&p.case, mlups)?;
        plans.push(resolve(&p.case).map_err(|(e, _)| first_error(e))?);
        per.push(json!({"index": p.index, "case_index": p.case_index, "rpm": p.rpm, "factor": p.factor, "estimate": e}));
    }
    let cpu: f64 = per.iter().filter_map(|x| x["estimate"]["wall_cpu_s"].as_f64()).sum();
    let gpu: Option<f64> = per.iter().map(|x| x["estimate"]["wall_gpu_s"].as_f64()).sum();
    Ok(json!({"points": per, "count": points.len(), "slots": sweep_slots(&plans, spec), "wall_cpu_s": cpu, "wall_gpu_s": gpu}))
}

/// Mesh references a case holds (for the app to show what it loaded).
pub fn meshes(case: &Case) -> Vec<(String, Option<String>, usize)> {
    let mut out = vec![];
    for b in &case.bodies {
        for s in b.geometry.shapes() {
            if let Shape::Mesh { mesh, .. } = s {
                out.push((b.name.clone(), mesh.path.clone(), mesh.mesh.triangles().len()));
            }
        }
    }
    out
}

/// Bounding box of a geometry (case units), `None` when a shape is unbounded.
pub fn geometry_bounds(g: &Geometry) -> Option<([f64; 3], [f64; 3])> {
    union_bounds(&g.shapes())
}
