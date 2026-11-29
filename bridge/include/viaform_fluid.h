#ifndef VIAFORM_FLUID_H
#define VIAFORM_FLUID_H

// Fluid engine (viaform-fluid): D3Q19 lattice Boltzmann with moving bodies, grid refinement,
// FW-H acoustics and forced convection, driven by one JSON case (docs/fluid/CASE.md).
//
// JSON calls: vf_fluid_call(op, params) with op one of validate, estimate, run, start, poll,
// cancel, result, drop, jobs, templates, template, version, presets, units. Replies are
// {"ok": result} or {"error": message, "code": code}, freed with sc_string_free. Run cases
// with start {case} -> {job}, then poll {job, since} until the state is done, cancelled or
// failed, then result {job} and drop {job}.

char *vf_fluid_call(const char *op, const char *params_json);

#endif
