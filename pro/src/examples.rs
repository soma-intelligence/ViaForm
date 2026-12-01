//! Minimal useful parameters for every command, as one script that runs top to bottom in a
//! single session (`tests/examples.rs` runs it). A value `"@name"` or `"@name.a.b"` stands for
//! the result (or a field of it) saved by an earlier step under `name`; steps with such
//! references are not published as examples, since they need that earlier result.
//!
//! Files go under [`DIR`].

use serde_json::{Value, json};

/// Scratch directory of the example files.
pub const DIR: &str = "/tmp/viaform-pro-examples";

/// One step: command, parameters, and the name its result is saved under (if any).
pub struct Step {
    pub id: &'static str,
    pub params: Value,
    pub save: Option<&'static str>,
}

fn st(id: &'static str, params: Value) -> Step {
    Step { id, params, save: None }
}
fn sv(id: &'static str, params: Value, save: &'static str) -> Step {
    Step { id, params, save: Some(save) }
}

fn f(name: &str) -> String {
    format!("{DIR}/{name}")
}

/// True when the parameters reference an earlier result.
pub fn has_refs(v: &Value) -> bool {
    match v {
        Value::String(s) => s.starts_with('@'),
        Value::Array(a) => a.iter().any(has_refs),
        Value::Object(o) => o.values().any(has_refs),
        _ => false,
    }
}

fn flat_tool() -> Value {
    json!({"id": 1, "name": "6 mm flat", "kind": {"type": "flat"}, "diameter": 6, "flute_length": 20, "stickout": 30, "holder_diameter": 30, "flutes": 3})
}
fn ball_tool() -> Value {
    json!({"id": 2, "name": "6 mm ball", "kind": {"type": "ball"}, "diameter": 6, "flute_length": 20, "stickout": 30, "holder_diameter": 30, "flutes": 2})
}
fn cut() -> Value {
    json!({"tool": flat_tool(), "rpm": 12000, "feed": 1000, "plunge": 300, "top": 0, "bottom": -3, "stepdown": 1, "safe_z": 5})
}
fn rect() -> Value {
    json!({"outer": [[0, 0], [40, 0], [40, 30], [0, 30]]})
}
fn pyramid() -> Value {
    json!({"vertices": [[0, 0, -10], [40, 0, -10], [40, 30, -10], [0, 30, -10], [20, 15, -2]],
           "triangles": [[0, 1, 4], [1, 2, 4], [2, 3, 4], [3, 0, 4], [0, 2, 1], [0, 3, 2]]})
}
fn pendulum() -> Value {
    json!({"gravity": [0, -9.81, 0],
           "bodies": [{"name": "bob", "mass": 1, "inertia": [1e-4, 1e-4, 1e-4], "position": [0.5, -0.866025403784, 0]}],
           "joints": [{"name": "pivot", "type": "revolute", "body_a": "ground", "body_b": "bob", "point": [0, 0, 0], "axis": [0, 0, 1]}]})
}
fn problem() -> Value {
    json!({"min": [0, 0, 0], "max": [32, 16, 1], "voxel_mm": 1,
           "supports": [{"region": {"min": [0, 0, 0], "max": [1, 16, 1]}}],
           "loads": [{"region": {"min": [31, 0, 0], "max": [32, 1, 1]}, "force_n": [0, -100, 0]}],
           "volume_target": 0.4})
}
fn tpl() -> &'static str {
    "jlcpcb_4l_jlc04161h_7628"
}
fn nets() -> Value {
    let track = |len: f64| json!([{"layer": "F.Cu", "width": 0.15, "points": [{"x": 0, "y": 0}, {"x": len, "y": 0}]}]);
    json!([{"name": "D0", "tracks": track(30.0)}, {"name": "D1", "tracks": track(25.0)}])
}
fn group() -> Value {
    json!({"name": "bus", "nets": ["D0", "D1"], "target": "longest", "tolerance": {"mm": 0.5}})
}

