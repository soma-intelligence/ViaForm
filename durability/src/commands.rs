//! `durability.*` and `motion.*` commands: JSON in, JSON out, input checked against the
//! published schema before anything runs (the error names the field path).

use std::fmt;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::fatigue::history::UnitStress;
use crate::fatigue::marin::MarinInput;
use crate::fatigue::material::FatigueMaterial;
use crate::fatigue::mean::MeanCorrection;
use crate::fatigue::rainflow::{histogram, rainflow, turning_points};
use crate::fatigue::sn::{KneeRule, SnCurve};
use crate::fatigue::study::{FatigueStudy, MaterialSpec, StressInput};
use crate::motion::{Mechanism, MotionOptions, Side, simulate};
use crate::nonlinear::NonlinearStudy;
use crate::schema::*;

pub const COMMANDS: [&str; 10] = [
    "durability.materials",
    "durability.sn_curve",
    "durability.marin",
    "durability.mean_stress",
    "durability.rainflow",
    "durability.life",
    "durability.plasticity",
    "motion.simulate",
    "motion.loads",
    "motion.schema",
];

#[derive(Debug, Clone, PartialEq)]
pub struct CommandError {
    pub message: String,
    pub details: Vec<String>,
}

impl CommandError {
    fn new(m: impl Into<String>) -> Self {
        CommandError { message: m.into(), details: Vec::new() }
    }

    pub fn to_json(&self) -> Value {
        json!({"error": self.message, "details": self.details})
    }
}

impl fmt::Display for CommandError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)?;
        for d in &self.details {
            write!(f, "\n  {d}")?;
        }
        Ok(())
    }
}

impl std::error::Error for CommandError {}

impl From<String> for CommandError {
    fn from(s: String) -> Self {
        CommandError::new(s)
    }
}

fn parse<T: for<'de> Deserialize<'de>>(v: &Value) -> Result<T, CommandError> {
    serde_json::from_value(v.clone()).map_err(|e| CommandError::new(format!("invalid parameters: {e}")))
}

fn to_value<T: serde::Serialize>(x: &T) -> Result<Value, CommandError> {
    serde_json::to_value(x).map_err(|e| CommandError::new(format!("serialisation: {e}")))
}

/// Run one command.
pub fn run(id: &str, params: &Value) -> Result<Value, CommandError> {
    let s = schema(id).ok_or_else(|| CommandError::new(format!("unknown command `{id}` (known: {})", COMMANDS.join(", "))))?;
    let errs = validate(&s["input"], params);
    if !errs.is_empty() {
        return Err(CommandError { message: format!("invalid parameters for `{id}`"), details: errs });
    }
    match id {
        "durability.materials" => Ok(json!({"materials": to_value(&FatigueMaterial::presets())?})),
        "durability.sn_curve" => sn_curve(params),
        "durability.marin" => marin(params),
        "durability.mean_stress" => mean_stress(params),
        "durability.rainflow" => rainflow_cmd(params),
        "durability.life" => {
            let study: FatigueStudy = parse(params)?;
            to_value(&study.run()?)
        }
        "durability.plasticity" => {
            let study: NonlinearStudy = parse(params)?;
            to_value(&study.run()?)
        }
        "motion.simulate" => {
            let mech: Mechanism = parse(&params["mechanism"])?;
            let opt: MotionOptions = parse(&params["options"])?;
            to_value(&simulate(&mech, &opt)?)
        }
        "motion.loads" => motion_loads(params),
        "motion.schema" => Ok(mechanism_schema()),
        _ => unreachable!("every listed command has a handler"),
    }
}

fn material_and_curve(params: &Value) -> Result<(FatigueMaterial, Option<crate::fatigue::MarinFactors>, SnCurve), CommandError> {
    let spec: MaterialSpec = parse(&params["material"])?;
    let mat = spec.resolve()?;
    let marin = match params.get("marin") {
        Some(m) if !m.is_null() => Some(parse::<MarinInput>(m)?.factors(mat.su)?),
        _ => None,
    };
    let curve = SnCurve::from_material(&mat, marin.as_ref())?;
    Ok((mat, marin, curve))
}

