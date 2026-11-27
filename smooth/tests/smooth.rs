use viaform_learn::{Brief, ResultSummary};
use viaform_smooth::command::{self, Request};
use viaform_smooth::measure::{distance_to, thickness};
use viaform_smooth::{Aabb, DensityGrid, Input, Method, SmoothParams, SurfaceParams, TaubinParams, judges, raw_surface, smooth, synth};

const N: usize = 40;
const R: f64 = 12.0;

fn centre() -> [f64; 3] {
    [0.5 * N as f64; 3]
}

fn radius(p: [f64; 3]) -> f64 {
    let c = centre();
    ((p[0] - c[0]).powi(2) + (p[1] - c[1]).powi(2) + (p[2] - c[2]).powi(2)).sqrt()
}

fn params(method: Method) -> SmoothParams {
    SmoothParams { method, ..SmoothParams::default() }
}

#[test]
fn smoothed_voxel_sphere_is_close_to_a_sphere() {
    let g = synth::sphere(N, 1.0, R);
    let raw = raw_surface(&g, 0.5).unwrap();
    let raw_err = raw.positions.iter().map(|&p| (radius(p) - R).abs()).fold(0.0, f64::max);
    // Worst radius error allowed, mm (voxels of 1 mm): the raw surface is off by up to 0.82.
    for (method, bound) in [(Method::Surface(SurfaceParams::default()), 0.5), (Method::Taubin(TaubinParams::default()), 0.6)] {
        let out = smooth(Input::Grid(&g), &params(method.clone())).unwrap();
        let rs: Vec<f64> = out.smoothed.positions.iter().map(|&p| radius(p)).collect();
        let mean = rs.iter().sum::<f64>() / rs.len() as f64;
        let worst = rs.iter().map(|r| (r - R).abs()).fold(0.0, f64::max);
        let spread = rs.iter().map(|r| (r - mean).abs()).fold(0.0, f64::max);
        // Within a third of a voxel on average, about half a voxel everywhere; rounder than raw.
        eprintln!("{method:?}: mean {mean:.3} worst {worst:.3} spread {spread:.3} raw {raw_err:.3}");
        assert!((mean - R).abs() < 0.35, "{method:?}: mean radius {mean}");
        assert!(worst < bound, "{method:?}: worst radius error {worst} (raw {raw_err})");
        assert!(spread < raw_err, "{method:?}: spread {spread} vs raw {raw_err}");
        assert!(out.after.topology.watertight, "{method:?}: {:?}", out.after.topology);
    }
}

#[test]
fn taubin_keeps_volume_within_two_percent() {
    let g = synth::sphere(N, 1.0, R);
    for preserve_volume in [false, true] {
        let p = TaubinParams { preserve_volume, ..TaubinParams::default() };
        let out = smooth(Input::Grid(&g), &params(Method::Taubin(p))).unwrap();
        let change = out.cost.volume_change_pct.abs();
        assert!(change < 2.0, "preserve {preserve_volume}: volume changed {change} %");
        if preserve_volume {
            assert!(change < 0.01, "{change}");
        }
        assert_eq!(out.smoothing, viaform_learn::Smoothing::Taubin { passes: 12, lambda: 0.5, mu: -0.53 });
    }
    // Plain Laplacian (mu tiny) shrinks much more: Taubin is what keeps the volume.
    let shrink = TaubinParams { mu: -1e-9, preserve_volume: false, ..TaubinParams::default() };
    let out = smooth(Input::Grid(&g), &params(Method::Taubin(shrink))).unwrap();
    assert!(out.cost.volume_change_pct < -2.0, "{}", out.cost.volume_change_pct);
}

/// A 30 × 20 × 10 block with a lumpy top: noise only above z = 6.
fn lumpy_block() -> DensityGrid {
    DensityGrid::from_fn([36, 26, 16], 1.0, [0.0; 3], |p| {
        let inside = (3.0..33.0).contains(&p[0]) && (3.0..23.0).contains(&p[1]) && p[2] < 10.0;
        let bump = ((p[0] * 1.7).sin() * (p[1] * 2.3).cos()) > 0.6 && p[2] < 11.0 && (3.0..33.0).contains(&p[0]) && (3.0..23.0).contains(&p[1]);
        if inside || bump { 1.0 } else { 0.0 }
    })
}

