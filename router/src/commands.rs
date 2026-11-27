//! The `route.*` commands (and a few board and history commands), JSON in and out. Each
//! command publishes a JSON Schema and checks its input against it before running.
//! Lengths are millimetres, points `{"x": mm, "y": mm}`, layers by name.

use crate::drc::check_board;
use crate::geom::{Posture, Pt, mm};
use crate::model::Board;
use crate::router::{Mode, Router, StartParams};
use crate::tune::TuneParams;
use serde::Serialize;
use serde_json::{Value, json};
use viaform_ecadpro::schema::{array, boolean, enumer, nonneg, object, pos, string, validate};

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct CommandError {
    pub code: &'static str,
    pub message: String,
}

impl CommandError {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        CommandError { code, message: message.into() }
    }
}

pub type Res = Result<Value, CommandError>;

pub const COMMANDS: &[&str] = &[
    "board.load",
    "board.get",
    "board.check",
    "route.start",
    "route.move",
    "route.via",
    "route.commit",
    "route.cancel",
    "route.tune",
    "history.undo",
    "history.redo",
];

fn point(desc: &str) -> Value {
    json!({
        "type": "object",
        "properties": {"x": {"type": "number"}, "y": {"type": "number"}},
        "required": ["x", "y"],
        "additionalProperties": false,
        "description": desc
    })
}

fn net_ref(desc: &str) -> Value {
    json!({"type": ["integer", "string"], "description": desc})
}

/// The JSON Schema of a command's parameters.
pub fn schema(id: &str) -> Option<Value> {
    let mut s = match id {
        "board.load" => object(&[("board", json!({"type": "object", "description": "board JSON (layers, rules, classes, nets, pairs, outline, items)"}))], &["board"], "Replace the board (one undo step)."),
        "board.get" => object(&[], &[], "The board as JSON."),
        "board.check" => object(&[], &[], "Clearance check of the whole board."),
        "route.start" => object(
            &[
                ("at", point("start point (on a pad, via or track end of the net)")),
                ("layer", string("copper layer name")),
                ("net", net_ref("net id or name; default: the copper under `at`")),
                ("width", pos("track width (mm); default: the net class width")),
                ("mode", enumer(&["ignore", "walkaround", "shove"], "obstacle handling; default shove")),
                ("posture", enumer(&["straight_first", "diagonal_first"], "which leg of the 45 degree head comes first")),
                ("smooth", boolean("smooth pushed tracks and walkaround paths; default true")),
                ("max_iterations", json!({"type": "integer", "minimum": 1, "description": "shove chain limit; default 400"})),
                ("pair", object(
                    &[
                        ("at_n", point("start of the pair's other line")),
                        ("gap", pos("edge-to-edge gap (mm); default: the declared pair gap")),
                        ("rule", json!({"type": "object", "description": "viaform-ecadpro differential pair rule (gap, max_uncoupled, max_skew..); its gap wins"})),
                    ],
                    &["at_n"],
                    "route a declared differential pair together",
                )),
            ],
            &["at", "layer"],
            "Start an interactive route.",
        ),
        "route.move" => object(&[("to", point("cursor"))], &["to"], "Move the head to the cursor; pushed tracks spring back when it leaves."),
        "route.via" => object(&[("layer", string("layer to continue on"))], &["layer"], "Place a via at the head end and continue on another layer."),
        "route.commit" => object(&[], &[], "Write the route into the board (one undo step)."),
        "route.cancel" => object(&[], &[], "Drop the route in progress."),
        "route.tune" => object(
            &[
                ("net", net_ref("net to tune (for a pair, either net)")),
                ("item", json!({"type": "integer", "description": "a segment of the line to tune"})),
                ("pair", boolean("tune the declared pair of `net` together")),
                ("target", pos("target net length (mm)")),
                ("match_net", net_ref("match this net's length")),
                ("zone", array(point("vertex"), "polygon the meanders must stay in")),
                ("style", enumer(&["trombone", "sawtooth"], "meander style")),
                ("side", enumer(&["left", "right", "auto"], "side of the bumps")),
                ("spacing", pos("spacing between meander runs (mm); default: the class clearance")),
                ("max_amplitude", pos("largest bump height (mm)")),
                ("tolerance", nonneg("length tolerance (mm)")),
            ],
            &[],
            "Lengthen a track or a pair with meanders in the free space (one undo step).",
        ),
        "history.undo" => object(&[], &[], "Undo the last board change."),
        "history.redo" => object(&[], &[], "Redo."),
        _ => return None,
    };
    s["$schema"] = json!("https://json-schema.org/draft/2020-12/schema");
    s["title"] = json!(id);
    Some(s)
}

fn layer_of(b: &Board, v: &Value) -> Result<u8, CommandError> {
    let name = v.as_str().unwrap_or_default();
    b.layer_index(name).ok_or_else(|| CommandError::new("bad_layer", format!("unknown layer {name}")))
}

