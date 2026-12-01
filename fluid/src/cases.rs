//! Validation cases shared by the tests and `examples/validate.rs`, with their reference data.

use crate::geometry::Shape;
use crate::lattice::CS2;
use crate::solver::{Collision, Config, Face, Profile, Solver};

/// Ghia, Ghia and Shin (1982), Table I: u on the vertical centreline, `(y, u/U)`, for
/// Re 100, 400 and 1000 (columns), 2D square cavity, lid at y = 1 moving in +x.
pub const GHIA_U: [(f64, [f64; 3]); 17] = [
    (1.0000, [1.00000, 1.00000, 1.00000]),
    (0.9766, [0.84123, 0.75837, 0.65928]),
    (0.9688, [0.78871, 0.68439, 0.57492]),
    (0.9609, [0.73722, 0.61756, 0.51117]),
    (0.9531, [0.68717, 0.55892, 0.46604]),
    (0.8516, [0.23151, 0.29093, 0.33304]),
    (0.7344, [0.00332, 0.16256, 0.18719]),
    (0.6172, [-0.13641, 0.02135, 0.05702]),
    (0.5000, [-0.20581, -0.11477, -0.06080]),
    (0.4531, [-0.21090, -0.17119, -0.10648]),
    (0.2813, [-0.15662, -0.32726, -0.27805]),
    (0.1719, [-0.10150, -0.24299, -0.38289]),
    (0.1016, [-0.06434, -0.14612, -0.29730]),
    (0.0703, [-0.04775, -0.10338, -0.22220]),
    (0.0625, [-0.04192, -0.09266, -0.20196]),
    (0.0547, [-0.03717, -0.08186, -0.18109]),
    (0.0000, [0.00000, 0.00000, 0.00000]),
];

/// Ghia, Ghia and Shin (1982), Table II: v on the horizontal centreline, `(x, v/U)`.
pub const GHIA_V: [(f64, [f64; 3]); 17] = [
    (1.0000, [0.00000, 0.00000, 0.00000]),
    (0.9688, [-0.05906, -0.12146, -0.21388]),
    (0.9609, [-0.07391, -0.15663, -0.27669]),
    (0.9531, [-0.08864, -0.19254, -0.33714]),
    (0.9453, [-0.10313, -0.22847, -0.39188]),
    (0.9063, [-0.16914, -0.23827, -0.51550]),
    (0.8594, [-0.22445, -0.44993, -0.42665]),
    (0.8047, [-0.24533, -0.38598, -0.31966]),
    (0.5000, [0.05454, 0.05186, 0.02526]),
    (0.2344, [0.17527, 0.30174, 0.32235]),
    (0.2266, [0.17507, 0.30203, 0.33075]),
    (0.1563, [0.16077, 0.28124, 0.37095]),
    (0.0938, [0.12317, 0.22965, 0.32627]),
    (0.0781, [0.10890, 0.20920, 0.30353]),
    (0.0703, [0.10091, 0.19713, 0.29012]),
    (0.0625, [0.09233, 0.18360, 0.27485]),
    (0.0000, [0.00000, 0.00000, 0.00000]),
];

/// Result of a cavity run against Ghia et al.
#[derive(Clone, Debug)]
pub struct CavityResult {
    pub steps: u64,
    pub converged: bool,
    /// Largest |ours - Ghia| / U over the 15 interior points of both centrelines.
    pub max_error: f64,
    /// RMS of the same.
    pub rms_error: f64,
    /// Per point `(coordinate, Ghia, ours)` for u then v.
    pub u: Vec<(f64, f64, f64)>,
    pub v: Vec<(f64, f64, f64)>,
}