#[test]
fn frozen_vertices_do_not_move() {
    let g = lumpy_block();
    // The support face: the bottom of the block, z = 0..1.
    let support = Aabb::new([-1.0, -1.0, -1.0], [40.0, 30.0, 1.2]);
    let p = SmoothParams { method: Method::Taubin(TaubinParams { passes: 30, ..TaubinParams::default() }), frozen: vec![support], ..SmoothParams::default() };
    let out = smooth(Input::Grid(&g), &p).unwrap();
    let frozen = out.frozen_vertices.iter().filter(|&&f| f).count();
    assert!(frozen > 100, "{frozen}");
    assert_eq!(out.taubin.unwrap().frozen_vertices, frozen);
    let mut moved_free = 0;
    for (i, (a, b)) in out.raw.positions.iter().zip(&out.smoothed.positions).enumerate() {
        if out.frozen_vertices[i] {
            assert_eq!(a, b, "frozen vertex {i} moved");
        } else if a != b {
            moved_free += 1;
        }
    }
    assert!(moved_free > 100, "the rest was smoothed: {moved_free}");

    // Level 2: the frozen bottom face stays flat on z = 0 (the voxel face), where unfrozen it
    // would round off.
    let sp = SmoothParams { method: Method::Surface(SurfaceParams { sigma_voxels: 1.5, ..SurfaceParams::default() }), frozen: vec![support], ..SmoothParams::default() };
    let out = smooth(Input::Grid(&g), &sp).unwrap();
    let bottom: Vec<[f64; 3]> = out.smoothed.positions.iter().copied().filter(|p| p[2] < 0.3 && (6.0..30.0).contains(&p[0]) && (6.0..20.0).contains(&p[1])).collect();
    assert!(bottom.len() > 50, "{}", bottom.len());
    let off = bottom.iter().map(|p| p[2].abs()).fold(0.0, f64::max);
    assert!(off < 1e-9, "bottom face moved off z = 0 by {off}");
    assert!(out.after.topology.watertight);
}

#[test]
fn outputs_are_watertight() {
    let g = synth::lumpy_bracket(3);
    for method in [Method::Taubin(TaubinParams::default()), Method::Surface(SurfaceParams { min_thickness_mm: Some(2.0), post_passes: 3, ..SurfaceParams::default() })] {
        let out = smooth(Input::Grid(&g), &params(method.clone())).unwrap();
        let t = out.after.topology;
        assert!(t.watertight, "{method:?}: {t:?}");
        assert_eq!((t.open_edges, t.nonmanifold_edges, t.misoriented_edges, t.nonmanifold_vertices), (0, 0, 0, 0));
        assert!(out.after.volume_mm3 > 0.0);
        assert!(out.cost.watertight);
    }
}

/// A 24 × 24 × 8 mm block with a 1 mm thick fin standing on it.
fn block_with_fin() -> DensityGrid {
    DensityGrid::from_fn([40, 40, 30], 1.0, [0.0; 3], |p| {
        let block = (8.0..32.0).contains(&p[0]) && (8.0..32.0).contains(&p[1]) && (4.0..12.0).contains(&p[2]);
        let fin = (19.0..20.0).contains(&p[0]) && (10.0..30.0).contains(&p[1]) && (12.0..24.0).contains(&p[2]);
        if block || fin { 1.0 } else { 0.0 }
    })
}

#[test]
fn minimum_thickness_is_imposed() {
    let g = block_with_fin();
    let before = thickness(&raw_surface(&g, 0.5).unwrap()).0.unwrap();
    assert!(before < 1.5, "the fin starts 1 mm thick: {before}");
    let sp = SurfaceParams { min_thickness_mm: Some(3.0), ..SurfaceParams::default() };
    let out = smooth(Input::Grid(&g), &params(Method::Surface(sp))).unwrap();
    assert!(out.cleanup.unwrap().thin_ridge_voxels > 100);
    let after = out.after.min_thickness_mm.unwrap();
    assert!(after >= 2.7, "min wall {after} mm against 3 mm asked");
    // The fin itself, measured across at mid height: two faces about 3 mm apart.
    let across: Vec<f64> = out.smoothed.positions.iter().filter(|p| (p[2] - 18.0).abs() < 0.5 && (p[1] - 20.0).abs() < 3.0).map(|p| p[0]).collect();
    let (lo, hi) = across.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), &x| (l.min(x), h.max(x)));
    assert!(hi - lo >= 2.8 && hi - lo <= 4.0, "fin {lo}..{hi}");
    // Without the minimum, the filter leaves the fin thin.
    let plain = smooth(Input::Grid(&g), &params(Method::Surface(SurfaceParams::default()))).unwrap();
    assert!(plain.after.min_thickness_mm.unwrap() < 2.0);
    assert_eq!(plain.cleanup.unwrap().thin_ridge_voxels, 0);
}

