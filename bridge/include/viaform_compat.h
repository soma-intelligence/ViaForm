// Compat (viaform_core::compat): which items a project holds (boards, firmware, cables, parts,
// the assembly), what each provides and requires, how that moved over the saves, and what
// breaks when one changes. One handle per window; replies are JSON {"ok": ...} or
// {"error": message}, freed with sc_string_free.
//
// "history" is the project's history folder, "project" the .viaform file, "staging" the file a
// save is being written to. A Save runs compat.stage, then finish_save, then compat.record.
#ifndef VIAFORM_COMPAT_H
#define VIAFORM_COMPAT_H

typedef struct VfCompat VfCompat;
typedef struct ScSession ScSession;

VfCompat *vf_compat_new(void);
void vf_compat_free(VfCompat *compat_handle);

// Runs one op. sc may be null; when given, the open design is read for extraction instead of
// the file. Ops (params JSON):
//  compat.items {history, project?} -> [items with versions and state]; project: also read the
//    working copy from that file
//  compat.discover {project} -> {items: [items found in the project and not yet added]}
//  compat.item.add {item} -> {item}; compat.item.remove {id} -> {removed}
//  compat.firmware.import {item, folder} -> {item, files}  (.rs and .toml files, 2 MB at most)
//  compat.cable.from_connector {id, name, board, connector, project} -> {item}
//  compat.accept {item, use} -> {accepted}  (accept the provider's current contract)
//  compat.impact {project, history} -> {breaks}
//  compat.stage {staging, history} -> {breaks, states}  (writes the compat entries into staging)
//  compat.record {project, history, message, author?} -> {commit}  (none when nothing changed)
//  compat.tag {history, item, label, vref?} -> {tag}
//  compat.where_used {history, item, vref} -> where the version is used
//  compat.config {history, root} -> the configuration of a root item
//  compat.latest_good {history, root} -> the latest version of root with passing evidence, or null
//  compat.graph {history, root, depth?} -> the graph around root (depth 2 by default)
//  compat.timeline {history, item} -> {item, versions: [{vref, label, number, commit, date,
//    message, tags, checks}]}
//  compat.evidence.add {evidence: [{check, result: "pass"|"fail" | checks, items?, components?,
//    numbers?}]} -> {added, evidence}  (checks: a pcb.checks reply, result and numbers from it)
//  compat.verify {project, history} -> {edges, added, evidence}  (assembly interference as
//    evidence between the items' components)
char *vf_compat_call(VfCompat *compat_handle, ScSession *sc, const char *op, const char *params_json);

#endif
