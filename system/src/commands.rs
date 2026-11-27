//! The `system.*`, `flex.*` and `variant.*` commands: JSON in, JSON out, each with a published
//! JSON Schema for its input (checked before anything runs) and its output.
//!
//! | Command | Does |
//! |---|---|
//! | `system.netlist` | system netlist of a multi-board project |
//! | `system.check` | unconnected pins, net conflicts, over-current through connectors, reversed connectors |
//! | `system.export` | netlist (JSON or text) or wire list (JSON or CSV) |
//! | `flex.min_bend_radius` | IPC-2223 minimum bend radius from layers and thickness, or from a stackup |
//! | `flex.check` | rigid-flex rules (bend areas, radius, stiffeners, zone stackups) |
//! | `flex.fold` | 3D pose of each rigid zone after folding |
//! | `variant.list` | variants of an assembly and what each changes |
//! | `variant.bom` | BOM of a variant (JSON or CSV) |
//! | `variant.placement` | placement file of a variant (JSON or CSV) |
//! | `variant.check` | power and dangling-net check of one variant, or of all |
//!
//! Stateless: every call carries its project, board or assembly.

use std::fmt;

use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use viaform_ecadpro::schema::{self, array, boolean, enumer, nonneg, num, object, pos, reference, string};

use crate::flex::{self, BendUse, RigidFlex, StackupSpec};
use crate::multiboard::{self, SystemProject};
use crate::variant::{self, Assembly};
use crate::{Issue, Severity};

pub const COMMANDS: [&str; 10] = [
    "system.netlist",
    "system.check",
    "system.export",
    "flex.min_bend_radius",
    "flex.check",
    "flex.fold",
    "variant.list",
    "variant.bom",
    "variant.placement",
    "variant.check",
];

/// A failed command: a message, and the schema violations when the input was malformed.
#[derive(Debug, Clone, PartialEq)]
pub struct CommandError {
    pub message: String,
    pub details: Vec<String>,
}

impl CommandError {
    fn new(message: impl Into<String>) -> Self {
        CommandError { message: message.into(), details: Vec::new() }
    }
    /// `{"error": message, "details": [...]}`.
    pub fn to_json(&self) -> Value {
        json!({"error": self.message, "details": self.details})
    }
}

impl fmt::Display for CommandError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.message)?;
        for d in &self.details {
            write!(f, "\n  {d}")?;
        }
        Ok(())
    }
}

impl std::error::Error for CommandError {}

// ---------------------------------------------------------------- schemas

fn point() -> Value {
    json!({"type": "array", "items": {"type": "number"}, "minItems": 2, "description": "[x, y] millimetres"})
}

fn polygon() -> Value {
    json!({"type": "array", "items": point(), "minItems": 3, "description": "closed outline, millimetres"})
}

fn opt(v: Value) -> Value {
    json!({"anyOf": [v, {"type": "null"}]})
}

