//! Compat (`viaform_core::compat`) for the Swift app: one handle per window, one JSON call.
//! Ops that read the open design (extraction, impact, stage, verify) take the session when one
//! is passed. Replies are `{"ok": ...}` or `{"error": message}`, freed with `sc_string_free`.

use std::ffi::c_char;

use serde_json::{Value, json};
use viaform_core::compat::Compat;

use super::{ScSession, guard, out, text};

pub struct VfCompat {
    compat: Compat,
}

/// A new compat state, with nothing pending.
#[unsafe(no_mangle)]
pub extern "C" fn vf_compat_new() -> *mut VfCompat {
    guard(std::ptr::null_mut(), || Box::into_raw(Box::new(VfCompat { compat: Compat::default() })))
}

/// # Safety
/// `h` is null or came from `vf_compat_new`, and is not used afterwards.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vf_compat_free(h: *mut VfCompat) {
    if !h.is_null() {
        // SAFETY: `h` came from `Box::into_raw` in `vf_compat_new`.
        drop(unsafe { Box::from_raw(h) });
    }
}

/// Runs `op` with `params` (a JSON object, may be null); `sc` is null or the open design. See
/// `viaform_compat.h` for the ops.
///
/// # Safety
/// `h` is a live handle; `sc` is null or a live session; `op` and `params` are NUL-terminated
/// strings (`params` may be null).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vf_compat_call(h: *mut VfCompat, sc: *mut ScSession, op: *const c_char, params: *const c_char) -> *mut c_char {
    // SAFETY: a live handle and a null or live session, per the contract above.
    let (Some(h), sc) = (unsafe { h.as_mut() }, unsafe { sc.as_mut() }) else { return out(&json!({"error": "no compat handle"})) };
    // SAFETY: NUL-terminated strings, per the contract above.
    let (op, params) = unsafe { (text(op), text(params)) };
    let reply = guard(Err("compat stopped on this call".to_string()), || {
        let op = op.ok_or("no op")?;
        let p: Value = match params {
            Some(p) if !p.trim().is_empty() => serde_json::from_str(p).map_err(|e| format!("params: {e}"))?,
            _ => json!({}),
        };
        h.compat.call(op, &p, sc.map(|s| &mut s.session))
    });
    out(&match reply {
        Ok(v) => json!({"ok": v}),
        Err(e) => json!({"error": e}),
    })
}