/// 2D lid-driven cavity at `re` (100, 400 or 1000) on `n x n` cells, in the x-z plane with one
/// periodic cell in y (so the 2D benchmark is solved exactly by the 3D code). Lid at +z moving
/// in +x at `u_lid` (lattice).
pub fn cavity(n: usize, re: f64, u_lid: f64, collision: Collision, max_steps: u64) -> CavityResult {
    let col = match re as i64 {
        100 => 0,
        400 => 1,
        1000 => 2,
        _ => panic!("Ghia data exist for Re 100, 400, 1000"),
    };
    let tau = 3.0 * u_lid * n as f64 / re + 0.5;
    let wall = Face::Wall { velocity: [0.0; 3] };
    let cfg = Config {
        dims: [n, 1, n],
        tau,
        collision,
        smagorinsky: None,
        body_force: [0.0; 3],
        faces: [
            wall,
            wall,
            Face::Periodic,
            Face::Periodic,
            wall,
            Face::Wall {
                velocity: [u_lid, 0.0, 0.0],
            },
        ],
    };
    let mut s = Solver::new(cfg).expect("cavity set-up");
    let (steps, converged) = s.run_to_steady(max_steps, 1000, 1e-7);
    let nf = n as f64;
    let mid = 0.5 * nf - 0.5;
    let (mut worst, mut sq, mut cnt) = (0.0f64, 0.0, 0.0);
    let mut u = vec![];
    let mut v = vec![];
    for &(y, r) in &GHIA_U[1..16] {
        let ours = s.sample([mid, 0.0, y * nf - 0.5])[1] / u_lid;
        let e = (ours - r[col]).abs();
        worst = worst.max(e);
        sq += e * e;
        cnt += 1.0;
        u.push((y, r[col], ours));
    }
    for &(x, r) in &GHIA_V[1..16] {
        let ours = s.sample([x * nf - 0.5, 0.0, mid])[3] / u_lid;
        let e = (ours - r[col]).abs();
        worst = worst.max(e);
        sq += e * e;
        cnt += 1.0;
        v.push((x, r[col], ours));
    }
    CavityResult {
        steps,
        converged,
        max_error: worst,
        rms_error: (sq / cnt).sqrt(),
        u,
        v,
    }
}

/// Result of the Schafer-Turek 2D-1 run.
#[derive(Clone, Debug)]
pub struct CylinderResult {
    pub steps: u64,
    pub converged: bool,
    pub cd: f64,
    pub cl: f64,
    /// Pressure difference front to back of the cylinder, Pa (benchmark units).
    pub dp: f64,
    pub cells: usize,
}

/// Schafer and Turek (1996) benchmark 2D-1: channel 2.2 x 0.41 m, cylinder D = 0.1 m centred at
/// (0.2, 0.2), parabolic inflow with mean 0.2 m/s, nu = 1e-3, Re 20. `d` cells per diameter
/// (the channel is 22 d by 4.1 d; use a multiple of 10), `u_max` the inflow peak (lattice).
/// Solved in the x-z plane with one periodic cell in y; the cylinder is voxelised by cell centre.
///
/// `interpolated` uses Bouzidi's interpolated bounce-back with the exact circle instead of
/// halfway bounce-back on the voxels.
pub fn schafer_turek_2d1(
    d: usize,
    u_max: f64,
    collision: Collision,
    interpolated: bool,
    max_steps: u64,
) -> CylinderResult {
    let df = d as f64;
    let nx = 22 * d;
    let nz = (4.1 * df).round() as usize;
    let u_mean = 2.0 / 3.0 * u_max;
    let nu = u_mean * df / 20.0;
    let tau = 3.0 * nu + 0.5;
    let wall = Face::Wall { velocity: [0.0; 3] };
    let cfg = Config {
        dims: [nx, 1, nz],
        tau,
        collision,
        smagorinsky: None,
        body_force: [0.0; 3],
        faces: [
            Face::Velocity {
                velocity: [u_max, 0.0, 0.0],
                profile: Profile::Parabolic,
            },
            Face::Pressure { density: 1.0 },
            Face::Periodic,
            Face::Periodic,
            wall,
            wall,
        ],
    };
    let mut s = Solver::new(cfg).expect("cylinder set-up");
    let (cx, cz, r) = (2.0 * df, 2.0 * df, 0.5 * df);
    for k in 0..nz {
        for i in 0..nx {
            let (x, z) = (i as f64 + 0.5 - cx, k as f64 + 0.5 - cz);
            if x * x + z * z <= r * r {
                s.set_solid(i, 0, k, true);
            }
        }
    }
    if interpolated {
        // Cell coordinates: cell i has its centre at i, so the circle's centre is at c - 1/2.
        let circle = [Shape::Cylinder {
            center: [cx - 0.5, 0.0, cz - 0.5],
            axis: [0.0, 1.0, 0.0],
            radius: r,
            length: None,
        }];
        s.set_wall_distance(|p, dir| circle[0].ray_hit(p, dir).filter(|t| *t <= 1.0));
    }
    let h = nz as f64;
    s.init(|i, _, k| {
        let (x, z) = (i as f64 + 0.5 - cx, k as f64 + 0.5 - cz);
        if x * x + z * z <= r * r {
            return (1.0, [0.0; 3]);
        }
        let sz = k as f64 + 0.5;
        (1.0, [u_max * 4.0 * sz * (h - sz) / (h * h), 0.0, 0.0])
    });
    let (steps, converged) = s.run_to_steady(max_steps, 500, 1e-7);
    // Average the force over a few steps (the momentum exchange has a small step-to-step ripple).
    let mut f = [0.0; 3];
    let avg = 100;
    for _ in 0..avg {
        s.step();
        let g = s.force();
        f[0] += g[0] / avg as f64;
        f[2] += g[2] / avg as f64;
    }
    let cd = 2.0 * f[0] / (u_mean * u_mean * df);
    let cl = 2.0 * f[2] / (u_mean * u_mean * df);
    // Pressure at (0.15, 0.2) and (0.25, 0.2), on the cylinder's surface: read in the first fluid
    // cell in front of and behind it (half a cell off), averaged over the two rows about z = 0.2.
    let (i_f, i_b, k) = ((3 * d) / 2 - 1, (5 * d) / 2, 2 * d);
    let pf = 0.5 * (s.density(i_f, 0, k - 1) + s.density(i_f, 0, k));
    let pb = 0.5 * (s.density(i_b, 0, k - 1) + s.density(i_b, 0, k));
    let scale = 0.2 / u_mean; // m/s per lattice velocity, rho = 1 kg/m3
    let dp = (pf - pb) * CS2 * scale * scale;
    CylinderResult {
        steps,
        converged,
        cd,
        cl,
        dp,
        cells: nx * nz,
    }
}

