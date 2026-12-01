//! Multilayer boards: stackup, inner layers, planes, through vias, router, DRC, fab and KiCad.

use serde_json::{json, Value};
use viaform_pcb::model::{LayerRole, BACK_CU, FRONT_CU};
use viaform_pcb::{fab, kicad, Session};

fn id(v: Value) -> u64 {
    v["result"]["id"].as_u64().unwrap()
}

fn codes(findings: &Value) -> Vec<String> {
    findings.as_array().unwrap().iter().map(|f| f["code"].as_str().unwrap().to_string()).collect()
}

/// Structural Gerber reader (same rules as the flight controller test): header first,
/// apertures defined before use, regions closed, M02 last. Returns the operation count.
fn check_gerber(name: &str, g: &str) -> usize {
    let mut defined = std::collections::BTreeSet::new();
    let (mut fs, mut mo, mut in_region, mut ended, mut ops) = (false, false, false, false, 0);
    for line in g.lines() {
        assert!(!ended, "{name}: data after M02");
        assert!(line.ends_with('*') || line.ends_with("*%"), "{name}: line without *: {line}");
        if line.starts_with('%') {
            let body = &line[1..line.len() - 2];
            if body.starts_with("FSLAX46Y46") {
                fs = true;
            }
            if body == "MOMM" {
                mo = true;
            }
            if let Some(rest) = body.strip_prefix("ADD") {
                let n: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
                let tpl = &rest[n.len()..];
                assert!(tpl.starts_with("C,") || tpl.starts_with("R,") || tpl.starts_with("O,"), "{name}: template {tpl}");
                defined.insert(n.parse::<u32>().unwrap());
            }
            continue;
        }
        assert!(fs && mo, "{name}: operation before FS and MO");
        match line {
            "G36*" => {
                assert!(!in_region);
                in_region = true;
            }
            "G37*" => {
                assert!(in_region);
                in_region = false;
            }
            "M02*" => ended = true,
            "G01*" | "G75*" => {}
            l if l.starts_with("G04") => {}
            l if l.starts_with('D') && !l.starts_with("D0") => {
                let n: u32 = l[1..l.len() - 1].parse().unwrap();
                assert!(defined.contains(&n), "{name}: D{n} used before definition");
                assert!(!in_region, "{name}: aperture change in region");
            }
            l => {
                assert!(l.ends_with("D01*") || l.ends_with("D02*") || l.ends_with("D03*"), "{name}: unknown {l}");
                assert!(l.contains('X') && l.contains('Y'), "{name}: no coordinates {l}");
                ops += 1;
            }
        }
    }
    assert!(ended && !in_region, "{name}: missing M02 or open region");
    ops
}

fn pins(v: &[(&str, &str, f64, f64)]) -> Value {
    Value::Array(v.iter().map(|(n, name, x, y)| json!({"number": n, "name": name, "position": {"x": x, "y": y}})).collect())
}