fn net_of(b: &Board, v: &Value) -> Result<u32, CommandError> {
    match v {
        Value::String(s) => b.net_by_name(s).ok_or_else(|| CommandError::new("bad_net", format!("unknown net {s}"))),
        _ => v
            .as_u64()
            .map(|n| n as u32)
            .filter(|n| b.nets.contains_key(n))
            .ok_or_else(|| CommandError::new("bad_net", format!("unknown net {v}"))),
    }
}

fn pt(v: &Value) -> Pt {
    Pt::mm(v["x"].as_f64().unwrap_or(0.0), v["y"].as_f64().unwrap_or(0.0))
}

fn fail(code: &'static str) -> impl Fn(String) -> CommandError {
    move |m| CommandError::new(code, m)
}

/// Run a command on the router.
pub fn run(r: &mut Router, id: &str, params: &Value) -> Res {
    let sch = schema(id).ok_or_else(|| CommandError::new("unknown_command", format!("unknown command {id}")))?;
    let errs = validate(&sch, params);
    if !errs.is_empty() {
        return Err(CommandError::new("invalid_params", errs.join("; ")));
    }
    match id {
        "board.load" => {
            let b = Board::from_json(&params["board"]).map_err(fail("bad_board"))?;
            r.load(b).map_err(fail("busy"))?;
            Ok(json!({"items": r.board.items().len()}))
        }
        "board.get" => Ok(r.preview().to_json()),
        "board.check" => {
            let v = check_board(&r.preview());
            Ok(json!({"ok": v.is_empty(), "violations": v}))
        }
        "route.start" => {
            let b = &r.board;
            let layer = layer_of(b, &params["layer"])?;
            let mode: Mode = params.get("mode").map(|m| serde_json::from_value(m.clone()).unwrap_or_default()).unwrap_or_default();
            let mut sp = StartParams::new(pt(&params["at"]), layer, mode);
            if let Some(n) = params.get("net") {
                sp.net = Some(net_of(b, n)?);
            }
            sp.width = params.get("width").and_then(Value::as_f64).map(mm);
            if let Some(p) = params.get("posture") {
                sp.posture = serde_json::from_value::<Posture>(p.clone()).unwrap_or_default();
            }
            sp.smooth = params.get("smooth").and_then(Value::as_bool).unwrap_or(true);
            if let Some(m) = params.get("max_iterations").and_then(Value::as_u64) {
                sp.max_iterations = m as usize;
            }
            if let Some(pp) = params.get("pair") {
                sp.pair_at = Some(pt(&pp["at_n"]));
                sp.gap = pp.get("gap").and_then(Value::as_f64).map(mm);
                if let Some(rule) = pp.get("rule") {
                    sp.rule = Some(serde_json::from_value(rule.clone()).map_err(|e| CommandError::new("bad_rule", e.to_string()))?);
                }
            }
            r.start(sp).map_err(fail("cannot_start"))?;
            let s = r.session().expect("session");
            Ok(json!({"net": s.net, "layer": s.base.layer_name(s.layer), "width": crate::geom::to_mm(s.width), "mode": s.mode, "pair": s.pair.is_some()}))
        }
        "route.move" => {
            let rep = r.move_to(pt(&params["to"])).map_err(fail("no_route"))?;
            Ok(serde_json::to_value(rep).expect("report serialises"))
        }
        "route.via" => {
            let layer = layer_of(&r.board, &params["layer"])?;
            let at = r.via(layer).map_err(fail("via_refused"))?;
            Ok(json!({"at": at, "layer": params["layer"]}))
        }
        "route.commit" => r.commit().map_err(fail("no_route")),
        "route.cancel" => {
            r.cancel().map_err(fail("no_route"))?;
            Ok(json!({}))
        }
        "route.tune" => {
            let mut p = params.clone();
            for k in ["net", "match_net"] {
                if let Some(v) = params.get(k) {
                    p[k] = json!(net_of(&r.board, v)?);
                }
            }
            let tp: TuneParams = serde_json::from_value(p).map_err(|e| CommandError::new("invalid_params", e.to_string()))?;
            let rep = r.tune(&tp).map_err(fail("tune_refused"))?;
            Ok(serde_json::to_value(rep).expect("report serialises"))
        }
        "history.undo" => {
            r.undo().map_err(fail("history"))?;
            Ok(json!({}))
        }
        "history.redo" => {
            r.redo().map_err(fail("history"))?;
            Ok(json!({}))
        }
        _ => Err(CommandError::new("unknown_command", id.to_string())),
    }
}

/// Every command with its schema.
pub fn catalogue() -> Value {
    Value::Array(COMMANDS.iter().map(|c| json!({"id": c, "schema": schema(c)})).collect())
}