#[test]
fn islands_and_pinholes_are_removed() {
    let mut g = DensityGrid::from_fn([40, 30, 30], 1.0, [0.0; 3], |p| {
        let body = (5.0..35.0).contains(&p[0]) && (5.0..25.0).contains(&p[1]) && (5.0..25.0).contains(&p[2]);
        let island = (1.0..3.0).contains(&p[0]) && (1.0..3.0).contains(&p[1]) && (1.0..3.0).contains(&p[2]);
        if body || island { 1.0 } else { 0.0 }
    });
    // Two pinholes (one voxel each) inside the body, and one real 6 × 6 × 6 cavity.
    for (i, j, k) in [(12, 12, 12), (25, 18, 20)] {
        let idx = g.index(i, j, k);
        g.values[idx] = 0.0;
    }
    for k in 12..18 {
        for j in 12..18 {
            for i in 22..28 {
                let idx = g.index(i, j, k);
                g.values[idx] = 0.0;
            }
        }
    }
    let raw = raw_surface(&g, 0.5).unwrap().topology();
    assert_eq!((raw.bodies, raw.cavities), (2, 3), "{raw:?}");
    let out = smooth(Input::Grid(&g), &params(Method::Surface(SurfaceParams::default()))).unwrap();
    let c = out.cleanup.unwrap();
    assert_eq!((c.islands_removed, c.island_voxels), (1, 8));
    assert_eq!((c.holes_filled, c.hole_voxels), (2, 2));
    let t = out.after.topology;
    assert_eq!((t.bodies, t.cavities), (1, 1), "the real cavity stays: {t:?}");
    assert!(t.watertight);
    // Nothing is left near the island.
    assert!(out.smoothed.positions.iter().all(|p| p[0] > 3.5 || p[1] > 3.5 || p[2] > 3.5));
    // The gap is measured against the cleaned part, so the island (3.5 mm from the body) does
    // not count as smoothing; what is left is the box corners the filter rounds.
    assert!(out.cost.max_deviation_mm < 2.0, "{}", out.cost.max_deviation_mm);
}

#[test]
fn deviation_is_measured_both_ways() {
    let g = synth::sphere(N, 1.0, R);
    let out = smooth(Input::Grid(&g), &params(Method::Taubin(TaubinParams::default()))).unwrap();
    let worst = out.raw.positions.iter().map(|&p| distance_to(&out.smoothed, p)).fold(0.0, f64::max);
    assert!(out.cost.max_deviation_mm >= worst - 1e-12);
    assert!(out.cost.max_deviation_mm > 0.0 && out.cost.max_deviation_mm < 1.0);
    assert!(out.cost.mean_deviation_mm <= out.cost.max_deviation_mm);
    assert!(out.after.quality.mean > 0.5);
    assert!((out.after.mass_g - out.after.volume_mm3 * 2.7e-3).abs() < 1e-9);
}

#[test]
fn mesh_input_and_errors() {
    let g = synth::sphere(24, 1.0, 7.0);
    let raw = raw_surface(&g, 0.5).unwrap();
    let out = smooth(Input::Mesh(&raw), &params(Method::Taubin(TaubinParams::default()))).unwrap();
    assert!(out.after.topology.watertight);
    assert!(smooth(Input::Mesh(&raw), &params(Method::Surface(SurfaceParams::default()))).is_err());
    let empty = DensityGrid::new([4, 4, 4], 1.0, [0.0; 3]);
    assert!(smooth(Input::Grid(&empty), &SmoothParams::default()).is_err());
    let mut bad = g.clone();
    bad.values.pop();
    assert!(smooth(Input::Grid(&bad), &SmoothParams::default()).is_err());
    let p = params(Method::Taubin(TaubinParams { lambda: 1.5, ..TaubinParams::default() }));
    assert!(smooth(Input::Grid(&g), &p).is_err());
}

