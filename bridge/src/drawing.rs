//! Drawings (`viaform_drawing`) for the Swift app: one handle per open drawing, one JSON call.
//! Ops that read the design (views, update, dimensions) take the open session; the others accept
//! a null one. Replies are `{"ok": ...}` or `{"error": message, "code": code}`, freed with
//! `sc_string_free`. See `viaform_drawing.h` for the ops.

use std::ffi::c_char;

use serde_json::{Value, json};
use viaform_drawing::Draw;

use super::{ScSession, guard, out, text};

pub struct VfDrawing {
    draw: Draw,
}

/// A new drawing with one A3 sheet.
#[unsafe(no_mangle)]
pub extern "C" fn vf_drawing_new() -> *mut VfDrawing {
    guard(std::ptr::null_mut(), || Box::into_raw(Box::new(VfDrawing { draw: Draw::new() })))
}

/// # Safety
/// `h` is null or came from `vf_drawing_new`, and is not used afterwards.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vf_drawing_free(h: *mut VfDrawing) {
    if !h.is_null() {
        // SAFETY: `h` came from `Box::into_raw` in `vf_drawing_new`.
        drop(unsafe { Box::from_raw(h) });
    }
}

/// Every drawing command: `[{id, title, params}]`.
#[unsafe(no_mangle)]
pub extern "C" fn vf_drawing_commands() -> *mut c_char {
    guard(std::ptr::null_mut(), || out(&viaform_drawing::commands()))
}

/// Runs `op` with `params` (a JSON object, may be null); `sc` is null or the open design.
///
/// # Safety
/// `h` is null or a live handle; `sc` is null or a live session; `op` and `params` are null or
/// NUL-terminated strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vf_drawing_call(h: *mut VfDrawing, sc: *mut ScSession, op: *const c_char, params: *const c_char) -> *mut c_char {
    // SAFETY: a null or live handle and session, per the contract above.
    let (Some(h), sc) = (unsafe { h.as_mut() }, unsafe { sc.as_mut() }) else { return out(&json!({"error": "no drawing", "code": "invalid_params"})) };
    // SAFETY: NUL-terminated strings, per the contract above.
    let (op, params) = unsafe { (text(op), text(params)) };
    let reply = guard(json!({"error": "the drawing stopped on this call", "code": "internal"}), || {
        let Some(op) = op else { return json!({"error": "no op", "code": "invalid_params"}) };
        let p: Value = match params {
            Some(p) if !p.trim().is_empty() => match serde_json::from_str(p) {
                Ok(v) => v,
                Err(e) => return json!({"error": format!("params: {e}"), "code": "invalid_params"}),
            },
            _ => json!({}),
        };
        viaform_drawing::call(&mut h.draw, sc.map(|s| &mut s.session), op, &p)
    });
    out(&reply)
}
