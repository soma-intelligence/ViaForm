//! The parts list (ISO 7573) from the project BOM, and balloons pointing at the bodies it lists.
//! A balloon names its edge by persistent reference: a body removed from the design leaves its
//! balloon and its row red, never removed.

use serde_json::{Value, json};
use solidcraft_engine::Session;

use crate::dims::{TEXT_H, path};
use crate::engine::Draw;
use crate::engine::params::{de, de_opt, get, point, str_req};
use crate::error::{DrawError, Result};
use crate::model::{Balloon, BomRow, Column, Ref, Sheet, Table};
use crate::refs::{Resolved, resolve};
use crate::scene::{Anchor, Item, Layer, Owner, Scene, Seg, circle};
use crate::source::BodySet;

/// Row height of the parts list (mm).
pub const ROW_H: f64 = 7.0;
/// Balloon circle diameter and number height (mm).
pub const BALLOON_D: f64 = 10.0;
pub const BALLOON_TEXT: f64 = 5.0;
/// The dot that ends a balloon leader on the part (mm).
const DOT_D: f64 = 1.0;

fn width(c: Column) -> f64 {
    match c {
        Column::Item => 12.0,
        Column::Part => 40.0,
        Column::Description => 50.0,
        Column::Material => 30.0,
        Column::Qty => 12.0,
    }
}

fn header(c: Column) -> &'static str {
    match c {
        Column::Item => "ITEM",
        Column::Part => "PART",
        Column::Description => "DESCRIPTION",
        Column::Material => "MATERIAL",
        Column::Qty => "QTY",
    }
}

fn cell(r: &BomRow, c: Column) -> String {
    match c {
        Column::Item => r.item.to_string(),
        Column::Part => r.part.clone(),
        Column::Description => r.description.clone(),
        Column::Material => r.material.clone(),
        Column::Qty => crate::dims::format_value(r.qty, 3),
    }
}

pub fn default_columns() -> Vec<Column> {
    vec![Column::Item, Column::Part, Column::Description, Column::Material, Column::Qty]
}

fn check_rows(rows: &[BomRow]) -> Result<()> {
    for r in rows {
        if !(r.qty.is_finite() && r.qty > 0.0) {
            return Err(DrawError::params(format!("row {} ({}): qty must be above 0, not {}", r.item, r.part, r.qty)));
        }
    }
    let mut items: Vec<u32> = rows.iter().map(|r| r.item).collect();
    items.sort_unstable();
    if items.windows(2).any(|w| w[0] == w[1]) {
        return Err(DrawError::params("two rows have the same item number"));
    }
    Ok(())
}

/// Whether a table placed at `at` sits on the title block (its header then goes at the bottom,
/// on the block, and the items count upwards).
fn on_title_block(s: &Sheet, at: [f64; 2]) -> bool {
    crate::sheet::title_block_box(s).is_ok_and(|b| at[0] >= b[0] - 1e-9 && at[0] <= b[2] + 1e-9 && at[1] >= b[1] - 1e-9 && at[1] <= b[3] + 2.0)
}

/// Whether row `r` names a body gone from the design.
fn row_gone(r: &BomRow, set: Option<&BodySet>) -> bool {
    set.is_some_and(|set| r.bodies.iter().any(|b| set.index(b).is_none()))
}

