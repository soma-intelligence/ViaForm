#ifndef VIAFORM_RENDER_H
#define VIAFORM_RENDER_H

typedef struct ScSession ScSession;

// Render job hosts (bridge/src/render.rs). SolidCraft leaves the image executors to the app:
// vf_render_install puts the native CPU image worker on the session (one worker shared by the
// process) and registers the Metal GPU path tracer once its background setup has finished.
// Idempotent: call it on every render queue tick.
//
// Reply: {"cpu": "ready"|"failed", "gpu": "preparing"|"ready"|"failed", "error"?: text}.
// The string is freed with sc_string_free.
char *vf_render_install(ScSession *s);

#endif
