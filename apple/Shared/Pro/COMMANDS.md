# Pro engine commands (for Pro Lab screens)

Call with `ProEngine.call("<id>", params)` (Shared/Pro/ProEngine.swift). Every command's tested
minimal params are in its schema `example` field: `ProEngine.commands()` lists id, domain,
summary, input, output; `vf_pro_schemas()` also carries `example`. Source of truth: `pro/src/`
(`examples.rs` has every example, `real.rs`, `generative.rs`, `mechanical.rs`, `electronics.rs`,
`project.rs` the dispatch).

Replies: `{"ok": v}` or `{"error": {"code", "message"}}`. Stateful domains (inspect, scan, probe,
learn, gdt, route, history) take `session` (default "default") and have `<domain>.reset`.

File paths: examples use `/tmp/viaform-pro-examples`. On iOS use
`FileManager.default.temporaryDirectory` or the app's Documents folder, never /tmp.

Ordered flows (same session): inspect (profile.new, artifact.generate, check.new, scan.import,
scale.solve, align, deviation, feature.fit, measure.add x3 LX WY TZ, judge, report, record,
profile.fit, preview, apply), scan (insert -> scan1, scale, align, segment, fit,
section_sketch, deviation, to_solid, record), route (board.demo, get, check, start, move, via,
commit, tune, history.undo/redo), history (init path, snapshot files, commit, tag, branch, log,
diff, files, checkout), surrogate (synth dir, train store->model, predict, seed).
