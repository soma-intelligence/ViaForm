//! Renders HandKit line art views and a forearm section, with timings.
//! cargo run --release -p viaform-report --example raster_handkit -- <assembly.json> <out dir>

use std::path::Path;
use std::time::Instant;
use viaform_report::camera::Camera;
use viaform_report::math::{v3, M4, V3};
use viaform_report::{model, raster, section, views};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let input = args.get(1).map(String::as_str).unwrap_or("docs/handkit/cad/assembly.json");
    let out = Path::new(args.get(2).map(String::as_str).unwrap_or("."));
    let t = Instant::now();
    let p = model::load(Path::new(input), &Default::default()).expect("load");
    println!("load {:.2}s, {} parts, {} tris", t.elapsed().as_secs_f64(), p.parts.len(), p.triangle_count());
    let mats = p.part_matrices(&p.pose("home"), &M4::IDENTITY);
    let styles = raster::default_styles(&p, &[]);
    let (w, h) = (3000u32, 2000u32);
    for (name, dir, up) in [("dorsal", V3::Y, V3::Z), ("radial", V3::X, V3::Z)] {
        let t = Instant::now();
        let cam = raster::fit_ortho(&p, &mats, &[], dir, up, w as f64 / h as f64, 0.04);
        let r = raster::render(&p, &mats, &styles, &cam, w, h, &raster::RenderOpts { background: Some([255, 255, 255, 255]), ..Default::default() });
        println!("{name} {w}x{h} {:.2}s", t.elapsed().as_secs_f64());
        r.image.write_png(&out.join(format!("raster_{name}.png"))).unwrap();
    }
    // Ghosted forearm shell: every part whose box reaches below z = -40 drawn translucent.
    let t = Instant::now();
    let cam = raster::fit_ortho(&p, &mats, &[], V3::Y, V3::Z, 1.5, 0.04);
    let st: Vec<raster::Style> = p
        .parts
        .iter()
        .enumerate()
        .map(|(i, part)| {
            let b = p.meshes[part.mesh].aabb().transformed(&mats[i]);
            if b.size().len() > 150.0 { raster::Style::ghost(0.25) } else { raster::Style::default().tinted([0.95, 0.75, 0.55]) }
        })
        .collect();
    let mut r = raster::render(&p, &mats, &st, &cam, 1500, 1000, &raster::RenderOpts { background: Some([255, 255, 255, 255]), ..Default::default() });
    let pts: Vec<V3> = (0..50).map(|k| v3(0.0, 30.0, -300.0 + k as f64 * 8.0)).collect();
    raster::draw_polyline3d(&mut r.image, &cam, &pts, 4.0, [200, 30, 30, 255], None);
    println!("ghost 1500x1000 {:.2}s", t.elapsed().as_secs_f64());
    r.image.write_png(&out.join("raster_ghost.png")).unwrap();
    // Sections at z = -100 (the cover split plane) and z = -140 (servos, fans).
    for z in [-100.0, -140.0] {
    let t = Instant::now();
    let s = section::slice(&p, &mats, &[], v3(0.0, 0.0, z), V3::Z);
    println!(
        "section z={z} {:.3}s: {} parts, {} loops, {:.1} mm2, open {}",
        t.elapsed().as_secs_f64(),
        s.parts.len(),
        s.parts.iter().map(|q| q.loops.len()).sum::<usize>(),
        s.total_area(),
        s.open_chains
    );
    for q in &s.parts {
        println!("  {:40} loops {:3} area {:9.1}", p.parts[q.part].name, q.loops.len(), q.area_mm2);
    }
    let img = draw_section(&s, 1200);
    img.write_png(&out.join(format!("raster_section_{}.png", -z as i64))).unwrap();
    }
    let t = Instant::now();
    let ax = section::longest_axis(&p, &mats, &[]);
    let st = section::auto_stations(&p, &mats, &[], ax, 3);
    println!("longest axis {:?}, stations {:?} in {:.2}s", ax, st, t.elapsed().as_secs_f64());
    let t = Instant::now();
    let vs = views::principal_views(&p, &mats, &[], &[], 1500, 1000);
    println!("principal views x4 1500x1000 {:.2}s, scale {:.3} px/mm", t.elapsed().as_secs_f64(), vs[0].px_per_mm);
    for v in &vs {
        println!("  {} extents {:.1} x {:.1}, {} dims, {} anchors", v.name, v.extents_mm.0, v.extents_mm.1, v.dims.len(), v.anchors.len());
        for d in &v.dims {
            println!("    {:?} {:?} {} ", d.kind, d.side, d.label);
        }
        let mut img = v.image.flatten([255, 255, 255]);
        for d in &v.dims {
            for q in [d.a, d.b] {
                for dy in -3i64..=3 {
                    for dx in -3i64..=3 {
                        img.blend((q.0 as i64 + dx).max(0) as u32, (q.1 as i64 + dy).max(0) as u32, [0, 90, 220, 255]);
                    }
                }
            }
        }
        img.write_png(&out.join(format!("raster_view_{}.png", v.name))).unwrap();
    }
    let _ = Camera::view_dir("front");
}

/// Quick even-odd fill of the section loops for a visual check.
fn draw_section(s: &section::Section, size: u32) -> viaform_report::image::Image {
    let (lo, hi) = section::bounds(s);
    let sc = (size as f64 * 0.9) / (hi.0 - lo.0).max(hi.1 - lo.1).max(1e-6);
    let mut img = viaform_report::image::Image::new(size, size, [255, 255, 255, 255]);
    let cx = (lo.0 + hi.0) * 0.5;
    let cy = (lo.1 + hi.1) * 0.5;
    for (k, part) in s.parts.iter().enumerate() {
        let col = [(60 + (k * 53) % 160) as u8, (80 + (k * 97) % 140) as u8, (120 + (k * 31) % 120) as u8, 255];
        for y in 0..size {
            let wy = cy - (y as f64 + 0.5 - size as f64 / 2.0) / sc;
            let mut xs: Vec<f64> = Vec::new();
            for l in &part.loops {
                for i in 0..l.len() {
                    let (a, b) = (l[i], l[(i + 1) % l.len()]);
                    if (a.1 > wy) != (b.1 > wy) {
                        xs.push(a.0 + (wy - a.1) / (b.1 - a.1) * (b.0 - a.0));
                    }
                }
            }
            xs.sort_by(|a, b| a.total_cmp(b));
            for pr in xs.chunks(2) {
                if pr.len() == 2 {
                    let x0 = ((pr[0] - cx) * sc + size as f64 / 2.0).max(0.0) as u32;
                    let x1 = ((pr[1] - cx) * sc + size as f64 / 2.0).min(size as f64 - 1.0) as u32;
                    for x in x0..=x1 {
                        img.put(x, y, col);
                    }
                }
            }
        }
    }
    img
}
