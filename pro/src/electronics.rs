//! Domain "electronics": stackups and impedance (ecadpro, `ecad.*`), signal and power
//! integrity (sipi, `sipi.*`), circuit simulation (spice), the interactive router (router,
//! `route.*`, one board per session) and multi-board systems (system, `system.*`).

use serde_json::{Value, json};
use viaform_router::router::Router;

use crate::registry::Registry;
use crate::sch::{self, e, out, sess, with_session};
use crate::{Cmd, Error, Res, detail_err, reset, session_of, strip_session, string_err};

const D: &str = "electronics";

pub fn run(domain: &str, id: &str, p: &Value) -> Res {
    match domain {
        "ecad" => ecad(id, p),
        "sipi" => sipi(id, p),
        "spice" => spice(id, p),
        "route" => route(id, p),
        "system" => system(id, p),
        _ => Err(Error::unknown(id)),
    }
}

pub fn commands() -> Vec<Cmd> {
    let mut v = ecad_commands();
    v.extend(sipi_commands());
    v.extend(spice_commands());
    v.extend(route_commands());
    v.extend(system_commands());
    v
}

// ---------------------------------------------------------------- ecad (ecadpro)

const ECAD: [(&str, &str); 9] = [
    ("ecad.stackup.templates", "List the built-in fab stackups, or return one."),
    ("ecad.stackup.validate", "Check a stackup: errors and warnings."),
    ("ecad.stackup.eval", "Dk/Df of every dielectric at a frequency, and layer depths."),
    ("ecad.impedance.calc", "Z0 or Zdiff, effective permittivity and delay of a line (formula, field solver or both)."),
    ("ecad.impedance.solve", "Width or gap for a target impedance."),
    ("ecad.impedance.section", "2D field solver on any rectangle cross-section."),
    ("ecad.diffpair.check", "Check a routed differential pair against its rule."),
    ("ecad.length.report", "Lengths, delays and matched-group deviations."),
    ("ecad.length.tune", "Meander the short nets of a group to its target."),
];

fn ecad(id: &str, p: &Value) -> Res {
    if !viaform_ecadpro::commands::COMMANDS.contains(&id) {
        return Err(Error::unknown(id));
    }
    viaform_ecadpro::commands::run(id, &strip_session(p)).map_err(|e| detail_err(e.message, &e.details))
}

fn ecad_commands() -> Vec<Cmd> {
    ECAD.iter()
        .filter_map(|(id, summary)| {
            let s = viaform_ecadpro::commands::schema(id)?;
            let c = Cmd::new(*id, D, *summary, s["input"].clone(), s["output"].clone());
            Some(match *id {
                "ecad.stackup.templates" => c.example(json!({})),
                _ => c,
            })
        })
        .collect()
}

// ---------------------------------------------------------------- sipi

fn sipi_inner(id: &str) -> Option<String> {
    let rest = id.strip_prefix("sipi.")?;
    let inner = if rest.starts_with("pi.") { rest.to_string() } else { format!("si.{rest}") };
    viaform_sipi::commands().iter().any(|c| c.id == inner).then_some(inner)
}

fn sipi_outer(inner: &str) -> String {
    match inner.strip_prefix("si.") {
        Some(rest) => format!("sipi.{rest}"),
        None => format!("sipi.{inner}"),
    }
}

fn sipi(id: &str, p: &Value) -> Res {
    let inner = sipi_inner(id).ok_or_else(|| Error::unknown(id))?;
    viaform_sipi::run(&inner, strip_session(p)).map_err(string_err)
}

fn sipi_commands() -> Vec<Cmd> {
    viaform_sipi::commands()
        .into_iter()
        .map(|c| Cmd::new(sipi_outer(c.id), D, c.summary, c.schema, out("command result")).example(c.example))
        .collect()
}

// ---------------------------------------------------------------- spice

