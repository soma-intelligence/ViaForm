//! The inspection commands, each with a JSON Schema for its parameters (the names of the loop 3
//! design, section 4.1). [`Session::call`] checks the parameters against the schema, then runs
//! the command. `bridge/src/inspect.rs` will forward `vf_inspect_call` here once the workspace
//! step wires the crate in.

use serde::Serialize;
use serde_json::{Value, json};

use crate::session::{InspectError, Res, Session, unsupported};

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

fn mm(desc: &str) -> Value {
    json!({"type": "number", "description": format!("{desc} (mm)")})
}
fn pos_mm(desc: &str) -> Value {
    json!({"type": "number", "exclusiveMinimum": 0, "description": format!("{desc} (mm)")})
}
fn text(desc: &str) -> Value {
    json!({"type": "string", "description": desc})
}
fn choice(options: &[&str], desc: &str) -> Value {
    json!({"type": "string", "enum": options, "description": desc})
}
fn flag(desc: &str) -> Value {
    json!({"type": "boolean", "description": desc})
}
fn point() -> Value {
    json!({"type": "array", "items": {"type": "number"}, "minItems": 3, "maxItems": 3})
}
fn mesh_inline() -> Value {
    json!({
        "type": "object",
        "description": "Design mesh in mm, Z up: vertices, triangles and optional named face groups",
        "required": ["vertices", "triangles"],
        "properties": {
            "vertices": {"type": "array", "items": point()},
            "triangles": {"type": "array", "items": {"type": "array", "items": {"type": "integer", "minimum": 0}, "minItems": 3, "maxItems": 3}},
            "regions": {"type": "object"}
        }
    })
}
fn part_source() -> [(&'static str, Value); 3] {
    [
        ("part_path", text("Mesh file of the design part (ply, obj, stl); OBJ groups become named faces")),
        ("part_units", choice(&["m", "cm", "mm", "in"], "Units of part_path (default mm)")),
        ("part_mesh", mesh_inline()),
    ]
}
fn with(mut base: Value, extra: impl IntoIterator<Item = (&'static str, Value)>) -> Value {
    if let Some(o) = base.as_object_mut() {
        for (k, v) in extra {
            o.insert(k.to_string(), v);
        }
    }
    base
}

/// Every command, in the order of the design table, then the profile command.
pub fn commands() -> Vec<Command> {
    let check_id = text("Check id from inspect.check.new");
    vec![
        Command {
            id: "inspect.check.new",
            summary: "Open a check of one made part against a design revision.",
            params: obj(
                &["part", "revision"],
                with(
                    json!({
                        "part": text("Body name (persistent), or a kept part such as witness-m"),
                        "revision": text("Design revision measured"),
                        "project": text("Project id (default local)"),
                        "make_item": text("Make manifest item or 3MF the part came from"),
                        "profile_id": text("Machine + material + settings profile"),
                        "check_id": text("Explicit id (default check-N)"),
                    }),
                    part_source(),
                ),
            ),
        },
        Command {
            id: "inspect.scan.import",
            summary: "Import a scan (mesh or point cloud), converted once to mm with Z up.",
            params: obj(
                &["check_id", "path", "source"],
                json!({
                    "check_id": check_id,
                    "path": text("Scan file"),
                    "format": choice(&["ply", "obj", "stl", "xyz", "usdz", "3mf"], "Default: from the extension"),
                    "source": choice(&["photo_full", "photo_reduced", "lidar", "truedepth", "external"], "How it was captured"),
                    "units": choice(&["m", "cm", "mm", "in"], "Units of the file (ScanKit writes m); default mm"),
                    "up_axis": choice(&["z", "y"], "Up axis of the file (ScanKit: y); default z"),
                    "u_mm": pos_mm("Systematic standard uncertainty of a surface point; default by source"),
                    "device": text("Capturing device (iPhone18,2) or scanner name"),
                }),
            ),
        },
        Command {
            id: "inspect.scale.solve",
            summary: "Fix the scan scale from reference spheres or a known length, with a capture quality check.",
            params: obj(
                &["check_id"],
                json!({
                    "check_id": check_id,
                    "method": choice(&["spheres", "known_length", "markers"], "Default spheres"),
                    "sphere_diameter_mm": pos_mm("Reference ball diameter"),
                    "sphere_spacing_mm": {"type": ["number", "array"], "items": {"type": "number"}, "description": "Centre spacing: one value (equilateral) or one per pair (mm)"},
                    "spacing_u_mm": pos_mm("Standard uncertainty of the spacing (default 0.01)"),
                    "diameter_u_mm": pos_mm("Standard uncertainty of the ball diameter (default 0.0005)"),
                    "count": {"type": "integer", "minimum": 1, "maximum": 8, "description": "Spheres to find (default 3)"},
                    "diameter_tol_mm": pos_mm("Largest ball diameter error to accept the capture (default 0.05)"),
                    "consistency": {"type": "number", "exclusiveMinimum": 0, "description": "Largest relative disagreement between pairs (default 0.001)"},
                    "known_length_mm": pos_mm("True length for method known_length"),
                    "known_length_u_mm": pos_mm("Its standard uncertainty (default 0.01)"),
                    "scan_points": {"type": "array", "items": point(), "minItems": 2, "maxItems": 2},
                }),
            ),
        },
        Command {
            id: "inspect.align",
            summary: "Rigid point-to-plane ICP of the scan onto the design. Never scales.",
            params: obj(
                &["check_id"],
                json!({
                    "check_id": check_id,
                    "method": choice(&["best_fit", "datums", "markers"], "Default best_fit"),
                    "datums": {"type": "array", "items": {"type": "string"}, "description": "Datum faces A, B, C by persistent name"},
                    "allow_scale": {"type": "boolean", "enum": [false], "description": "Always false"},
                    "crop_mm": json!({"type": "number", "minimum": 0, "description": "Keep scan points this close to the part box (mm, default 10)"}),
                    "max_distance_mm": pos_mm("Final pairing distance (default 1)"),
                    "initial": {"type": "array", "items": {"type": "number"}, "minItems": 16, "maxItems": 16, "description": "Starting pose, row-major 4x4"},
                }),
            ),
        },
        Command {
            id: "inspect.deviation",
            summary: "Signed deviation per design vertex, with mean, standard deviation, RMS, p95 and the worst spot.",
            params: obj(
                &["check_id"],
                json!({
                    "check_id": check_id,
                    "max_distance_mm": pos_mm("Farther is unseen (default 1)"),
                    "signed": flag("Signed distances (default true)"),
                    "patch_mm": json!({"type": "number", "minimum": 0, "description": "Local median radius against noise (mm, default 1)"}),
                    "bin_mm": pos_mm("Histogram bin (default 0.05)"),
                    "include_map": flag("Return the per-vertex map"),
                    "map_path": text("Write the map as little-endian f32 here"),
                }),
            ),
        },
        Command {
            id: "inspect.feature.fit",
            summary: "Fit a plane, cylinder, sphere or circle to the scan on one design face; optionally set a characteristic.",
            params: obj(
                &["check_id", "face", "kind"],
                json!({
                    "check_id": check_id,
                    "face": text("Persistent name of the design face"),
                    "kind": choice(&["plane", "cylinder", "sphere", "circle"], "Feature"),
                    "criterion": choice(&["least_squares", "minimum_zone"], "Default least_squares"),
                    "region": {"type": "object", "description": "Override: {triangles: [...]} or {box: [[x0,y0,z0],[x1,y1,z1]]}"},
                    "max_distance_mm": pos_mm("Scan points this close to the face count (default 0.5)"),
                    "edge_margin_mm": json!({"type": "number", "minimum": 0, "description": "Ignore points this close to the face border (mm, default 1)"}),
                    "axis_hint": point(),
                    "characteristic": {
                        "type": "object",
                        "required": ["id", "kind"],
                        "properties": {
                            "id": text("Characteristic id"),
                            "kind": choice(&["diameter", "radius", "flatness", "roundness", "cylindricity", "straightness", "profile"], "What the fit measures"),
                            "nominal": mm("Nominal size"),
                            "lower": mm("Lower deviation"),
                            "upper": mm("Upper deviation"),
                        }
                    },
                }),
            ),
        },
        Command {
            id: "inspect.measure.add",
            summary: "Add a caliper or probe reading to a characteristic (readings average, uncertainties combine).",
            params: obj(
                &["check_id", "characteristic", "value_mm", "uncertainty_mm", "instrument"],
                json!({
                    "check_id": check_id,
                    "characteristic": text("Characteristic id (witness ids LX, D3... are known)"),
                    "value_mm": mm("Reading"),
                    "uncertainty_mm": pos_mm("Standard uncertainty of the instrument"),
                    "instrument": {
                        "type": "object",
                        "required": ["id", "kind"],
                        "properties": {
                            "id": text("Instrument id"),
                            "kind": choice(&["ble_caliper", "manual_entry", "kit_probe", "external_import"], "viaform.measure/1 instrument kind"),
                            "model": text("Model (Sylvac S_Cal EVO)"),
                            "serial": text("Serial number (hashed when shared)"),
                            "resolution_mm": pos_mm("Display step"),
                        }
                    },
                    "kind": choice(&["length", "diameter", "radius", "thickness", "angle", "flatness", "straightness", "roundness", "cylindricity", "parallelism", "perpendicularity", "position", "profile"], "For a new characteristic"),
                    "nominal": mm("For a new characteristic"),
                    "lower": mm("Lower deviation"),
                    "upper": mm("Upper deviation"),
                    "face": text("Persistent name of the face"),
                    "axis": choice(&["x", "y", "z", "hole"], "Printed dimension type, for compensation fits"),
                }),
            ),
        },
        Command {
            id: "inspect.judge",
            summary: "Verdict per characteristic and overall, ISO 14253-1 guard band (conforming, nonconforming, indeterminate).",
            params: obj(
                &["check_id"],
                json!({
                    "check_id": check_id,
                    "tolerances": choice(&["explicit", "profile_default", "drawing"], "Where missing limits come from (default explicit)"),
                    "decision_rule": choice(&["iso14253_guard", "simple"], "Default iso14253_guard"),
                    "profile_id": text("Profile for profile_default when the check has none"),
                }),
            ),
        },
        Command {
            id: "inspect.report",
            summary: "Inspection report as JSON or CSV (PDF later).",
            params: obj(
                &["check_id"],
                json!({
                    "check_id": check_id,
                    "format": choice(&["json", "csv", "pdf"], "Default json"),
                    "path": text("Write the report here"),
                }),
            ),
        },
        Command {
            id: "inspect.record",
            summary: "Build the viaform.measure/1 inspection record, validated, ready for the shared model.",
            params: obj(
                &["check_id"],
                json!({
                    "check_id": check_id,
                    "share": flag("Feed the shared model (default true, decision P-D9)"),
                    "notice_version": text("Collection notice shown (default 2026-11-27)"),
                    "accepted_utc": text("When the user accepted (default: now)"),
                    "operator": text("Pseudonymous operator id (never shared)"),
                    "notes": text("Free text (never shared)"),
                    "path": text("Write the record here"),
                    "map_path": text("Write the deviation map blob here"),
                    "map_uri": text("URI to cite for the map (default map_path)"),
                    "scan_record": text("Id of the scan record"),
                    "accepted_anyway": flag("The user keeps the part despite the verdict"),
                    "created_utc": text("Override the creation time (RFC 3339)"),
                    "id": text("Override the record id"),
                    "conditions": {"type": "object", "properties": {
                        "temperature_c": {"type": "number"}, "humidity": {"type": "number", "minimum": 0, "maximum": 1},
                        "source": {"type": "string"}}},
                }),
            ),
        },
        Command {
            id: "compensate.artifact.generate",
            summary: "Generate the witness part and the dimensions to measure on it.",
            params: obj(
                &[],
                json!({
                    "profile_id": text("Profile the witness is for"),
                    "size": choice(&["s", "m", "l"], "60, 100 or 150 mm plate (default m)"),
                    "path": text("Write the witness mesh (stl, or obj with named faces)"),
                }),
            ),
        },
        Command {
            id: "compensate.profile.fit",
            summary: "Fit the profile's compensation model on measured checks; bumps the profile version.",
            params: obj(
                &["profile_id", "checks"],
                json!({
                    "profile_id": text("Profile"),
                    "model": choice(&["scale", "scale_holes", "field"], "Default scale_holes"),
                    "checks": {"type": "array", "items": {"type": "string"}, "minItems": 1},
                }),
            ),
        },
        Command {
            id: "compensate.preview",
            summary: "Compensated geometry of a part and the expected residual.",
            params: obj(
                &["profile_id"],
                with(
                    json!({
                        "profile_id": text("Profile with a fitted compensation"),
                        "part": text("Kept part name"),
                        "include_mesh": flag("Return the compensated mesh and per-vertex prediction"),
                        "keep_as": text("Keep the compensated mesh under this part name"),
                    }),
                    part_source(),
                ),
            ),
        },
        Command {
            id: "compensate.apply",
            summary: "Write the 3MF for the next print: slicer settings, or a pre-compensated mesh.",
            params: obj(
                &["profile_id", "make_item"],
                with(
                    json!({
                        "profile_id": text("Profile with a fitted compensation"),
                        "make_item": text("3MF path to write"),
                        "target": choice(&["slicer_params", "mesh"], "Default slicer_params"),
                        "part": text("Kept part name"),
                        "name": text("Object name in the 3MF"),
                    }),
                    part_source(),
                ),
            ),
        },
        Command {
            id: "compensate.profile.new",
            summary: "Create a machine + material + settings profile.",
            params: obj(
                &["id", "machine", "material"],
                json!({
                    "id": text("Profile id (a1-petg-02)"),
                    "machine": {"type": "object", "required": ["vendor", "model"], "properties": {
                        "vendor": {"type": "string"}, "model": {"type": "string"}, "nozzle_mm": {"type": "number", "exclusiveMinimum": 0}}},
                    "material": {"type": "object", "required": ["family"], "properties": {
                        "family": {"type": "string"}, "brand": {"type": "string"}, "product": {"type": "string"}}},
                    "settings": {"type": "object", "description": "layer_mm, walls, infill, nozzle_c, bed_c, plate..."},
                    "default_tolerance_mm": pos_mm("Default size tolerance, plus or minus (default 0.2)"),
                    "default_form_tolerance_mm": pos_mm("Default form tolerance (default 0.2)"),
                }),
            ),
        },
    ]
}

/// The schema of one command, or `None` when unknown.
pub fn schema(id: &str) -> Option<Value> {
    commands().into_iter().find(|c| c.id == id).map(|c| c.params)
}

impl Session {
    /// Run one command: parameters checked against its schema first.
    pub fn call(&mut self, id: &str, params: &Value) -> Res<Value> {
        if id == "inspect.schema" {
            return Ok(match params.get("id").and_then(Value::as_str) {
                Some(cmd) => schema(cmd).unwrap_or(Value::Null),
                None => serde_json::to_value(commands()).unwrap_or(Value::Null),
            });
        }
        let Some(sch) = schema(id) else {
            return Err(unsupported(format!("unknown command `{id}`")));
        };
        let params = if params.is_null() { json!({}) } else { params.clone() };
        let problems = crate::schema::check(&sch, &params);
        if !problems.is_empty() {
            return Err(InspectError {
                code: "bad_params",
                message: problems.join("; "),
            });
        }
        match id {
            "inspect.check.new" => self.check_new(&params),
            "inspect.scan.import" => self.scan_import(&params),
            "inspect.scale.solve" => self.scale_solve(&params),
            "inspect.align" => self.align(&params),
            "inspect.deviation" => self.deviation(&params),
            "inspect.feature.fit" => self.feature_fit(&params),
            "inspect.measure.add" => self.measure_add(&params),
            "inspect.judge" => self.judge(&params),
            "inspect.report" => self.report(&params),
            "inspect.record" => self.record(&params),
            "compensate.artifact.generate" => self.artifact_generate(&params),
            "compensate.profile.fit" => self.profile_fit(&params),
            "compensate.preview" => self.preview(&params),
            "compensate.apply" => self.apply(&params),
            "compensate.profile.new" => self.profile_new(&params),
            _ => Err(unsupported(format!("unknown command `{id}`"))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fourteen_design_commands_plus_profiles() {
        let ids: Vec<&str> = commands().iter().map(|c| c.id).collect();
        assert_eq!(ids.len(), 15);
        for c in commands() {
            assert_eq!(c.params["type"], "object", "{}", c.id);
        }
        let mut s = Session::new();
        let e = s.call("inspect.align", &json!({"check_id": "c", "allow_scale": true})).unwrap_err();
        assert_eq!(e.code, "bad_params");
        let e = s.call("inspect.nope", &json!({})).unwrap_err();
        assert_eq!(e.code, "unsupported");
    }
}
