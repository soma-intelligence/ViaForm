mod fixture;

use fixture::{Fixture, tmp};
use serde_json::json;
use viaform_core::asm::model::Assembly;
use viaform_make::{Severity, Source, guide};

fn asm(v: serde_json::Value) -> Assembly {
    Assembly::from_json(&v).unwrap()
}

#[test]
fn order_follows_the_joints_from_ground() {
    let a = asm(json!({
        "format": "viaform-asm", "version": 1, "name": "T", "ground": "A",
        "components": [
            {"id": "A", "name": "A"}, {"id": "B", "name": "B"}, {"id": "C", "name": "C"},
            {"id": "D", "name": "D"}, {"id": "E", "name": "E"}
        ],
        "joints": [
            {"id": "J1", "type": "revolute", "parent": "A", "child": "B"},
            {"id": "J2", "type": "fixed", "parent": "B", "child": "C"},
            {"id": "J3", "type": "prismatic", "parent": "A", "child": "D"}
        ]
    }));
    let (steps, checks) = guide::order(&a);
    let names: Vec<&str> = steps.iter().map(|s| s.component.as_str()).collect();
    assert_eq!(names, ["A", "B", "C", "D", "E"]);
    assert_eq!(steps[0].number, 1);
    assert_eq!(steps[0].parent, None);
    assert_eq!(steps[1].joint.as_deref(), Some("J1"));
    assert_eq!(steps[2].parent.as_deref(), Some("B"));
    assert_eq!(steps[2].joint.as_deref(), Some("J2"));
    assert_eq!(steps[3].kind.as_deref(), Some("prismatic"));
    assert_eq!(steps[4].joint, None);
    let un: Vec<_> = checks.iter().filter(|c| c.id == "guide.unjoined").collect();
    assert_eq!(un.len(), 1, "{checks:#?}");
    assert_eq!(un[0].severity, Severity::Warning);
    assert!(un[0].hint.contains('E') && un[0].hint.contains("Assemble"), "{}", un[0].hint);
}

#[test]
fn no_ground_starts_from_the_first_component_by_name_with_a_warning() {
    let a = asm(json!({
        "format": "viaform-asm", "version": 1, "name": "T",
        "components": [{"id": "z", "name": "Zed"}, {"id": "a", "name": "Alpha"}],
        "joints": [{"id": "J", "type": "fixed", "parent": "a", "child": "z"}]
    }));
    let (steps, checks) = guide::order(&a);
    assert_eq!(steps.iter().map(|s| s.component.as_str()).collect::<Vec<_>>(), ["Alpha", "Zed"]);
    assert!(checks.iter().any(|c| c.id == "guide.no_ground" && c.severity == Severity::Warning && !c.hint.is_empty()));
}

#[test]
fn explode_moves_along_the_joint_axis_away_from_the_parent() {
    let p = fixture::project(&tmp("guide-explode"), Fixture { assembly: true, ..Fixture::default() });
    let src = Source::open(&p, None).unwrap();
    let steps = guide::steps(&src).unwrap().0;
    let arm = steps.iter().find(|s| s.component == "Arm").unwrap();
    let e = arm.explode;
    let len = (e[0] * e[0] + e[1] * e[1] + e[2] * e[2]).sqrt();
    assert!(e[2] > 0.0, "{e:?}");
    assert!(e[0].abs() < 1e-9 && e[1].abs() < 1e-9, "{e:?}");
    assert!(len >= 10.0, "{e:?}");
    let base = steps.iter().find(|s| s.component == "Base").unwrap();
    assert_eq!(base.explode, [0.0, 0.0, 0.0]);
}

fn bodies_signature(src: &Source) -> Vec<(String, String)> {
    let state = src.ws.cad.world_state().unwrap();
    state.bodies.iter().map(|b| (b.name.clone(), format!("{:?}", viaform_make::parts::body_bounds(&b.body)))).collect()
}

#[test]
fn the_guide_has_a_cover_and_one_page_per_step_and_leaves_the_design_unchanged() {
    let p = fixture::project(&tmp("guide-pages"), Fixture::all());
    let mut src = Source::open(&p, None).unwrap();
    let before = bodies_signature(&src);
    let out = tmp("guide-pages-out");
    let checks = guide::write_guide(&mut src, &out).unwrap();
    assert_eq!(before, bodies_signature(&src));
    let doc = lopdf::Document::load(out.join("guide/assembly-guide.pdf")).unwrap();
    assert_eq!(doc.get_pages().len(), 1 + 2);
    assert!(checks.iter().any(|c| c.id == "guide.cover_missing" && c.severity == Severity::Warning));
    assert!(checks.iter().all(|c| !c.hint.is_empty()));
}