/// Library parts: an 8-pin SMD IC (SOIC-like), a 0805-like capacitor, a 4-pin header.
fn library(s: &mut Session) {
    let ic_pins = pins(&[("1", "VCC", -5.0, 3.0), ("2", "A", -5.0, 1.0), ("3", "B", -5.0, -1.0), ("4", "GND", -5.0, -3.0), ("5", "YA", 5.0, -3.0), ("6", "YB", 5.0, -1.0), ("7", "GND2", 5.0, 1.0), ("8", "VCC2", 5.0, 3.0)]);
    s.call("library.symbol.upsert", &json!({"definition": {"name": "DRV", "reference": "U", "pins": ic_pins}})).unwrap();
    let mut pads = vec![];
    for k in 0..4 {
        let y = -1.905 + 1.27 * k as f64;
        pads.push(json!({"number": (k + 1).to_string(), "pad_type": "smd", "shape": "rect", "position": {"x": -2.7, "y": y}, "size": {"x": 1.5, "y": 0.6}}));
        pads.push(json!({"number": (8 - k).to_string(), "pad_type": "smd", "shape": "rect", "position": {"x": 2.7, "y": y}, "size": {"x": 1.5, "y": 0.6}}));
    }
    s.call("library.footprint.upsert", &json!({"definition": {"name": "SO8", "pads": pads}})).unwrap();
    s.call("library.symbol.upsert", &json!({"definition": {"name": "CAP", "reference": "C", "pins": pins(&[("1", "1", -2.0, 0.0), ("2", "2", 2.0, 0.0)])}})).unwrap();
    s.call(
        "library.footprint.upsert",
        &json!({"definition": {"name": "C0805", "pads": [
            {"number": "1", "pad_type": "smd", "shape": "rect", "position": {"x": -1.0, "y": 0}, "size": {"x": 1.2, "y": 1.3}},
            {"number": "2", "pad_type": "smd", "shape": "rect", "position": {"x": 1.0, "y": 0}, "size": {"x": 1.2, "y": 1.3}}]}}),
    )
    .unwrap();
    s.call("library.symbol.upsert", &json!({"definition": {"name": "HDR4", "reference": "J", "pins": pins(&[("1", "1", 0.0, 3.0), ("2", "2", 0.0, 1.0), ("3", "3", 0.0, -1.0), ("4", "4", 0.0, -3.0)])}})).unwrap();
    let hdr: Vec<Value> = (0..4)
        .map(|k| json!({"number": (k + 1).to_string(), "pad_type": "thru_hole", "shape": if k == 0 { "rect" } else { "circle" }, "position": {"x": 0, "y": -3.81 + 2.54 * k as f64}, "size": {"x": 1.7, "y": 1.7}, "drill": 1.0}))
        .collect();
    s.call("library.footprint.upsert", &json!({"definition": {"name": "HDR4_THT", "pads": hdr}})).unwrap();
}

fn part(s: &mut Session, symbol: &str, footprint: &str) -> u64 {
    let c = id(s.call("component.place_custom", &json!({"name": symbol, "position": {"x": 0, "y": 0}})).unwrap());
    s.call("footprint.assign_custom", &json!({"id": c, "name": footprint})).unwrap();
    c
}

fn connect(s: &mut Session, name: &str, members: &[(u64, &str)]) -> u64 {
    let net = id(s.call("net.create", &json!({"name": name})).unwrap());
    let pins: Vec<Value> = members.iter().map(|(c, p)| json!({"component": c, "pin": p})).collect();
    s.call("net.connect", &json!({"net": net, "pins": pins})).unwrap();
    net
}

/// A 64 x 44 mm four-layer motor driver style board: two SMD drivers with decoupling caps, an
/// input and an output header, GND on In1.Cu and 3V3 on In2.Cu.
fn four_layer_board() -> (Session, u64, u64) {
    let mut s = Session::new();
    s.call("project.rename", &json!({"name": "ML Test"})).unwrap();
    s.call("board.resize", &json!({"width": 64, "height": 44})).unwrap();
    s.call("board.stackup.set", &json!({"layers": 4})).unwrap();
    library(&mut s);
    let (u1, u2) = (part(&mut s, "DRV", "SO8"), part(&mut s, "DRV", "SO8"));
    let (c1, c2) = (part(&mut s, "CAP", "C0805"), part(&mut s, "CAP", "C0805"));
    let (j1, j2) = (part(&mut s, "HDR4", "HDR4_THT"), part(&mut s, "HDR4", "HDR4_THT"));
    let vcc = connect(&mut s, "3V3", &[(u1, "1"), (u1, "8"), (u2, "1"), (u2, "8"), (c1, "1"), (c2, "1"), (j1, "1"), (j2, "4")]);
    let gnd = connect(&mut s, "GND", &[(u1, "4"), (u1, "7"), (u2, "4"), (u2, "7"), (c1, "2"), (c2, "2"), (j1, "2"), (j2, "3")]);
    connect(&mut s, "SIG1", &[(j1, "3"), (u1, "2")]);
    connect(&mut s, "SIG2", &[(j1, "4"), (u1, "3")]);
    connect(&mut s, "MID_A", &[(u1, "5"), (u2, "2")]);
    connect(&mut s, "MID_B", &[(u1, "6"), (u2, "3")]);
    connect(&mut s, "OUT_A", &[(u2, "5"), (j2, "1")]);
    connect(&mut s, "OUT_B", &[(u2, "6"), (j2, "2")]);
    s.call("board.sync", &json!({})).unwrap();
    for (c, x, y) in [(u1, 22.0, 18.0), (u2, 42.0, 18.0), (c1, 22.0, 28.0), (c2, 42.0, 28.0), (j1, 6.0, 22.0), (j2, 58.0, 22.0)] {
        let f = s.project.board.footprints.iter().find(|f| f.component == c).unwrap().id;
        s.call("footprint.move", &json!({"id": f, "position": {"x": x, "y": y}})).unwrap();
    }
    s.call("plane.add", &json!({"net": gnd, "layer": "In1.Cu"})).unwrap();
    s.call("plane.add", &json!({"net": vcc, "layer": "In2.Cu"})).unwrap();
    (s, gnd, vcc)
}

