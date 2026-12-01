// The Make bundle (viaform_make): from a saved .viaform, one reproducible manufacturing folder
// (STEP per part, 3MF per printed part with print hints, Gerber, Excellon, pick and place,
// .kicad_pcb, drawings PDF and DXF, bom.csv, assembly guide PDF, checks.json, manifest.json and
// a copy of the project). The checks run first; only an error blocks. Nothing is ordered
// automatically: nothing here places an order, opens a supplier cart or uploads anything.
//
// Every returned string is JSON freed with sc_string_free.
#ifndef VIAFORM_MAKE_H
#define VIAFORM_MAKE_H

#include <stdint.h>

typedef struct VfMakeJob VfMakeJob;
typedef struct VfFlow VfFlow;

// Starts a job on a thread of its own. mode: "check" (checks only, writes nothing), "build" or
// "verify". params: {project, renders?, out?, built_on: "YYYY-MM-DD", settings?, bundle?}
// (bundle: the folder to verify). With a non-null flow and mode "build", the job is also a
// make.bundle job of the pipeline (vf_flow_tick ends it and records a new revision). Null with
// *error set ({"error", "code": "invalid_params"}) on bad params.
VfMakeJob *vf_make_start(const char *mode, const char *params_json, VfFlow *flow, char **error);
// {state: running|done|failed|cancelled, done, total, label, error}
char *vf_make_poll(const VfMakeJob *job);
// Asks the job to stop; a stopped build leaves no folder.
void vf_make_cancel(VfMakeJob *job);
// {"ok": report} (check, build: {checks, errors, warnings, coverage, parts, files, dir, zip,
// manifest_sha256}; dir is null when an error blocked the build) or {"ok": verify} ({same,
// differing, missing, extra, entries_match}); else {"error", "code"}: running, cancelled, failed.
char *vf_make_finish(VfMakeJob *job);
// Stops the job if needed, waits for its thread, frees it.
void vf_make_free(VfMakeJob *job);

// {"ok": settings} from the project's make.json (the defaults when it has none).
char *vf_make_settings_read(const char *project);
// The last step of a whole-project save: moves the project written at staging onto dest with
// one rename, carrying every entry of source (null for none) the save did not write, except the
// names in drop_json (a JSON array; a trailing / names a folder). staging is removed either way.
// {"ok": {"saved", "carried"}} or {"error", "code"}.
char *vf_project_finish_save(const char *staging, const char *source, const char *dest, const char *drop_json);
// Writes make.json into the project, every other entry kept: {"ok": true} or {"error", "code"}.
char *vf_make_settings_write(const char *project, const char *settings_json);

#endif
