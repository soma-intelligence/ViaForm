//! `cam.*` commands: a name, a JSON schema of the input, and [`run`] taking and returning JSON.

use crate::geom::{offset, Loop, Profile};
use crate::ops2d::{
    chamfer, contour, drill, face, pocket, ChamferParams, ContourParams, DrillParams, FaceParams,
    PocketParams,
};
use crate::ops3d::{finish_raster, rough_levels, Finish3dParams, Rough3dParams};
use crate::path::Program;
use crate::post::{post_by_name, PostOptions};
use crate::sim::{simulate, SimOptions, Stock};
use crate::tool::{feeds, library, material, materials, Tool};
use crate::{CamError, Result};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// A command with the JSON schema of its input.
#[derive(Clone, Debug, Serialize)]
pub struct Command {
    pub name: &'static str,
    pub description: &'static str,
    pub schema: Value,
}

fn num() -> Value {
    json!({"type": "number"})
}
fn pos() -> Value {
    json!({"type": "number", "exclusiveMinimum": 0})
}
fn p2() -> Value {
    json!({"type": "array", "items": {"type": "number"}, "minItems": 2, "maxItems": 2, "description": "[x, y] mm"})
}
fn p3() -> Value {
    json!({"type": "array", "items": {"type": "number"}, "minItems": 3, "maxItems": 3, "description": "[x, y, z] mm"})
}
fn lp() -> Value {
    json!({"type": "array", "items": p2(), "minItems": 3, "description": "closed loop of points"})
}
fn profile() -> Value {
    json!({"type": "object", "required": ["outer"], "properties": {"outer": lp(), "holes": {"type": "array", "items": lp()}}})
}
fn tool() -> Value {
    json!({
        "type": "object",
        "required": ["id", "name", "kind", "diameter", "flute_length", "stickout", "holder_diameter", "flutes"],
        "properties": {
            "id": {"type": "integer", "minimum": 0},
            "name": {"type": "string"},
            "kind": {"oneOf": [
                {"type": "object", "required": ["type"], "properties": {"type": {"const": "flat"}}},
                {"type": "object", "required": ["type"], "properties": {"type": {"const": "ball"}}},
                {"type": "object", "required": ["type", "corner_radius"], "properties": {"type": {"const": "bull"}, "corner_radius": pos()}},
                {"type": "object", "required": ["type", "point_angle"], "properties": {"type": {"const": "drill"}, "point_angle": pos()}},
                {"type": "object", "required": ["type", "angle", "tip_diameter"], "properties": {"type": {"const": "chamfer"}, "angle": pos(), "tip_diameter": num()}}
            ]},
            "diameter": pos(), "flute_length": pos(), "stickout": pos(), "holder_diameter": pos(),
            "flutes": {"type": "integer", "minimum": 1}
        }
    })
}
fn entry() -> Value {
    json!({"oneOf": [
        {"type": "object", "required": ["type"], "properties": {"type": {"const": "plunge"}}},
        {"type": "object", "required": ["type", "angle"], "properties": {"type": {"const": "ramp"}, "angle": pos()}},
        {"type": "object", "required": ["type", "radius", "angle"], "properties": {"type": {"const": "helix"}, "radius": pos(), "angle": pos()}}
    ]})
}
fn cut() -> Value {
    json!({
        "type": "object",
        "required": ["tool", "rpm", "feed", "plunge", "top", "bottom", "stepdown", "safe_z"],
        "properties": {
            "tool": tool(), "rpm": pos(), "feed": pos(), "plunge": pos(), "top": num(), "bottom": num(),
            "stepdown": pos(), "safe_z": num(), "clearance": num(), "coolant": {"type": "boolean"}, "tolerance": pos()
        }
    })
}
fn stock() -> Value {
    json!({"type": "object", "required": ["min", "max"], "properties": {"min": p3(), "max": p3()}})
}
fn mesh() -> Value {
    json!({"type": "object", "required": ["vertices", "triangles"], "properties": {
        "vertices": {"type": "array", "items": p3()},
        "triangles": {"type": "array", "items": {"type": "array", "items": {"type": "integer", "minimum": 0}, "minItems": 3, "maxItems": 3}}
    }})
}
fn program() -> Value {
    json!({"type": "object", "required": ["name", "safe_z", "toolpaths"], "description": "a program as returned by the operations, wrapped",
        "properties": {"name": {"type": "string"}, "safe_z": num(), "rapid_rate": pos(), "start": p3(), "toolpaths": {"type": "array", "items": {"type": "object"}}}})
}
fn obj(required: &[&str], props: Value) -> Value {
    json!({"type": "object", "required": required, "properties": props})
}
fn side() -> Value {
    json!({"enum": ["outside", "inside", "on"]})
}