fn spice(id: &str, p: &Value) -> Res {
    if !matches!(id, "spice.parse" | "spice.run") {
        return Err(Error::unknown(id));
    }
    viaform_spice::commands::run(id, &strip_session(p)).map_err(|e| {
        let j = e.to_json();
        let mut m = e.message.clone();
        if let (Some(l), Some(c)) = (j.get("line").and_then(Value::as_u64), j.get("column").and_then(Value::as_u64)) {
            m = format!("{m} (line {l}, column {c})");
        }
        detail_err(m, &e.details)
    })
}

pub(crate) const RC: &str = "rc low pass\nV1 in 0 AC 1\nR1 in out 1k\nC1 out 0 1u\n.ac dec 10 10 100k\n.end\n";

fn spice_commands() -> Vec<Cmd> {
    ["spice.parse", "spice.run"]
        .iter()
        .filter_map(|id| {
            let s = viaform_spice::commands::schema(id)?;
            let summary = s["description"].as_str().unwrap_or_default().to_string();
            Some(Cmd::new(*id, D, summary, s, out("parse: {title, nodes, elements, models, analyses, measures}; run: {title, op, measures, datasets, csv?}"))
                .example(json!({"netlist": RC})))
        })
        .collect()
}

// ---------------------------------------------------------------- route (router)

static ROUTE: Registry<Router> = Registry::new();

fn new_router() -> Router {
    Router::new(Default::default())
}

fn route_inner(id: &str) -> Option<String> {
    let rest = id.strip_prefix("route.")?;
    let inner = if rest.starts_with("board.") || rest.starts_with("history.") { rest.to_string() } else { id.to_string() };
    viaform_router::commands::COMMANDS.contains(&inner.as_str()).then_some(inner)
}

fn route_outer(inner: &str) -> String {
    if inner.starts_with("route.") { inner.to_string() } else { format!("route.{inner}") }
}

fn route(id: &str, p: &Value) -> Res {
    let sess = session_of(p);
    match id {
        "route.reset" => return reset(&ROUTE, p),
        "route.board.demo" => {
            use viaform_router::demo;
            let case = p.get("case").and_then(Value::as_str).unwrap_or("bundle");
            let board = match case {
                "walk" => demo::walk_case().0,
                "pair" => demo::pair_case().0,
                "bundle" => demo::bundle(4).0,
                "empty" => demo::empty(),
                other => return Err(Error::bad(format!("unknown case `{other}` (bundle, walk, pair, empty)"))),
            };
            return ROUTE.with(&sess, new_router, |r| {
                r.load(board).map_err(|m| Error::new("busy", m))?;
                Ok(json!({"case": case, "items": r.board.items().len(), "board": r.preview().to_json()}))
            });
        }
        _ => {}
    }
    let inner = route_inner(id).ok_or_else(|| Error::unknown(id))?;
    let params = strip_session(p);
    ROUTE.with(&sess, new_router, |r| viaform_router::commands::run(r, &inner, &params)).map_err(|e| match e.code {
        "invalid_params" => Error::bad(e.message),
        "unknown_command" => Error::unknown(id),
        code => Error::new(code, e.message),
    })
}

fn route_commands() -> Vec<Cmd> {
    let mut v: Vec<Cmd> = viaform_router::commands::COMMANDS
        .iter()
        .filter_map(|c| {
            let s = viaform_router::commands::schema(c)?;
            let summary = s["description"].as_str().unwrap_or_default().to_string();
            Some(Cmd::new(route_outer(c), D, summary, with_session(s), out("command result")))
        })
        .map(|c| match c.id.as_str() {
            "route.start" => c.example(json!({"at": {"x": 15.0, "y": 1.0}, "layer": "F.Cu"})),
            "route.move" => c.example(json!({"to": {"x": 15.0, "y": 12.0}})),
            "route.commit" | "route.cancel" | "route.board.get" | "route.board.check" | "route.history.undo" | "route.history.redo" => c.example(json!({})),
            _ => c,
        })
        .collect();
    v.push(
        Cmd::new("route.board.demo", D, "Load a demo board into the session: bundle (4 tracks and a free SIG pad at 15, 1), walk, pair or empty.",
            sess(&[("case", e(&["bundle", "walk", "pair", "empty"], "Demo board (default bundle)"))], &[]),
            out("{case, items, board}"))
        .example(json!({"case": "bundle"})),
    );
    v.push(Cmd::new("route.reset", D, "Drop the session's router and board.", sch::reset(), out("{dropped}")));
    v
}