/// The table drawn: a frame, column rules, the header and one row per BOM line.
fn table_items(s: &Sheet, t: &Table, set: Option<&BodySet>, out: &mut Vec<Item>) {
    let owner = Owner::Table(t.id.clone());
    let w: f64 = t.columns.iter().map(|c| width(*c)).sum();
    let n = t.rows.len() + 1;
    let h = n as f64 * ROW_H;
    let up = on_title_block(s, t.at);
    // `y0`: the bottom of the table.
    let (x0, y0) = if up {
        let top = crate::sheet::title_block_box(s).map(|b| b[3]).unwrap_or(t.at[1]);
        (t.at[0], top)
    } else {
        (t.at[0], t.at[1] - h)
    };
    out.push(Item::Path { layer: Layer::Border, segs: crate::scene::rect([x0, y0, x0 + w, y0 + h]), closed: true, owner: owner.clone() });
    // Row `k` (0 = header) bottom edge.
    let row_y = |k: usize| if up { y0 + k as f64 * ROW_H } else { y0 + h - (k + 1) as f64 * ROW_H };
    for k in 1..n {
        let y = if up { row_y(k) } else { row_y(k - 1) };
        let layer = if k == 1 { Layer::Border } else { Layer::Title };
        out.push(path(layer, vec![Seg::Line([x0, y], [x0 + w, y])], &owner));
    }
    let mut x = x0;
    for (ci, c) in t.columns.iter().enumerate() {
        if ci > 0 {
            out.push(path(Layer::Title, vec![Seg::Line([x, y0], [x, y0 + h])], &owner));
        }
        let cw = width(*c);
        let text_at = |k: usize| [x + 1.5, row_y(k) + (ROW_H - TEXT_H * crate::scene::CAP_OF_EM) / 2.0];
        out.push(Item::Text { layer: Layer::Text, at: text_at(0), height: TEXT_H, angle_deg: 0.0, anchor: Anchor::BottomLeft, text: header(*c).into(), owner: owner.clone() });
        for (ri, r) in t.rows.iter().enumerate() {
            let layer = if row_gone(r, set) { Layer::Orphan } else { Layer::Text };
            out.push(Item::Text { layer, at: text_at(ri + 1), height: TEXT_H, angle_deg: 0.0, anchor: Anchor::BottomLeft, text: cell(r, *c), owner: owner.clone() });
        }
        x += cw;
    }
}

/// Where a balloon's leader ends on its edge (paper), or why it cannot be found.
fn anchor_of(d: &Draw, set: &BodySet, b: &Balloon) -> Result<[f64; 2]> {
    let f = d.frame(&b.view)?;
    match resolve(&b.r, set) {
        Resolved::Found { geom, .. } => {
            let p = match &geom {
                crate::refs::EdgeGeom::Circle { centre, radius, normal, .. } => {
                    // A point on the circle, not its centre: off the normal, along any direction.
                    let hint = if normal[0].abs() < 0.9 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
                    let k = hint[0] * normal[0] + hint[1] * normal[1] + hint[2] * normal[2];
                    let u = [hint[0] - k * normal[0], hint[1] - k * normal[1], hint[2] - k * normal[2]];
                    let l = (u[0] * u[0] + u[1] * u[1] + u[2] * u[2]).sqrt().max(1e-12);
                    [centre[0] + u[0] / l * radius, centre[1] + u[1] / l * radius, centre[2] + u[2] / l * radius]
                }
                g => g.point(Some(crate::model::RefPoint::Mid)),
            };
            Ok(f.paper(p))
        }
        Resolved::Orphan { why } => Err(DrawError::not_found(why)),
    }
}

/// A balloon drawn: circle with its number, leader from the circle to the dot on the part.
fn balloon_items(at: [f64; 2], to: Option<[f64; 2]>, item: u32, layer: Layer, owner: &Owner, out: &mut Vec<Item>) {
    let r = BALLOON_D / 2.0;
    out.push(Item::Path { layer, segs: vec![circle(at, r)], closed: true, owner: owner.clone() });
    out.push(Item::Text { layer, at, height: BALLOON_TEXT, angle_deg: 0.0, anchor: Anchor::MiddleCentre, text: item.to_string(), owner: owner.clone() });
    if let Some(p) = to {
        let d = [p[0] - at[0], p[1] - at[1]];
        let l = d[0].hypot(d[1]);
        if l > r {
            let s = [at[0] + d[0] / l * r, at[1] + d[1] / l * r];
            out.push(path(layer, vec![Seg::Line(s, p)], owner));
        }
        out.push(Item::Fill { layer, rings: vec![(0..12).map(|k| crate::scene::polar(p, DOT_D / 2.0, k as f64 * 30.0)).collect()], owner: owner.clone() });
    }
}