fn defs() -> Value {
    let net_kind = enumer(&["signal", "power", "ground"], "net kind");
    json!({
        "board_net": object(&[
            ("name", string("local net name")),
            ("kind", net_kind),
            ("voltage", opt(num("volts"))),
            ("current_a", opt(nonneg("amperes this board draws"))),
            ("source", boolean("this board supplies the net")),
        ], &["name"], "a net of one board"),
        "connector": object(&[
            ("refdes", string("designator")),
            ("part", string("part name")),
            ("pins", array(object(&[("number", string("pin number")), ("net", opt(string("local net")))], &["number"], "pin"), "pins in physical order")),
            ("current_per_pin_a", opt(pos("rated current per contact"))),
        ], &["refdes", "pins"], "board connector"),
        "board": object(&[
            ("name", string("board name")),
            ("nets", array(reference("board_net"), "declared nets")),
            ("connectors", array(reference("connector"), "connectors")),
            ("aliases", json!({"type": "object", "additionalProperties": {"type": "string"}, "description": "local net to system net"})),
        ], &["name"], "one board"),
        "end": object(&[
            ("board", string("board")),
            ("connector", string("connector designator")),
            ("flipped", boolean("plugged turned 180 degrees")),
        ], &["board", "connector"], "link end"),
        "link": object(&[
            ("name", string("cable or mate name")),
            ("kind", enumer(&["ribbon", "harness", "direct"], "link kind")),
            ("a", reference("end")),
            ("b", reference("end")),
            ("wires", array(object(&[
                ("a_pin", string("pin at end a")),
                ("b_pin", string("pin at end b")),
                ("color", opt(string("insulation colour"))),
                ("gauge_awg", opt(json!({"type": "integer", "minimum": 0}))),
                ("current_a", opt(pos("rated current"))),
            ], &["a_pin", "b_pin"], "wire"), "explicit wires; empty means pin for pin")),
            ("current_per_wire_a", opt(pos("rated current per conductor"))),
            ("length_mm", opt(pos("cable length"))),
        ], &["name", "kind", "a", "b"], "cable or board to board mate"),
        "project": object(&[
            ("name", string("project name")),
            ("boards", array(reference("board"), "boards")),
            ("links", array(reference("link"), "links")),
        ], &["name", "boards"], "multi-board project"),
        "stackup": {"anyOf": [
            {"type": "string", "description": "viaform-ecadpro template name"},
            {"type": "object", "description": "viaform-ecadpro stackup", "required": ["name", "layers"]}
        ]},
        "zone": object(&[
            ("name", string("zone name")),
            ("kind", enumer(&["rigid", "flex", "transition"], "zone kind")),
            ("outline", polygon()),
            ("stackup", reference("stackup")),
            ("coverlay_mm", nonneg("coverlay per side")),
            ("stiffeners", array(object(&[
                ("material", string("FR-4, polyimide, steel...")),
                ("thickness_mm", pos("thickness")),
                ("side", enumer(&["top", "bottom"], "side")),
                ("outline", polygon()),
            ], &["material", "thickness_mm", "outline"], "stiffener"), "stiffeners")),
        ], &["name", "kind", "outline", "stackup"], "board zone"),
        "bend": object(&[
            ("name", string("bend name")),
            ("zone", string("flex zone")),
            ("from", point()),
            ("to", point()),
            ("angle_deg", num("degrees, positive folds towards the top side")),
            ("radius_mm", nonneg("inside radius")),
            ("use", enumer(&["static", "dynamic"], "bend use")),
            ("moves", opt(array(string("zone"), "zones moved (default: away from base)"))),
        ], &["name", "zone", "from", "to", "angle_deg", "radius_mm"], "bend line"),
        "rigid_flex": object(&[
            ("name", string("board name")),
            ("zones", array(reference("zone"), "zones")),
            ("bends", array(reference("bend"), "bends")),
            ("base", opt(string("fixed zone"))),
            ("vias", array(object(&[("at", point()), ("drill_mm", nonneg("drill")), ("net", opt(string("net")))], &["at"], "via"), "vias")),
            ("tracks", array(object(&[
                ("layer", string("copper layer")),
                ("net", opt(string("net"))),
                ("width_mm", nonneg("width")),
                ("points", json!({"type": "array", "items": point(), "minItems": 2})),
            ], &["layer", "points"], "track"), "tracks")),
            ("components", array(object(&[("refdes", string("designator")), ("at", point()), ("size", opt(point()))], &["refdes", "at"], "part"), "parts")),
            ("rules", object(&[
                ("max_track_angle_deg", nonneg("max angle from square")),
                ("min_bend_to_rigid_mm", nonneg("bend to rigid distance")),
                ("bend_margin_mm", nonneg("keep-out around the arc")),
            ], &[], "rules")),
        ], &["name", "zones"], "rigid-flex board"),
        "component": object(&[
            ("refdes", string("designator")),
            ("value", string("value")),
            ("footprint", string("footprint")),
            ("mpn", string("manufacturer part number")),
            ("manufacturer", string("manufacturer")),
            ("at", point()),
            ("rotation_deg", num("rotation")),
            ("side", enumer(&["top", "bottom"], "side")),
            ("pins", json!({"type": "object", "additionalProperties": {"type": "string"}, "description": "pin to net"})),
            ("supplies", array(string("net"), "nets this part powers")),
            ("requires", array(string("net"), "nets it needs to power them")),
            ("fitted", boolean("fitted in the base build")),
        ], &["refdes", "value", "footprint", "at"], "part"),
        "variant": object(&[
            ("name", string("variant name")),
            ("description", string("description")),
            ("dnp", array(string("designator"), "not fitted")),
            ("fit", array(string("designator"), "fitted although the base leaves it out")),
            ("replace", json!({"type": "object", "additionalProperties": object(&[
                ("value", opt(string("value"))),
                ("footprint", opt(string("footprint"))),
                ("mpn", opt(string("part number"))),
                ("manufacturer", opt(string("manufacturer"))),
            ], &[], "replacement")})),
        ], &["name"], "assembly variant"),
        "assembly": object(&[
            ("name", string("assembly name")),
            ("components", array(reference("component"), "parts")),
            ("power_nets", array(string("net"), "nets that must be powered")),
            ("variants", array(reference("variant"), "variants")),
        ], &["name", "components"], "assembly"),
    })
}

