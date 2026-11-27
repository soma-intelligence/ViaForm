//! The GD&T and stack-up commands, each with a JSON Schema for its parameters.
//! [`crate::Session::call`] checks the parameters against the schema, then runs the command.

use serde::Serialize;
use serde_json::{Value, json};

/// One command: its id, a sentence, and the schema of its parameters.
#[derive(Debug, Clone, Serialize)]
pub struct Command {
    pub id: &'static str,
    pub summary: &'static str,
    pub params: Value,
}

fn obj(required: &[&str], props: Value) -> Value {
    json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "type": "object",
        "additionalProperties": false,
        "required": required,
        "properties": props,
    })
}
fn inner(required: &[&str], props: Value) -> Value {
    json!({"type": "object", "additionalProperties": false, "required": required, "properties": props})
}
fn variant(tag: &str, required: &[&str], props: Value) -> Value {
    let mut p = props;
    p["type"] = json!({"const": tag});
    let mut req: Vec<&str> = vec!["type"];
    req.extend_from_slice(required);
    inner(&req, p)
}
fn num(desc: &str) -> Value {
    json!({"type": "number", "description": desc})
}
fn pos(desc: &str) -> Value {
    json!({"type": "number", "exclusiveMinimum": 0, "description": desc})
}
fn text(desc: &str) -> Value {
    json!({"type": "string", "minLength": 1, "description": desc})
}
fn choice(options: &[&str], desc: &str) -> Value {
    json!({"type": "string", "enum": options, "description": desc})
}
fn flag(desc: &str) -> Value {
    json!({"type": "boolean", "description": desc})
}
fn v3(desc: &str) -> Value {
    json!({"type": "array", "items": {"type": "number"}, "minItems": 3, "maxItems": 3, "description": desc})
}
fn points(desc: &str) -> Value {
    json!({"type": "array", "items": v3("x, y, z (mm)"), "description": desc})
}

const ENTITIES: &[&str] = &["plane", "cylinder", "sphere", "cone", "torus", "freeform", "width", "line", "circle", "point"];
const SYMBOLS: &[&str] = &[
    "straightness",
    "flatness",
    "circularity",
    "cylindricity",
    "line_profile",
    "surface_profile",
    "angularity",
    "perpendicularity",
    "parallelism",
    "position",
    "concentricity",
    "symmetry",
    "circular_runout",
    "total_runout",
];
const MATERIAL: &[&str] = &["rfs", "mmc", "lmc"];

fn target() -> Value {
    inner(
        &["persistent_name", "entity"],
        json!({
            "persistent_name": text("Persistent name of the model entity, given by the kernel"),
            "entity": choice(ENTITIES, "Geometry type of the entity"),
            "internal": flag("Internal feature (hole, slot) rather than external (pin, tab)"),
        }),
    )
}

fn dim_tolerance() -> Value {
    json!({"oneOf": [
        variant("bilateral", &["upper", "lower"], json!({"upper": num("Upper deviation (mm)"), "lower": num("Lower deviation (mm), signed")})),
        variant("symmetric", &["value"], json!({"value": pos("± value (mm)")})),
        variant("limits", &["min", "max"], json!({"min": num("Smallest size (mm)"), "max": num("Largest size (mm)")})),
        variant("fit", &["class"], json!({"class": text("ISO 286 class: H7 for a hole, g6 for a shaft")})),
        variant("basic", &[], json!({})),
    ]})
}

fn datum_ref() -> Value {
    inner(
        &["labels"],
        json!({
            "labels": {"type": "array", "items": {"type": "string"}, "minItems": 1, "description": "One label, or several for a common datum (A-B)"},
            "material": choice(MATERIAL, "RMB (rfs, default), MMB (mmc) or LMB (lmc)"),
        }),
    )
}

fn modifier() -> Value {
    json!({"oneOf": [
        variant("projected", &["length_mm"], json!({"length_mm": pos("Projected zone length (mm)")})),
        variant("free_state", &[], json!({})),
        variant("tangent_plane", &[], json!({})),
        variant("unequal", &["outer_mm"], json!({"outer_mm": {"type": "number", "minimum": 0, "description": "Part of the zone outside the material (mm)"}})),
        variant("statistical", &[], json!({})),
        variant("common_zone", &[], json!({})),
    ]})
}

