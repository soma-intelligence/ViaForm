// Stress tests of a finished part (viaform-core::stress::StressJob, viaform-generative
// solid::stress): the part's mesh voxelised, a printed (layer-aware) material, fixtures and load
// cases on picked faces, bores, patches or regions (or the automatic ones), solved on their own
// thread; von Mises, interlayer index, safety factor and displacement per case, with where.
// Request JSON: {name, material ("PETG" | "PLA+" | "TPU 95A" or the values), setup ({mode:
// "cases", fixtures: [{name, target, fix}], cases: [{name, note, fixtures?, loads: [{type:
// "force" | "bearing" | "pressure" | "torque", target, ...}], acceleration?}]} or {mode: "auto",
// pins?, anchors?, fasteners?, contacts?, params?}), options? ({voxel, target_elements,
// min_voxel, build, safety_target, exclude_layers, tolerance, min_contact_mm2, infill?: {skin,
// density}}), sample? ("bracket" | "bar"), mesh_path?}.
// Targets: {kind: "faces", seeds: [[x,y,z]], angle} | {kind: "bore", base, axis, radius, length}
// | {kind: "patch", center, radius} | {kind: "region", region} | {kind: "slab", point, normal,
// depth} | {kind: "near", points, reach}. Full reference: docs/generative/STRESS.md. Strings are freed with
// sc_string_free, meshes with vf_generate_mesh_free.
#ifndef VIAFORM_STRESS_H
#define VIAFORM_STRESS_H

#include <stdbool.h>
#include <stdint.h>
#include "viaform_generate.h"

typedef struct VfStressJob VfStressJob;

// Starts a test on the mesh (flat arrays, or NULL with a sample or mesh_path in the request).
// NULL when it does not start; *error (if error is not NULL) then gets {"error": ...}.
VfStressJob *vf_stress_start(const float *positions, uint64_t vertex_count, const uint32_t *indices,
                             uint64_t index_count, const char *request_json, char **error);
// {running, stage ("voxelising" | "solving" | "mapping" | "done"), case, cases, fraction, seconds}.
char *vf_stress_progress(const VfStressJob *job);
// Asks the test to stop after its current solve (the report then answers "cancelled").
void vf_stress_cancel(const VfStressJob *job);
// Waits: {"ok": report} or {"error"}. Report: {name, material, build, voxel, grid, elements,
// fill, mesh_mm3, open_columns, pieces, floating_mm3, bores, inferred: [{case, kind, what, rule}],
// cases: [{name, note, max_von_mises, max_von_mises_raw, von_mises_at, max_interlayer,
// utilisation, safety_factor, mode ("in_layer" | "interlayer"), critical_at, max_displacement,
// displacement_at, applied, requested, iterations, residual, warnings}], min_safety_factor,
// governing_case, safety_target, passed, seconds, warnings}.
char *vf_stress_report(const VfStressJob *job);
// Waits: the part's mesh with one value per vertex in `stress`: field 0 von Mises (MPa), 1
// utilisation (1 / safety factor); case an index or -1 for the worst over the cases.
VfGenMesh *vf_stress_field(const VfStressJob *job, int64_t case_index, uint32_t field);
// Writes <name>.json, <name>.png (safety map) and <name>_von_mises.png into dir: {"ok": [paths]}.
char *vf_stress_write(const VfStressJob *job, const char *dir);
// Cancels a running test and frees the handle.
void vf_stress_free(VfStressJob *job);
// The material presets as a JSON array.
char *vf_stress_materials(void);
// A built-in sample part ("bracket": a 40 x 16 x 6 mm lug with a 5 mm pin hole; "bar").
VfGenMesh *vf_stress_sample(const char *name);
// The triangles of the face picked at point[3] (connected, normals within angle degrees):
// {"ok": [triangle indices]}.
char *vf_stress_pick_face(const float *positions, uint64_t vertex_count, const uint32_t *indices,
                          uint64_t index_count, const double *point, double angle);

#endif