fn png_4x4() -> Vec<u8> {
    let mut v = Vec::new();
    {
        let mut e = png::Encoder::new(&mut v, 4, 4);
        e.set_color(png::ColorType::Rgba);
        e.set_depth(png::BitDepth::Eight);
        let mut w = e.write_header().unwrap();
        let data: Vec<u8> = (0..16).flat_map(|i| [i as u8 * 10, 100, 200, if i % 2 == 0 { 255 } else { 0 }]).collect();
        w.write_image_data(&data).unwrap();
    }
    v
}

#[test]
fn a_pinned_render_of_this_revision_is_the_cover() {
    let p = fixture::project(&tmp("guide-cover"), Fixture::all());
    let src0 = Source::open(&p, None).unwrap();
    let rev = guide::design_revision(&src0).expect("the fixture pipeline has a design revision");
    let renders = tmp("guide-cover-renders");
    std::fs::write(renders.join("a.png"), png_4x4()).unwrap();
    std::fs::write(renders.join("old.png"), png_4x4()).unwrap();
    std::fs::write(
        renders.join("index.json"),
        json!({"version": 1, "renders": [
            {"name": "Old", "png": "old.png", "designRevision": "Frame v0", "pinned": true, "created": "2026-11-01T10:00:00Z"},
            {"name": "Hero", "png": "a.png", "designRevision": rev, "pinned": true, "created": "2026-11-20T10:00:00Z"},
            {"name": "Draft", "png": "old.png", "designRevision": rev, "pinned": false, "created": "2026-11-25T10:00:00Z"}
        ]})
        .to_string(),
    )
    .unwrap();
    let mut src = Source::open(&p, Some(&renders)).unwrap();
    let (cover, cc) = guide::cover(&src);
    assert_eq!(cover.as_ref().map(|c| c.0.as_str()), Some("a.png"));
    assert!(cc.is_empty(), "{cc:#?}");
    let out = tmp("guide-cover-out");
    let checks = guide::write_guide(&mut src, &out).unwrap();
    assert!(checks.iter().all(|c| !c.id.starts_with("guide.cover")), "{checks:#?}");
    let pdf = std::fs::read(out.join("guide/assembly-guide.pdf")).unwrap();
    assert!(pdf.windows(15).any(|w| w == b"/Subtype /Image"));
    assert_eq!(std::fs::read(out.join("source/renders/a.png")).unwrap(), png_4x4());
}

#[test]
fn an_older_pinned_render_is_used_with_a_warning() {
    let p = fixture::project(&tmp("guide-stale"), Fixture::all());
    let renders = tmp("guide-stale-renders");
    std::fs::write(renders.join("old.png"), png_4x4()).unwrap();
    std::fs::write(
        renders.join("index.json"),
        json!({"version": 1, "renders": [{"name": "Old", "png": "old.png", "designRevision": "Frame v0", "pinned": true, "created": "2026-11-01T10:00:00Z"}]}).to_string(),
    )
    .unwrap();
    let src = Source::open(&p, Some(&renders)).unwrap();
    let (cover, cc) = guide::cover(&src);
    assert_eq!(cover.map(|c| c.0), Some("old.png".to_string()));
    let w = cc.iter().find(|c| c.id == "guide.cover_stale").unwrap();
    assert_eq!(w.severity, Severity::Warning);
    assert!(w.hint.contains("Frame v0"), "{}", w.hint);
}

#[test]
fn no_assembly_is_an_info_and_writes_nothing() {
    let p = fixture::project(&tmp("guide-none"), Fixture::default());
    let mut src = Source::open(&p, None).unwrap();
    let out = tmp("guide-none-out");
    let checks = guide::write_guide(&mut src, &out).unwrap();
    assert!(!out.join("guide").exists());
    assert_eq!(checks.len(), 1);
    assert_eq!((checks[0].id.as_str(), checks[0].severity), ("guide.no_assembly", Severity::Info));
}

#[test]
fn the_guide_is_byte_identical_across_builds() {
    let p = fixture::project(&tmp("guide-same"), Fixture::all());
    let a = tmp("guide-same-a");
    let b = tmp("guide-same-b");
    guide::write_guide(&mut Source::open(&p, None).unwrap(), &a).unwrap();
    guide::write_guide(&mut Source::open(&p, None).unwrap(), &b).unwrap();
    assert_eq!(std::fs::read(a.join("guide/assembly-guide.pdf")).unwrap(), std::fs::read(b.join("guide/assembly-guide.pdf")).unwrap());
}