/// Draws the parts lists and balloons of `sheet`; orphan balloons go to `sc.orphans`.
pub fn draw(d: &Draw, sheet: &Sheet, sc: &mut Scene) {
    let set = d.prep.as_ref().map(|p| p.set.clone());
    for t in &sheet.tables {
        table_items(sheet, t, set.as_deref(), &mut sc.items);
    }
    for b in &sheet.balloons {
        let owner = Owner::Balloon(b.id.clone());
        let to = set.as_deref().ok_or_else(|| DrawError::not_found("the design has not been read yet")).and_then(|set| anchor_of(d, set, b));
        match to {
            Ok(p) => balloon_items(b.at, Some(p), b.item, Layer::Dim, &owner, &mut sc.items),
            Err(_) => {
                sc.orphans.push(b.id.clone());
                balloon_items(b.at, None, b.item, Layer::Orphan, &owner, &mut sc.items);
            }
        }
    }
}

/// Balloons whose edge is gone.
pub fn orphans(d: &Draw) -> Vec<Value> {
    let set = d.prep.as_ref().map(|p| p.set.clone());
    let mut out = Vec::new();
    for s in &d.doc.sheets {
        for b in &s.balloons {
            let why = match set.as_deref() {
                None => Some("the design has not been read yet: update the drawing".to_string()),
                Some(set) => match resolve(&b.r, set) {
                    Resolved::Orphan { why } => Some(why),
                    Resolved::Found { verified: false, .. } => Some("unverified name".into()),
                    Resolved::Found { .. } => None,
                },
            };
            if let Some(why) = why {
                out.push(json!({"owner": format!("balloon:{}", b.id), "kind": "balloon", "why": why, "last_value": b.item}));
            }
        }
    }
    out
}

fn table_mut<'a>(d: &'a mut Draw, id: &str) -> Result<&'a mut Table> {
    d.doc.sheets.iter_mut().flat_map(|s| s.tables.iter_mut()).find(|t| t.id == id).ok_or_else(|| DrawError::not_found(format!("no parts list {id}")))
}

/// The angle of `p` around `c`, clockwise from straight up, in [0, 2 pi).
fn clockwise_from_top(c: [f64; 2], p: [f64; 2]) -> f64 {
    let a = (p[0] - c[0]).atan2(p[1] - c[1]);
    if a < 0.0 { a + std::f64::consts::TAU } else { a }
}