// ---------------------------------------------------------------- system

const SYSTEM: [(&str, &str); 10] = [
    ("system.netlist", "System netlist of a multi-board project."),
    ("system.check", "Unconnected pins, net conflicts, over-current through connectors, reversed connectors."),
    ("system.export", "Netlist (JSON or text) or wire list (JSON or CSV)."),
    ("flex.min_bend_radius", "IPC-2223 minimum bend radius from layers and thickness, or from a stackup."),
    ("flex.check", "Rigid-flex rules: bend areas, radius, stiffeners, zone stackups."),
    ("flex.fold", "3D pose of each rigid zone after folding."),
    ("variant.list", "Variants of an assembly and what each changes."),
    ("variant.bom", "BOM of a variant (JSON or CSV)."),
    ("variant.placement", "Placement file of a variant (JSON or CSV)."),
    ("variant.check", "Power and dangling-net check of one variant, or of all."),
];

fn system_inner(id: &str) -> Option<String> {
    let rest = id.strip_prefix("system.")?;
    let inner = if rest.starts_with("flex.") || rest.starts_with("variant.") { rest.to_string() } else { id.to_string() };
    viaform_system::commands::COMMANDS.contains(&inner.as_str()).then_some(inner)
}

fn system_outer(inner: &str) -> String {
    if inner.starts_with("system.") { inner.to_string() } else { format!("system.{inner}") }
}

fn system(id: &str, p: &Value) -> Res {
    if id == "system.demo" {
        use viaform_system::demo;
        let kind = p.get("kind").and_then(Value::as_str).unwrap_or("project");
        let v = match kind {
            "project" => serde_json::to_value(demo::two_boards()),
            "project3" => serde_json::to_value(demo::three_boards()),
            "rigid_flex" => serde_json::to_value(demo::rigid_flex_90()),
            "assembly" => serde_json::to_value(demo::assembly()),
            "flex_stackup" => serde_json::to_value(demo::flex_2l()),
            other => return Err(Error::bad(format!("unknown kind `{other}` (project, project3, rigid_flex, assembly, flex_stackup)"))),
        };
        return v.map_err(|e| Error::failed(e.to_string()));
    }
    let inner = system_inner(id).ok_or_else(|| Error::unknown(id))?;
    viaform_system::commands::execute(&inner, &strip_session(p)).map_err(|e| detail_err(e.message, &e.details))
}

fn system_commands() -> Vec<Cmd> {
    let mut v: Vec<Cmd> = SYSTEM
        .iter()
        .filter_map(|(c, summary)| {
            let (i, o) = viaform_system::commands::schema(c)?;
            Some(Cmd::new(system_outer(c), D, *summary, i, o))
        })
        .map(|c| match c.id.as_str() {
            "system.flex.min_bend_radius" => c.example(json!({"copper_layers": 2, "thickness_mm": 0.1, "use": "dynamic"})),
            _ => c,
        })
        .collect();
    v.push(
        Cmd::new("system.demo", D, "A demo input to start from: project (two boards), project3, rigid_flex, assembly or flex_stackup.",
            crate::sch::obj(&[("kind", e(&["project", "project3", "rigid_flex", "assembly", "flex_stackup"], "Default project"))], &[]),
            out("the demo JSON: pass it as `project`, `board`, `assembly` or `stackup`"))
        .example(json!({"kind": "project"})),
    );
    v
}