/// Every command.
pub fn commands() -> Vec<Command> {
    vec![
        Command { name: "cam.tools", description: "The default tool library.", schema: obj(&[], json!({})) },
        Command { name: "cam.materials", description: "Built-in materials with starting cutting data.", schema: obj(&[], json!({})) },
        Command {
            name: "cam.feeds",
            description: "Spindle speed and feeds for a tool in a material (rpm = Vc 1000 / (pi D), feed = rpm z fz).",
            schema: obj(&["tool", "material"], json!({"tool": tool(), "material": {"type": "string"}, "max_rpm": pos()})),
        },
        Command { name: "cam.offset", description: "Offsets a profile: positive grows, negative shrinks.", schema: obj(&["profile", "distance"], json!({"profile": profile(), "distance": num(), "tolerance": pos()})) },
        Command {
            name: "cam.face",
            description: "Facing toolpath over a rectangle.",
            schema: obj(&["min", "max", "cut", "stepover"], json!({"min": p2(), "max": p2(), "cut": cut(), "stepover": pos()})),
        },
        Command {
            name: "cam.pocket",
            description: "Pocket toolpath (offsets or zigzag, ramp or helix entry, depth passes); holes are islands.",
            schema: obj(
                &["profile", "cut", "stepover"],
                json!({"profile": profile(), "cut": cut(), "stepover": pos(), "strategy": {"enum": ["offset", "zigzag"]}, "entry": entry(), "stock_to_leave": num(), "climb": {"type": "boolean"}}),
            ),
        },
        Command {
            name: "cam.contour",
            description: "Contour toolpath with radius compensation (computer or control) and tabs.",
            schema: obj(
                &["profile", "cut"],
                json!({"profile": profile(), "cut": cut(), "side": side(), "compensation": {"enum": ["computer", "control"]}, "climb": {"type": "boolean"},
                    "tabs": {"type": "object", "required": ["count", "width", "height"], "properties": {"count": {"type": "integer", "minimum": 0}, "width": pos(), "height": pos()}},
                    "entry": entry(), "stock_to_leave": num()}),
            ),
        },
        Command {
            name: "cam.drill",
            description: "Drilling toolpath, simple or pecking.",
            schema: obj(
                &["points", "tool", "rpm", "feed", "top", "bottom", "safe_z"],
                json!({"points": {"type": "array", "items": p2(), "minItems": 1}, "tool": tool(), "rpm": pos(), "feed": pos(), "top": num(), "bottom": num(), "peck": pos(), "safe_z": num(), "clearance": num(), "coolant": {"type": "boolean"}}),
            ),
        },
        Command {
            name: "cam.chamfer",
            description: "Chamfer of the top edges of a profile with a chamfer mill.",
            schema: obj(
                &["profile", "tool", "rpm", "feed", "plunge", "top", "width", "safe_z"],
                json!({"profile": profile(), "tool": tool(), "rpm": pos(), "feed": pos(), "plunge": pos(), "top": num(), "width": pos(), "side": side(), "safe_z": num(), "clearance": num(), "extra_depth": num(), "climb": {"type": "boolean"}, "tolerance": pos(), "coolant": {"type": "boolean"}}),
            ),
        },
        Command {
            name: "cam.rough3d",
            description: "Roughing by Z levels over a mesh (drop cutter).",
            schema: obj(&["mesh", "stock", "cut", "stepover"], json!({"mesh": mesh(), "stock": stock(), "cut": cut(), "stepover": pos(), "stock_to_leave": num(), "sample": pos(), "entry": entry()})),
        },
        Command {
            name: "cam.finish3d",
            description: "Parallel (raster) finishing over a mesh with a ball end mill (drop cutter).",
            schema: obj(
                &["mesh", "tool", "rpm", "feed", "plunge", "safe_z", "top", "stepover"],
                json!({"mesh": mesh(), "tool": tool(), "rpm": pos(), "feed": pos(), "plunge": pos(), "safe_z": num(), "top": num(), "stepover": pos(), "sample": pos(), "tolerance": pos(), "min": p2(), "max": p2(), "floor": num(), "clearance": num(), "coolant": {"type": "boolean"}}),
            ),
        },
        Command {
            name: "cam.simulate",
            description: "Heightmap simulation: removed and remaining material, rapids in material, shank and holder collisions, time.",
            schema: obj(&["program", "stock"], json!({"program": program(), "stock": stock(), "cell": pos()})),
        },
        Command {
            name: "cam.post",
            description: "G-code of a program for a post (grbl or fanuc), with arcs where they fit.",
            schema: obj(&["program", "post"], json!({"program": program(), "post": {"enum": ["grbl", "fanuc"]}, "arcs": {"type": "boolean"}, "arc_tolerance": pos(), "decimals": {"type": "integer", "minimum": 1, "maximum": 6}, "program_number": {"type": "integer", "minimum": 0}})),
        },
    ]
}

