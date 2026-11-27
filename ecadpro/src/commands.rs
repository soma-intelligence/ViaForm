//! The `ecad.*` commands: JSON in, JSON out, each with a published JSON Schema for its input
//! (checked before anything runs) and its output.
//!
//! | Command | Does |
//! |---|---|
//! | `ecad.stackup.templates` | lists the built-in fab stackups, or returns one |
//! | `ecad.stackup.validate` | checks a stackup (errors and warnings) |
//! | `ecad.stackup.eval` | Dk/Df of every dielectric at a frequency, layer depths |
//! | `ecad.impedance.calc` | Z0 / Zdiff, eeff, delay of a line (formula, solver or both) |
//! | `ecad.impedance.solve` | width or gap for a target impedance |
//! | `ecad.impedance.section` | 2D field solver on any rectangle cross-section |
//! | `ecad.diffpair.check` | checks a routed differential pair against its rule |
//! | `ecad.length.report` | lengths, delays and matched-group deviations |
//! | `ecad.length.tune` | meanders the short nets of a group to its target |
//!
//! Stateless: every call carries its stackup (or a template name) and geometry.

use std::fmt;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::diffpair;
use crate::impedance::{self, Geometry, LineKind, Method, Variable, solver};
use crate::length::{self, DelayModel, Group, Net};
use crate::meander;
use crate::schema::{self, *};
use crate::stackup::{self, DEFAULT_FREQ_HZ, Stackup};

pub const COMMANDS: [&str; 9] = [
    "ecad.stackup.templates",
    "ecad.stackup.validate",
    "ecad.stackup.eval",
    "ecad.impedance.calc",
    "ecad.impedance.solve",
    "ecad.impedance.section",
    "ecad.diffpair.check",
    "ecad.length.report",
    "ecad.length.tune",
];

/// A failed command: a message, and the schema violations when the input was malformed.
#[derive(Debug, Clone, PartialEq)]
pub struct CommandError {
    pub message: String,
    pub details: Vec<String>,
}