#[test]
fn four_layer_board_end_to_end() {
    let (mut s, gnd, vcc) = four_layer_board();
    let st = s.call("board.stackup.get", &json!({})).unwrap()["result"].clone();
    assert_eq!(st["names"], json!(["F.Cu", "In1.Cu", "In2.Cu", "B.Cu"]));
    assert_eq!(st["copper_layers"], 4);
    assert!((st["thickness"].as_f64().unwrap() - 1.6).abs() < 1e-9, "{st}");
    assert_eq!(st["layers"].as_array().unwrap().len(), 7, "4 copper and 3 dielectric");
    assert_eq!(st["layers"][2]["role"], "plane");
    assert_eq!(st["layers"][2]["zones"][0]["net_name"], "GND");

    // Before routing, the through hole header pads already join their planes: no airwire may
    // run between J1 and J2 for GND or 3V3.
    let j_ids: Vec<u64> = s.project.board.footprints.iter().filter(|f| f.name == "HDR4_THT").map(|f| f.id).collect();
    let air = s.checks()["airwires"].clone();
    for a in air.as_array().unwrap() {
        let net = a["net"].as_u64().unwrap();
        if net == gnd || net == vcc {
            let (f, t) = (a["from_object"].as_u64().unwrap(), a["to_object"].as_u64().unwrap());
            assert!(!(j_ids.contains(&f) && j_ids.contains(&t)), "plane joins the headers: {a}");
        }
    }

    // Route: signals on the outer layers, power pins fanned out to the planes through vias.
    let r = s.call("route.auto", &json!({})).unwrap()["result"].clone();
    assert!(r["failed"].as_array().unwrap().is_empty(), "{r}");
    assert!(r["vias"].as_u64().unwrap() >= 8, "every SMD power pin has a fanout via: {r}");
    for t in &s.project.board.tracks {
        assert!(t.layer == FRONT_CU || t.layer == BACK_CU, "plane layers carry no tracks: {t:?}");
    }
    // The power nets reach their planes with vias only: their tracks are short fanouts from a
    // pad to a via, never a run from pin to pin.
    for t in s.project.board.tracks.iter().filter(|t| t.net == gnd || t.net == vcc) {
        assert!(t.start.dist(t.end) <= 5.0e6, "{t:?}");
        let ends_on_via = s.project.board.vias.iter().any(|v| v.net == t.net && (v.at == t.start || v.at == t.end));
        let path_to_via = s.project.board.tracks.iter().filter(|u| u.net == t.net).any(|u| s.project.board.vias.iter().any(|v| v.at == u.end && (u.start == t.end || u.id == t.id)));
        assert!(ends_on_via || path_to_via, "{t:?}");
    }
    let c = s.checks();
    assert!(c["airwires"].as_array().unwrap().is_empty(), "{:#}", c["airwires"]);
    assert!(c["drc"].as_array().unwrap().is_empty(), "DRC must be clean: {:#}", c["drc"]);
    let plane = s.project.board.zones.iter().find(|z| z.layer == "In1.Cu").unwrap();
    assert_eq!(plane.filled.len(), 1, "one solid GND plane");
    let area: f64 = plane.filled.iter().map(viaform_pcb::geom::shape_area).sum::<f64>() / 1e12;
    assert!(area > 0.85 * 64.0 * 44.0, "{area}");
    // Every via is cleared by an antipad on the plane of the other net.
    let vcc_plane = s.project.board.zones.iter().find(|z| z.layer == "In2.Cu").unwrap();
    let holes: usize = vcc_plane.filled[0].len() - 1;
    let gnd_vias = s.project.board.vias.iter().filter(|v| v.net == gnd).count();
    assert!(holes >= gnd_vias, "{holes} holes for {gnd_vias} GND vias in the 3V3 plane");

    // Gerbers: one file per copper layer, standard names and X2 functions, all well formed.
    let g = fab::gerbers(&s.project);
    let want = [
        ("ML_Test-F_Cu.gbr", "Copper,L1,Top,Signal"),
        ("ML_Test-In1_Cu.gbr", "Copper,L2,Inr,Plane"),
        ("ML_Test-In2_Cu.gbr", "Copper,L3,Inr,Plane"),
        ("ML_Test-B_Cu.gbr", "Copper,L4,Bot,Signal"),
    ];
    for (file, function) in want {
        let body = g.get(file).unwrap_or_else(|| panic!("missing {file}: {:?}", g.keys().collect::<Vec<_>>()));
        assert!(body.contains(&format!("%TF.FileFunction,{function}*%")), "{file}");
        assert!(check_gerber(file, body) > 0, "{file} is empty");
    }
    assert!(g["ML_Test-In1_Cu.gbr"].contains("G36*"), "the plane is drawn as regions");
    assert!(g["ML_Test-In1_Cu.gbr"].contains("%TO.N,GND*%"));
    for k in ["F_Mask", "B_Mask", "F_Paste", "B_Paste", "F_SilkS", "B_SilkS", "Edge_Cuts"] {
        let file = format!("ML_Test-{k}.gbr");
        check_gerber(&file, &g[&file]);
    }
    assert_eq!(g.len(), 11);
    // Drills: every hole through layers 1 to 4.
    let d = fab::drills(&s.project);
    let pth = &d["ML_Test-PTH.drl"];
    assert!(pth.contains("TF.FileFunction,Plated,1,4,PTH"));
    let hits = pth.lines().filter(|l| l.starts_with('X')).count();
    assert_eq!(hits, 8 + s.project.board.vias.len());
    // Fab notes and the job file carry the stackup.
    let notes = fab::fab_notes(&s.project);
    let readme = &notes["ML_Test-fab-readme.txt"];
    for want in ["| In1.Cu | copper |", "plane (GND)", "plane (3V3)", "prepreg", "| ML_Test-In2_Cu.gbr | Copper,L3,Inr,Plane | Positive | G2 |", "through vias only"] {
        assert!(readme.contains(want), "readme lacks {want}:\n{readme}");
    }
    assert!(!readme.contains('\u{2014}'));
    let job: Value = serde_json::from_str(&notes["ML_Test-job.gbrjob"]).unwrap();
    assert_eq!(job["GeneralSpecs"]["LayerNumber"], 4);
    let stack = job["MaterialStackup"].as_array().unwrap();
    assert_eq!(stack.iter().filter(|l| l["Type"] == "Copper").count(), 4);
    assert_eq!(stack.iter().filter(|l| l["Type"] == "Dielectric").count(), 3);
    assert_eq!(job["FilesAttributes"].as_array().unwrap().len(), 11);
    // export.fab writes them all.
    let dir = std::env::temp_dir().join(format!("viaform-pcb-ml-{}", std::process::id()));
    let out = s.call("export.fab", &json!({"dir": dir.to_str().unwrap()})).unwrap();
    let files: Vec<String> = out["result"]["files"].as_array().unwrap().iter().map(|f| f.as_str().unwrap().to_string()).collect();
    for want in ["ML_Test-In1_Cu.gbr", "ML_Test-In2_Cu.gbr", "ML_Test-job.gbrjob", "ML_Test-fab-readme.txt", "ML_Test-PTH.drl"] {
        assert!(files.iter().any(|f| f == want), "{want} not in {files:?}");
    }

    // KiCad: copper layers, plane layers as power, the stackup, through vias. Read back whole.
    let k = kicad::export_pcb(&s.project);
    for want in ["(1 \"In1.Cu\" power)", "(2 \"In2.Cu\" power)", "(31 \"B.Cu\" signal)", "(stackup", "(layer \"dielectric 2\" (type \"core\")", "(layer \"In1.Cu\" (type \"copper\") (thickness 0.0175))"] {
        assert!(k.contains(want), "kicad lacks {want}");
    }
    assert_eq!(k.matches("(via ").count(), s.project.board.vias.len());
    assert_eq!(k.matches("(layers \"F.Cu\" \"B.Cu\")").count(), s.project.board.vias.len());
    let back = kicad::import_pcb(&k).unwrap();
    assert_eq!(back.board.stackup, s.project.board.stackup);
    assert_eq!(back.board.tracks.len(), s.project.board.tracks.len());
    assert_eq!(back.board.vias.len(), s.project.board.vias.len());
    assert_eq!(back.board.zones.iter().map(|z| z.layer.clone()).collect::<Vec<_>>(), ["In1.Cu", "In2.Cu"]);

    // Native file: version 2, the stackup kept, read back identical.
    let path = dir.join("ml.vfpcb");
    s.call("file.save", &json!({"path": path.to_str().unwrap()})).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("\"version\": 2") && text.contains("\"stackup\""));
    let mut t = Session::new();
    t.call("file.open", &json!({"path": path.to_str().unwrap()})).unwrap();
    assert_eq!(t.project, s.project);
    std::fs::remove_dir_all(&dir).ok();

    // The 3D link sees every copper layer.
    let link = s.call("link.geometry", &json!({})).unwrap()["result"].clone();
    for l in ["F.Cu", "In1.Cu", "In2.Cu", "B.Cu"] {
        assert!(!link["copper"][l].as_array().unwrap().is_empty(), "{l}");
    }
    assert_eq!(link["copper_layers"].as_array().unwrap().len(), 4);
}