fn sn_curve(params: &Value) -> Result<Value, CommandError> {
    let (mat, marin, curve) = material_and_curve(params)?;
    let knee: KneeRule = match params.get("knee") {
        Some(k) => parse(k)?,
        None => KneeRule::Material,
    };
    let amps: Vec<f64> = match params.get("amplitudes") {
        Some(a) => parse(a)?,
        None => vec![],
    };
    let lives: Vec<Value> = amps.iter().map(|&s| {
        let n = curve.life(s, knee);
        json!({"amplitude": s, "life": if n.is_finite() { json!(n) } else { Value::Null }})
    }).collect();
    let points: Vec<Value> = [1.0e3, 1.0e4, 1.0e5, 1.0e6, 1.0e7, 1.0e8, 1.0e9].iter().map(|&n| json!({"cycles": n, "strength": curve.strength(n)})).collect();
    Ok(json!({"material": mat.name, "verified": mat.verified, "source": mat.source, "curve": to_value(&curve)?, "marin": to_value(&marin)?, "points": points, "lives": lives}))
}

fn marin(params: &Value) -> Result<Value, CommandError> {
    let su = match (params.get("su"), params.get("material")) {
        (Some(s), _) => s.as_f64().unwrap_or(0.0),
        (None, Some(m)) => parse::<MaterialSpec>(m)?.resolve()?.su,
        (None, None) => return Err(CommandError::new("give `su` or `material`")),
    };
    let mut input = params.clone();
    if let Some(o) = input.as_object_mut() {
        o.remove("su");
        o.remove("material");
    }
    to_value(&parse::<MarinInput>(&input)?.factors(su)?)
}

fn mean_stress(params: &Value) -> Result<Value, CommandError> {
    let (mat, _, curve) = material_and_curve(params)?;
    let crit: MeanCorrection = parse(&params["criterion"])?;
    let sa = params["sa"].as_f64().unwrap_or(0.0);
    let sm = params["sm"].as_f64().unwrap_or(0.0);
    let cycles = params.get("cycles").and_then(Value::as_f64).unwrap_or(curve.n_e);
    let strength = curve.strength(cycles);
    let eq = crit.equivalent(sa, sm, mat.su, mat.sy);
    let sf = crit.safety_factor(sa, sm, strength, mat.su, mat.sy);
    let fin = |x: f64| if x.is_finite() { json!(x) } else { Value::Null };
    Ok(json!({
        "criterion": to_value(&crit)?,
        "equivalent_amplitude": fin(eq),
        "strength": strength,
        "cycles": cycles,
        "safety_factor": fin(sf),
        "yield_safety_factor": fin(mat.sy / (sa.abs() + sm.abs()).max(1e-300)),
    }))
}

fn rainflow_cmd(params: &Value) -> Result<Value, CommandError> {
    let x: Vec<f64> = parse(&params["history"])?;
    let gate = params.get("gate").and_then(Value::as_f64).unwrap_or(0.0);
    let cycles = rainflow(&x, gate);
    let hist: Vec<Value> = histogram(&cycles, 1e-12).iter().map(|(r, c)| json!({"range": r, "count": c})).collect();
    Ok(json!({
        "turning_points": turning_points(&x, gate),
        "cycles": to_value(&cycles)?,
        "histogram": hist,
        "total_count": cycles.iter().map(|c| c.count).sum::<f64>(),
    }))
}

fn motion_loads(params: &Value) -> Result<Value, CommandError> {
    let mech: Mechanism = parse(&params["mechanism"])?;
    let opt: MotionOptions = parse(&params["options"])?;
    let joint = params["joint"].as_str().unwrap_or_default();
    let side: Side = match params.get("side") {
        Some(s) => parse(s)?,
        None => Side::B,
    };
    let with_motor = params.get("with_motor").and_then(Value::as_bool).unwrap_or(true);
    let res = simulate(&mech, &opt)?;
    let wrench = res.wrench(joint, side, with_motor, &mech)?;
    let loads = crate::fatigue::LoadHistory::from_wrench(&wrench)?;
    let mut out = json!({"wrench": to_value(&wrench)?, "loads": to_value(&loads)?, "warnings": res.warnings});
    if let Some(f) = params.get("fatigue") {
        let unit: Vec<UnitStress> = parse(&params["unit"]).map_err(|_| CommandError::new("`fatigue` needs `unit` (stress per unit fx..mz)"))?;
        let mut f = f.clone();
        f["history"] = to_value(&StressInput::Wrench { wrench, unit })?;
        let study: FatigueStudy = parse(&f)?;
        out["fatigue"] = to_value(&study.run()?)?;
    }
    Ok(out)
}

// MARK: Schemas

