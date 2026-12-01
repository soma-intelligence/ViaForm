//! Demo: an aluminium plate (facing, pocket with an island, drilling, chamfer, contour with
//! tabs) and a 3-axis bump (roughing by levels, raster finishing). Writes G-code for GRBL and
//! a Fanuc-like control, the simulated stock as PNG, the toolpaths as SVG and a JSON report.
//!
//! Usage: `viaform-cam-demo [output directory]` (default `cam-demo-out`).

use std::path::PathBuf;
use viaform_cam::geom::{circle_loop, rounded_rect_loop, Profile, P2, P3};
use viaform_cam::image::{heightmap_png, toolpath_svg};
use viaform_cam::mesh::Mesh;
use viaform_cam::ops2d::*;
use viaform_cam::ops3d::{finish_raster, rough_levels, Finish3dParams, Rough3dParams};
use viaform_cam::path::Program;
use viaform_cam::post::{fanuc, grbl, PostOptions, PostProcessor};
use viaform_cam::sim::{simulate, SimOptions, Stock};
use viaform_cam::tool::{feeds, material, Tool};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = PathBuf::from(
        std::env::args()
            .nth(1)
            .unwrap_or_else(|| "cam-demo-out".into()),
    );
    std::fs::create_dir_all(&dir)?;
    let al = material("aluminium_6061").ok_or("material")?;
    let max_rpm = 18_000.0;
    let safe = 15.0;

    // Plate: stock 100 x 70 x 10, part outline a rounded rectangle 90 x 60.
    let stock = Stock::new(P3::new(0.0, 0.0, 0.0), P3::new(100.0, 70.0, 10.0));
    let f10 = Tool::flat(3, 10.0, 3);
    let f6 = Tool::flat(2, 6.0, 3);
    let dr = Tool::drill(8, 5.0);
    let ch = Tool::chamfer(11, 6.0, 90.0);
    let s10 = feeds(&f10, &al, max_rpm)?;
    let s6 = feeds(&f6, &al, max_rpm)?;
    let sd = feeds(&dr, &al, max_rpm)?;
    let sc = feeds(&ch, &al, max_rpm)?;
    let top = 9.5;
    let facing = face(&FaceParams {
        min: P2::new(0.0, 0.0),
        max: P2::new(100.0, 70.0),
        cut: Cut::new(
            f10.clone(),
            s10.rpm,
            s10.feed,
            s10.plunge,
            10.0,
            top,
            1.0,
            safe,
        ),
        stepover: 7.0,
    })?;
    let pocket_profile = Profile::new(rounded_rect_loop(25.0, 20.0, 75.0, 50.0, 4.0, 8))
        .with_hole(circle_loop(P2::new(50.0, 35.0), 6.0, 96));
    let pk = pocket(&PocketParams {
        profile: pocket_profile.clone(),
        cut: Cut::new(
            f6.clone(),
            s6.rpm,
            s6.feed,
            s6.plunge,
            top,
            top - 5.0,
            s6.stepdown.max(1.5),
            safe,
        ),
        stepover: 2.4,
        strategy: PocketStrategy::Offset,
        entry: Entry::Helix {
            radius: 1.5,
            angle: 3.0,
        },
        stock_to_leave: 0.0,
        climb: true,
    })?;
    let holes = vec![
        P2::new(12.0, 12.0),
        P2::new(88.0, 12.0),
        P2::new(88.0, 58.0),
        P2::new(12.0, 58.0),
    ];
    let dl = drill(&DrillParams {
        points: holes.clone(),
        tool: dr.clone(),
        rpm: sd.rpm,
        feed: sd.feed,
        top,
        bottom: -0.5 - dr.tip_length(),
        peck: Some(3.0),
        safe_z: safe,
        clearance: 1.0,
        coolant: true,
    })?;
    let outline = Profile::new(rounded_rect_loop(5.0, 5.0, 95.0, 65.0, 6.0, 8));
    let cf = chamfer(&ChamferParams {
        profile: pocket_profile.clone(),
        tool: ch.clone(),
        rpm: sc.rpm,
        feed: sc.feed,
        plunge: sc.plunge,
        top,
        width: 0.8,
        side: Side::Inside,
        safe_z: safe,
        clearance: 1.0,
        extra_depth: 0.2,
        climb: true,
        tolerance: 0.01,
        coolant: false,
    })?;
    let ct = contour(&ContourParams {
        profile: outline.clone(),
        cut: Cut::new(f6.clone(), s6.rpm, s6.feed, s6.plunge, top, -0.3, 2.5, safe),
        side: Side::Outside,
        compensation: Compensation::Computer,
        climb: true,
        tabs: Some(Tabs {
            count: 4,
            width: 5.0,
            height: 1.5,
        }),
        entry: Entry::Ramp { angle: 4.0 },
        stock_to_leave: 0.0,
    })?;
    let mut plate = Program::new("ViaForm plate demo", safe);
    plate.toolpaths = vec![facing, pk, dl, cf, ct];
    let (hm, rep) = simulate(&plate, &stock, &SimOptions { cell: 0.25 })?;
    let opts = PostOptions::default();
    std::fs::write(dir.join("plate_grbl.nc"), grbl().post(&plate, &opts)?)?;
    std::fs::write(dir.join("plate_fanuc.nc"), fanuc().post(&plate, &opts)?)?;
    std::fs::write(dir.join("plate_sim.png"), heightmap_png(&hm))?;
    let mut outlines = outline.loops();
    outlines.extend(pocket_profile.loops());
    std::fs::write(
        dir.join("plate_paths.svg"),
        toolpath_svg(&plate, &outlines, 1000.0),
    )?;

    // 3-axis bump on a 60 x 60 x 16 block.
    let bump = |x: f64, y: f64| 14.0 * (-((x - 30.0).powi(2) + (y - 30.0).powi(2)) / 250.0).exp();
    let mesh = Mesh::height_field(bump, P2::new(0.0, 0.0), P2::new(60.0, 60.0), 60, 60);
    let block = Stock::new(P3::new(0.0, 0.0, 0.0), P3::new(60.0, 60.0, 16.0));
    let b6 = Tool::ball(5, 6.0, 2);
    let sb = feeds(&b6, &al, max_rpm)?;
    let rough = rough_levels(&Rough3dParams {
        mesh: mesh.clone(),
        stock: block,
        cut: Cut::new(f6.clone(), s6.rpm, s6.feed, s6.plunge, 16.0, 0.0, 3.0, 25.0),
        stepover: 3.5,
        stock_to_leave: 0.4,
        sample: 0.25,
        entry: Entry::Ramp { angle: 4.0 },
    })?;
    let finish = finish_raster(&Finish3dParams {
        mesh: mesh.clone(),
        tool: b6,
        rpm: sb.rpm,
        feed: sb.feed,
        plunge: sb.plunge,
        safe_z: 25.0,
        top: 16.0,
        stepover: 0.5,
        sample: 0.25,
        tolerance: 0.005,
        min: None,
        max: None,
        floor: None,
        clearance: 1.0,
        coolant: false,
    })?;
    let mut dome = Program::new("ViaForm bump demo", 25.0);
    dome.toolpaths = vec![rough, finish];
    let (hm3, rep3) = simulate(&dome, &block, &SimOptions { cell: 0.25 })?;
    std::fs::write(dir.join("bump_grbl.nc"), grbl().post(&dome, &opts)?)?;
    std::fs::write(dir.join("bump_sim.png"), heightmap_png(&hm3))?;
    std::fs::write(dir.join("bump_paths.svg"), toolpath_svg(&dome, &[], 1000.0))?;

    let report = serde_json::json!({ "plate": rep, "bump": rep3 });
    std::fs::write(
        dir.join("report.json"),
        serde_json::to_string_pretty(&report)?,
    )?;
    for (name, r) in [("plate", &rep), ("bump", &rep3)] {
        println!(
            "{name}: {:.1} min, {:.0} mm3 removed, {} collisions{}",
            r.time.total_seconds / 60.0,
            r.removed_volume,
            r.collisions.len(),
            if r.notes.is_empty() {
                String::new()
            } else {
                format!(", notes: {}", r.notes.join("; "))
            }
        );
    }
    println!("written to {}", dir.display());
    Ok(())
}