/// The whole script, every command at least once.
pub fn script() -> Vec<Step> {
    let record = serde_json::from_str::<Value>(include_str!("../../measure/examples/deflection_test.json")).unwrap_or(Value::Null);
    let wav = f("bar.wav");
    let witness = f("witness.obj");
    let brief = json!({"mass_target_g": 50, "max_displacement_mm": 0.5});
    let result = json!({"mass_g": 48, "max_stress_mpa": 60, "max_displacement_mm": 0.3, "feasible": true, "converged": true});
    vec![
        // ------------------------------------------------ real: measure
        st("measure.example", json!({"kind": "deflection_test"})),
        st("measure.create", json!({
            "kind": "deflection_test",
            "model": {"project": "prj-demo", "revision": "r1"},
            "instruments": [{"id": "dial", "kind": "manual_entry"}],
            "content": {"method": "dial_gauge", "support": {"kind": "clamped"},
                        "points": [{"id": "tip", "load": {"value": 9.81, "unit": "N", "uncertainty": {"standard": 0.004, "k": 2.0, "evaluation": "b"}},
                                    "at_mm": [38, 8, 6], "direction": [0, 0, -1],
                                    "displacement": {"value": 0.412, "unit": "mm", "uncertainty": {"standard": 0.005, "k": 2.0, "evaluation": "b"}}, "instrument": "dial"}]}})),
        st("measure.validate", json!({"record": record})),
        st("measure.shareable", json!({"record": record})),
        st("measure.units.convert", json!({"value": 1.0, "from": "in", "to": "mm"})),
        // ------------------------------------------------ real: test lab
        st("test.synth", json!({"path": wav})),
        st("test.ingest", json!({"wav": wav})),
        sv("test.identify", json!({"wav": wav}), "identify"),
        sv("test.calibrate", json!({
            "model": {"type": "beam", "support": "free", "length_mm": 100, "width_mm": 20, "thickness_mm": 5, "mass_g": 27, "nu": 0.33},
            "params": [{"name": "e_gpa", "initial": 10}],
            "modes": [{"order": 1, "f_hz": 2574.8, "sigma_hz": 0.5}, {"order": 2, "f_hz": 6982.1, "sigma_hz": 1.0}]}), "calibration"),
        st("test.apply", json!({"calibration": "@calibration", "name": "6061 bar (recalibrated)"})),
        st("test.record", json!({
            "kind": "deflection_test", "created_utc": "2026-11-27T19:00:00Z", "project": "prj-demo", "revision": "r1", "method": "dial_gauge",
            "instrument": {"kind": "ble_caliper", "model": "Mitutoyo 543-794B"},
            "points": [{"id": "tip", "load_n": 9.81, "at_mm": [38, 8, 6], "direction": [0, 0, -1], "disp_mm": 0.412, "disp_sigma_mm": 0.005}]})),
        st("test.record", json!({
            "kind": "modal_test", "created_utc": "2026-11-27T18:02:11Z", "project": "prj-demo", "revision": "r1",
            "identify": "@identify", "mass_g": 27.0, "mass_sigma_g": 0.01,
            "instrument": {"kind": "iphone_microphone", "host": "iPhone18,2"}})),
        // ------------------------------------------------ real: inspect
        st("inspect.compensate.profile.new", json!({"id": "a1-petg", "machine": {"vendor": "Bambu Lab", "model": "A1"}, "material": {"family": "PETG"}})),
        st("inspect.compensate.artifact.generate", json!({"profile_id": "a1-petg", "size": "m", "path": witness})),
        st("inspect.check.new", json!({"part": "witness-m", "revision": "r1", "profile_id": "a1-petg", "check_id": "c1"})),
        st("inspect.scan.import", json!({"check_id": "c1", "path": witness, "source": "external"})),
        st("inspect.scale.solve", json!({"check_id": "c1", "method": "known_length", "known_length_mm": 100, "scan_points": [[-50, 0, 0], [50, 0, 0]]})),
        st("inspect.align", json!({"check_id": "c1"})),
        st("inspect.deviation", json!({"check_id": "c1"})),
        st("inspect.feature.fit", json!({"check_id": "c1", "face": "top", "kind": "plane"})),
        st("inspect.measure.add", json!({"check_id": "c1", "characteristic": "LX", "value_mm": 100.05, "uncertainty_mm": 0.01,
                                         "instrument": {"id": "cal-1", "kind": "manual_entry"}})),
        st("inspect.measure.add", json!({"check_id": "c1", "characteristic": "WY", "value_mm": 16.70, "uncertainty_mm": 0.01,
                                         "instrument": {"id": "cal-1", "kind": "manual_entry"}})),
        st("inspect.measure.add", json!({"check_id": "c1", "characteristic": "TZ", "value_mm": 4.02, "uncertainty_mm": 0.01,
                                         "instrument": {"id": "cal-1", "kind": "manual_entry"}})),
        st("inspect.judge", json!({"check_id": "c1", "tolerances": "profile_default"})),
        st("inspect.report", json!({"check_id": "c1"})),
        st("inspect.record", json!({"check_id": "c1", "share": false})),
        st("inspect.compensate.profile.fit", json!({"profile_id": "a1-petg", "checks": ["c1"], "model": "scale"})),
        st("inspect.compensate.preview", json!({"profile_id": "a1-petg", "part": "witness-m"})),
        st("inspect.compensate.apply", json!({"profile_id": "a1-petg", "make_item": f("next.3mf"), "part": "witness-m"})),
        st("inspect.reset", json!({})),
        // ------------------------------------------------ real: scan
        st("scan.insert", json!({"path": witness})),
        st("scan.scale", json!({"scan": "scan1", "a": [0, 0, 0], "b": [100, 0, 0], "measured": 100})),
        st("scan.align", json!({"scan": "scan1", "mode": "principal"})),
        st("scan.segment", json!({"scan": "scan1"})),
        st("scan.fit", json!({"scan": "scan1"})),
        st("scan.section_sketch", json!({"scan": "scan1", "plane": "XY", "offset": 1})),
        st("scan.deviation", json!({"scan": "scan1"})),
        st("scan.to_solid", json!({"scan": "scan1", "strategy": "prismatic"})),
        st("scan.record", json!({"scan": "scan1", "share": false, "path": f("witness.vfscan")})),
        st("scan.list", json!({})),
        st("scan.reset", json!({})),
        // ------------------------------------------------ real: probe
        st("probe.connect", json!({"signals": {"1:0": {"kind": "sine", "offset": 20, "amplitude": 15, "hz": 0.5}}})),
        st("probe.stream", json!({"seconds": 2})),
        st("probe.read", json!({"port": 1, "voie": 0, "max": 50})),
        st("probe.summary", json!({})),
        st("probe.info", json!({})),
        st("probe.record", json!({"project": "prj-demo", "revision": "r1"})),
        st("probe.reset", json!({})),
        // ------------------------------------------------ generative
        st("smooth.run", json!({"grid": crate::generative::demo_grid(), "method": {"kind": "taubin", "passes": 4}})),
        st("surrogate.synth", json!({"dir": f("surrogate"), "count": 8, "nelx": 16, "nely": 8, "iterations": 10})),
        st("surrogate.train", json!({"store": f("surrogate"), "out": f("surrogate-model.json")})),
        st("surrogate.predict", json!({"model": f("surrogate-model.json"), "problem": problem()})),
        st("surrogate.seed", json!({"model": f("surrogate-model.json"), "problem": problem()})),
        st("learn.score", json!({"brief": brief, "result": result})),
        st("learn.add", json!({"brief": brief, "result": result})),
        st("learn.list", json!({})),
        st("learn.export", json!({})),
        st("learn.tune", json!({"brief": brief})),
        st("learn.reset", json!({})),
        // ------------------------------------------------ mechanical: gdt
        st("gdt.iso286.limits", json!({"nominal_mm": 20, "class": "H7"})),
        st("gdt.iso286.fit", json!({"nominal_mm": 20, "fit": "H7/g6"})),
        st("gdt.model.new", json!({"standard": "asme_y14_5_2018", "name": "bracket"})),
        st("gdt.datum.add", json!({"label": "A", "target": {"persistent_name": "face:bottom", "entity": "plane"}})),
        st("gdt.dimension.add", json!({"id": "d1", "target": {"persistent_name": "hole:1", "entity": "cylinder", "internal": true},
                                       "kind": "diameter", "nominal": 10, "tolerance": {"type": "fit", "class": "H7"}})),
        st("gdt.frame.add", json!({"frame": {"id": "f1", "target": {"persistent_name": "face:top", "entity": "plane"}, "symbol": "flatness", "tolerance_mm": 0.05}})),
        st("gdt.validate", json!({})),
        st("gdt.evaluate", json!({"frame_id": "f1", "points": [[0, 0, 0], [10, 0, 0.01], [0, 10, -0.01], [10, 10, 0.005], [5, 5, 0.002]]})),
        sv("gdt.model.get", json!({}), "gdt_model"),
        st("gdt.model.load", json!({"model": "@gdt_model"})),
        st("gdt.remove", json!({"id": "f1"})),
        st("gdt.stackup.new", json!({"id": "s1", "closure": {"type": "linear"}, "lsl_mm": 0.05, "usl_mm": 0.5})),
        st("gdt.stackup.contributor.add", json!({"stackup_id": "s1", "contributor": {"id": "housing", "nominal": 50.0, "upper": 0.1, "lower": -0.1, "variable": {"type": "linear", "sensitivity": 1.0}}})),
        st("gdt.stackup.contributor.add", json!({"stackup_id": "s1", "contributor": {"id": "shaft", "nominal": 49.8, "upper": 0.05, "lower": -0.05, "variable": {"type": "linear", "sensitivity": -1.0}}})),
        st("gdt.stackup.analyze", json!({"stackup_id": "s1"})),
        st("gdt.stackup.get", json!({"stackup_id": "s1"})),
        st("gdt.stackup.quick", json!({"lsl_mm": 0.05, "usl_mm": 0.5, "contributors": [
            {"id": "housing", "nominal": 50.0, "upper": 0.1, "lower": -0.1, "variable": {"type": "linear", "sensitivity": 1.0}},
            {"id": "shaft", "nominal": 49.8, "upper": 0.05, "lower": -0.05, "variable": {"type": "linear", "sensitivity": -1.0}}]})),
        st("gdt.reset", json!({})),
        // ------------------------------------------------ mechanical: cam
        st("cam.tools", json!({})),
        sv("cam.materials", json!({}), "materials"),
        st("cam.feeds", json!({"tool": flat_tool(), "material": "aluminium_6061"})),
        st("cam.offset", json!({"profile": rect(), "distance": -3})),
        st("cam.face", json!({"min": [0, 0], "max": [40, 30], "cut": cut(), "stepover": 4})),
        sv("cam.pocket", json!({"profile": rect(), "cut": cut(), "stepover": 2.4}), "pocket"),
        st("cam.contour", json!({"profile": rect(), "cut": cut(), "side": "outside"})),
        st("cam.drill", json!({"points": [[10, 10], [30, 20]], "tool": {"id": 3, "name": "5 mm drill", "kind": {"type": "drill", "point_angle": 118}, "diameter": 5, "flute_length": 30, "stickout": 40, "holder_diameter": 20, "flutes": 2},
                               "rpm": 3000, "feed": 200, "top": 0, "bottom": -8, "safe_z": 5})),
        st("cam.chamfer", json!({"profile": rect(), "tool": {"id": 4, "name": "90 deg chamfer", "kind": {"type": "chamfer", "angle": 90, "tip_diameter": 0}, "diameter": 10, "flute_length": 10, "stickout": 30, "holder_diameter": 20, "flutes": 2},
                                 "rpm": 10000, "feed": 600, "plunge": 200, "top": 0, "width": 0.5, "safe_z": 5})),
        st("cam.rough3d", json!({"mesh": pyramid(), "stock": {"min": [0, 0, -10], "max": [40, 30, 0]}, "cut": cut(), "stepover": 2.4})),
        st("cam.finish3d", json!({"mesh": pyramid(), "tool": ball_tool(), "rpm": 12000, "feed": 800, "plunge": 300, "safe_z": 5, "top": 0, "stepover": 1})),
        st("cam.simulate", json!({"program": {"name": "pocket", "safe_z": 5, "toolpaths": ["@pocket"]}, "stock": {"min": [0, 0, -10], "max": [40, 30, 0]}})),
        st("cam.post", json!({"program": {"name": "pocket", "safe_z": 5, "toolpaths": ["@pocket"]}, "post": "grbl"})),
        // ------------------------------------------------ mechanical: fatigue
        st("fatigue.materials", json!({})),
        st("fatigue.sn_curve", json!({"material": "7075", "amplitudes": [200, 100]})),
        st("fatigue.marin", json!({"su": 630, "surface": "machined"})),
        st("fatigue.mean_stress", json!({"material": "Al 6061-T6", "criterion": "goodman", "sa": 100, "sm": 50})),
        st("fatigue.rainflow", json!({"history": [0, 100, -50, 80, -20, 120, 0]})),
        st("fatigue.life", json!({"material": "Al 6061-T6", "history": {"kind": "uniaxial", "s": [0, 140.3, -20.7, 160.1, 0]}})),
        st("fatigue.plasticity", json!({"model": {"type": "bar", "nodes": [0, 50, 100], "elements": [{"nodes": [0, 1], "area": 10}, {"nodes": [1, 2], "area": 10}],
                                                  "material": {"e": 200000, "nu": 0.3, "sy": 250, "h": 2020.2}, "supports": [{"node": 0}], "loads": [{"node": 2, "force": 3000}]},
                                        "options": {"steps": 6}})),
        st("fatigue.motion.simulate", json!({"mechanism": pendulum(), "options": {"t_end": 0.2, "dt": 0.002}})),
        st("fatigue.motion.loads", json!({"mechanism": pendulum(), "options": {"t_end": 0.5, "dt": 0.002}, "joint": "pivot"})),
        st("fatigue.motion.schema", json!({})),
        // ------------------------------------------------ electronics: ecad
        st("ecad.stackup.templates", json!({})),
        st("ecad.stackup.validate", json!({"template": tpl()})),
        st("ecad.stackup.eval", json!({"template": tpl()})),
        st("ecad.impedance.calc", json!({"template": tpl(), "layer": "F.Cu", "width": 0.2})),
        st("ecad.impedance.solve", json!({"template": tpl(), "layer": "F.Cu", "width": 0.2, "target": 50})),
        st("ecad.impedance.section", json!({"x_min": -1, "x_max": 1, "y_max": 1, "regions": [{"x0": -1, "x1": 1, "y0": 0, "y1": 0.2, "er": 4.3}],
                                            "conductors": [{"x0": -0.1, "x1": 0.1, "y0": 0.2, "y1": 0.235, "net": 0}]})),
        st("ecad.diffpair.check", json!({"template": tpl(), "rule": {"gap": 0.15, "max_uncoupled": 2, "max_skew": 0.1},
                                         "route": {"p": [{"x": 0, "y": 0}, {"x": 20, "y": 0}], "n": [{"x": 0, "y": 0.3}, {"x": 20, "y": 0.3}], "width": 0.15, "layer": "F.Cu"}})),
        st("ecad.length.report", json!({"template": tpl(), "nets": nets(), "groups": [group()]})),
        st("ecad.length.tune", json!({"template": tpl(), "nets": nets(), "group": group(), "tune": [{"net": "D1"}], "meander": {"spacing": 0.3}})),
        // ------------------------------------------------ electronics: sipi (the crate's own examples)
        // filled in by `published()` from the crate.
        // ------------------------------------------------ electronics: spice
        st("spice.parse", json!({"netlist": crate::electronics::RC})),
        st("spice.run", json!({"netlist": crate::electronics::RC})),
        // ------------------------------------------------ electronics: route
        st("route.board.demo", json!({"case": "bundle"})),
        sv("route.board.get", json!({}), "board"),
        st("route.board.check", json!({})),
        st("route.start", json!({"at": {"x": 15.0, "y": 1.0}, "layer": "F.Cu"})),
        st("route.move", json!({"to": {"x": 15.0, "y": 3.0}})),
        st("route.via", json!({"layer": "B.Cu"})),
        st("route.move", json!({"to": {"x": 15.0, "y": 12.0}})),
        st("route.commit", json!({})),
        st("route.tune", json!({"net": "SIG", "target": 20})),
        st("route.history.undo", json!({})),
        st("route.history.redo", json!({})),
        st("route.start", json!({"at": {"x": 15.0, "y": 1.0}, "layer": "F.Cu"})),
        st("route.cancel", json!({})),
        st("route.board.load", json!({"board": "@board"})),
        st("route.reset", json!({})),
        // ------------------------------------------------ electronics: system
        sv("system.demo", json!({"kind": "project"}), "project"),
        sv("system.demo", json!({"kind": "rigid_flex"}), "rigid_flex"),
        sv("system.demo", json!({"kind": "assembly"}), "assembly"),
        st("system.netlist", json!({"project": "@project"})),
        st("system.check", json!({"project": "@project"})),
        st("system.export", json!({"project": "@project", "format": "wiring_csv"})),
        st("system.flex.min_bend_radius", json!({"copper_layers": 2, "thickness_mm": 0.1, "use": "dynamic"})),
        st("system.flex.check", json!({"board": "@rigid_flex"})),
        st("system.flex.fold", json!({"board": "@rigid_flex"})),
        st("system.variant.list", json!({"assembly": "@assembly"})),
        st("system.variant.bom", json!({"assembly": "@assembly", "format": "csv"})),
        st("system.variant.placement", json!({"assembly": "@assembly"})),
        st("system.variant.check", json!({"assembly": "@assembly"})),
        // ------------------------------------------------ project: history
        st("history.init", json!({"path": f("history")})),
        st("history.snapshot", json!({"files": {"part.json": "{\"w\": 10}"}})),
        st("history.commit", json!({"message": "first version"})),
        st("history.tag", json!({"name": "v1"})),
        st("history.branch", json!({"name": "lid"})),
        st("history.commit", json!({"message": "wider", "files": {"part.json": "{\"w\": 12}"}})),
        st("history.log", json!({"limit": 20})),
        st("history.diff", json!({"old": "v1"})),
        st("history.files", json!({"rev": "v1"})),
        st("history.checkout", json!({"target": "v1"})),
        st("history.reset", json!({})),
    ]
}

/// The published example of each command: its first step without references.
pub fn published() -> std::collections::HashMap<&'static str, Value> {
    let mut m = std::collections::HashMap::new();
    for s in script() {
        if !has_refs(&s.params) {
            m.entry(s.id).or_insert(s.params);
        }
    }
    m
}