fn material_schema() -> Value {
    any_of(
        vec![
            string("preset name (durability.materials)"),
            object(
                vec![
                    ("name", string("name")),
                    ("family", one_of(&["steel", "aluminium", "polymer", "other"], "family")),
                    ("su", num_gt(0.0, "ultimate strength, MPa")),
                    ("sy", num_gt(0.0, "yield strength, MPa")),
                    ("e", num_gt(0.0, "Young's modulus, MPa")),
                    ("s_1e3", num_gt(0.0, "fully reversed strength at 1e3 cycles, MPa")),
                    ("se_prime", num_gt(0.0, "unmodified fatigue strength at the knee, MPa")),
                    ("n_e", num_gt(1000.0, "cycles at the knee")),
                    ("endurance_limit", boolean("true endurance limit (no damage below)")),
                    ("source", string("where the numbers come from")),
                    ("verified", boolean("checked against a published table")),
                ],
                &["name", "family", "su", "sy", "e", "s_1e3", "se_prime", "n_e", "endurance_limit", "source"],
                "full material",
            ),
        ],
        "fatigue material",
    )
}

fn marin_props() -> Vec<(&'static str, Value)> {
    vec![
        ("surface", one_of(&["polished", "ground", "machined", "hot_rolled", "as_forged"], "surface finish (ka)")),
        ("ka", nullable(num_gt(0.0, "surface factor, overrides `surface`"))),
        (
            "section",
            nullable(any_of(
                vec![
                    object(vec![("shape", one_of(&["round"], "round")), ("d", num_gt(0.0, "diameter, mm"))], &["shape", "d"], "round section"),
                    object(vec![("shape", one_of(&["rectangle"], "rectangle")), ("h", num_gt(0.0, "height, mm")), ("b", num_gt(0.0, "width, mm"))], &["shape", "h", "b"], "rectangular section"),
                ],
                "section for the size factor",
            )),
        ),
        ("rotating", boolean("round section rotating in bending")),
        ("kb", nullable(num_gt(0.0, "size factor, overrides `section`"))),
        ("loading", one_of(&["bending", "axial", "torsion"], "load type (kc)")),
        ("kc", nullable(num_gt(0.0, "load factor"))),
        ("temperature_c", nullable(num("temperature, C (kd)"))),
        ("kd", nullable(num_gt(0.0, "temperature factor"))),
        ("reliability", nullable(num_range(0.5, 0.999999, "reliability (ke)"))),
        ("ke", nullable(num_gt(0.0, "reliability factor"))),
        ("kf_misc", nullable(num_gt(0.0, "miscellaneous factor"))),
    ]
}

fn marin_schema() -> Value {
    object(marin_props(), &[], "Marin factors (Shigley 6-9)")
}

fn criterion() -> Value {
    one_of(&["none", "goodman", "gerber", "soderberg", "swt"], "mean stress correction")
}

fn knee() -> Value {
    one_of(&["material", "cutoff", "continue", "haibach"], "S-N rule past the knee")
}

fn voigt() -> Value {
    numbers(6, "stress xx yy zz xy yz zx, MPa")
}

fn unit_schema() -> Value {
    array(object(vec![("channel", string("load channel")), ("stress", numbers(6, "stress per unit load, Voigt xx yy zz xy yz zx"))], &["channel", "stress"], "unit stress"), "stress per unit of each load channel")
}

fn load_history_schema() -> Value {
    object(
        vec![
            ("t", array(json!({"type": "number"}), "times, s")),
            ("channels", array(json!({"type": "string"}), "channel names")),
            ("values", array(array(json!({"type": "number"}), "one sample"), "values[sample][channel]")),
            ("units", array(json!({"type": "string"}), "units")),
            ("source", string("origin")),
        ],
        &["t", "channels", "values"],
        "load history",
    )
}

fn wrench_schema() -> Value {
    object(
        vec![
            ("body", string("body")),
            ("source", string("source")),
            ("t", array(json!({"type": "number"}), "times, s")),
            ("force", array(numbers(3, "N"), "force, body frame")),
            ("torque", array(numbers(3, "N m"), "torque about `at`, body frame")),
            ("at", array(numbers(3, "m"), "application point, body frame")),
            ("accel", array(numbers(6, "linear and angular"), "body acceleration")),
        ],
        &["body", "t", "force", "torque"],
        "wrench series (phys G3 shape)",
    )
}