/// Schiller and Naumann (1933) drag correlation for a sphere, Re < 800.
pub fn schiller_naumann(re: f64) -> f64 {
    24.0 / re * (1.0 + 0.15 * re.powf(0.687))
}

// ------------------------------------------------------------------------------------------
// Case templates (docs/fluid/CASE.md, Templates). Each returns a full case the app can edit
// and pass to `validate`, `estimate`, `run` or `start`.

use serde_json::{Value, json};

use crate::EngineError;

fn p_f64(p: &Value, k: &str, d: f64) -> Result<f64, EngineError> {
    match p.get(k) {
        None | Some(Value::Null) => Ok(d),
        Some(v) => v
            .as_f64()
            .ok_or_else(|| EngineError::new("bad_params", format!("{k}: expected a number"))),
    }
}

fn p_str<'a>(p: &'a Value, k: &str, d: &'a str) -> Result<&'a str, EngineError> {
    match p.get(k) {
        None | Some(Value::Null) => Ok(d),
        Some(v) => v
            .as_str()
            .ok_or_else(|| EngineError::new("bad_params", format!("{k}: expected a string"))),
    }
}

fn p_vec3(p: &Value, k: &str, d: [f64; 3]) -> Result<[f64; 3], EngineError> {
    match p.get(k) {
        None | Some(Value::Null) => Ok(d),
        Some(v) => serde_json::from_value(v.clone())
            .map_err(|_| EngineError::new("bad_params", format!("{k}: expected [x, y, z]"))),
    }
}

/// Index of the coordinate axis `v` points along; an error when it is not axis aligned.
fn axis_index(v: [f64; 3], what: &str) -> Result<(usize, f64), EngineError> {
    let n = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    for a in 0..3 {
        if n > 0.0 && (v[a].abs() / n - 1.0).abs() < 1e-9 {
            return Ok((a, v[a].signum()));
        }
    }
    Err(EngineError::new(
        "bad_params",
        format!("{what} must lie along x, y or z for this template (edit the case for other directions)"),
    ))
}