impl CommandError {
    fn new(message: impl Into<String>) -> Self {
        CommandError {
            message: message.into(),
            details: Vec::new(),
        }
    }
    /// `{"error": message, "details": [...]}`.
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

type Res = Result<Value, CommandError>;

/// Run one command.
pub fn run(id: &str, params: &Value) -> Res {
    let s = schema(id).ok_or_else(|| {
        CommandError::new(format!(
            "unknown command `{id}` (known: {})",
            COMMANDS.join(", ")
        ))
    })?;
    let errs = schema::validate(&s["input"], params);
    if !errs.is_empty() {
        return Err(CommandError {
            message: format!("invalid parameters for `{id}`"),
            details: errs,
        });
    }
    match id {
        "ecad.stackup.templates" => templates(params),
        "ecad.stackup.validate" => validate_cmd(params),
        "ecad.stackup.eval" => eval(params),
        "ecad.impedance.calc" => calc(params),
        "ecad.impedance.solve" => solve(params),
        "ecad.impedance.section" => section(params),
        "ecad.diffpair.check" => diffpair_check(params),
        "ecad.length.report" => length_report(params),
        "ecad.length.tune" => length_tune(params),
        _ => unreachable!("every listed command has a handler"),
    }
}

fn parse<T: for<'de> Deserialize<'de>>(v: &Value, what: &str) -> Result<T, CommandError> {
    serde_json::from_value(v.clone()).map_err(|e| CommandError::new(format!("{what}: {e}")))
}

fn to_json<T: serde::Serialize>(v: &T) -> Value {
    serde_json::to_value(v).expect("serialisable")
}

fn freq(p: &Value) -> f64 {
    p.get("freq_hz")
        .and_then(Value::as_f64)
        .unwrap_or(DEFAULT_FREQ_HZ)
}

fn opts(p: &Value) -> solver::Options {
    solver::Options {
        quality: p.get("quality").and_then(Value::as_f64).unwrap_or(1.0),
        ..Default::default()
    }
}

/// The stackup given inline (`stackup`) or by template name (`template`); None if neither.
fn stackup_of(p: &Value) -> Result<Option<Stackup>, CommandError> {
    if let Some(s) = p.get("stackup") {
        let st: Stackup = parse(s, "stackup")?;
        let errs: Vec<String> = st
            .validate()
            .into_iter()
            .filter(|i| i.severity == "error")
            .map(|i| i.message)
            .collect();
        if !errs.is_empty() {
            return Err(CommandError {
                message: format!("stackup `{}` is invalid", st.name),
                details: errs,
            });
        }
        return Ok(Some(st));
    }
    if let Some(n) = p.get("template").and_then(Value::as_str) {
        return stackup::template(n)
            .map(Some)
            .ok_or_else(|| CommandError::new(format!("no template `{n}`")));
    }
    Ok(None)
}

fn need_stackup(p: &Value) -> Result<Stackup, CommandError> {
    stackup_of(p)?.ok_or_else(|| CommandError::new("give `stackup` or `template`"))
}

// ---------------------------------------------------------------- stackup

fn templates(p: &Value) -> Res {
    if let Some(n) = p.get("name").and_then(Value::as_str) {
        let st =
            stackup::template(n).ok_or_else(|| CommandError::new(format!("no template `{n}`")))?;
        return Ok(json!({"stackup": st}));
    }
    let list: Vec<Value> = stackup::templates()
        .iter()
        .map(|s| json!({"name": s.name, "source": s.source, "copper_layers": s.copper_count(), "thickness_mm": s.total_thickness()}))
        .collect();
    Ok(json!({"templates": list}))
}

fn validate_cmd(p: &Value) -> Res {
    let st: Stackup = match p.get("stackup") {
        Some(s) => parse(s, "stackup")?,
        None => need_stackup(p)?,
    };
    let issues = st.validate();
    Ok(json!({
        "valid": issues.iter().all(|i| i.severity != "error"),
        "issues": issues,
        "copper_layers": st.copper_names(),
        "thickness_mm": st.total_thickness(),
    }))
}

fn eval(p: &Value) -> Res {
    let st = need_stackup(p)?;
    let f = freq(p);
    let layers: Vec<Value> = st
        .layers
        .iter()
        .enumerate()
        .map(|(i, l)| {
            let base =
                json!({"index": i, "depth_mm": st.depth_of(i), "thickness_mm": l.thickness()});
            let mut o = base.as_object().cloned().expect("object");
            match l {
                stackup::Layer::Copper { name, role, .. } => {
                    o.insert("type".into(), json!("copper"));
                    o.insert("name".into(), json!(name));
                    o.insert("role".into(), to_json(role));
                }
                stackup::Layer::Dielectric { material, kind, .. } => {
                    let (dk, df) = l.material().expect("dielectric").at(f);
                    o.insert("type".into(), json!("dielectric"));
                    o.insert("kind".into(), to_json(kind));
                    o.insert("material".into(), json!(material));
                    o.insert("dk".into(), json!(dk));
                    o.insert("df".into(), json!(df));
                }
            }
            Value::Object(o)
        })
        .collect();
    Ok(
        json!({"name": st.name, "freq_hz": f, "thickness_mm": st.total_thickness(), "layers": layers}),
    )
}

// ---------------------------------------------------------------- impedance

fn geometry_of(p: &Value) -> Result<(Geometry, Vec<String>), CommandError> {
    if let Some(g) = p.get("geometry") {
        return Ok((parse(g, "geometry")?, Vec::new()));
    }
    let st = need_stackup(p)?;
    let layer = p
        .get("layer")
        .and_then(Value::as_str)
        .ok_or_else(|| CommandError::new("give `geometry`, or `layer` with a stackup"))?;
    let width = p
        .get("width")
        .and_then(Value::as_f64)
        .ok_or_else(|| CommandError::new("give `width`"))?;
    let gap = p.get("gap").and_then(Value::as_f64);
    let kind = match p.get("kind").and_then(Value::as_str).unwrap_or("single") {
        "diff" => LineKind::Diff(gap.ok_or_else(|| CommandError::new("a diff line needs `gap`"))?),
        "coplanar" => {
            LineKind::Coplanar(gap.ok_or_else(|| CommandError::new("a coplanar line needs `gap`"))?)
        }
        _ => LineKind::Single,
    };
    Ok(impedance::geometry_on_layer(
        &st,
        layer,
        width,
        kind,
        freq(p),
    )?)
}

fn methods(p: &Value) -> Vec<Method> {
    match p.get("method").and_then(Value::as_str).unwrap_or("formula") {
        "solver" => vec![Method::Solver],
        "both" => vec![Method::Formula, Method::Solver],
        _ => vec![Method::Formula],
    }
}

fn calc(p: &Value) -> Res {
    let (g, warns) = geometry_of(p)?;
    let f = freq(p);
    let o = opts(p);
    let mut results = Vec::new();
    for m in methods(p) {
        results.push(impedance::analyze(&g, m, f, &o)?);
    }
    let mut out = json!({"geometry": g, "results": results, "warnings": warns});
    if results.len() == 2 {
        let (a, b) = (results[0].main(), results[1].main());
        out["deviation_pct"] = json!(100.0 * (a - b) / b);
    }
    Ok(out)
}

fn solve(p: &Value) -> Res {
    let (g, warns) = geometry_of(p)?;
    let target = p["target"].as_f64().expect("schema checked");
    let var = match p.get("variable").and_then(Value::as_str) {
        Some("gap") => Variable::Gap,
        _ => Variable::Width,
    };
    let m = if p.get("method").and_then(Value::as_str) == Some("solver") {
        Method::Solver
    } else {
        Method::Formula
    };
    let (gg, a) = impedance::synthesize(&g, target, var, m, freq(p), &opts(p))?;
    Ok(
        json!({"geometry": gg, "width": gg.width(), "gap": gg.gap(), "result": a, "warnings": warns}),
    )
}

fn section(p: &Value) -> Res {
    let rect = |v: &Value| {
        solver::Rect::new(
            v["x0"].as_f64().unwrap_or(0.0),
            v["x1"].as_f64().unwrap_or(0.0),
            v["y0"].as_f64().unwrap_or(0.0),
            v["y1"].as_f64().unwrap_or(0.0),
        )
    };
    let regions = p
        .get("regions")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .map(|r| solver::Region {
                    rect: rect(r),
                    er: r["er"].as_f64().unwrap_or(1.0),
                })
                .collect()
        })
        .unwrap_or_default();
    let conductors = p["conductors"]
        .as_array()
        .expect("schema checked")
        .iter()
        .map(|c| {
            let net = match &c["net"] {
                Value::String(_) => solver::Net::Ground,
                v => solver::Net::Signal(v.as_u64().unwrap_or(0) as usize),
            };
            solver::Conductor { rect: rect(c), net }
        })
        .collect();
    let s = solver::Section {
        x_min: p["x_min"].as_f64().expect("schema checked"),
        x_max: p["x_max"].as_f64().expect("schema checked"),
        y_max: p["y_max"].as_f64().expect("schema checked"),
        bottom_ground: p
            .get("bottom_ground")
            .and_then(Value::as_bool)
            .unwrap_or(true),
        top_ground: p
            .get("top_ground")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        background_er: p
            .get("background_er")
            .and_then(Value::as_f64)
            .unwrap_or(1.0),
        regions,
        conductors,
    };
    let sol = solver::solve(&s, &opts(p))?;
    let scale = |m: &Vec<Vec<f64>>, k: f64| -> Vec<Vec<f64>> {
        m.iter()
            .map(|r| r.iter().map(|v| v * k).collect())
            .collect()
    };
    let mut out = json!({
        "c_pf_per_m": scale(&sol.c, 1e12),
        "c0_pf_per_m": scale(&sol.c0, 1e12),
        "l_nh_per_m": scale(&sol.l, 1e9),
        "nodes": sol.nodes,
    });
    if sol.c.len() == 1 {
        let m = sol.single();
        out["z0"] = json!(m.z0);
        out["eps_eff"] = json!(m.eps_eff);
        out["delay_ps_per_mm"] = json!(crate::consts::delay_ps_per_mm(m.eps_eff));
    } else {
        let d = sol.differential();
        let c = sol.common();
        out["z_diff"] = json!(d.z0);
        out["z_comm"] = json!(c.z0);
        out["eps_eff_diff"] = json!(d.eps_eff);
        out["eps_eff_comm"] = json!(c.eps_eff);
    }
    Ok(out)
}

