// Pro commands (viaform-pro): one JSON call over the pro crates. Command ids are namespaced
// (measure.*, test.*, scan.*, inspect.*, compensate.*, probe.*, generate.smooth, learn.*,
// surrogate.*, ecad.*, si.*, pi.*, spice.*, route.*, system.*, flex.*, variant.*, gdt.*,
// stackup.*, cam.*, durability.*, motion.*, history.*). Replies are {"ok": value} or
// {"error": {"code", "message"}}. Strings are freed with sc_string_free.
#ifndef VIAFORM_PRO_H
#define VIAFORM_PRO_H

// Runs one command; params_json may be NULL.
char *vf_pro_run(const char *command, const char *params_json);
// {"commands": [{id, domain, summary, input, output}]}.
char *vf_pro_schemas(void);

#endif