/// The templates and their parameters.
pub fn templates() -> Value {
    json!([
        {"name": "propeller_bench", "description": "Propeller on a static thrust bench: loads, CT, CP, FM and far-field noise (FW-H on a permeable cylinder). Pass `compare` for two propellers side by side (two separate runs).",
         "params": {"mesh": "mesh reference: {\"path\": \"prop.stl\"} | {\"stl_ascii\": ...} | {\"vertices\", \"triangles\"} (mm, hub at the origin, axis along `axis`); default a two-blade test rotor made of pitched plates",
                    "transform": "mesh transform (default none)", "rpm": 6000, "diameter_mm": 127, "blades": 2, "axis": [0, 0, 1],
                    "thrust_direction": "default `axis`", "cells_per_diameter": 32, "levels": 2, "revolutions": 4, "backend": "auto",
                    "observer_distance_m": 1.0, "observer_angles_deg": [135, 90], "acoustics": true, "fluid": "air",
                    "slice": "true: a mid-plane slice through the rotor axis (velocity, pressure, vorticity), live during the run",
                    "compare": "[{overrides for prop A}, {overrides for prop B}] returns {\"cases\": [a, b]}"}},
        {"name": "external_aero", "description": "Body in a wind or water tunnel: drag, lift, cD, cL, wake slice.",
         "params": {"geometry": "shape or list of shapes (mm); default a 50 mm sphere", "velocity": 10.0, "direction": [1, 0, 0],
                    "cells_per_length": 16, "reference_area_mm2": "default the frontal area of the bounding box", "fluid": "air",
                    "refine": false, "flow_throughs": 2.0, "backend": "auto"}},
        {"name": "channel", "description": "Internal flow: plates (2D), square duct or round pipe. Pressure drop, velocity profile.",
         "params": {"kind": "plates | duct | pipe", "length_mm": 200, "height_mm": 20, "mean_velocity": 0.05, "fluid": "water",
                    "cells_across": 20, "flow_throughs": 3.0, "backend": "auto"}},
        {"name": "cooling", "description": "Forced convection over a heated block: heat flow, outlet temperature (CPU only).",
         "params": {"block_mm": [20, 20, 10], "block_c": 60, "inlet_c": 25, "velocity": 0.2, "fluid": "air", "cells_per_block": 20,
                    "flow_throughs": 2.0}}
    ])
}

/// Builds a template case from its parameters.
pub fn template(name: &str, p: &Value) -> Result<Value, EngineError> {
    match name {
        "propeller_bench" => propeller_bench(p),
        "external_aero" => external_aero(p),
        "channel" => channel(p),
        "cooling" => cooling(p),
        _ => Err(EngineError::new(
            "unknown_template",
            format!("unknown template {name} (propeller_bench, external_aero, channel, cooling)"),
        )),
    }
}

/// Inline test rotor of `blades` pitched plates on a box hub (mm), hub at the origin, axis +z.
/// A plate pitched by `pitch_deg` about its span axis; blade `k` turned by `k * 360 / blades`.
pub fn test_rotor(diameter_mm: f64, blades: usize, pitch_deg: f64) -> Value {
    let r = 0.5 * diameter_mm;
    // Fat blades, so that a coarse test grid still resolves them (about 0.3 r chord, 0.1 r thick).
    let (r0, chord, thick) = (0.15 * r, 0.3 * r, 0.1 * r);
    let (pc, ps) = (pitch_deg.to_radians().cos(), pitch_deg.to_radians().sin());
    let mut v: Vec<[f64; 3]> = vec![];
    let mut t: Vec<[u32; 3]> = vec![];
    // Hub: a short box.
    let hub = 0.15 * r;
    let add_box = |corners: [[f64; 3]; 8], v: &mut Vec<[f64; 3]>, t: &mut Vec<[u32; 3]>| {
        let b = v.len() as u32;
        v.extend_from_slice(&corners);
        // Faces of the box with outward winding (corners indexed by bits x, y, z).
        let quads = [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]];
        for q in quads {
            t.push([b + q[0], b + q[1], b + q[2]]);
            t.push([b + q[0], b + q[2], b + q[3]]);
        }
    };
    let corner = |x: f64, y: f64, z: f64| [x, y, z];
    let mut hubc = [[0.0; 3]; 8];
    for (i, c) in hubc.iter_mut().enumerate() {
        *c = corner(
            if i & 1 == 0 { -hub } else { hub },
            if i & 2 == 0 { -hub } else { hub },
            if i & 4 == 0 { -0.6 * hub } else { 0.6 * hub },
        );
    }
    add_box(hubc, &mut v, &mut t);
    for k in 0..blades {
        let th = 2.0 * std::f64::consts::PI * k as f64 / blades as f64;
        let (c, s) = (th.cos(), th.sin());
        let mut cs = [[0.0; 3]; 8];
        for (i, out) in cs.iter_mut().enumerate() {
            // Local frame: span along x, chord along y, thickness along z, pitched about x.
            let xl = if i & 1 == 0 { r0 } else { r };
            let yl = if i & 2 == 0 { -0.5 * chord } else { 0.5 * chord };
            let zl = if i & 4 == 0 { -0.5 * thick } else { 0.5 * thick };
            let (yp, zp) = (yl * pc - zl * ps, yl * ps + zl * pc);
            *out = [xl * c - yp * s, xl * s + yp * c, zp];
        }
        add_box(cs, &mut v, &mut t);
    }
    json!({"vertices": v, "triangles": t})
}