#[test]
fn two_layer_projects_are_unchanged() {
    let s = Session::sample();
    let text = viaform_pcb::to_vfpcb(&s.project);
    assert!(text.contains("\"version\": 1"));
    for absent in ["stackup", "antipad", "layer_clearance"] {
        assert!(!text.contains(absent), "two-layer files do not carry {absent}");
    }
    let p = viaform_pcb::from_vfpcb(&text).unwrap();
    assert_eq!(p, s.project);
    assert_eq!(p.board.stackup.count(), 2);
    assert_eq!(p.copper_layers(), ["F.Cu", "B.Cu"]);
    // An old file without the new rule fields loads with their defaults.
    let mut v: Value = serde_json::from_str(&text).unwrap();
    v["rules"].as_object_mut().unwrap().remove("antipad");
    let p = viaform_pcb::from_vfpcb(&v.to_string()).unwrap();
    assert_eq!(p.rules.antipad, viaform_pcb::model::DEFAULT_ANTIPAD);
    // A two-layer KiCad export keeps the earlier layer list, with no stackup block.
    let k = kicad::export_pcb(&s.project);
    assert!(!k.contains("(stackup") && k.contains("(0 \"F.Cu\" signal)\n    (31 \"B.Cu\" signal)\n    (32 \"B.Adhes\""));
    // Two-layer Gerbers keep the plain copper functions and file names.
    let g = fab::gerbers(&s.project);
    assert!(g.iter().any(|(k, v)| k.ends_with("-F_Cu.gbr") && v.contains("%TF.FileFunction,Copper,L1,Top*%")));
    assert!(g.iter().any(|(k, v)| k.ends_with("-B_Cu.gbr") && v.contains("%TF.FileFunction,Copper,L2,Bot*%")));
    assert!(fab::drills(&s.project).values().all(|d| d.contains(",1,2,")));
}

