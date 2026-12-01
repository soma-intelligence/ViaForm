//! Domain "mechanical": GD&T and tolerance stack-ups (gdt), CAM (cam), fatigue and motion
//! (durability, as `fatigue.*`).

use serde_json::{Value, json};

use crate::registry::Registry;
use crate::sch::{self, a, i, o, obj, out, with_session};
use crate::{Cmd, Error, Res, detail_err, reset, session_of, strip_session};

const D: &str = "mechanical";

pub fn run(domain: &str, id: &str, p: &Value) -> Res {
    match domain {
        "gdt" => gdt(id, p),
        "cam" => cam(id, p),
        "fatigue" => fatigue(id, p),
        _ => Err(Error::unknown(id)),
    }
}

pub fn commands() -> Vec<Cmd> {
    let mut v = gdt_commands();
    v.extend(cam_commands());
    v.extend(fatigue_commands());
    v
}

// ---------------------------------------------------------------- gdt

static GDT: Registry<viaform_gdt::Session> = Registry::new();

fn gdt_inner(id: &str) -> Option<String> {
    let inner = match id.strip_prefix("gdt.stackup.") {
        Some(rest) => format!("stackup.{rest}"),
        None => id.to_string(),
    };
    viaform_gdt::commands().iter().any(|c| c.id == inner).then_some(inner)
}

fn gdt_err(e: viaform_gdt::GdtError) -> Error {
    Error::new(e.code, e.message)
}

fn gdt(id: &str, p: &Value) -> Res {
    match id {
        "gdt.reset" => return reset(&GDT, p),
        "gdt.stackup.quick" => return stackup_quick(p),
        _ => {}
    }
    let inner = gdt_inner(id).ok_or_else(|| Error::unknown(id))?;
    let params = strip_session(p);
    GDT.with(&session_of(p), viaform_gdt::Session::new, |s| s.call(&inner, &params)).map_err(gdt_err)
}

/// A one-call stack-up on a fresh session: new chain, its links, analysis.
fn stackup_quick(p: &Value) -> Res {
    let contributors = p
        .get("contributors")
        .and_then(Value::as_array)
        .filter(|c| !c.is_empty())
        .ok_or_else(|| Error::bad("`contributors` (non-empty array) is required"))?;
    let mut s = viaform_gdt::Session::new();
    let mut new = json!({"id": "quick", "closure": p.get("closure").cloned().unwrap_or(json!({"type": "linear"}))});
    for k in ["lsl_mm", "usl_mm", "name"] {
        if let Some(v) = p.get(k) {
            new[k] = v.clone();
        }
    }
    s.call("stackup.new", &new).map_err(gdt_err)?;
    for c in contributors {
        s.call("stackup.contributor.add", &json!({"stackup_id": "quick", "contributor": c})).map_err(gdt_err)?;
    }
    let mut an = json!({"stackup_id": "quick"});
    for k in ["methods", "samples", "seed", "z"] {
        if let Some(v) = p.get(k) {
            an[k] = v.clone();
        }
    }
    s.call("stackup.analyze", &an).map_err(gdt_err)
}