fn propeller_one(p: &Value) -> Result<Value, EngineError> {
    let d = p_f64(p, "diameter_mm", 127.0)?;
    let rpm = p_f64(p, "rpm", 6000.0)?;
    let blades = p_f64(p, "blades", 2.0)? as usize;
    let axis = p_vec3(p, "axis", [0.0, 0.0, 1.0])?;
    let thrust = p_vec3(p, "thrust_direction", axis)?;
    let (ai, sign) = axis_index(thrust, "thrust_direction")?;
    axis_index(axis, "axis")?;
    let cpd = p_f64(p, "cells_per_diameter", 32.0)?;
    let levels = p_f64(p, "levels", 2.0)? as usize;
    let revs = p_f64(p, "revolutions", 4.0)?;
    let dist = p_f64(p, "observer_distance_m", 1.0)? * 1000.0;
    let angles: Vec<f64> = match p.get("observer_angles_deg") {
        Some(v) => serde_json::from_value(v.clone())
            .map_err(|_| EngineError::new("bad_params", "observer_angles_deg: expected numbers"))?,
        None => vec![135.0, 90.0],
    };
    if !(d > 0.0 && cpd >= 4.0 && blades >= 1) {
        return Err(EngineError::new("bad_params", "diameter_mm must be positive, cells_per_diameter at least 4, blades at least 1"));
    }
    let mesh = match p.get("mesh") {
        Some(m) => m.clone(),
        None => test_rotor(d, blades, 20.0),
    };
    // A hover wake takes several revolutions to settle: average the last 40 % of the run
    // (at most what follows a 1.5 revolution start).
    let averaged = (0.4 * revs).min(revs - 1.5).max(0.5).min(revs);
    let geometry = json!({"type": "mesh", "mesh": mesh, "transform": p.get("transform").cloned().unwrap_or(json!({}))});
    // Domain: 7 D across and 14 D along the axis, the wake (opposite the thrust) 11 D long and
    // 3 D ahead, so the hover jet and its starting vortex leave through a far-field face well
    // away from the rotor instead of stagnating and recirculating into it (a 4 D by 6 D box
    // did, after about 9 revolutions). The extra volume is level 0 cells, about 2 % of the
    // cost at 5 levels. A 1.5 D absorbing layer lines every face (see `domain.sponge`).
    let (across, wake, ahead) = (7.0, 11.0, 3.0);
    let mut size = [across * d; 3];
    size[ai] = (wake + ahead) * d;
    let mut origin = [-0.5 * across * d; 3];
    origin[ai] = if sign > 0.0 { -wake * d } else { -ahead * d };
    let finest = d / cpd;
    // Snap the domain to whole coarse cells.
    let coarse = finest * (1u64 << levels) as f64;
    for a in 0..3 {
        let n = (size[a] / coarse).ceil();
        let grow = n * coarse - size[a];
        size[a] += grow;
        origin[a] -= 0.5 * grow;
    }
    let mut observers = vec![];
    let radial = (ai + 1) % 3;
    for a in &angles {
        let th = a.to_radians();
        let mut pos = [0.0; 3];
        pos[ai] = sign * dist * th.cos();
        pos[radial] = dist * th.sin();
        observers.push(json!({"name": format!("{} m at {a} deg", dist / 1000.0), "position": pos, "frame": "domain"}));
    }
    let name = p_str(p, "name", "propeller")?;
    let mut case = json!({
        "name": name,
        "template": "propeller_bench",
        "units": "mm",
        "fluid": p.get("fluid").cloned().unwrap_or(json!("air")),
        "domain": {"size": size, "origin": origin, "cell": finest, "faces": {"default": "far_field"},
                   "sponge": {"thickness": 1.5 * d, "velocity": "mean"}},
        "refinement": {"type": "auto", "levels": levels, "margin_cells": 12},
        "bodies": [{
            "name": name,
            "geometry": geometry,
            "motion": {"type": "rotation", "rpm": rpm, "axis": axis, "center": [0, 0, 0], "spin_up_revolutions": 1.0},
            "outputs": {"thrust_direction": thrust, "rotor": {"diameter": d, "blades": blades}}
        }],
        "run": {"duration": {"revolutions": revs}, "mach": 0.1, "les": "auto", "backend": p_str(p, "backend", "auto")?,
                "averaging": {"last_revolutions": averaged}}
    });
    if p.get("slice").and_then(Value::as_bool).unwrap_or(true) {
        // The plane holding the rotor axis and the observers' radial direction, through the hub.
        let normal = ["x", "y", "z"][(ai + 2) % 3];
        case["probes"] = json!([{"type": "plane", "name": "mid plane", "axis": normal, "at": 0.0, "quantities": ["velocity", "pressure", "vorticity"]}]);
        case["run"]["live"] = json!({"every_s": 2.0});
    }
    if levels == 0 {
        case.as_object_mut().map(|o| o.remove("refinement"));
    }
    if p.get("acoustics").and_then(Value::as_bool).unwrap_or(true) {
        // `open_cylinder` (default): 0.3 D ahead of the disc, 1.2 D down the wake, open where the
        // wake leaves, so the wake's turbulent flux is not counted as sound and the rays to
        // observers down to about 25 deg off the wake axis still cross the side.
        // `closed_cylinder`: the closed 0.6 D cylinder (the wake crosses its downstream cap).
        // `solid`: FW-H on the blades themselves (loading and thickness noise only).
        let tn = (thrust[0] * thrust[0] + thrust[1] * thrust[1] + thrust[2] * thrust[2]).sqrt();
        let t = thrust.map(|v| v / tn);
        // `all`: the three in one run, each reported on its own (`separate`).
        let one = |k: &str| -> Result<Value, EngineError> {
            Ok(match k {
                "open_cylinder" => json!({"type": "permeable_cylinder", "name": "FW-H open cylinder",
                    "center": t.map(|v| -0.45 * d * v), "axis": thrust, "radius": 0.6 * d, "length": 1.5 * d, "caps": "end"}),
                "closed_cylinder" => json!({"type": "permeable_cylinder", "name": "FW-H cylinder", "center": [0, 0, 0], "axis": thrust, "radius": 0.6 * d, "length": 0.6 * d}),
                "solid" => json!({"type": "solid", "body": name}),
                other => return Err(EngineError::new("bad_params", format!("fwh: {other} (expected open_cylinder, closed_cylinder, solid or all)"))),
            })
        };
        let kind = p_str(p, "fwh", "open_cylinder")?;
        let surfaces = if kind == "all" {
            vec![one("open_cylinder")?, one("closed_cylinder")?, one("solid")?]
        } else {
            vec![one(&kind)?]
        };
        case["acoustics"] = json!({
            "surfaces": surfaces,
            "separate": kind == "all",
            "observers": observers,
            "harmonics": 5
        });
    }
    Ok(case)
}