#[test]
fn stackup_commands_validate() {
    let mut s = Session::new();
    let err = s.call("board.stackup.set", &json!({"layers": 3})).unwrap_err();
    assert_eq!(err.code, "invalid_params");
    let r = s.call("board.stackup.set", &json!({"layers": 6, "thickness": 1.6, "inner_oz": 1})).unwrap()["result"].clone();
    assert_eq!(r["names"], json!(["F.Cu", "In1.Cu", "In2.Cu", "In3.Cu", "In4.Cu", "B.Cu"]));
    assert!((r["thickness"].as_f64().unwrap() - 1.6).abs() < 1e-9);
    assert_eq!(s.project.version, 2);
    assert_eq!(s.project.board.stackup.copper[2].role, LayerRole::Signal);
    assert_eq!(s.project.board.stackup.copper[2].thickness, 35_000);
    // Roles and dielectrics alone keep the build.
    s.call("board.stackup.set", &json!({"roles": {"In2.Cu": "plane", "In3.Cu": "mixed"}, "finish": "ENIG"})).unwrap();
    assert!(s.project.board.stackup.is_plane("In2.Cu"));
    assert_eq!(s.project.board.stackup.finish, "ENIG");
    assert_eq!(s.call("board.stackup.set", &json!({"roles": {"In9.Cu": "plane"}})).unwrap_err().code, "invalid_params");
    assert_eq!(s.call("board.stackup.set", &json!({"dielectrics": [{"thickness": 0.2}]})).unwrap_err().code, "invalid_params");
    // A board too thin for the build is refused.
    assert!(s.call("board.stackup.set", &json!({"layers": 6, "thickness": 0.3})).is_err());
    // Layers: tracks go on inner layers of the stackup only.
    let net = id(s.call("net.create", &json!({"name": "X"})).unwrap());
    s.call("track.add", &json!({"net": net, "layer": "In4.Cu", "start": [5, 5], "end": [10, 5]})).unwrap();
    assert!(s.call("track.add", &json!({"net": net, "layer": "In5.Cu", "start": [5, 5], "end": [10, 5]})).is_err());
    assert!(s.call("track.add", &json!({"net": net, "layer": "F.Mask", "start": [5, 5], "end": [10, 5]})).is_err());
    // Dropping a layer that holds copper is refused, atomically.
    let before = s.project.clone();
    let err = s.call("board.stackup.set", &json!({"layers": 4})).unwrap_err();
    assert_eq!(err.code, "layer_in_use");
    assert_eq!(s.project, before);
    s.call("undo", &json!({})).unwrap();
    s.call("board.stackup.set", &json!({"layers": 2})).unwrap();
    assert_eq!(s.project.version, 1);
    assert!(s.project.board.stackup.is_default());
    assert!(s.call("track.add", &json!({"net": net, "layer": "In1.Cu", "start": [5, 5], "end": [10, 5]})).is_err());
    // Planes go on plane layers only.
    s.call("board.stackup.set", &json!({"layers": 4, "roles": {"In2.Cu": "signal"}})).unwrap();
    assert_eq!(s.call("plane.add", &json!({"net": net, "layer": "In2.Cu"})).unwrap_err().code, "not_a_plane");
    assert_eq!(s.call("plane.add", &json!({"net": net, "layer": "F.Cu"})).unwrap_err().code, "not_a_plane");
    s.call("plane.add", &json!({"net": net, "layer": "In1.Cu"})).unwrap();
    // Undo walks back through stackup changes.
    s.call("undo", &json!({})).unwrap();
    assert!(s.project.board.zones.is_empty());
}

