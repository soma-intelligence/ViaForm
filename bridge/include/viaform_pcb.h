// The electronics autoroute as a background job (bridge/src/pcb_route.rs): routing runs on a copy
// of the board on its own thread, reports progress, can be cancelled, and lands through
// route.apply as one undo step. Every returned string is freed with sc_string_free.
#ifndef VIAFORM_PCB_H
#define VIAFORM_PCB_H

#include "viaform.h"
#include "viaform_flow.h"

// Starts routing (params as route.auto: layers, width, vias, ripup). flow may be NULL; when it is
// a pipeline the run is a job of electronics.board, whose Stop cancels it.
// -> {"ok": {"job": id | null}} or {"error", "code": "busy"}
char *pcb_route_start(PcbSession *s, VfFlow *flow, const char *params_json);
// -> {"state": "idle" | "running" | "done" | "cancelled" | "failed", "done", "total", "error"?}
char *pcb_route_poll(const PcbSession *s);
// Asks the running route to stop; the board stays as it was.
void pcb_route_cancel(PcbSession *s);
// Lands a finished route (refused with code stale_plan when the board changed meanwhile) and
// clears the slot. -> {"ok": {"routed", "connections", ...} | null} or {"error", "code"}
char *pcb_route_finish(PcbSession *s);

#endif