/// The `table.*` and `balloon.*` commands.
pub(crate) fn call(d: &mut Draw, cad: Option<&mut Session>, op: &str, p: &Value) -> Result<Value> {
    match op {
        "table.bom" => {
            let sheet = str_req(p, "sheet")?;
            let si = d.doc.sheets.iter().position(|s| s.id == sheet).ok_or_else(|| DrawError::not_found(format!("no sheet {sheet}")))?;
            let rows: Vec<BomRow> = de(p, "rows")?;
            check_rows(&rows)?;
            let columns = de_opt::<Vec<Column>>(p, "columns")?.unwrap_or_else(default_columns);
            if columns.is_empty() {
                return Err(DrawError::params("table.bom: give at least one column"));
            }
            let id = d.doc.new_id("t");
            d.doc.sheets[si].tables.push(Table { id: id.clone(), at: point(p, "at")?, rows, columns });
            Ok(json!({"table": id}))
        }
        "table.edit" => {
            let id = str_req(p, "table")?.to_string();
            let rows = de_opt::<Vec<BomRow>>(p, "rows")?;
            if let Some(r) = &rows {
                check_rows(r)?;
            }
            let columns = de_opt::<Vec<Column>>(p, "columns")?;
            if columns.as_ref().is_some_and(Vec::is_empty) {
                return Err(DrawError::params("table.edit: give at least one column"));
            }
            let at = get(p, "at").map(|_| point(p, "at")).transpose()?;
            let t = table_mut(d, &id)?;
            if let Some(r) = rows {
                t.rows = r;
            }
            if let Some(c) = columns {
                t.columns = c;
            }
            if let Some(a) = at {
                t.at = a;
            }
            Ok(json!({"table": id}))
        }
        "table.delete" => {
            let id = str_req(p, "table")?.to_string();
            table_mut(d, &id)?;
            for s in &mut d.doc.sheets {
                s.tables.retain(|t| t.id != id);
            }
            Ok(json!({"deleted": id}))
        }
        "balloon.add" => {
            let view = str_req(p, "view")?.to_string();
            let (si, _) = d.doc.find_view(&view)?;
            let mut raw = get(p, "ref").cloned().ok_or_else(|| DrawError::params("`ref` is required: {body, edge}"))?;
            if raw.get("view").is_none() {
                raw["view"] = json!(view);
            }
            let r: Ref = serde_json::from_value(raw).map_err(|e| DrawError::params(format!("ref: {e}")))?;
            let cad = cad.ok_or_else(|| DrawError::params("`balloon.add` needs the open design"))?;
            d.ensure_prep(cad)?;
            d.refresh(cad, None, false)?;
            let set = d.prep.as_ref().map(|p| p.set.clone()).ok_or_else(|| DrawError::not_found("the design has not been read yet"))?;
            if let Resolved::Orphan { why } = resolve(&r, &set) {
                return Err(DrawError::not_found(why));
            }
            let item = match de_opt::<u32>(p, "item")? {
                Some(i) => i,
                None => d.doc.sheets[si]
                    .tables
                    .iter()
                    .flat_map(|t| t.rows.iter())
                    .find(|row| row.bodies.contains(&r.body))
                    .map(|row| row.item)
                    .ok_or_else(|| DrawError::params(format!("the body \"{}\" is in no row of a parts list on this sheet: add it to a row or give `item`", r.body)))?,
            };
            let id = d.doc.new_id("b");
            d.doc.sheets[si].balloons.push(Balloon { id: id.clone(), view, r, item, at: point(p, "at")? });
            Ok(json!({"balloon": id, "item": item}))
        }
        "balloon.delete" => {
            let id = str_req(p, "balloon")?.to_string();
            let mut found = false;
            for s in &mut d.doc.sheets {
                let n = s.balloons.len();
                s.balloons.retain(|b| b.id != id);
                found |= n != s.balloons.len();
            }
            if !found {
                return Err(DrawError::not_found(format!("no balloon {id}")));
            }
            Ok(json!({"deleted": id}))
        }
        "balloon.renumber" => {
            let id = str_req(p, "table")?.to_string();
            let si = d.doc.sheets.iter().position(|s| s.tables.iter().any(|t| t.id == id)).ok_or_else(|| DrawError::not_found(format!("no parts list {id}")))?;
            let sheet = &d.doc.sheets[si];
            let t = sheet.tables.iter().find(|t| t.id == id).cloned().ok_or_else(|| DrawError::not_found(format!("no parts list {id}")))?;
            // Around the middle of the balloons, clockwise from the top.
            let n = sheet.balloons.len().max(1) as f64;
            let c = sheet.balloons.iter().fold([0.0, 0.0], |a, b| [a[0] + b.at[0] / n, a[1] + b.at[1] / n]);
            let mut order: Vec<&Balloon> = sheet.balloons.iter().filter(|b| t.rows.iter().any(|r| r.item == b.item)).collect();
            order.sort_by(|a, b| clockwise_from_top(c, a.at).total_cmp(&clockwise_from_top(c, b.at)));
            // Old item to new: balloons in order first, rows with no balloon after, as they were.
            let mut map: Vec<(u32, u32)> = Vec::new();
            for b in &order {
                if !map.iter().any(|(old, _)| *old == b.item) {
                    map.push((b.item, map.len() as u32 + 1));
                }
            }
            for r in &t.rows {
                if !map.iter().any(|(old, _)| *old == r.item) {
                    map.push((r.item, map.len() as u32 + 1));
                }
            }
            let new_of = |old: u32| map.iter().find(|(o, _)| *o == old).map_or(old, |(_, n)| *n);
            let sheet = &mut d.doc.sheets[si];
            for b in &mut sheet.balloons {
                if t.rows.iter().any(|r| r.item == b.item) {
                    b.item = new_of(b.item);
                }
            }
            if let Some(t) = sheet.tables.iter_mut().find(|t| t.id == id) {
                for r in &mut t.rows {
                    r.item = new_of(r.item);
                }
                t.rows.sort_by_key(|r| r.item);
            }
            Ok(json!({"table": id, "renumbered": map.len()}))
        }
        _ => Err(DrawError::params(format!("unknown command `{op}`"))),
    }
}
