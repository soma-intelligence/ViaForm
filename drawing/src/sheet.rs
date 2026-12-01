//! A sheet on paper: its size, the ISO 5457 drawing border with reference fields and centring
//! marks, and ViaForm's title block (the ISO 7200 field set) with the scale, the sheet count and
//! the projection symbol (ISO 5456-2).

use solidcore_record::Vec2;
use solidcraft_engine::geom::cell::{Content, Part};
use solidcraft_engine::geom::drawing_sheet::{DrawingBorderProfile, Orientation as GOrientation, PaperSize, Sheet as GSheet, SheetLayout};
use solidcraft_engine::geom::title_block::{Cell, CellKind, Label, TextCell, TitleBlock};

use crate::error::{DrawError, Result};
use crate::font::text_width;
use crate::model::{Drawing, Orientation, Projection, Sheet, SheetSize, Units};
use crate::scene::{Anchor, CAP_OF_EM, Layer, Owner, Scene, Seg, circle, rect};

fn paper(size: SheetSize) -> PaperSize {
    match size {
        SheetSize::A4 => PaperSize::A4,
        SheetSize::A3 => PaperSize::A3,
        SheetSize::A2 => PaperSize::A2,
        SheetSize::A1 => PaperSize::A1,
        SheetSize::A0 => PaperSize::A0,
        SheetSize::AnsiA => PaperSize::AnsiA,
        SheetSize::AnsiB => PaperSize::AnsiB,
        SheetSize::AnsiC => PaperSize::AnsiC,
        SheetSize::AnsiD => PaperSize::AnsiD,
        SheetSize::AnsiE => PaperSize::AnsiE,
    }
}

fn gsheet(s: &Sheet) -> GSheet {
    GSheet::standard(
        paper(s.size),
        match s.orientation {
            Orientation::Landscape => GOrientation::Landscape,
            Orientation::Portrait => GOrientation::Portrait,
        },
    )
}

/// The sheet's width and height as it lies.
pub fn size_mm(s: &Sheet) -> Result<[f64; 2]> {
    let v = gsheet(s).size_mm().map_err(|e| DrawError::params(e.to_string()))?;
    Ok([v.x, v.y])
}

/// The border and fields of the sheet.
pub fn layout(s: &Sheet) -> Result<SheetLayout> {
    DrawingBorderProfile::iso().layout(&gsheet(s)).map_err(|e| DrawError::params(e.to_string()))
}

/// The drawing area left for views: inside the border, above the title block.
pub fn drawing_area(s: &Sheet) -> Result<[f64; 4]> {
    let l = layout(s)?;
    let b = l.drawing_border;
    Ok([b.min.x, b.min.y + BLOCK_H, b.max.x, b.max.y])
}

/// The title block's box: the bottom-right corner inside the border.
pub fn title_block_box(s: &Sheet) -> Result<[f64; 4]> {
    let b = layout(s)?.drawing_border;
    Ok([b.max.x - BLOCK_W, b.min.y, b.max.x, b.min.y + BLOCK_H])
}

const BLOCK_W: f64 = 180.0;
const BLOCK_H: f64 = 32.0;
const LABEL_CAP: f64 = 1.4;
const VALUE_CAP: f64 = 2.0;
const TITLE_CAP: f64 = 4.0;

/// The title block cells: (name, rect from the block's lower-right corner, label, value cap).
const CELLS: [(&str, [f64; 4], &str, f64); 14] = [
    ("drawn_by", [-180.0, 24.0, -135.0, 32.0], "Drawn by", VALUE_CAP),
    ("date", [-135.0, 24.0, -100.0, 32.0], "Date", VALUE_CAP),
    ("checked_by", [-100.0, 24.0, -60.0, 32.0], "Checked by", VALUE_CAP),
    ("size", [-60.0, 24.0, -40.0, 32.0], "Size", VALUE_CAP),
    ("units", [-40.0, 24.0, -20.0, 32.0], "Units", VALUE_CAP),
    ("material", [-60.0, 16.0, -20.0, 24.0], "Material", VALUE_CAP),
    ("title", [-180.0, 8.0, -60.0, 24.0], "Title", TITLE_CAP),
    ("mass", [-60.0, 8.0, -40.0, 16.0], "Mass", VALUE_CAP),
    ("scale", [-40.0, 8.0, -20.0, 16.0], "Scale", VALUE_CAP),
    ("company", [-180.0, 0.0, -110.0, 8.0], "Owner", VALUE_CAP),
    ("number", [-110.0, 0.0, -40.0, 8.0], "Drawing number", VALUE_CAP),
    ("revision", [-40.0, 0.0, -20.0, 8.0], "Rev", VALUE_CAP),
    ("sheet", [-20.0, 0.0, 0.0, 8.0], "Sheet", VALUE_CAP),
    ("projection", [-20.0, 8.0, 0.0, 32.0], "", 0.0),
];

fn title_block() -> TitleBlock {
    let cells = CELLS
        .iter()
        .map(|(name, r, label, cap)| Cell {
            name: name.to_string(),
            rect_mm: *r,
            label: (!label.is_empty()).then(|| Label { text: label.to_string(), cap_mm: LABEL_CAP }),
            kind: if *name == "projection" {
                CellKind::ProjectionSymbol
            } else {
                CellKind::Text(TextCell { content: Content(vec![Part::Text(String::new())]), cap_mm: *cap, align: Default::default(), fit: Default::default() })
            },
        })
        .collect();
    TitleBlock { size_mm: Vec2::new(BLOCK_W, BLOCK_H), outline_line_mm: 0.7, cell_line_mm: 0.35, cells }
}

