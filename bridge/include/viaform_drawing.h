// Drawings (viaform_drawing): associative 2D drawings of the open design (drawings/<id>.json in
// the .viaform, format viaform-drawing/1): sheets with a title block, base, projected,
// isometric, section, detail and partial views with exact hidden lines, dimensions citing edges
// by their persistent names, ISO 286 fits, parts lists and balloons, PDF and DXF. One handle per
// open drawing; replies are JSON {"ok": ...} or {"error": message, "code": code}, freed with
// sc_string_free. Codes: invalid_params, not_found, format, geometry, io, cancelled.
//
// Units: paper positions [x, y] in mm from the sheet's lower-left corner (y up), model sizes in
// mm, angles in degrees. A failing op leaves the drawing as it was.
#ifndef VIAFORM_DRAWING_H
#define VIAFORM_DRAWING_H

#include <stdint.h>

typedef struct VfDrawing VfDrawing;
typedef struct VfDrawingJob VfDrawingJob;
typedef struct ScSession ScSession;

VfDrawing *vf_drawing_new(void);
void vf_drawing_free(VfDrawing *drawing);
// [{id, title, params}] for every op.
char *vf_drawing_commands(void);

// Runs one op. sc may be null for ops that do not read the design (they answer an error naming
// the design otherwise). Ops (params JSON):
//  drawing.new {name?, size?: A4|A3|A2|A1|A0|ANSI-A..ANSI-E, orientation?: landscape|portrait,
//    standard?: iso|ansi, projection?: first|third, units?: mm|in} -> {drawing}
//  drawing.get -> {drawing}; drawing.settings {name?, standard?, projection?, units?}
//  undo, redo -> {drawing}; commands -> [{id, title, params}]
//  update {revision} -> {updated, revision}   (needs sc; recomputes views whose revision moved)
//  orphans -> [{owner, kind, why, last_value}]
//  sheet.add {size?, orientation?, name?} -> {sheet}; sheet.edit {sheet, size?, orientation?,
//    name?, scale?}; sheet.delete {sheet}; sheet.title {sheet, fields: {title, number, revision,
//    drawn_by, date, checked_by, material, mass, company}}
//  sheet.scene {sheet} -> {size_mm, items: [{type: path|fill|text, layer, ...}], views: [{id,
//    bbox}], orphans}; sheet.pick {sheet, at, tolerance_mm?} -> {hits}
//  view.base {sheet, bodies?, orientation, scale?, at, style?: {hidden, tangent, threads}} -> {view}
//  view.projected {parent, at} -> {view, orientation}
//  view.section {parent, line: [[x, y], ...], label?, at, flip?, pitch_mm?} -> {view}
//  view.detail {parent, centre, radius_mm, scale, label?, at} -> {view}
//  view.partial {view, boundary}; view.move {view, at}; view.edit {view, scale?, style?,
//    orientation?, label?}; view.delete {view, with_children?}
//  dim.add {kind, view, refs: [{body, edge, point?}], at, orient?, tol?, text?, decimals?}
//    -> {dim, value}; dim.edit {dim, ...}; dim.move {dim, at}; dim.delete {dim};
//    dim.reattach {dim, refs}
//  annot.center_mark {view, refs}; annot.centerline {view, refs}; annot.hole_callout {view, ref,
//    at}; annot.text {sheet, at, text, height?}; annot.delete {annot}
//  table.bom {sheet, at, rows}; table.edit {table, rows?, columns?}; table.delete {table}
//  balloon.add {view, ref, item?, at}; balloon.renumber {table}; balloon.delete {balloon}
//  export.pdf {sheets?, path?} -> {path, bytes} | {pdf_base64}
//  export.dxf {sheet, path?} -> {path, bytes} | {dxf}
//  save {path}; open {path, id}; list {path} -> [{id, name, sheets}]
char *vf_drawing_call(VfDrawing *drawing, ScSession *sc, const char *op, const char *params_json);

// Background update of every stale view (the update op without blocking): the design is read
// in vf_drawing_update_start, the views are computed on a thread. Poll answers {done, total,
// label, finished?: {ok: {views}} | {error, code}}; finish takes the views into the drawing
// ({"ok": {"updated": n}}) only when the job succeeded, so a cancelled or failed job keeps the
// last good views. Free the job after finish (freeing a running job cancels it and waits).
VfDrawingJob *vf_drawing_update_start(VfDrawing *drawing, ScSession *sc, const char *params_json, char **error);
char *vf_drawing_update_poll(VfDrawingJob *job);
void vf_drawing_update_cancel(VfDrawingJob *job);
char *vf_drawing_update_finish(VfDrawing *drawing, VfDrawingJob *job);
void vf_drawing_update_free(VfDrawingJob *job);

#endif
