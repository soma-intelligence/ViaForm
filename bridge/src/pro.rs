//! C ABI for the pro commands (viaform-pro): one JSON call that reaches every pro crate
//! (measure, testlab, scancad, inspect, probe, smooth, learn, surrogate, ecadpro, sipi, spice,
//! router, system, gdt, cam, durability, history). Replies are `{"ok": value}` or
//! `{"error": {"code", "message"}}`, freed with `sc_string_free`.

use std::ffi::c_char;

use serde_json::{Value, json};

use super::{guard, out, text};

/// Runs one pro command. `params_json` may be null (no parameters).
///
/// # Safety
/// `command` and `params_json` are null or NUL-terminated strings that outlive the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vf_pro_run(command: *const c_char, params_json: *const c_char) -> *mut c_char {
    guard(std::ptr::null_mut(), || {
        // SAFETY: the caller passes NUL-terminated strings or null.
        let Some(id) = (unsafe { text(command) }) else {
            return out(&json!({"error": {"code": "bad_request", "message": "no command"}}));
        };
        // SAFETY: as above.
        let params = match unsafe { text(params_json) } {
            None | Some("") => Value::Object(Default::default()),
            Some(s) => match serde_json::from_str(s) {
                Ok(v) => v,
                Err(e) => return out(&json!({"error": {"code": "bad_json", "message": e.to_string()}})),
            },
        };
        out(&viaform_pro::run(id, &params))
    })
}

/// Every pro command with its schema: `{"commands": [{id, domain, summary, input, output}]}`.
#[unsafe(no_mangle)]
pub extern "C" fn vf_pro_schemas() -> *mut c_char {
    guard(std::ptr::null_mut(), || out(&viaform_pro::schemas()))
}