fn frame() -> Value {
    inner(
        &["id", "target", "symbol", "tolerance_mm"],
        json!({
            "id": text("Frame id"),
            "target": target(),
            "symbol": choice(SYMBOLS, "Geometric characteristic"),
            "tolerance_mm": {"type": "number", "minimum": 0, "description": "Zone width or diameter (mm)"},
            "zone": choice(&["width", "diameter", "spherical_diameter"], "Zone shape, width by default"),
            "material": choice(MATERIAL, "Material condition on the tolerance: rfs (default), mmc, lmc"),
            "datums": {"type": "array", "items": datum_ref(), "maxItems": 3, "description": "Primary, secondary, tertiary"},
            "modifiers": {"type": "array", "items": modifier()},
            "pattern_count": {"type": "integer", "minimum": 1, "description": "4X: number of like features"},
            "size_dimension": text("Id of the feature's size dimension (needed for MMC and LMC)"),
        }),
    )
}

fn closure() -> Value {
    json!({"oneOf": [
        variant("linear", &[], json!({})),
        variant("spatial", &["target", "direction"], json!({"target": v3("Point whose displacement is the gap (mm)"), "direction": v3("Direction the gap is measured along")})),
    ]})
}

fn contributor() -> Value {
    inner(
        &["id", "nominal"],
        json!({
            "id": text("Contributor id"),
            "name": {"type": "string"},
            "nominal": num("Nominal value (mm, degrees for a rotation)"),
            "upper": num("Upper deviation, signed"),
            "lower": num("Lower deviation, signed"),
            "iso_class": text("ISO 286 class replacing upper and lower (H7, g6)"),
            "variable": {"oneOf": [
                variant("linear", &[], json!({"sensitivity": num("Sensitivity of the gap, +1 or -1 in a 1D chain")})),
                variant("translation", &["direction"], json!({"direction": v3("Direction of the length")})),
                variant("rotation", &["axis", "pivot"], json!({"axis": v3("Rotation axis"), "pivot": v3("Point on the axis (mm)")})),
            ]},
            "distribution": {"oneOf": [
                variant("normal", &[], json!({"sigmas": pos("Half tolerance in standard deviations (3 for Cp 1)")})),
                variant("uniform", &[], json!({})),
                variant("shifted_normal", &["shift"], json!({"sigmas": pos("Half tolerance in standard deviations"), "shift": num("Mean shift as a fraction of the half tolerance, signed")})),
            ]},
        }),
    )
}

