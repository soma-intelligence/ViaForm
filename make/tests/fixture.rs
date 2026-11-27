//! The fixture project the make tests build from: a 40 x 20 x 10 box "Base" and a 10 x 10 x 30
//! box "Arm" standing on it, each its own component, plus whichever of the board, assembly,
//! drawing, BOM and pipeline the test asks for. Included with `mod fixture;` by each test file.
#![allow(dead_code)]

use std::path::{Path, PathBuf};

use serde_json::json;
use viaform_core::Workspace;

#[derive(Clone, Copy, Debug, Default)]
pub struct Fixture {
    pub board: bool,
    pub assembly: bool,
    pub drawing: bool,
    pub bom: bool,
    pub flow: bool,
}

impl Fixture {
    pub fn all() -> Fixture {
        Fixture { board: true, assembly: true, drawing: true, bom: true, flow: true }
    }
}

/// A fresh empty folder under the system temp folder, unique to this process and `tag`.
pub fn tmp(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("vf-make-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// The fixture design, unsaved: Base and Arm as components, Arm standing on Base.
pub fn workspace(board: bool) -> Workspace {
    let mut ws = Workspace::new(board);
    if board {
        ws.pcb_execute("route.auto", json!({})).unwrap();
    }
    ws.cad_execute("component.create", &json!({"name": "Base"})).unwrap();
    ws.cad_execute("solid.box", &json!({"length": 40, "width": 20, "height": 10, "body_name": "Base"})).unwrap();
    ws.cad_execute("component.activate", &json!({"component": "root"})).unwrap();
    ws.cad_execute("component.create", &json!({"name": "Arm"})).unwrap();
    ws.cad_execute("solid.box", &json!({"length": 10, "width": 10, "height": 30, "corner": [15, 5, 10], "body_name": "Arm", "operation": "new"}))
        .unwrap();
    ws.cad_execute("component.activate", &json!({"component": "root"})).unwrap();
    ws
}

/// Saves the fixture into `dir/Robot.viaform` and returns the path.
pub fn project(dir: &Path, with: Fixture) -> PathBuf {
    let mut ws = workspace(with.board);
    let path = dir.join("Robot.viaform");
    save(&mut ws, &path, with);
    path
}

/// Saves `ws` at `path` with the entries `with` asks for.
pub fn save(ws: &mut Workspace, path: &Path, with: Fixture) {
    {
        let _held = viaform_make::source::project_lock();
        viaform_core::project::save(ws, path).unwrap();
    }
    if with.assembly {
        let asm = viaform_core::asm::model::Assembly::from_json(&json!({
            "format": "viaform-asm",
            "version": 1,
            "name": "Robot",
            "ground": "Base",
            "components": [
                {"id": "Base", "name": "Base", "bodies": ["Base"]},
                {"id": "Arm", "name": "Arm", "bodies": ["Arm"]}
            ],
            "joints": [
                {"id": "Rev1", "type": "revolute", "parent": "Base", "child": "Arm", "origin": [0, 0, 10], "axis": [0, 0, 1]}
            ]
        }))
        .unwrap();
        viaform_core::asm::store::write_into(path, &asm).unwrap();
    }
    if with.drawing {
        let mut d = viaform_drawing::Draw::new();
        d.call(None, "drawing.new", &json!({"name": "Base drawing", "size": "A3", "orientation": "landscape"})).unwrap();
        let sheet = d.doc.sheets[0].id.clone();
        d.call(Some(&mut ws.cad), "view.base", &json!({"sheet": sheet, "orientation": "front", "at": [200, 150], "bodies": ["Base"]})).unwrap();
        d.call(None, "save", &json!({"path": path.to_str().unwrap()})).unwrap();
    }
    if with.bom {
        let mut bom = viaform_bom::Bom::default();
        bom.name = "Robot".into();
        bom.lines.push(viaform_bom::Line {
            id: "design:Arm".into(),
            origin: "design".into(),
            reference: "Arm".into(),
            qty: 1,
            made: Some(viaform_bom::Made { material: "PETG".into(), process: "fdm".into(), unit_cost_usd: None }),
            definitions: vec!["Arm".into()],
            ..Default::default()
        });
        bom.lines.push(viaform_bom::Line {
            id: "manual:M3x8".into(),
            origin: "manual".into(),
            reference: "M3x8".into(),
            description: "M3x8 screw".into(),
            qty: 4,
            offers: vec![viaform_bom::Offer {
                supplier: "Hardware Shop".into(),
                sku: "M3X8".into(),
                unit_price_usd: Some(0.10),
                moq: 1,
                via: "file".into(),
                ..Default::default()
            }],
            ..Default::default()
        });
        viaform_bom::project::write_into(path, &bom).unwrap();
    }
    if with.flow {
        let mut flow = viaform_core::flow::Flow::new();
        let ids: Vec<String> = flow.graph().artifacts.iter().map(|a| a.id.clone()).filter(|id| id != "make.bundle").collect();
        // Inputs first: produce in rounds until every artifact has a revision.
        let mut left = ids;
        while !left.is_empty() {
            let before = left.len();
            left.retain(|id| {
                let inputs = flow.graph().artifacts.iter().find(|a| &a.id == id).unwrap().inputs.clone();
                if inputs.iter().any(|i| i != "make.bundle" && flow.revision(i) == 0) {
                    return true;
                }
                flow.produce(id, viaform_core::flow::Build::summary(&format!("{id} for the make tests"))).unwrap();
                false
            });
            assert!(left.len() < before, "the pipeline graph has a loop: {left:?}");
        }
        viaform_core::flow::persist::write_into(path, &flow).unwrap();
    }
}