#[test]
fn summary_feeds_the_learn_judges() {
    let g = synth::lumpy_bracket(5);
    let out = smooth(Input::Grid(&g), &params(Method::Surface(SurfaceParams { min_thickness_mm: Some(2.0), ..SurfaceParams::default() }))).unwrap();
    let brief = Brief { min: [0.0; 3], max: [60.0, 24.0, 30.0], voxel_mm: 1.0, min_wall_mm: Some(1.5), mass_target_g: Some(out.after.mass_g), ..Brief::default() };
    let base = ResultSummary { max_stress_mpa: 50.0, max_displacement_mm: 0.1, feasible: true, converged: true, ..ResultSummary::default() };
    let (summary, notes, verdict) = judges::judge(&out, &brief, &base);
    assert!((summary.mass_g - out.after.volume_mm3 * brief.material.density_g_mm3).abs() < 1e-9);
    assert!((summary.volume_fraction - out.after.volume_mm3 / brief.space_mm3()).abs() < 1e-12);
    assert_eq!(summary.min_wall_mm, out.after.min_thickness_mm);
    assert_eq!(summary.bodies, 1);
    assert_eq!(summary.max_stress_mpa, 50.0, "the optimiser's figures are kept");
    let names: Vec<&str> = notes.iter().map(|n| n.judge.as_str()).collect();
    assert!(names.contains(&"smoothing_fidelity") && names.contains(&"watertight"), "{names:?}");
    let wt = notes.iter().find(|n| n.judge == "watertight").unwrap();
    assert!(wt.passed && wt.applicable);
    let wall = notes.iter().find(|n| n.judge == "min_wall").unwrap();
    assert!(wall.applicable && wall.passed, "{wall:?}");
    assert!(verdict.score > 0.0);
    // A smoothing that moved the surface far fails the fidelity judge, and the part with it.
    let mut far = out.clone();
    far.cost.max_deviation_mm = 5.0;
    let (_, notes, verdict) = judges::judge(&far, &brief, &base);
    assert!(!notes.iter().find(|n| n.judge == "smoothing_fidelity").unwrap().passed);
    assert!(!verdict.passed && verdict.failed.contains(&"smoothing_fidelity".to_string()));
}

#[test]
fn command_runs_from_json_and_writes_files() {
    let dir = std::env::temp_dir().join(format!("viaform-smooth-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let g = synth::sphere(20, 1.0, 6.0);
    for (file, method) in [("s.stl", serde_json::json!({ "kind": "surface" })), ("t.3mf", serde_json::json!({ "kind": "taubin", "passes": 5 }))] {
        let path = dir.join(file);
        let params = serde_json::json!({
            "grid": g, "method": method, "frozen": [{ "min": [0, 0, 0], "max": [20, 20, 5] }],
            "output": { "path": path }, "return_mesh": true
        });
        let v = command::dispatch(command::ID, &params).unwrap();
        assert_eq!(v["schema"], command::REPORT_SCHEMA);
        assert_eq!(v["after"]["topology"]["watertight"], true);
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(v["written"]["bytes"].as_u64().unwrap() as usize, bytes.len());
        if file.ends_with(".stl") {
            let tris = u32::from_le_bytes([bytes[80], bytes[81], bytes[82], bytes[83]]) as usize;
            assert_eq!(bytes.len(), 84 + 50 * tris);
            assert_eq!(v["mesh"]["triangles"].as_array().unwrap().len(), tris);
        } else {
            assert!(bytes.starts_with(b"PK\x03\x04"));
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    assert!(command::dispatch(command::ID, &serde_json::json!({ "method": { "kind": "taubin" } })).is_err());
    assert!(command::dispatch(command::ID, &serde_json::json!({ "grid": g, "bogus": 1 })).is_err());
    let s = command::dispatch("generate.smooth.schema", &serde_json::Value::Null).unwrap();
    assert_eq!(s["id"], "generate.smooth");
    assert!(s["params"]["properties"]["method"]["oneOf"].as_array().unwrap().len() == 2);
    assert!(s["result"]["properties"]["cost"].is_object());
    // Every parameter the schema names deserialises into the request.
    let req: Request = serde_json::from_value(serde_json::json!({ "grid": g, "level": 0.4, "density_g_mm3": 1.2e-3,
        "method": { "kind": "surface", "sigma_voxels": 1.5, "min_thickness_mm": 2.0, "island_share": 0.02, "min_island_voxels": 4, "max_hole_mm3": 3.0, "post_passes": 1, "preserve_volume": false } })).unwrap();
    assert!(matches!(req.method, Method::Surface(SurfaceParams { post_passes: 1, .. })));
}