/// The value of title cell `name` on `sheet`.
fn value(d: &Drawing, sheet: &Sheet, name: &str) -> String {
    match name {
        "scale" => sheet.scale.clone(),
        "size" => sheet.size.name().to_string(),
        "units" => match d.units {
            Units::Mm => "mm".into(),
            Units::In => "in".into(),
        },
        "sheet" => {
            let n = d.sheets.iter().position(|s| s.id == sheet.id).map_or(1, |i| i + 1);
            format!("{n}/{}", d.sheets.len())
        }
        "title" => sheet.title.get("title").cloned().unwrap_or_else(|| d.name.clone()),
        _ => sheet.title.get(name).cloned().unwrap_or_default(),
    }
}

/// The paper scene of a sheet: border, fields, centring marks and title block.
pub fn sheet_scene(d: &Drawing, sheet: &Sheet) -> Result<Scene> {
    let l = layout(sheet)?;
    let mut sc = Scene { size_mm: size_mm(sheet)?, ..Scene::default() };
    let o = || Owner::Sheet;
    let b = l.drawing_border;
    let border = [b.min.x, b.min.y, b.max.x, b.max.y];
    sc.path(Layer::Border, rect(border), true, o());
    // The grid reference border, its field ticks and labels.
    let g = l.grid_border;
    let gb = [g.min.x, g.min.y, g.max.x, g.max.y];
    sc.path(Layer::Dim, rect(gb), true, o());
    let label_h = 3.0;
    for f in &l.columns {
        let mid = (f.from_mm + f.to_mm) / 2.0;
        for (y_out, y_in) in [(gb[1], border[1]), (gb[3], border[3])] {
            sc.path(Layer::Dim, vec![Seg::Line([f.to_mm, y_out], [f.to_mm, y_in])], false, o());
            sc.text(Layer::Text, [mid, (y_out + y_in) / 2.0], label_h, Anchor::MiddleCentre, f.label.clone(), o());
        }
    }
    for f in &l.rows {
        let mid = (f.from_mm + f.to_mm) / 2.0;
        for (x_out, x_in) in [(gb[0], border[0]), (gb[2], border[2])] {
            sc.path(Layer::Dim, vec![Seg::Line([x_out, f.from_mm], [x_in, f.from_mm])], false, o());
            sc.text(Layer::Text, [(x_out + x_in) / 2.0, mid], label_h, Anchor::MiddleCentre, f.label.clone(), o());
        }
    }
    for [a, z] in &l.centring_marks {
        sc.path(Layer::Border, vec![Seg::Line([a.x, a.y], [z.x, z.y])], false, o());
    }
    // The title block.
    let tb = title_block().layout(&l).map_err(|e| DrawError::params(e.to_string()))?;
    let ob = [tb.outline.min.x, tb.outline.min.y, tb.outline.max.x, tb.outline.max.y];
    sc.path(Layer::Border, rect(ob), true, o());
    for (cell, (name, _, label, cap)) in tb.cells.iter().zip(CELLS.iter()) {
        let r = [cell.rect.min.x, cell.rect.min.y, cell.rect.max.x, cell.rect.max.y];
        sc.path(Layer::Title, rect(r), true, o());
        if let Some(at) = cell.label_at {
            sc.text(Layer::Text, [at.x, at.y], LABEL_CAP / CAP_OF_EM, Anchor::BottomLeft, *label, o());
        }
        let vb = cell.value_box;
        if *name == "projection" {
            projection_symbol(&mut sc, d.projection, [vb.min.x, vb.min.y, vb.max.x, vb.max.y]);
            continue;
        }
        let text = value(d, sheet, name);
        if text.is_empty() {
            continue;
        }
        let room = vb.max.x - vb.min.x;
        let mut h = cap / CAP_OF_EM;
        let w = text_width(&text, h);
        if w > room {
            h *= room / w;
        }
        sc.text(Layer::Text, [vb.min.x, vb.min.y + 0.3 * VALUE_CAP.min(*cap)], h, Anchor::BottomLeft, text, o());
    }
    Ok(sc)
}

/// The projection symbol in `bx`: a truncated cone seen from the side and from its end. First
/// angle puts the end view right of the cone, third angle left of it.
pub fn projection_symbol(sc: &mut Scene, p: Projection, bx: [f64; 4]) {
    let h = ((bx[2] - bx[0]) / 5.0).min((bx[3] - bx[1]) / 2.4).max(0.5);
    let cy = (bx[1] + bx[3]) / 2.0;
    let cx = (bx[0] + bx[2]) / 2.0;
    // Cone: length 2h, large end 2h high, small end h high; the end view: circles of 2h and h.
    let (cone_x, circle_x) = match p {
        Projection::First => (cx - 1.25 * h, cx + 1.5 * h),
        Projection::Third => (cx + 1.25 * h, cx - 1.5 * h),
    };
    let (x0, x1) = (cone_x - h, cone_x + h);
    // The small end faces the end view in third angle, away from it in first.
    let (small_x, large_x) = match p {
        Projection::First => (x0, x1),
        Projection::Third => (x0, x1),
    };
    let cone = vec![
        Seg::Line([small_x, cy - h / 2.0], [large_x, cy - h]),
        Seg::Line([large_x, cy - h], [large_x, cy + h]),
        Seg::Line([large_x, cy + h], [small_x, cy + h / 2.0]),
        Seg::Line([small_x, cy + h / 2.0], [small_x, cy - h / 2.0]),
    ];
    sc.path(Layer::Title, cone, true, Owner::Sheet);
    sc.path(Layer::Title, vec![circle([circle_x, cy], h), circle([circle_x, cy], h / 2.0)], false, Owner::Sheet);
}