fn history_schema() -> Value {
    any_of(
        vec![
            object(vec![("kind", one_of(&["uniaxial"], "uniaxial")), ("s", array(json!({"type": "number"}), "stress, MPa")), ("t", array(json!({"type": "number"}), "times, s"))], &["kind", "s"], "scalar history"),
            object(vec![("kind", one_of(&["tensor"], "tensor")), ("stress", array(voigt(), "tensors")), ("t", array(json!({"type": "number"}), "times, s"))], &["kind", "stress"], "tensor history"),
            object(vec![("kind", one_of(&["superposed"], "superposed")), ("loads", load_history_schema()), ("unit", unit_schema())], &["kind", "loads", "unit"], "loads times unit stresses"),
            object(vec![("kind", one_of(&["wrench"], "wrench")), ("wrench", wrench_schema()), ("unit", unit_schema())], &["kind", "wrench", "unit"], "wrench times unit stresses"),
        ],
        "stress history at the point",
    )
}

fn study_props(with_history: bool) -> Vec<(&'static str, Value)> {
    let mut v = vec![
        ("material", material_schema()),
        ("marin", nullable(marin_schema())),
        ("kf", num_ge(1.0, "fatigue notch factor (1)")),
        ("mean", criterion()),
        ("knee", knee()),
        ("gate", num_ge(0.0, "rainflow hysteresis gate, MPa (0)")),
        ("target_repeats", num_gt(0.0, "passes of the history to survive (1e6)")),
        ("duration_s", nullable(num_gt(0.0, "duration of one pass, s"))),
        ("reduction", one_of(&["signed_von_mises", "max_principal", "critical_plane"], "multiaxial reduction")),
        ("sign", one_of(&["principal", "hydrostatic"], "sign rule of signed von Mises")),
        ("plane_step_deg", num_range(1.0, 45.0, "critical plane grid step, degrees (10)")),
    ];
    if with_history {
        v.push(("history", history_schema()));
    }
    v
}

fn j2_schema() -> Value {
    object(
        vec![("e", num_gt(0.0, "Young's modulus, MPa")), ("nu", num_range(-0.99, 0.499, "Poisson's ratio")), ("sy", num_gt(0.0, "yield stress, MPa")), ("h", num_ge(0.0, "isotropic plastic modulus, MPa"))],
        &["e", "nu", "sy"],
        "J2 material",
    )
}

fn plasticity_schema() -> Value {
    let bar = object(
        vec![
            ("type", one_of(&["bar"], "1D bar")),
            ("nodes", array(json!({"type": "number"}), "node x, mm")),
            ("elements", array(object(vec![("nodes", json!({"type": "array", "items": {"type": "integer", "minimum": 0}, "minItems": 2, "maxItems": 2})), ("area", num_gt(0.0, "mm²"))], &["nodes", "area"], "element"), "elements")),
            ("material", j2_schema()),
            ("supports", array(object(vec![("node", int_ge(0, "node")), ("value", num("prescribed displacement at λ = 1, mm"))], &["node"], "support"), "supports")),
            ("loads", array(object(vec![("node", int_ge(0, "node")), ("force", num("N at λ = 1"))], &["node", "force"], "load"), "loads")),
            ("wall", nullable(object(vec![("x", num("wall position, mm")), ("normal", num_range(-1.0, 1.0, "+1 or -1, into the allowed side")), ("penalty", num_gt(0.0, "N/mm"))], &["x", "normal", "penalty"], "rigid wall"))),
        ],
        &["type", "nodes", "elements", "material"],
        "bar model",
    );
    let plate = object(
        vec![
            ("type", one_of(&["plate"], "plane stress plate")),
            ("kind", one_of(&["q4", "q8"], "element type")),
            ("nodes", array(numbers(2, "x, y mm"), "nodes")),
            ("elements", array(array(json!({"type": "integer", "minimum": 0}), "node ids, corners counter clockwise then mid-sides"), "elements")),
            ("thickness", num_gt(0.0, "mm")),
            ("material", j2_schema()),
            ("supports", array(object(vec![("node", int_ge(0, "node")), ("dof", one_of(&["x", "y"], "dof")), ("value", num("prescribed displacement at λ = 1, mm"))], &["node", "dof"], "support"), "supports")),
            ("loads", array(object(vec![("node", int_ge(0, "node")), ("force", numbers(2, "N at λ = 1"))], &["node", "force"], "load"), "loads")),
            ("contact", nullable(object(vec![("point", numbers(2, "point on the plane, mm")), ("normal", numbers(2, "unit normal into the allowed side")), ("penalty", num_gt(0.0, "N/mm per node"))], &["point", "normal", "penalty"], "rigid plane"))),
        ],
        &["type", "kind", "nodes", "elements", "thickness", "material"],
        "plate model",
    );
    object(
        vec![
            ("model", any_of(vec![bar, plate], "model")),
            ("options", object(vec![("steps", int_ge(1, "load increments (10)")), ("max_iter", int_ge(1, "Newton iterations (25)")), ("tol", num_gt(0.0, "relative residual (1e-8)")), ("max_cuts", int_ge(0, "step halvings (8)"))], &[], "Newton options")),
            ("monitor", array(object(vec![("node", int_ge(0, "node")), ("dof", one_of(&["x", "y"], "dof"))], &["node"], "dof to follow"), "monitored dofs")),
        ],
        &["model"],
        "durability.plasticity parameters",
    )
}