// ---------------------------------------------------------------- pairs and lengths

fn method1(p: &Value) -> Method {
    if p.get("method").and_then(Value::as_str) == Some("solver") {
        Method::Solver
    } else {
        Method::Formula
    }
}

fn diffpair_check(p: &Value) -> Res {
    let route: diffpair::Route = parse(&p["route"], "route")?;
    let rule: diffpair::Rule = parse(&p["rule"], "rule")?;
    let st = stackup_of(p)?;
    let r = diffpair::check(&route, &rule, st.as_ref(), method1(p), freq(p))?;
    Ok(to_json(&r))
}

fn length_report(p: &Value) -> Res {
    let nets: Vec<Net> = parse(&p["nets"], "nets")?;
    let groups: Vec<Group> = match p.get("groups") {
        Some(g) => parse(g, "groups")?,
        None => Vec::new(),
    };
    let st = stackup_of(p)?;
    let mut dm = DelayModel::new(st.as_ref(), freq(p), method1(p));
    let mut nl = Vec::new();
    for n in &nets {
        nl.push(length::measure(n, &mut dm)?);
    }
    let mut gr = Vec::new();
    for g in &groups {
        gr.push(length::report(g, &nets, &mut dm)?);
    }
    Ok(json!({"nets": nl, "groups": gr}))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TuneSpec {
    net: String,
    #[serde(default)]
    track: Option<usize>,
    #[serde(default)]
    zone: Option<Vec<crate::geom::P>>,
    #[serde(default)]
    obstacles: Vec<meander::Obstacle>,
}

fn length_tune(p: &Value) -> Res {
    let mut nets: Vec<Net> = parse(&p["nets"], "nets")?;
    let group: Group = parse(&p["group"], "group")?;
    let specs: Vec<TuneSpec> = parse(&p["tune"], "tune")?;
    let mopt: meander::Options = parse(&p["meander"], "meander")?;
    let st = stackup_of(p)?;
    let mut dm = DelayModel::new(st.as_ref(), freq(p), method1(p));
    let before = length::report(&group, &nets, &mut dm)?;
    let mut tuned = Vec::new();
    for m in before.members.iter().filter(|m| m.status == "short") {
        let Some(spec) = specs.iter().find(|s| s.net == m.name) else {
            tuned.push(json!({"net": m.name, "skipped": "no tune entry for this net"}));
            continue;
        };
        let net = nets
            .iter_mut()
            .find(|n| n.name == m.name)
            .expect("reported net exists");
        let ti = match spec.track {
            Some(i) => i,
            None => (0..net.tracks.len())
                .max_by(|a, b| {
                    crate::geom::length(&net.tracks[*a].points)
                        .total_cmp(&crate::geom::length(&net.tracks[*b].points))
                })
                .ok_or_else(|| CommandError::new(format!("net `{}` has no track", m.name)))?,
        };
        let tr = net
            .tracks
            .get(ti)
            .ok_or_else(|| CommandError::new(format!("net `{}` has no track {ti}", m.name)))?
            .clone();
        let l = crate::geom::length(&tr.points);
        let mut o = mopt.clone();
        let tol_mm = match group.tolerance {
            length::Tolerance::Mm(t) => t,
            length::Tolerance::Ps(t) => t / dm.per_mm(&tr.layer, tr.width)?,
        };
        o.tolerance = o.tolerance.min(0.5 * tol_mm);
        let out = meander::tune(
            &tr.points,
            tr.width,
            l + m.needed_length,
            spec.zone.as_deref(),
            &spec.obstacles,
            &o,
        )?;
        net.tracks[ti].points = out.points.clone();
        tuned.push(json!({"net": m.name, "track": ti, "outcome": out}));
    }
    let after = length::report(&group, &nets, &mut dm)?;
    Ok(json!({"before": before, "after": after, "tuned": tuned, "nets": nets}))
}

// ---------------------------------------------------------------- schemas

fn defs() -> Value {
    let point = object(&[("x", num("mm")), ("y", num("mm"))], &["x", "y"], "point");
    let polyline = json!({"type": "array", "items": reference("point"), "minItems": 2, "description": "polyline, mm"});
    let copper = object(
        &[
            ("type", enumer(&["copper"], "layer type")),
            ("name", string("F.Cu, In1.Cu.., B.Cu")),
            ("thickness_mm", pos("copper thickness")),
            (
                "role",
                enumer(&["signal", "plane", "mixed"], "what the layer carries"),
            ),
        ],
        &["type", "name", "thickness_mm"],
        "copper layer",
    );
    let dielectric = object(
        &[
            ("type", enumer(&["dielectric"], "layer type")),
            ("kind", enumer(&["core", "prepreg"], "build role")),
            ("thickness_mm", pos("pressed thickness")),
            ("material", string("material name")),
            ("dk", num("relative permittivity at freq_hz")),
            ("df", num("loss tangent at freq_hz")),
            ("freq_hz", pos("frequency of dk/df (default 1 GHz)")),
        ],
        &["type", "thickness_mm", "dk", "df"],
        "dielectric layer",
    );
    let mask = object(
        &[
            ("thickness_mm", pos("mm")),
            ("dk", num("Dk")),
            ("df", nonneg("Df")),
        ],
        &["thickness_mm", "dk"],
        "solder mask",
    );
    let stackup = object(
        &[
            ("name", string("stackup name")),
            ("source", string("where the numbers come from")),
            (
                "layers",
                json!({"type": "array", "items": {"oneOf": [copper, dielectric]}, "minItems": 1, "description": "top to bottom"}),
            ),
            ("mask", mask),
        ],
        &["name", "layers"],
        "layer stack",
    );
    let gmask = object(
        &[("thickness", pos("mm")), ("er", num("Dk"))],
        &["thickness", "er"],
        "solder mask over the line",
    );
    let variant = |name: &str, fields: &[&str]| {
        let mut props: Vec<(&str, Value)> = vec![("structure", enumer(&[name], "structure"))];
        for f in fields {
            let s = match *f {
                "mask" => gmask.clone(),
                "thickness" => nonneg("strip thickness, mm"),
                "er" | "er_below" => num("Dk (er_below: dielectric under a stripline)"),
                _ => pos("mm"),
            };
            props.push((f, s));
        }
        let req: Vec<&str> = std::iter::once("structure")
            .chain(
                fields
                    .iter()
                    .copied()
                    .filter(|f| *f != "mask" && *f != "er_below"),
            )
            .collect();
        object(&props, &req, name)
    };
    let geometry = json!({"oneOf": [
        variant("microstrip", &["width", "h", "thickness", "er", "mask"]),
        variant("stripline", &["width", "h_above", "h_below", "thickness", "er", "er_below"]),
        variant("cpwg", &["width", "gap", "h", "thickness", "er", "mask"]),
        variant("diff_microstrip", &["width", "gap", "h", "thickness", "er", "mask"]),
        variant("diff_stripline", &["width", "gap", "h_above", "h_below", "thickness", "er", "er_below"]),
    ]});
    let track = object(
        &[
            ("layer", string("copper layer")),
            ("width", pos("mm")),
            ("points", reference("polyline")),
        ],
        &["layer", "width", "points"],
        "track",
    );
    let via = object(
        &[("from", string("layer")), ("to", string("layer"))],
        &["from", "to"],
        "through via between two layers",
    );
    let net = object(
        &[
            ("name", string("net name")),
            ("tracks", array(reference("track"), "tracks")),
            ("vias", array(reference("via"), "vias")),
            ("extra_length", nonneg("length outside the board, mm")),
            ("extra_delay", nonneg("delay outside the board, ps")),
        ],
        &["name"],
        "net",
    );
    let target = json!({"oneOf": [
        enumer(&["longest"], "the longest member"),
        object(&[("length", pos("mm"))], &["length"], "length target"),
        object(&[("delay", pos("ps"))], &["delay"], "delay target"),
    ]});
    let tolerance = json!({"oneOf": [
        object(&[("mm", pos("mm"))], &["mm"], "length tolerance"),
        object(&[("ps", pos("ps"))], &["ps"], "delay tolerance"),
    ]});
    let group = object(
        &[
            ("name", string("group name")),
            ("nets", array(string("net name"), "members")),
            ("target", target),
            ("tolerance", tolerance),
        ],
        &["name", "nets", "target", "tolerance"],
        "matched group",
    );
    let obstacle = object(
        &[
            (
                "points",
                json!({"type": "array", "items": reference("point"), "minItems": 1}),
            ),
            ("width", nonneg("mm")),
        ],
        &["points"],
        "copper to keep clear of",
    );
    let meander = object(
        &[
            ("style", enumer(&["trombone", "sawtooth"], "meander shape")),
            (
                "side",
                enumer(&["left", "right", "auto"], "side of the track (y up)"),
            ),
            (
                "spacing",
                pos("edge-to-edge spacing between meander runs, mm"),
            ),
            ("clearance", nonneg("to obstacles, mm (default spacing)")),
            ("zone_margin", nonneg("copper margin inside the zone, mm")),
            ("max_amplitude", pos("largest bump height, mm")),
            ("min_amplitude", pos("smallest bump height, mm")),
            (
                "pitch",
                pos("trombone leg pitch or sawtooth tooth base, mm"),
            ),
            (
                "miter",
                json!({"type": "number", "minimum": 0, "maximum": 1, "description": "trombone chamfer, fraction of half the pitch"}),
            ),
            ("tolerance", pos("length tolerance, mm")),
        ],
        &["spacing"],
        "meander options",
    );
    json!({"point": point, "polyline": polyline, "stackup": stackup, "geometry": geometry, "track": track, "via": via, "net": net, "group": group, "obstacle": obstacle, "meander": meander})
}

fn with_defs(mut input: Value) -> Value {
    input["$defs"] = defs();
    input
}

fn stack_props() -> Vec<(&'static str, Value)> {
    vec![
        ("stackup", reference("stackup")),
        (
            "template",
            json!({"type": "string", "enum": stackup::templates().iter().map(|s| s.name.clone()).collect::<Vec<_>>(), "description": "built-in stackup"}),
        ),
        (
            "freq_hz",
            pos("frequency for Dk/Df and dispersion (default 1e9)"),
        ),
    ]
}

fn line_props() -> Vec<(&'static str, Value)> {
    let mut v = stack_props();
    v.extend([
        ("geometry", reference("geometry")),
        ("layer", string("copper layer of the stackup")),
        ("width", pos("strip width, mm")),
        ("gap", pos("pair gap or coplanar gap, mm")),
        (
            "kind",
            enumer(&["single", "diff", "coplanar"], "line kind on the layer"),
        ),
        ("quality", pos("solver grid refinement (default 1)")),
    ]);
    v
}

fn analysis_schema() -> Value {
    json!({"type": "object", "required": ["structure", "method", "z0", "eps_eff", "delay_ps_per_mm"], "properties": {
        "structure": {"type": "string"}, "method": {"enum": ["formula", "solver"]}, "model": {"type": "string"},
        "z0": {"type": "number"}, "eps_eff": {"type": "number"}, "delay_ps_per_mm": {"type": "number"},
        "z_diff": {"type": "number"}, "z_odd": {"type": "number"}, "z_comm": {"type": "number"}, "z_even": {"type": "number"},
        "warnings": {"type": "array", "items": {"type": "string"}}}})
}

/// The stackup may be any object: reporting what is wrong with it is the command's job.
fn validate_input() -> Value {
    let mut p = stack_props();
    p[0].1 = json!({"type": "object", "description": "stackup to check"});
    with_defs(object(&p, &[], "stackup to check (stackup or template)"))
}

/// `{"input": schema, "output": schema}` of a command.
pub fn schema(id: &str) -> Option<Value> {
    let obj =
        |props: Vec<(&str, Value)>, req: &[&str], desc: &str| with_defs(object(&props, req, desc));
    let out = |props: Value, req: &[&str]| json!({"type": "object", "properties": props, "required": req});
    Some(match id {
        "ecad.stackup.templates" => json!({
            "input": obj(vec![("name", string("template to return"))], &[], "list templates or get one"),
            "output": {"type": "object", "properties": {"templates": {"type": "array"}, "stackup": {"type": "object"}}},
        }),
        "ecad.stackup.validate" => json!({
            "input": validate_input(),
            "output": out(json!({"valid": {"type": "boolean"}, "issues": {"type": "array"}, "copper_layers": {"type": "array"}, "thickness_mm": {"type": "number"}}), &["valid", "issues"]),
        }),
        "ecad.stackup.eval" => json!({
            "input": obj(stack_props(), &[], "Dk/Df at a frequency"),
            "output": out(json!({"freq_hz": {"type": "number"}, "thickness_mm": {"type": "number"}, "layers": {"type": "array"}}), &["freq_hz", "layers"]),
        }),
        "ecad.impedance.calc" => {
            let mut p = line_props();
            p.push((
                "method",
                enumer(
                    &["formula", "solver", "both"],
                    "closed form, field solver, or both",
                ),
            ));
            json!({
                "input": obj(p, &[], "geometry, or stackup + layer + width"),
                "output": out(json!({"geometry": {"type": "object"}, "results": {"type": "array", "items": analysis_schema()}, "deviation_pct": {"type": "number"}, "warnings": {"type": "array"}}), &["geometry", "results"]),
            })
        }
        "ecad.impedance.solve" => {
            let mut p = line_props();
            p.push((
                "method",
                enumer(&["formula", "solver"], "closed form or field solver"),
            ));
            p.push(("target", pos("target ohms: Zdiff for pairs, Z0 otherwise")));
            p.push((
                "variable",
                enumer(&["width", "gap"], "what to solve for (default width)"),
            ));
            json!({
                "input": obj(p, &["target"], "inverse synthesis"),
                "output": out(json!({"geometry": {"type": "object"}, "width": {"type": "number"}, "gap": {"type": ["number", "null"]}, "result": analysis_schema()}), &["geometry", "width", "result"]),
            })
        }
        "ecad.impedance.section" => {
            let rect = |extra: (&str, Value), req: &[&str]| {
                object(
                    &[
                        ("x0", num("mm")),
                        ("x1", num("mm")),
                        ("y0", num("mm")),
                        ("y1", num("mm")),
                        extra,
                    ],
                    req,
                    "rectangle",
                )
            };
            let net = json!({"oneOf": [{"type": "string", "enum": ["ground"]}, {"type": "integer", "minimum": 0, "maximum": 1}], "description": "\"ground\" or signal 0/1"});
            json!({
                "input": obj(vec![
                    ("x_min", num("domain left, mm")), ("x_max", num("domain right, mm")), ("y_max", pos("domain top, mm (bottom is y = 0)")),
                    ("bottom_ground", boolean("ground plane at y = 0 (default true)")), ("top_ground", boolean("ground plane at y_max (default false)")),
                    ("background_er", num("Dk outside the regions (default 1)")),
                    ("regions", array(rect(("er", num("Dk")), &["x0", "x1", "y0", "y1", "er"]), "dielectric rectangles, later ones on top")),
                    ("conductors", json!({"type": "array", "minItems": 1, "items": rect(("net", net), &["x0", "x1", "y0", "y1", "net"])})),
                    ("quality", pos("grid refinement (default 1)")),
                ], &["x_min", "x_max", "y_max", "conductors"], "free cross-section"),
                "output": out(json!({"c_pf_per_m": {"type": "array"}, "l_nh_per_m": {"type": "array"}, "z0": {"type": "number"}, "z_diff": {"type": "number"}, "nodes": {"type": "integer"}}), &["c_pf_per_m", "l_nh_per_m", "nodes"]),
            })
        }
        "ecad.diffpair.check" => {
            let mut p = stack_props();
            let rule = object(
                &[
                    ("z_diff", pos("target Zdiff, ohm")),
                    ("z_tolerance_pct", pos("percent (default 10)")),
                    ("gap", pos("coupled gap, mm")),
                    ("gap_tolerance", nonneg("mm (default 10 % of gap)")),
                    ("max_uncoupled", nonneg("mm")),
                    ("max_skew", nonneg("mm")),
                    ("max_phase_skew", nonneg("mm")),
                ],
                &["gap", "max_uncoupled", "max_skew"],
                "pair rule",
            );
            let route = object(
                &[
                    ("p", reference("polyline")),
                    ("n", reference("polyline")),
                    ("width", pos("mm")),
                    ("width_n", pos("mm")),
                    ("layer", string("copper layer")),
                ],
                &["p", "n", "width"],
                "routed pair",
            );
            p.extend([
                ("rule", rule),
                ("route", route),
                ("method", enumer(&["formula", "solver"], "impedance method")),
            ]);
            json!({
                "input": obj(p, &["rule", "route"], "check a routed differential pair"),
                "output": out(json!({"ok": {"type": "boolean"}, "skew": {"type": "number"}, "phase_skew": {"type": "number"}, "uncoupled_length": {"type": "number"}, "violations": {"type": "array"}}), &["ok", "skew", "violations"]),
            })
        }
        "ecad.length.report" => {
            let mut p = stack_props();
            p.extend([
                ("nets", array(reference("net"), "nets")),
                ("groups", array(reference("group"), "matched groups")),
                ("method", enumer(&["formula", "solver"], "delay model")),
            ]);
            json!({
                "input": obj(p, &["nets"], "lengths and group deviations"),
                "output": out(json!({"nets": {"type": "array"}, "groups": {"type": "array"}}), &["nets", "groups"]),
            })
        }
        "ecad.length.tune" => {
            let mut p = stack_props();
            let spec = object(
                &[
                    ("net", string("net to meander")),
                    (
                        "track",
                        json!({"type": "integer", "minimum": 0, "description": "track index (default longest)"}),
                    ),
                    (
                        "zone",
                        json!({"type": "array", "items": reference("point"), "minItems": 3, "description": "allowed polygon"}),
                    ),
                    (
                        "obstacles",
                        array(reference("obstacle"), "copper to keep clear of"),
                    ),
                ],
                &["net"],
                "where a net may be meandered",
            );
            p.extend([
                ("nets", array(reference("net"), "nets")),
                ("group", reference("group")),
                ("tune", array(spec, "per-net zones")),
                ("meander", reference("meander")),
                ("method", enumer(&["formula", "solver"], "delay model")),
            ]);
            json!({
                "input": obj(p, &["nets", "group", "tune", "meander"], "meander a group's short nets to its target"),
                "output": out(json!({"before": {"type": "object"}, "after": {"type": "object"}, "tuned": {"type": "array"}, "nets": {"type": "array"}}), &["before", "after", "tuned", "nets"]),
            })
        }
        _ => return None,
    })
}