fn merge(base: &Value, over: &Value) -> Value {
    let mut out = base.clone();
    if let (Some(o), Some(v)) = (out.as_object_mut(), over.as_object()) {
        for (k, x) in v {
            o.insert(k.clone(), x.clone());
        }
    }
    out
}

/// Propeller bench. With `compare: [a, b]`, two cases built from the shared parameters and
/// each override: two separate runs, so the propellers do not disturb each other's inflow or
/// mask each other's noise, and each gets the finest grid around itself.
fn propeller_bench(p: &Value) -> Result<Value, EngineError> {
    match p.get("compare") {
        None | Some(Value::Null) => propeller_one(p),
        Some(Value::Array(list)) if list.len() == 2 => {
            let mut cases = vec![];
            for (i, o) in list.iter().enumerate() {
                let mut q = merge(p, o);
                q.as_object_mut().map(|m| m.remove("compare"));
                if o.get("name").is_none() {
                    q["name"] = json!(format!("propeller {}", ["A", "B"][i]));
                }
                cases.push(propeller_one(&q)?);
            }
            Ok(json!({"cases": cases, "compare": "two separate runs on identical domains; compare the `bodies` and `acoustics` blocks of the two results"}))
        }
        Some(_) => Err(EngineError::new("bad_params", "compare: expected two override objects")),
    }
}

