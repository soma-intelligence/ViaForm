//! A sheet's scene as DXF through SolidCraft's writer, one layer per line type: VISIBLE,
//! TANGENT, HIDDEN, CENTER (dashed: the writer has no centre linetype), HATCH, DIM, TEXT, BORDER,
//! TITLE, SECTION, THREAD and ORPHAN (red).

use solidcore_record::Vec2;
use solidcraft_engine::io::{DxfEntity, DxfLayer, DxfLinetype, DxfShape, write_dxf_drawing};

use crate::error::{DrawError, Result};
use crate::font::text_width;
use crate::scene::{CAP_OF_EM, Item, Layer, Scene, Seg};

fn v(p: [f64; 2]) -> Vec2 {
    Vec2::new(p[0], p[1])
}

/// The DXF layers, by line type.
pub fn layers() -> Vec<DxfLayer> {
    Layer::ALL
        .iter()
        .map(|l| {
            let color = if *l == Layer::Orphan { 1 } else { 7 };
            let linetype = match l {
                Layer::Hidden => DxfLinetype::Hidden,
                Layer::Center => DxfLinetype::Dashed,
                _ => DxfLinetype::Continuous,
            };
            DxfLayer { name: l.name().to_string(), color, linetype }
        })
        .collect()
}

fn seg_shape(s: &Seg) -> DxfShape {
    match *s {
        Seg::Line(a, b) => DxfShape::Line(v(a), v(b)),
        Seg::Arc { c, r, a0, a1 } => {
            if (a1 - a0 - 360.0).abs() < 1e-9 {
                DxfShape::Circle { c: v(c), r }
            } else {
                DxfShape::Arc { c: v(c), r, a0, a1 }
            }
        }
        Seg::Cubic(a, b, c, d) => DxfShape::Spline { degree: 3, knots: vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0], ctrl: vec![v(a), v(b), v(c), v(d)], weights: None },
    }
}

/// The DXF text of a sheet's scene.
pub fn write_dxf(scene: &Scene) -> Result<String> {
    let mut ents = Vec::new();
    for item in &scene.items {
        let layer = item.layer().name().to_string();
        match item {
            Item::Path { segs, .. } => {
                for s in segs {
                    ents.push(DxfEntity { layer: layer.clone(), shape: seg_shape(s) });
                }
            }
            Item::Fill { rings, .. } => {
                for ring in rings.iter().filter(|r| r.len() >= 2) {
                    let mut points: Vec<Vec2> = ring.iter().map(|p| v(*p)).collect();
                    points.push(points[0]);
                    ents.push(DxfEntity { layer: layer.clone(), shape: DxfShape::Polyline { points } });
                }
            }
            Item::Text { at, height, angle_deg, anchor, text, .. } => {
                // DXF text sits centred on its baseline.
                let (fx, fy) = anchor.fractions();
                let w = text_width(text, *height);
                let (dx, dy) = ((0.5 - fx) * w, -fy * height * CAP_OF_EM);
                let (sn, cs) = angle_deg.to_radians().sin_cos();
                let o = [at[0] + dx * cs - dy * sn, at[1] + dx * sn + dy * cs];
                ents.push(DxfEntity { layer, shape: DxfShape::Text { at: v(o), height: height * CAP_OF_EM, angle_deg: *angle_deg, text: text.clone() } });
            }
        }
    }
    write_dxf_drawing(&layers(), &ents).map_err(|e| DrawError::format(format!("DXF: {e}")))
}
