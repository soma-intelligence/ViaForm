//! One-way migration of an old `board.pcbcraft` entry (format 1 `.viaform` projects) into a
//! viaform-pcb session. PCBCraft is read only through `pcbcraft_io::load` and the JSON of
//! `pcbcraft_engine::Session::inspect`, then the board is replayed as viaform-pcb commands, so
//! every migrated object went through the same checks as one drawn by hand. What cannot be
//! mapped becomes a warning, never a failure of the whole board.

use std::collections::BTreeMap;

use serde_json::{Value, json};

/// The migrated board and one warning per item that was left out.
pub struct Migrated {
    pub session: viaform_pcb::Session,
    pub warnings: Vec<String>,
}

fn s<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(Value::as_str).unwrap_or("")
}

fn f(v: &Value, k: &str) -> f64 {
    v.get(k).and_then(Value::as_f64).unwrap_or(0.0)
}

fn pt(v: &Value) -> Value {
    json!({"x": f(v, "x"), "y": f(v, "y")})
}

fn new_id(r: &Value) -> Option<u64> {
    r.pointer("/result/id").and_then(Value::as_u64)
}

/// Reads the PCBCraft project in `bytes` and replays it into a fresh viaform-pcb session with
/// an empty undo history.
pub fn board_from_pcbcraft(bytes: &[u8]) -> Result<Migrated, String> {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let path = std::env::temp_dir().join(format!("viaform-migrate-{}-{nanos}.pcbcraft", std::process::id()));
    std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
    let loaded = pcbcraft_io::load(&path);
    let _ = std::fs::remove_file(&path);
    let project = loaded.map_err(|e| format!("The PCBCraft board could not be read: {e}"))?;
    let mut old = pcbcraft_engine::Session::default();
    old.replace(project).map_err(|e| format!("The PCBCraft board could not be read: {e}"))?;
    let inspect = old.inspect();
    let p = inspect.get("project").ok_or("The PCBCraft board is empty")?;
    Ok(replay(p))
}