fn parse<T: DeserializeOwned>(v: &Value) -> Result<T> {
    serde_json::from_value(v.clone()).map_err(|e| CamError::Invalid(e.to_string()))
}

fn out<T: Serialize>(v: &T) -> Result<Value> {
    serde_json::to_value(v).map_err(|e| CamError::Invalid(e.to_string()))
}

#[derive(Deserialize)]
struct FeedsIn {
    tool: Tool,
    material: String,
    #[serde(default)]
    max_rpm: Option<f64>,
}

#[derive(Deserialize)]
struct OffsetIn {
    profile: Profile,
    distance: f64,
    #[serde(default)]
    tolerance: Option<f64>,
}

#[derive(Deserialize)]
struct SimIn {
    program: Program,
    stock: Stock,
    #[serde(default)]
    cell: Option<f64>,
}

#[derive(Deserialize)]
struct PostIn {
    program: Program,
    post: String,
    #[serde(flatten)]
    options: PostOptsIn,
}

#[derive(Deserialize)]
struct PostOptsIn {
    #[serde(default)]
    arcs: Option<bool>,
    #[serde(default)]
    arc_tolerance: Option<f64>,
    #[serde(default)]
    decimals: Option<usize>,
    #[serde(default)]
    program_number: Option<u32>,
}

/// Runs a command on its JSON input.
pub fn run(name: &str, input: &Value) -> Result<Value> {
    match name {
        "cam.tools" => out(&library()),
        "cam.materials" => out(&materials()),
        "cam.feeds" => {
            let i: FeedsIn = parse(input)?;
            let m = material(&i.material)
                .ok_or_else(|| CamError::Invalid(format!("unknown material {}", i.material)))?;
            out(&feeds(&i.tool, &m, i.max_rpm.unwrap_or(24_000.0))?)
        }
        "cam.offset" => {
            let i: OffsetIn = parse(input)?;
            i.profile.validate()?;
            let loops: Vec<Loop> =
                offset(&i.profile.loops(), i.distance, i.tolerance.unwrap_or(0.01));
            out(&json!({ "loops": loops }))
        }
        "cam.face" => out(&face(&parse::<FaceParams>(input)?)?),
        "cam.pocket" => out(&pocket(&parse::<PocketParams>(input)?)?),
        "cam.contour" => out(&contour(&parse::<ContourParams>(input)?)?),
        "cam.drill" => out(&drill(&parse::<DrillParams>(input)?)?),
        "cam.chamfer" => out(&chamfer(&parse::<ChamferParams>(input)?)?),
        "cam.rough3d" => out(&rough_levels(&parse::<Rough3dParams>(input)?)?),
        "cam.finish3d" => out(&finish_raster(&parse::<Finish3dParams>(input)?)?),
        "cam.simulate" => {
            let i: SimIn = parse(input)?;
            let opts = SimOptions {
                cell: i.cell.unwrap_or(0.25),
            };
            let (hm, report) = simulate(&i.program, &i.stock, &opts)?;
            out(
                &json!({ "report": report, "heightmap": { "nx": hm.nx, "ny": hm.ny, "cell": hm.cell, "min": hm.range().0, "max": hm.range().1 } }),
            )
        }
        "cam.post" => {
            let i: PostIn = parse(input)?;
            let post = post_by_name(&i.post)
                .ok_or_else(|| CamError::Invalid(format!("unknown post {}", i.post)))?;
            let d = PostOptions::default();
            let opts = PostOptions {
                arcs: i.options.arcs.unwrap_or(d.arcs),
                arc_tolerance: i.options.arc_tolerance.unwrap_or(d.arc_tolerance),
                decimals: i.options.decimals.unwrap_or(d.decimals),
                program_number: i.options.program_number.unwrap_or(d.program_number),
            };
            out(&json!({ "post": post.name(), "gcode": post.post(&i.program, &opts)? }))
        }
        _ => Err(CamError::Invalid(format!("unknown command {name}"))),
    }
}