/// Every command with its schema.
pub fn commands() -> Vec<Command> {
    vec![
        Command {
            id: "gdt.iso286.limits",
            summary: "Limits of an ISO 286 tolerance class (H7, g6, js5) at a nominal size up to 500 mm.",
            params: obj(&["nominal_mm", "class"], json!({"nominal_mm": pos("Nominal size (mm)"), "class": text("Tolerance class")})),
        },
        Command {
            id: "gdt.iso286.fit",
            summary: "A hole and shaft fit (H7/g6): both limits, clearance or interference, fit type.",
            params: obj(&["nominal_mm", "fit"], json!({"nominal_mm": pos("Nominal size (mm)"), "fit": text("hole/shaft, like H7/g6")})),
        },
        Command {
            id: "gdt.model.new",
            summary: "Start the MBD model of a part under ASME Y14.5-2018 or ISO 1101.",
            params: obj(
                &["standard"],
                json!({"standard": choice(&["asme_y14_5_2018", "iso_1101_2017"], "Standard the annotations follow"), "name": text("Part name")}),
            ),
        },
        Command {
            id: "gdt.model.load",
            summary: "Load a whole viaform.gdt/1 model (as written by gdt.model.get).",
            params: obj(&["model"], json!({"model": {"type": "object"}})),
        },
        Command {
            id: "gdt.model.get",
            summary: "The model as stable JSON (viaform.gdt/1).",
            params: obj(&[], json!({})),
        },
        Command {
            id: "gdt.datum.add",
            summary: "Declare a datum feature (A, B, C) on a model entity.",
            params: obj(&["label", "target"], json!({"label": text("Datum letter(s)"), "target": target()})),
        },
        Command {
            id: "gdt.dimension.add",
            summary: "Add a toleranced dimension: bilateral, symmetric, limits, ISO 286 class or basic.",
            params: obj(
                &["id", "target", "kind", "nominal", "tolerance"],
                json!({
                    "id": text("Dimension id"),
                    "target": target(),
                    "kind": choice(&["diameter", "radius", "length", "width", "depth", "angle"], "What the dimension measures"),
                    "nominal": num("Nominal value (mm or degrees)"),
                    "tolerance": dim_tolerance(),
                    "envelope": flag("ISO envelope requirement (E)"),
                    "independency": flag("Independency (I)"),
                }),
            ),
        },
        Command {
            id: "gdt.frame.add",
            summary: "Add a feature control frame; answers the frame's issues without refusing it.",
            params: obj(&["frame"], json!({"frame": frame()})),
        },
        Command {
            id: "gdt.remove",
            summary: "Remove a dimension, frame (by id) or datum (by label).",
            params: obj(&["id"], json!({"id": text("Dimension or frame id, or datum label")})),
        },
        Command {
            id: "gdt.validate",
            summary: "Semantic check of the whole model: errors and warnings with paths and messages.",
            params: obj(&[], json!({})),
        },
        Command {
            id: "gdt.evaluate",
            summary: "Judge a frame on measured points (flatness, cylindricity, position with bonus, surface profile), three-state verdict.",
            params: obj(
                &["frame_id"],
                json!({
                    "frame_id": text("Frame to judge"),
                    "method": choice(&["minimum_zone", "least_squares"], "Fit criterion, minimum zone by default"),
                    "points": points("Measured surface points in the datum reference frame (mm)"),
                    "axis_points": points("Derived points for position: axis points, centres, median points"),
                    "nominal": {"type": "array", "items": inner(&["point", "normal"], json!({"point": v3("Nominal point (mm)"), "normal": v3("Outward normal")})), "description": "Profile: nominal point and normal per measured point"},
                    "true_position": inner(&["point"], json!({"point": v3("True position (mm)"), "direction": v3("True axis, or zone normal for a width zone")})),
                    "actual_size_mm": pos("Actual size of the feature, for MMC and LMC"),
                    "u_mm": {"type": "number", "minimum": 0, "description": "Standard uncertainty of the evaluated value (mm), supplied"},
                    "k": pos("Coverage factor, 2 by default"),
                    "decision_rule": choice(&["iso14253_guard", "simple"], "Default iso14253_guard"),
                    "instrument": text("Instrument name for the characteristic"),
                    "body": text("Body name for the characteristic anchor, part by default"),
                    "axis_hint": v3("Seed for the cylinder axis"),
                }),
            ),
        },
        Command {
            id: "stackup.new",
            summary: "Start a tolerance chain: 1D (linear) or linearised 3D (spatial target and direction), with gap limits.",
            params: obj(
                &["id", "closure"],
                json!({
                    "id": text("Stack-up id"),
                    "name": {"type": "string"},
                    "closure": closure(),
                    "lsl_mm": num("Lower limit of the gap (mm)"),
                    "usl_mm": num("Upper limit of the gap (mm)"),
                }),
            ),
        },
        Command {
            id: "stackup.contributor.add",
            summary: "Add a link to a chain: nominal, deviations or ISO class, sensitivity or 3D geometry, distribution.",
            params: obj(&["stackup_id", "contributor"], json!({"stackup_id": text("Stack-up id"), "contributor": contributor()})),
        },
        Command {
            id: "stackup.analyze",
            summary: "Worst case, RSS and Monte Carlo of a chain, contributions per link, estimated nonconforming rate.",
            params: obj(
                &["stackup_id"],
                json!({
                    "stackup_id": text("Stack-up id"),
                    "methods": {"type": "array", "items": choice(&["worst_case", "rss", "monte_carlo"], "Method")},
                    "samples": {"type": "integer", "minimum": 100, "maximum": 20000000, "description": "Monte Carlo samples, 100000 by default"},
                    "seed": {"type": "integer", "minimum": 0, "description": "Monte Carlo seed (deterministic)"},
                    "z": pos("Standard deviations for the RSS range, 3 by default"),
                }),
            ),
        },
        Command {
            id: "stackup.get",
            summary: "A chain as stable JSON.",
            params: obj(&["stackup_id"], json!({"stackup_id": text("Stack-up id")})),
        },
    ]
}