fn input(props: &[(&str, Value)], required: &[&str], desc: &str) -> Value {
    let mut s = object(props, required, desc);
    s["$defs"] = defs();
    s
}

fn issues_schema() -> Value {
    object(
        &[
            ("issues", array(object(&[
                ("severity", enumer(&["error", "warning"], "severity")),
                ("code", string("issue code")),
                ("message", string("message")),
                ("at", json!({"type": "object"})),
            ], &["severity", "code", "message"], "issue"), "findings")),
            ("errors", json!({"type": "integer"})),
            ("warnings", json!({"type": "integer"})),
        ],
        &["issues", "errors", "warnings"],
        "check result",
    )
}

/// Input and output schemas of a command.
pub fn schema(cmd: &str) -> Option<(Value, Value)> {
    let fmt_out = |formats: &[&str]| object(&[("format", enumer(formats, "format")), ("content", json!({"description": "JSON value, or text for text formats"}))], &["format", "content"], "export");
    let variant_arg = || opt(string("variant name; absent or \"base\" for the base build"));
    Some(match cmd {
        "system.netlist" => (
            input(&[("project", reference("project"))], &["project"], "system netlist"),
            json!({"type": "object", "required": ["project", "nets", "renames"], "description": "system netlist: nets with members, pins, crossings"}),
        ),
        "system.check" => (input(&[("project", reference("project"))], &["project"], "system checks"), issues_schema()),
        "system.export" => {
            let f = ["netlist_json", "netlist_text", "wiring_json", "wiring_csv"];
            (input(&[("project", reference("project")), ("format", enumer(&f, "export format"))], &["project", "format"], "export"), fmt_out(&f))
        }
        "flex.min_bend_radius" => (
            input(
                &[
                    ("copper_layers", json!({"type": "integer", "minimum": 1})),
                    ("thickness_mm", pos("flex thickness")),
                    ("stackup", reference("stackup")),
                    ("coverlay_mm", nonneg("coverlay per side, with a stackup")),
                    ("use", enumer(&["static", "dynamic"], "bend use")),
                ],
                &[],
                "give copper_layers and thickness_mm, or a stackup",
            ),
            object(
                &[
                    ("copper_layers", json!({"type": "integer"})),
                    ("thickness_mm", num("thickness")),
                    ("ratio", num("radius over thickness")),
                    ("min_radius_mm", num("minimum inside radius")),
                    ("use", enumer(&["static", "dynamic"], "use")),
                ],
                &["copper_layers", "thickness_mm", "ratio", "min_radius_mm", "use"],
                "IPC-2223 minimum bend radius",
            ),
        ),
        "flex.check" => (input(&[("board", reference("rigid_flex"))], &["board"], "rigid-flex checks"), issues_schema()),
        "flex.fold" => (
            input(&[("board", reference("rigid_flex"))], &["board"], "fold"),
            json!({"type": "object", "required": ["base", "rigid", "other", "bent_zones", "bends"], "description": "rigid zone poses: matrix (3 rows of 4), axis, angle_deg, outline_3d"}),
        ),
        "variant.list" => (
            input(&[("assembly", reference("assembly"))], &["assembly"], "variants"),
            object(&[("variants", array(json!({"type": "object"}), "variant summaries"))], &["variants"], "variants"),
        ),
        "variant.bom" => (
            input(&[("assembly", reference("assembly")), ("variant", variant_arg()), ("format", enumer(&["json", "csv"], "format"))], &["assembly"], "BOM"),
            fmt_out(&["json", "csv"]),
        ),
        "variant.placement" => (
            input(&[("assembly", reference("assembly")), ("variant", variant_arg()), ("format", enumer(&["json", "csv"], "format"))], &["assembly"], "placement"),
            fmt_out(&["json", "csv"]),
        ),
        "variant.check" => (
            input(&[("assembly", reference("assembly")), ("variant", variant_arg())], &["assembly"], "variant check; every variant and the base when variant is absent"),
            json!({"type": "object", "required": ["results"], "description": "per variant: issues, errors, warnings"}),
        ),
        _ => return None,
    })
}

// ---------------------------------------------------------------- execution

fn arg<T: DeserializeOwned>(v: &Value, key: &str) -> Result<T, CommandError> {
    serde_json::from_value(v.get(key).cloned().unwrap_or(Value::Null)).map_err(|e| CommandError::new(format!("{key}: {e}")))
}

fn issues_json(issues: &[Issue]) -> Value {
    let errors = issues.iter().filter(|i| i.severity == Severity::Error).count();
    json!({"issues": issues, "errors": errors, "warnings": issues.len() - errors})
}