fn external_aero(p: &Value) -> Result<Value, EngineError> {
    let geometry = p
        .get("geometry")
        .cloned()
        .unwrap_or(json!({"type": "sphere", "center": [0, 0, 0], "radius": 25.0}));
    let g: crate::case::Geometry = serde_json::from_value(geometry.clone())
        .map_err(|e| EngineError::new("bad_params", format!("geometry: {e}")))?;
    let (lo, hi) = crate::case::geometry_bounds(&g)
        .ok_or_else(|| EngineError::new("bad_params", "geometry: needs bounded shapes"))?;
    let dir = p_vec3(p, "direction", [1.0, 0.0, 0.0])?;
    let (ai, sign) = axis_index(dir, "direction")?;
    let u = p_f64(p, "velocity", 10.0)?;
    let ext = [0, 1, 2].map(|a| hi[a] - lo[a]);
    let l = ext.iter().copied().fold(0.0, f64::max);
    let cpl = p_f64(p, "cells_per_length", 16.0)?;
    let cell = l / cpl;
    let c = [0, 1, 2].map(|a| 0.5 * (lo[a] + hi[a]));
    let mut origin = [0, 1, 2].map(|a| c[a] - 0.5 * ext[a] - 3.0 * l);
    let mut size = [0, 1, 2].map(|a| ext[a] + 6.0 * l);
    // Along the flow: 3 L ahead, 8 L behind.
    size[ai] = ext[ai] + 11.0 * l;
    origin[ai] = if sign > 0.0 { lo[ai] - 3.0 * l } else { lo[ai] - 8.0 * l };
    let area = p_f64(p, "reference_area_mm2", ext[(ai + 1) % 3] * ext[(ai + 2) % 3])?;
    let mut velocity = [0.0; 3];
    velocity[ai] = sign * u;
    let names = ["x_min", "x_max", "y_min", "y_max", "z_min", "z_max"];
    let (inlet, outlet) = if sign > 0.0 { (names[2 * ai], names[2 * ai + 1]) } else { (names[2 * ai + 1], names[2 * ai]) };
    let mut faces = json!({"default": "slip"});
    faces[inlet] = json!({"type": "inlet", "velocity": velocity});
    faces[outlet] = json!({"type": "outlet", "pressure": 0.0});
    let mut wake_axis = ["x", "y", "z"][(ai + 2) % 3];
    if ai == 2 {
        wake_axis = "y";
    }
    let mut case = json!({
        "name": p_str(p, "name", "external aero")?,
        "template": "external_aero",
        "units": "mm",
        "fluid": p.get("fluid").cloned().unwrap_or(json!("air")),
        "domain": {"size": size, "origin": origin, "cell": cell, "faces": faces},
        "bodies": [{"name": "body", "geometry": geometry, "outputs": {"reference": {"area": area, "length": l}}}],
        "probes": [{"type": "plane", "name": "mid plane", "axis": wake_axis, "at": c[["x", "y", "z"].iter().position(|x| *x == wake_axis).unwrap_or(1)]}],
        "run": {"duration": {"flow_throughs": p_f64(p, "flow_throughs", 2.0)?}, "mach": 0.1, "les": "auto", "backend": p_str(p, "backend", "auto")?,
                "live": {"every_s": 2.0}}
    });
    if p.get("refine").and_then(Value::as_bool).unwrap_or(false) {
        case["refinement"] = json!({"type": "auto", "levels": 2, "margin_cells": 12});
        case["domain"]["cell"] = json!(cell);
    }
    Ok(case)
}

