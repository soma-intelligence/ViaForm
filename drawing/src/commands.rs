//! The command table: every op with its title and the text of its params. Paper positions are
//! `[x, y]` millimetres from the sheet's lower-left corner.

use serde_json::{Value, json};

/// `(id, title, params)` for every command, in the order `commands` lists them.
pub const COMMANDS: &[(&str, &str, &str)] = &[
    ("drawing.new", "New drawing", "{name?, size?: A4|A3|A2|A1|A0|ANSI-A..ANSI-E, orientation?: landscape|portrait, standard?: iso|ansi, projection?: first|third, units?: mm|in}"),
    ("drawing.get", "Get the drawing", "{} -> {drawing}"),
    ("drawing.settings", "Document settings", "{name?, standard?: iso|ansi, projection?: first|third, units?: mm|in}"),
    ("undo", "Undo", "{}"),
    ("redo", "Redo", "{}"),
    ("commands", "List commands", "{} -> [{id, title, params}]"),
    ("update", "Update views", "{revision} : recomputes views whose design revision moved (needs the design)"),
    ("orphans", "Review", "{} -> [{owner, kind, why, last_value}]"),
    ("sheet.add", "Add sheet", "{size?, orientation?, name?} -> {sheet}"),
    ("sheet.edit", "Edit sheet", "{sheet, size?, orientation?, name?, scale?: \"1:2\"}"),
    ("sheet.delete", "Delete sheet", "{sheet} : the last sheet stays"),
    ("sheet.title", "Title block", "{sheet, fields: {title?, number?, revision?, drawn_by?, date?, checked_by?, material?, mass?, company?}}"),
    ("sheet.scene", "Sheet scene", "{sheet} -> {size_mm, items, views, orphans}"),
    ("sheet.pick", "Pick on sheet", "{sheet, at: [x, y], tolerance_mm?} -> {hits: [{owner, kind, ref?, distance_mm}]}"),
    ("view.base", "Base view", "{sheet, bodies?: [name], orientation: front|back|top|bottom|left|right|iso_front_right|... or {dir, up}, scale?: \"1:2\", at: [x, y], style?: {hidden, tangent, threads}}"),
    ("view.projected", "Projected view", "{parent, at: [x, y]} : orthographic within 30 degrees of the parent's axes, isometric otherwise"),
    ("view.section", "Section view", "{parent, line: [[x, y], [x, y], ...], label?, at: [x, y], flip?, pitch_mm?} : two points = planar, more = stepped"),
    ("view.detail", "Detail view", "{parent, centre: [x, y], radius_mm, scale: \"2:1\", label?, at: [x, y]}"),
    ("view.partial", "Partial view", "{view, boundary: [[x, y], ...]} : 3 to 64 points; [] clears"),
    ("view.move", "Move view", "{view, at: [x, y]} : aligned children follow"),
    ("view.edit", "Edit view", "{view, scale?, style?: {hidden, tangent, threads}, orientation?, label?}"),
    ("view.delete", "Delete view", "{view, with_children?: bool}"),
    ("dim.add", "Dimension", "{kind: linear|aligned|angular|radius|diameter|ordinate|chain, view, refs: [{body, edge, point?}], at: [x, y], orient?: horizontal|vertical|aligned, tol?, text?, decimals?} -> {dim, value}"),
    ("dim.edit", "Edit dimension", "{dim, at?, orient?, tol?: {kind: symmetric|deviation|limits|fit, ...} | null, text?, decimals?}"),
    ("dim.move", "Move dimension", "{dim, at: [x, y]}"),
    ("dim.delete", "Delete dimension", "{dim}"),
    ("dim.reattach", "Reattach dimension", "{dim, refs: [{body, edge, point?}]}"),
    ("annot.center_mark", "Center mark", "{view, refs: [{body, edge}]}"),
    ("annot.centerline", "Centerline", "{view, refs: [{body, edge}, {body, edge}]}"),
    ("annot.hole_callout", "Hole callout", "{view, ref: {body, edge}, at: [x, y]}"),
    ("annot.text", "Text", "{sheet, at: [x, y], text, height?: mm}"),
    ("annot.delete", "Delete annotation", "{annot}"),
    ("table.bom", "Parts list", "{sheet, at: [x, y], rows: [{item, part, description?, material?, qty, bodies?: [name]}]}"),
    ("table.edit", "Edit parts list", "{table, rows?, columns?: [item|part|description|material|qty]}"),
    ("table.delete", "Delete parts list", "{table}"),
    ("balloon.add", "Balloon", "{view, ref: {body, edge}, item?, at: [x, y]}"),
    ("balloon.renumber", "Renumber balloons", "{table} : clockwise from the top"),
    ("balloon.delete", "Delete balloon", "{balloon}"),
    ("export.pdf", "Export PDF", "{sheets?: [id], path?} -> {path, bytes} or {pdf_base64}"),
    ("export.dxf", "Export DXF", "{sheet, path?} -> {path, bytes} or {dxf}"),
    ("save", "Save into project", "{path} : writes drawings/<id>.json into the .viaform"),
    ("open", "Open from project", "{path, id}"),
    ("list", "List drawings", "{path} -> [{id, name, sheets}]"),
];

/// Every command: `[{id, title, params}]`.
pub fn commands() -> Value {
    Value::Array(COMMANDS.iter().map(|(id, title, params)| json!({"id": id, "title": title, "params": params})).collect())
}