fn to_json<T: serde::Serialize>(x: &T) -> Result<Value, CommandError> {
    serde_json::to_value(x).map_err(|e| CommandError::new(e.to_string()))
}

/// Runs a command on its JSON input.
pub fn execute(cmd: &str, params: &Value) -> Result<Value, CommandError> {
    let (in_schema, _) = schema(cmd).ok_or_else(|| CommandError::new(format!("unknown command {cmd}")))?;
    let errs = schema::validate(&in_schema, params);
    if !errs.is_empty() {
        return Err(CommandError { message: format!("{cmd}: invalid input"), details: errs });
    }
    let variant_name = |v: &Value| v.get("variant").and_then(Value::as_str).map(String::from);
    match cmd {
        "system.netlist" => to_json(&multiboard::netlist(&arg::<SystemProject>(params, "project")?)),
        "system.check" => Ok(issues_json(&multiboard::check(&arg::<SystemProject>(params, "project")?))),
        "system.export" => {
            let p: SystemProject = arg(params, "project")?;
            let format: String = arg(params, "format")?;
            let content = match format.as_str() {
                "netlist_json" => to_json(&multiboard::netlist(&p))?,
                "netlist_text" => Value::String(multiboard::netlist_text(&multiboard::netlist(&p))),
                "wiring_json" => to_json(&multiboard::wiring(&p))?,
                _ => Value::String(multiboard::wiring_csv(&multiboard::wiring(&p))),
            };
            Ok(json!({"format": format, "content": content}))
        }
        "flex.min_bend_radius" => {
            let usage: BendUse = if params.get("use").is_some() { arg(params, "use")? } else { BendUse::Static };
            let r = if params.get("stackup").is_some() {
                let spec: StackupSpec = arg(params, "stackup")?;
                let s = spec.resolve().ok_or_else(|| CommandError::new("unknown stackup template"))?;
                let cov = params.get("coverlay_mm").and_then(Value::as_f64).unwrap_or(0.0);
                flex::min_bend_radius(s.copper_count(), s.total_thickness() + 2.0 * cov, usage)
            } else {
                let (Some(l), Some(t)) = (params.get("copper_layers").and_then(Value::as_u64), params.get("thickness_mm").and_then(Value::as_f64)) else {
                    return Err(CommandError::new("give copper_layers and thickness_mm, or a stackup"));
                };
                flex::min_bend_radius(l as usize, t, usage)
            };
            to_json(&r)
        }
        "flex.check" => Ok(issues_json(&flex::check(&arg::<RigidFlex>(params, "board")?))),
        "flex.fold" => to_json(&flex::fold(&arg::<RigidFlex>(params, "board")?).map_err(CommandError::new)?),
        "variant.list" => {
            let a: Assembly = arg(params, "assembly")?;
            let list: Vec<Value> = a
                .variants
                .iter()
                .map(|v| json!({"name": v.name, "description": v.description, "dnp": v.dnp, "fit": v.fit, "replace": v.replace.keys().collect::<Vec<_>>()}))
                .collect();
            Ok(json!({"variants": list}))
        }
        "variant.bom" | "variant.placement" => {
            let a: Assembly = arg(params, "assembly")?;
            let v = variant_name(params);
            let csv = params.get("format").and_then(Value::as_str) == Some("csv");
            let content = if cmd == "variant.bom" {
                let b = variant::bom(&a, v.as_deref()).map_err(CommandError::new)?;
                if csv { Value::String(variant::bom_csv(&b)) } else { to_json(&b)? }
            } else {
                let p = variant::placement(&a, v.as_deref()).map_err(CommandError::new)?;
                if csv { Value::String(variant::placement_csv(&p)) } else { to_json(&p)? }
            };
            Ok(json!({"format": if csv { "csv" } else { "json" }, "content": content}))
        }
        "variant.check" => {
            let a: Assembly = arg(params, "assembly")?;
            let names: Vec<String> = match variant_name(params) {
                Some(n) => vec![n],
                None => std::iter::once("base".to_string()).chain(a.variants.iter().map(|v| v.name.clone())).collect(),
            };
            let mut results = serde_json::Map::new();
            for n in names {
                let iss = variant::check(&a, Some(&n)).map_err(CommandError::new)?;
                results.insert(n, issues_json(&iss));
            }
            Ok(json!({"results": results}))
        }
        _ => Err(CommandError::new(format!("unknown command {cmd}"))),
    }
}

/// Every command with its schemas, for discovery.
pub fn catalogue() -> Value {
    let list: Vec<Value> = COMMANDS
        .iter()
        .filter_map(|c| schema(c).map(|(i, o)| json!({"id": c, "input": i, "output": o})))
        .collect();
    Value::Array(list)
}
