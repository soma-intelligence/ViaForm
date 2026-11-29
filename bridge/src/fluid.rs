//! C ABI for the fluid engine (viaform-fluid): one stateless JSON call. Jobs started with
//! `start` live in the engine's own registry, so the Swift app polls them by id.
//!
//! Ops are those of `viaform_fluid::call` (docs/fluid/CASE.md): `validate`, `estimate`, `run`
//! (a `case`, or the legacy wind tunnel), `start`, `poll`, `cancel`, `result`, `drop`, `jobs`,
//! `templates`, `template`, plus `version`, `presets` and `units`. Replies are `{"ok": result}`
//! or `{"error": message, "code": code}`, freed with `sc_string_free`. A synchronous `run`
//! blocks the calling thread; the app runs cases with `start` and `poll` instead.

use std::ffi::c_char;

use serde_json::{Value, json};

use super::{guard, out, text};

fn reply(r: Result<Value, viaform_fluid::EngineError>) -> Value {
    match r {
        Ok(v) => json!({"ok": v}),
        Err(e) => json!({"error": e.message, "code": e.code}),
    }
}

/// Runs one op of the fluid engine.
///
/// # Safety
/// `op` and `params_json` are null or NUL-terminated strings (null params is `{}`).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vf_fluid_call(op: *const c_char, params_json: *const c_char) -> *mut c_char {
    // SAFETY: NUL-terminated strings, per the contract above.
    let (op, params) = unsafe { (text(op), text(params_json)) };
    let Some(op) = op else {
        return out(&json!({"error": "no op", "code": "bad_params"}));
    };
    let params = match params.map(serde_json::from_str::<Value>) {
        None => json!({}),
        Some(Ok(v)) => v,
        Some(Err(e)) => return out(&json!({"error": format!("params are not JSON: {e}"), "code": "bad_params"})),
    };
    out(&guard(json!({"error": "the fluid engine panicked", "code": "panic"}), || {
        reply(viaform_fluid::call(op, &params))
    }))
}