fn gdt_commands() -> Vec<Cmd> {
    let mut v: Vec<Cmd> = viaform_gdt::commands()
        .into_iter()
        .map(|c| {
            let id = if c.id.starts_with("stackup.") { format!("gdt.{}", c.id) } else { c.id.to_string() };
            Cmd::new(id, D, c.summary, with_session(c.params), out("command result"))
        })
        .map(|c| match c.id.as_str() {
            "gdt.iso286.fit" => c.example(json!({"nominal_mm": 20, "fit": "H7/g6"})),
            "gdt.iso286.limits" => c.example(json!({"nominal_mm": 20, "class": "H7"})),
            _ => c,
        })
        .collect();
    v.push(
        Cmd::new("gdt.stackup.quick", D, "One-call tolerance stack-up: a chain, its links and the worst case, RSS and Monte Carlo analysis (no session).",
            obj(&[("contributors", a(o("As gdt.stackup.contributor.add: {id, nominal, upper, lower | iso_class, variable, distribution}"), "Links")),
                  ("closure", o("{type: linear} (default) or {type: spatial, target, direction}")),
                  ("lsl_mm", json!({"type": "number"})), ("usl_mm", json!({"type": "number"})),
                  ("methods", a(json!({"enum": ["worst_case", "rss", "monte_carlo"]}), "Default all")),
                  ("samples", i("Monte Carlo samples")), ("seed", i("Monte Carlo seed")), ("z", json!({"type": "number"}))],
                &["contributors"]),
            out("analysis: worst case, rss, monte carlo, contributions"))
        .example(json!({"lsl_mm": 0.05, "usl_mm": 0.5, "contributors": [
            {"id": "housing", "nominal": 50.0, "upper": 0.1, "lower": -0.1, "variable": {"type": "linear", "sensitivity": 1.0}},
            {"id": "shaft", "nominal": 49.8, "upper": 0.05, "lower": -0.05, "variable": {"type": "linear", "sensitivity": -1.0}}],
            "methods": ["worst_case", "rss"]})),
    );
    v.push(Cmd::new("gdt.reset", D, "Drop the GD&T session (model and stack-ups).", sch::reset(), out("{dropped}")));
    v
}

// ---------------------------------------------------------------- cam

fn cam(id: &str, p: &Value) -> Res {
    if !viaform_cam::commands::commands().iter().any(|c| c.name == id) {
        return Err(Error::unknown(id));
    }
    viaform_cam::commands::run(id, &strip_session(p)).map_err(|e| match e {
        viaform_cam::CamError::Invalid(m) => Error::bad(m),
        viaform_cam::CamError::Unsupported(m) => Error::new("unsupported", m),
    })
}

fn cam_commands() -> Vec<Cmd> {
    viaform_cam::commands::commands()
        .into_iter()
        .map(|c| {
            let cmd = Cmd::new(c.name, D, c.description, c.schema, out("command result"));
            match c.name {
                "cam.tools" | "cam.materials" => cmd.example(json!({})),
                _ => cmd,
            }
        })
        .collect()
}

// ---------------------------------------------------------------- fatigue (durability)

fn fatigue_inner(id: &str) -> Option<String> {
    let rest = id.strip_prefix("fatigue.")?;
    let inner = if rest.starts_with("motion.") { rest.to_string() } else { format!("durability.{rest}") };
    viaform_durability::commands::COMMANDS.contains(&inner.as_str()).then_some(inner)
}

fn fatigue_outer(inner: &str) -> String {
    match inner.strip_prefix("durability.") {
        Some(rest) => format!("fatigue.{rest}"),
        None => format!("fatigue.{inner}"),
    }
}

fn fatigue(id: &str, p: &Value) -> Res {
    let inner = fatigue_inner(id).ok_or_else(|| Error::unknown(id))?;
    viaform_durability::commands::run(&inner, &strip_session(p)).map_err(|e| detail_err(e.message, &e.details))
}

fn fatigue_commands() -> Vec<Cmd> {
    viaform_durability::commands::COMMANDS
        .iter()
        .filter_map(|c| viaform_durability::commands::schema(c))
        .map(|s| {
            let id = fatigue_outer(s["id"].as_str().unwrap_or_default());
            let cmd = Cmd::new(id.clone(), D, s["summary"].as_str().unwrap_or_default(), s["input"].clone(), s["output"].clone());
            match id.as_str() {
                "fatigue.materials" | "fatigue.motion.schema" => cmd.example(json!({})),
                "fatigue.rainflow" => cmd.example(json!({"history": [0, 100, -50, 80, -20, 120, 0]})),
                _ => cmd,
            }
        })
        .collect()
}