#[test]
fn blind_and_buried_vias_are_refused() {
    let mut s = Session::new();
    s.call("board.stackup.set", &json!({"layers": 4})).unwrap();
    let net = id(s.call("net.create", &json!({"name": "X"})).unwrap());
    for p in [
        json!({"net": net, "at": [5, 5], "type": "blind"}),
        json!({"net": net, "at": [5, 5], "type": "buried"}),
        json!({"net": net, "at": [5, 5], "type": "micro"}),
        json!({"net": net, "at": [5, 5], "layers": ["F.Cu", "In1.Cu"]}),
        json!({"net": net, "at": [5, 5], "layers": ["In1.Cu", "In2.Cu"]}),
    ] {
        let e = s.call("via.add", &p).unwrap_err();
        assert_eq!(e.code, "unsupported", "{p}");
    }
    assert!(s.project.board.vias.is_empty());
    s.call("via.add", &json!({"net": net, "at": [5, 5], "type": "through", "layers": ["B.Cu", "F.Cu"]})).unwrap();
    assert_eq!(s.inspect()["project"]["board"]["vias"][0]["type"], "through");
    // KiCad boards with a blind via are refused rather than misread.
    let k = kicad::export_pcb(&s.project).replace("(via (at", "(via blind (at").replace("(layers \"F.Cu\" \"B.Cu\") (net", "(layers \"F.Cu\" \"In1.Cu\") (net");
    assert_eq!(kicad::import_pcb(&k).unwrap_err().code, "unsupported");
}