fn channel(p: &Value) -> Result<Value, EngineError> {
    let kind = p_str(p, "kind", "plates")?;
    let len = p_f64(p, "length_mm", 200.0)?;
    let h = p_f64(p, "height_mm", 20.0)?;
    let um = p_f64(p, "mean_velocity", 0.05)?;
    let n = p_f64(p, "cells_across", 20.0)?;
    let cell = h / n;
    let ft = p_f64(p, "flow_throughs", 3.0)?;
    let mut case = json!({
        "name": p_str(p, "name", "channel")?,
        "template": "channel",
        "units": "mm",
        "fluid": p.get("fluid").cloned().unwrap_or(json!("water")),
        "run": {"duration": {"flow_throughs": ft}, "mach": 0.05, "les": "off", "backend": p_str(p, "backend", "auto")?,
                "averaging": {"last_fraction": 0.2}, "convergence": {"tolerance": 1e-7, "check_every": 200}},
        "probes": [
            {"type": "line", "name": "profile at 3/4 length", "from": [0.25 * len, 0.0, -0.5 * h + 0.5 * cell], "to": [0.25 * len, 0.0, 0.5 * h - 0.5 * cell], "points": n as usize, "quantities": ["velocity"]},
            {"type": "point", "name": "centre", "position": [0.0, 0.0, 0.0], "quantities": ["velocity", "pressure"]}
        ]
    });
    match kind {
        "plates" => {
            case["domain"] = json!({
                "size": [len, cell, h], "cell": cell,
                "faces": {"x_min": {"type": "inlet", "velocity": [1.5 * um, 0, 0], "profile": "parabolic"}, "x_max": {"type": "outlet", "pressure": 0},
                          "y_min": "periodic", "y_max": "periodic", "z_min": "wall", "z_max": "wall"}
            });
        }
        "duct" => {
            case["domain"] = json!({
                "size": [len, h, h], "cell": cell,
                "faces": {"x_min": {"type": "inlet", "velocity": [2.096 * um, 0, 0], "profile": "parabolic"}, "x_max": {"type": "outlet", "pressure": 0},
                          "default": "wall"}
            });
        }
        "pipe" => {
            let w = h + 2.0 * cell;
            case["domain"] = json!({
                "size": [len, w, w], "cell": cell,
                "faces": {"x_min": {"type": "inlet", "velocity": [um, 0, 0]}, "x_max": {"type": "outlet", "pressure": 0}, "default": "wall"}
            });
            case["bodies"] = json!([{"name": "pipe wall", "inside_out": true, "geometry": {"type": "cylinder", "center": [0, 0, 0], "axis": [1, 0, 0], "radius": 0.5 * h}, "outputs": {"loads": false}}]);
        }
        _ => return Err(EngineError::new("bad_params", "kind: plates, duct or pipe")),
    }
    Ok(case)
}

fn cooling(p: &Value) -> Result<Value, EngineError> {
    let b = p_vec3(p, "block_mm", [20.0, 20.0, 10.0])?;
    let tb = p_f64(p, "block_c", 60.0)?;
    let tin = p_f64(p, "inlet_c", 25.0)?;
    // The D3Q7 temperature solver wants a cell Peclet number u dx / alpha under about 10:
    // 0.2 m/s of air on 1 mm cells is 9.
    let u = p_f64(p, "velocity", 0.2)?;
    let n = p_f64(p, "cells_per_block", 20.0)?;
    let l = b[0].max(b[1]);
    let cell = l / n;
    let size = [b[0] + 8.0 * l, b[1] + 4.0 * l, b[2] + 3.0 * l];
    let origin = [-2.0 * l - 0.5 * b[0], -0.5 * size[1], -0.5 * size[2]];
    Ok(json!({
        "name": p_str(p, "name", "cooling")?,
        "template": "cooling",
        "units": "mm",
        "fluid": p.get("fluid").cloned().unwrap_or(json!({"preset": "air", "temperature_c": tin})),
        "domain": {"size": size, "origin": origin, "cell": cell,
                   "faces": {"x_min": {"type": "inlet", "velocity": [u, 0, 0]}, "x_max": {"type": "outlet", "pressure": 0}, "default": "slip"}},
        "bodies": [{"name": "block", "geometry": {"type": "box", "min": [-0.5 * b[0], -0.5 * b[1], -0.5 * b[2]], "max": [0.5 * b[0], 0.5 * b[1], 0.5 * b[2]]},
                    "temperature_c": tb, "outputs": {"reference": {"area": b[1] * b[2], "length": b[0]}}}],
        "thermal": {"inlet_c": tin},
        "run": {"duration": {"flow_throughs": p_f64(p, "flow_throughs", 2.0)?}, "mach": 0.1, "les": "auto", "backend": "cpu"}
    }))
}