fn law_schema() -> Value {
    any_of(
        vec![
            object(vec![("type", one_of(&["constant_velocity"], "v t")), ("velocity", num("rad/s or m/s"))], &["type", "velocity"], "constant velocity"),
            object(vec![("type", one_of(&["polynomial"], "Σ c_k t^k")), ("coeffs", json!({"type": "array", "items": {"type": "number"}, "minItems": 1}))], &["type", "coeffs"], "polynomial"),
            object(vec![("type", one_of(&["sine"], "sine")), ("amplitude", num("amplitude")), ("frequency_hz", num("Hz")), ("phase", num("rad")), ("offset", num("offset"))], &["type", "amplitude", "frequency_hz"], "sine"),
            object(vec![("type", one_of(&["table"], "table")), ("t", json!({"type": "array", "items": {"type": "number"}, "minItems": 2})), ("value", json!({"type": "array", "items": {"type": "number"}, "minItems": 2}))], &["type", "t", "value"], "cubic table"),
        ],
        "imposed motion law (from the assembly, at 0 for t = 0)",
    )
}

/// The mechanism JSON schema.
pub fn mechanism_schema() -> Value {
    object(
        vec![
            ("name", string("name")),
            ("gravity", numbers(3, "m/s², default [0, 0, -9.81]")),
            (
                "bodies",
                json!({"type": "array", "minItems": 1, "description": "rigid bodies", "items": object(
                    vec![
                        ("name", string("unique, not `ground`")),
                        ("mass", num_gt(0.0, "kg")),
                        ("inertia", json!({"type": "array", "items": {"type": "number"}, "minItems": 3, "maxItems": 6, "description": "about the centre of mass, body frame, kg m²: [ixx, iyy, izz] or [ixx, iyy, izz, ixy, iyz, izx]"})),
                        ("position", numbers(3, "centre of mass, world, m")),
                        ("orientation", nullable(numbers(4, "quaternion [w, x, y, z]"))),
                        ("velocity", numbers(3, "initial velocity, m/s")),
                        ("angular_velocity", numbers(3, "initial angular velocity, world, rad/s")),
                    ],
                    &["name", "mass", "inertia", "position"],
                    "body",
                )}),
            ),
            (
                "joints",
                array(
                    object(
                        vec![
                            ("name", string("unique")),
                            ("type", one_of(&["revolute", "prismatic", "spherical"], "joint type")),
                            ("body_a", string("body or `ground`")),
                            ("body_b", string("body or `ground`")),
                            ("point", numbers(3, "joint point, world at t = 0, m")),
                            ("axis", nullable(numbers(3, "joint axis, world at t = 0"))),
                        ],
                        &["name", "type", "body_a", "body_b", "point"],
                        "joint",
                    ),
                    "joints",
                ),
            ),
            ("motors", array(object(vec![("name", string("name")), ("joint", string("revolute or prismatic joint")), ("law", law_schema())], &["name", "joint", "law"], "motor"), "motors")),
        ],
        &["bodies", "joints"],
        "mechanism",
    )
}

fn motion_options_schema() -> Value {
    object(
        vec![
            ("t_end", num_gt(0.0, "end time, s")),
            ("dt", num_gt(0.0, "time step, s (1e-3)")),
            ("record_every", int_ge(1, "record every n steps (1)")),
            ("alpha", num_ge(0.0, "Baumgarte damping, 1/s (20)")),
            ("beta", num_ge(0.0, "Baumgarte stiffness, 1/s (20)")),
            ("tol", num_gt(0.0, "Newton tolerance (1e-10)")),
        ],
        &["t_end"],
        "motion options",
    )
}