#[test]
fn router_uses_inner_signal_layers() {
    // Six layers, both outer layers walled off across the board: the only way across is on
    // In2.Cu or In3.Cu, through vias.
    let mut s = Session::new();
    s.call("board.resize", &json!({"width": 40, "height": 30})).unwrap();
    s.call("board.stackup.set", &json!({"layers": 6})).unwrap();
    library(&mut s);
    let (a, b) = (part(&mut s, "CAP", "C0805"), part(&mut s, "CAP", "C0805"));
    connect(&mut s, "N1", &[(a, "2"), (b, "1")]);
    connect(&mut s, "N2", &[(a, "1"), (b, "2")]);
    s.call("board.sync", &json!({})).unwrap();
    let fa = s.project.board.footprints.iter().find(|f| f.component == a).unwrap().id;
    let fb = s.project.board.footprints.iter().find(|f| f.component == b).unwrap().id;
    s.call("footprint.move", &json!({"id": fa, "position": {"x": 8, "y": 15}})).unwrap();
    s.call("footprint.move", &json!({"id": fb, "position": {"x": 32, "y": 15}})).unwrap();
    s.call("keepout.add", &json!({"points": [[19, 0], [21, 0], [21, 30], [19, 30]], "layers": ["F.Cu", "B.Cu"], "vias": false})).unwrap();
    let opt = viaform_pcb::engine::route_options(&s.project, &json!({})).unwrap();
    assert_eq!(opt.layers, ["F.Cu", "In2.Cu", "In3.Cu", "B.Cu"], "plane layers are left out by default");
    let r = s.call("route.auto", &json!({})).unwrap()["result"].clone();
    assert_eq!(r["routed"], 2, "{r}");
    assert!(s.project.board.tracks.iter().any(|t| t.layer == "In2.Cu" || t.layer == "In3.Cu"));
    for t in s.project.board.tracks.iter().filter(|t| t.layer == "F.Cu" || t.layer == "B.Cu") {
        assert!(t.start.x.max(t.end.x) < 19_000_000 || t.start.x.min(t.end.x) > 21_000_000, "{t:?}");
    }
    let c = s.checks();
    // The empty plane layers are reported, nothing else.
    assert_eq!(codes(&c["drc"]), ["plane_missing", "plane_missing"], "{:#}", c["drc"]);
    assert!(c["airwires"].as_array().unwrap().is_empty());
    // Inner layers get their own Gerbers.
    let g = fab::gerbers(&s.project);
    assert!(g.keys().any(|k| k.ends_with("-In3_Cu.gbr")) && g.keys().any(|k| k.ends_with("-In4_Cu.gbr")));
    assert!(g.iter().find(|(k, _)| k.ends_with("-In2_Cu.gbr")).unwrap().1.contains("%TF.FileFunction,Copper,L3,Inr,Signal*%"));
    assert!(g.iter().find(|(k, _)| k.ends_with("-In4_Cu.gbr")).unwrap().1.contains("%TF.FileFunction,Copper,L5,Inr,Plane*%"));
}