/// Replays the `project` object of a PCBCraft `inspect` reply as viaform-pcb commands.
fn replay(p: &Value) -> Migrated {
    let list = |v: &Value, k: &str| v.get(k).and_then(Value::as_array).cloned().unwrap_or_default();

    let mut s_new = viaform_pcb::Session::new();
    let mut warnings = vec![];
    let mut run = |s_new: &mut viaform_pcb::Session, op: &str, params: Value, warnings: &mut Vec<String>, what: &str| -> Option<Value> {
        match s_new.call(op, &params) {
            Ok(v) => Some(v),
            Err(e) => {
                warnings.push(format!("{what} was not migrated: {}", e.message));
                None
            }
        }
    };

    let name = s(p, "name");
    if !name.is_empty() {
        run(&mut s_new, "project.rename", json!({"name": name}), &mut warnings, "The project name");
    }

    // Parts: built-in kinds only; library parts have no counterpart yet.
    let mut ids: BTreeMap<u64, u64> = BTreeMap::new();
    let mut refs: BTreeMap<u64, String> = BTreeMap::new();
    for c in list(p, "components") {
        let (old_id, kind, reference) = (c.get("id").and_then(Value::as_u64).unwrap_or(0), s(&c, "kind"), s(&c, "reference"));
        refs.insert(old_id, reference.to_string());
        // A library symbol has no counterpart yet. A built-in part keeps its kind; PCBCraft
        // resolves a footprint for every part (`library_footprint`), and the replay gives it the
        // viaform-pcb footprint of its kind instead.
        let library = kind == "library" || c.get("library_symbol").is_some_and(|v| !v.is_null());
        if library || !viaform_pcb::library::BUILTIN_KINDS.contains(&kind) {
            warnings.push(format!("Part {reference} ({kind}) was not migrated: place it again"));
            continue;
        }
        let params = json!({"kind": kind, "position": pt(c.get("position").unwrap_or(&Value::Null)), "reference": reference,
                            "value": s(&c, "value"), "rotation": f(&c, "rotation")});
        if let Some(id) = run(&mut s_new, "component.add", params, &mut warnings, &format!("Part {reference}")).as_ref().and_then(new_id) {
            ids.insert(old_id, id);
        }
    }

    // Wires between migrated parts.
    let pin = |r: &Value, ids: &BTreeMap<u64, u64>| -> Option<Value> {
        let c = ids.get(&r.get("component")?.as_u64()?)?;
        let n = match r.get("pin")? {
            Value::String(x) => x.clone(),
            other => other.to_string(),
        };
        Some(json!({"component": c, "pin": n}))
    };
    let old_nets: BTreeMap<u64, String> = list(p, "nets").iter().filter_map(|n| Some((n.get("id")?.as_u64()?, s(n, "name").to_string()))).collect();
    let mut net_pin: BTreeMap<u64, Value> = BTreeMap::new();
    for w in list(p, "wires") {
        let (Some(a), Some(b)) = (w.get("from").and_then(|r| pin(r, &ids)), w.get("to").and_then(|r| pin(r, &ids))) else {
            continue;
        };
        if run(&mut s_new, "wire.connect", json!({"from": a, "to": b}), &mut warnings, "A wire").is_some()
            && let Some(n) = w.get("net").and_then(Value::as_u64)
        {
            net_pin.entry(n).or_insert(a);
        }
    }

    // Net names: the PCBCraft name wins over the extracted default.
    let pin_net = |s_new: &viaform_pcb::Session, r: &Value| -> Option<u64> {
        let i = s_new.inspect();
        let c = i["project"]["components"].as_array()?.iter().find(|c| c["id"] == r["component"])?.clone();
        c["pins"].as_array()?.iter().find(|q| q["number"] == r["pin"])?.get("net")?.as_u64()
    };
    for (old, r) in &net_pin {
        let (Some(name), Some(id)) = (old_nets.get(old), pin_net(&s_new, r)) else { continue };
        let current = s_new.project.nets.iter().find(|n| n.id == id).map(|n| n.name.clone());
        if !name.is_empty() && current.as_deref() != Some(name.as_str()) {
            run(&mut s_new, "net.rename", json!({"id": id, "name": name}), &mut warnings, &format!("Net {name}"));
        }
    }

    // The board: size, cutouts, footprints where they were, tracks.
    let b = p.get("board").cloned().unwrap_or(Value::Null);
    if f(&b, "width") > 0.0 && f(&b, "height") > 0.0 {
        run(&mut s_new, "board.resize", json!({"width": f(&b, "width"), "height": f(&b, "height")}), &mut warnings, "The board size");
    }
    for c in list(&b, "cutouts") {
        run(&mut s_new, "board.cutout.add", json!({"center": pt(&c["center"]), "radius": f(&c, "radius")}), &mut warnings, "A cutout");
    }
    run(&mut s_new, "board.sync", json!({}), &mut warnings, "The board update");
    for fp in list(&b, "footprints") {
        let Some(new_c) = fp.get("component").and_then(Value::as_u64).and_then(|c| ids.get(&c)) else { continue };
        let Some(id) = s_new.project.board.footprints.iter().find(|x| x.component == *new_c).map(|x| x.id) else { continue };
        let reference = fp.get("component").and_then(Value::as_u64).and_then(|c| refs.get(&c)).cloned().unwrap_or_default();
        run(&mut s_new, "footprint.move", json!({"id": id, "position": pt(&fp["position"])}), &mut warnings, &format!("Footprint {reference}"));
        let deg = f(&fp, "rotation");
        if deg.abs() > 1e-9 {
            run(&mut s_new, "footprint.rotate", json!({"id": id, "degrees": deg}), &mut warnings, &format!("Footprint {reference}"));
        }
    }
    let mut skipped_tracks = 0;
    for t in list(&b, "tracks") {
        let name = t.get("net").and_then(Value::as_u64).and_then(|n| old_nets.get(&n)).cloned().unwrap_or_default();
        let Some(net) = s_new.project.nets.iter().find(|n| n.name == name).map(|n| n.id) else {
            skipped_tracks += 1;
            continue;
        };
        let params = json!({"net": net, "start": pt(&t["start"]), "end": pt(&t["end"]), "width": f(&t, "width"), "layer": s(&t, "layer")});
        if s_new.call("track.add", &params).is_err() {
            skipped_tracks += 1;
        }
    }
    if skipped_tracks > 0 {
        warnings.push(format!("{skipped_tracks} track segments were not migrated: route them again"));
    }

    // A fresh session: the replay is not something to undo.
    let mut session = viaform_pcb::Session::new();
    session.project = s_new.project;
    session.revision = 1;
    Migrated { session, warnings }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn to_bytes(old: &pcbcraft_engine::Session) -> Vec<u8> {
        let path = std::env::temp_dir().join(format!("viaform-migrate-test-{}-{:?}.pcbcraft", std::process::id(), std::thread::current().id()));
        pcbcraft_io::save(&old.project, &path).unwrap();
        let b = std::fs::read(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        b
    }

    fn sample_with_a_track() -> pcbcraft_engine::Session {
        let mut old = pcbcraft_engine::Session::sample().unwrap();
        let i = old.inspect();
        let fps = i["project"]["board"]["footprints"].as_array().unwrap().clone();
        // Route one connection: the first pad of the first two footprints that share a net.
        'outer: for a in &fps {
            for pa in a["pads"].as_array().unwrap() {
                for b in &fps {
                    if a["id"] == b["id"] {
                        continue;
                    }
                    for pb in b["pads"].as_array().unwrap() {
                        if !pa["net"].is_null() && pa["net"] == pb["net"] {
                            let r = old.execute(
                                "track.route",
                                json!({"from": {"footprint": a["id"], "pad": pa["number"]}, "to": {"footprint": b["id"], "pad": pb["number"]}, "width": 0.4, "layer": "F.Cu"}),
                                None,
                            );
                            if r.is_ok() {
                                break 'outer;
                            }
                        }
                    }
                }
            }
        }
        old
    }

    #[test]
    fn a_pcbcraft_board_migrates_with_its_parts_nets_and_tracks() {
        let old = sample_with_a_track();
        let before = old.inspect();
        let m = board_from_pcbcraft(&to_bytes(&old)).unwrap();
        let p = &m.session.project;
        let comps = before["project"]["components"].as_array().unwrap();
        assert_eq!(p.components.len(), comps.len());
        for c in comps {
            assert!(p.components.iter().any(|n| n.reference == c["reference"].as_str().unwrap()), "{}", c["reference"]);
        }
        for n in before["project"]["nets"].as_array().unwrap() {
            assert!(p.nets.iter().any(|x| x.name == n["name"].as_str().unwrap()), "net {}", n["name"]);
        }
        for f in before["project"]["board"]["footprints"].as_array().unwrap() {
            let reference = comps.iter().find(|c| c["id"] == f["component"]).unwrap()["reference"].as_str().unwrap();
            let comp = p.components.iter().find(|c| c.reference == reference).unwrap();
            let nf = p.board.footprints.iter().find(|x| x.component == comp.id).unwrap();
            assert!((viaform_pcb::geom::to_mm(nf.position.x) - f["position"]["x"].as_f64().unwrap()).abs() < 1e-6);
            assert!((viaform_pcb::geom::to_mm(nf.position.y) - f["position"]["y"].as_f64().unwrap()).abs() < 1e-6);
        }
        let tracks = before["project"]["board"]["tracks"].as_array().unwrap().len();
        assert!(tracks > 0);
        assert_eq!(p.board.tracks.len(), tracks);
        assert!(m.warnings.is_empty(), "{:?}", m.warnings);
        assert_eq!(m.session.history(), (0, 0));
    }

    #[test]
    fn unmapped_parts_become_warnings() {
        // PCBCraft's loader only accepts its four templates and library parts, so the unmapped
        // part is set on the inspected project the replay reads.
        let old = pcbcraft_engine::Session::sample().unwrap();
        let mut v = old.inspect()["project"].clone();
        v["components"][1]["kind"] = json!("opamp");
        let reference = v["components"][1]["reference"].as_str().unwrap().to_string();
        let m = replay(&v);
        assert_eq!(m.session.project.components.len(), old.project.components.len() - 1);
        assert_eq!(m.warnings.iter().filter(|w| w.contains(&reference) && w.contains("opamp")).count(), 1, "{:?}", m.warnings);
    }

    #[test]
    fn damaged_bytes_are_an_error_not_a_panic() {
        assert!(board_from_pcbcraft(b"not json").is_err());
        assert!(board_from_pcbcraft(b"").is_err());
    }
}