/// `{id, summary, input, output}` for one command.
pub fn schema(id: &str) -> Option<Value> {
    let (summary, input, output) = match id {
        "durability.materials" => ("List the fatigue material presets with their sources.", object(vec![], &[], "no parameters"), open_object("{materials: [...]}")),
        "durability.sn_curve" => (
            "S-N curve of a material (Marin factors optional), strengths at 1e3..1e9 cycles, lives at given amplitudes.",
            object(vec![("material", material_schema()), ("marin", nullable(marin_schema())), ("knee", knee()), ("amplitudes", array(num_gt(0.0, "MPa"), "fully reversed amplitudes"))], &["material"], "durability.sn_curve parameters"),
            open_object("{material, verified, source, curve: {a, b, sf, n_e, se, s_1e3, su, endurance_limit}, marin, points, lives}"),
        ),
        "durability.marin" => {
            let mut p = marin_props();
            p.push(("su", num_gt(0.0, "ultimate strength, MPa")));
            p.push(("material", material_schema()));
            ("Marin factors ka..kf and their product.", object(p, &[], "durability.marin parameters (su or material)"), open_object("{ka, kb, kc, kd, ke, kf, k, warnings}"))
        }
        "durability.mean_stress" => (
            "Equivalent fully reversed amplitude and safety factor of one cycle (Goodman, Gerber, Soderberg, SWT).",
            object(
                vec![("material", material_schema()), ("marin", nullable(marin_schema())), ("criterion", criterion()), ("sa", num_ge(0.0, "amplitude, MPa")), ("sm", num("mean, MPa")), ("cycles", num_gt(0.0, "target life (default: the knee)"))],
                &["material", "criterion", "sa", "sm"],
                "durability.mean_stress parameters",
            ),
            open_object("{criterion, equivalent_amplitude, strength, cycles, safety_factor, yield_safety_factor}"),
        ),
        "durability.rainflow" => (
            "Rainflow count (ASTM E1049) of a history.",
            object(vec![("history", json!({"type": "array", "items": {"type": "number"}, "minItems": 2, "description": "samples"})), ("gate", num_ge(0.0, "hysteresis gate"))], &["history"], "durability.rainflow parameters"),
            open_object("{turning_points, cycles: [{range, mean, count, start, end}], histogram: [{range, count}], total_count}"),
        ),
        "durability.life" => (
            "Fatigue life and safety factor at a point: rainflow, mean stress correction, Miner.",
            object(study_props(true), &["material", "history"], "durability.life parameters"),
            open_object("{material, verified, curve, marin, cycles, cycle_count, damage_per_repeat, repeats_to_failure, seconds_to_failure, safety_factor, max_stress, yield_safety_factor, plane_normal, warnings}"),
        ),
        "durability.plasticity" => (
            "Nonlinear reference solve: bar or plane stress plate, J2 plasticity, Newton under load control, rigid plane contact.",
            plasticity_schema(),
            open_object("{converged, lambda, message, path: [{lambda, u, force, reaction, contact_force}], displacement, stresses, max_von_mises, max_plastic_strain, plastic_points}"),
        ),
        "motion.simulate" => (
            "Multibody motion study: positions, velocities, joint reactions, motor effort, energy.",
            object(vec![("mechanism", mechanism_schema()), ("options", motion_options_schema())], &["mechanism", "options"], "motion.simulate parameters"),
            open_object("{t, bodies, joints, motors, kinetic, potential, energy, motor_work, constraint_error, steps, warnings}"),
        ),
        "motion.loads" => {
            let mut fat = study_props(false);
            fat.retain(|(k, _)| *k != "history");
            (
                "Run a motion study and export one joint's wrench history as fatigue loads; with `unit` and `fatigue`, run the fatigue study on it.",
                object(
                    vec![
                        ("mechanism", mechanism_schema()),
                        ("options", motion_options_schema()),
                        ("joint", string("joint name")),
                        ("side", one_of(&["a", "b"], "body of the joint that receives the wrench (b)")),
                        ("with_motor", boolean("add the motor effort of a driven joint (true)")),
                        ("unit", unit_schema()),
                        ("fatigue", object(fat, &["material"], "durability.life parameters without history")),
                    ],
                    &["mechanism", "options", "joint"],
                    "motion.loads parameters",
                ),
                open_object("{wrench, loads, fatigue?, warnings}"),
            )
        }
        "motion.schema" => ("The mechanism JSON schema.", object(vec![], &[], "no parameters"), open_object("JSON schema")),
        _ => return None,
    };
    Some(json!({"id": id, "summary": summary, "input": input, "output": output}))
}

/// Every command schema.
pub fn schemas() -> Value {
    Value::Array(COMMANDS.iter().filter_map(|c| schema(c)).collect())
}