#[test]
fn drc_per_layer_antipads_and_planes() {
    let (mut s, gnd, vcc) = four_layer_board();
    s.call("route.auto", &json!({})).unwrap();
    assert!(s.checks()["drc"].as_array().unwrap().is_empty());
    // Antipad: widen the rule after the fill, and the planes are now too close to the holes.
    s.call("rules.set", &json!({"antipad": 0.6})).unwrap();
    let drc = codes(&s.checks()["drc"]);
    assert!(drc.contains(&"antipad".to_string()) && !drc.contains(&"clearance".to_string()), "{drc:?}");
    s.call("zone.fill", &json!({})).unwrap();
    assert!(s.checks()["drc"].as_array().unwrap().is_empty(), "the refill honours the new antipad");
    // Per-layer clearance: two 3V3/GND tracks 0.5 mm apart on B.Cu pass the board rule but
    // not a 0.6 mm rule on B.Cu, and the rule on F.Cu does not reach them.
    let t1 = id(s.call("track.add", &json!({"net": gnd, "layer": "B.Cu", "start": [10, 40], "end": [20, 40], "width": 0.3})).unwrap());
    let t2 = id(s.call("track.add", &json!({"net": vcc, "layer": "B.Cu", "start": [10, 40.8], "end": [20, 40.8], "width": 0.3})).unwrap());
    let between = |s: &Session| -> Vec<Value> {
        s.checks()["drc"].as_array().unwrap().iter().filter(|f| f["objects"] == json!([t1, t2]) || f["objects"] == json!([t2, t1])).cloned().collect()
    };
    assert!(between(&s).is_empty());
    s.call("rules.set", &json!({"layer_clearance": {"F.Cu": 0.6}})).unwrap();
    assert!(between(&s).is_empty(), "a rule on F.Cu does not reach B.Cu");
    s.call("rules.set", &json!({"layer_clearance": {"B.Cu": 0.6}})).unwrap();
    let f = between(&s);
    assert_eq!(f.len(), 1, "{f:?}");
    assert_eq!(f[0]["code"], "clearance");
    assert!(f[0]["message"].as_str().unwrap().contains("on B.Cu"), "{}", f[0]);
    assert_eq!(s.inspect()["project"]["rules"]["layer_clearance"]["B.Cu"], json!(0.6));
    // The loose tracks reach no pad: isolated copper.
    assert!(codes(&s.checks()["drc"]).contains(&"isolated_copper".to_string()));
    s.call("rules.set", &json!({"layer_clearance": {"B.Cu": null, "F.Cu": null}})).unwrap();
    assert!(s.project.rules.layer_clearance.is_empty());
}

#[test]
fn plane_splits_overlaps_and_missing_planes() {
    let (mut s, gnd, vcc) = four_layer_board();
    // A 3V3 track across In1.Cu from edge to edge cuts the GND plane in two.
    s.call("track.add", &json!({"net": vcc, "layer": "In1.Cu", "start": [32, 0.5], "end": [32, 43.5], "width": 0.5})).unwrap();
    s.call("zone.fill", &json!({})).unwrap();
    let gp = s.project.board.zones.iter().find(|z| z.layer == "In1.Cu").unwrap();
    assert_eq!(gp.filled.len(), 2);
    assert!(codes(&s.checks()["drc"]).contains(&"plane_split".to_string()));
    // A second plane of another net overlapping the first on In2.Cu.
    s.call("plane.add", &json!({"net": gnd, "layer": "In2.Cu", "points": [[0, 0], [10, 0], [10, 10], [0, 10]]})).unwrap();
    assert!(codes(&s.checks()["drc"]).contains(&"plane_overlap".to_string()));
    // A plane layer with no plane at all.
    let mut t = Session::new();
    t.call("board.stackup.set", &json!({"layers": 4})).unwrap();
    assert_eq!(codes(&t.checks()["drc"]), ["plane_missing", "plane_missing"]);
    // A lone via is isolated copper.
    let n = id(t.call("net.create", &json!({"name": "Y"})).unwrap());
    t.call("via.add", &json!({"net": n, "at": [10, 10]})).unwrap();
    assert!(codes(&t.checks()["drc"]).contains(&"isolated_copper".to_string()));
}
