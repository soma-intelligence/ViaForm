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

/// A background update of a drawing's views (see `viaform_drawing::job`).
pub struct VfDrawingJob {
    job: viaform_drawing::job::UpdateJob,
    /// The result once the job ended, kept for `vf_drawing_update_finish`.
    result: Option<viaform_drawing::Result<viaform_drawing::job::UpdateDone>>,
}

fn job_finished(r: &viaform_drawing::Result<viaform_drawing::job::UpdateDone>) -> Value {
    match r {
        Ok(d) => json!({"ok": {"views": d.lines.len()}}),
        Err(e) => json!({"error": e.message, "code": e.code}),
    }
}

/// Starts the update of every stale view: reads the design now, computes on a thread. Null with
/// `*error` set (free with `sc_string_free`) when the design cannot be read.
///
/// # Safety
/// `h` and `sc` are live handles; `params` is null or a NUL-terminated string; `error` is null or
/// writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vf_drawing_update_start(h: *mut VfDrawing, sc: *mut ScSession, _params: *const c_char, error: *mut *mut c_char) -> *mut VfDrawingJob {
    let set_error = |m: &str| {
        if !error.is_null() {
            // SAFETY: `error` is writable, per the contract above.
            unsafe { *error = out(&json!({"error": m, "code": "invalid_params"})) };
        }
    };
    // SAFETY: live handles, per the contract above.
    let (Some(h), Some(sc)) = (unsafe { h.as_mut() }, unsafe { sc.as_mut() }) else {
        set_error("no drawing or no design");
        return std::ptr::null_mut();
    };
    let r = guard(Err(viaform_drawing::DrawError::new("internal", "the drawing stopped on this call")), || h.draw.begin_update(&sc.session));
    match r {
        Ok(job) => Box::into_raw(Box::new(VfDrawingJob { job, result: None })),
        Err(e) => {
            if !error.is_null() {
                // SAFETY: `error` is writable, per the contract above.
                unsafe { *error = out(&json!({"error": e.message, "code": e.code})) };
            }
            std::ptr::null_mut()
        }
    }
}

/// `{done, total, label, finished?: {ok: {views}} | {error, code}}`.
///
/// # Safety
/// `job` is null or a live job.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vf_drawing_update_poll(job: *mut VfDrawingJob) -> *mut c_char {
    // SAFETY: a null or live job, per the contract above.
    let Some(j) = (unsafe { job.as_mut() }) else { return out(&json!({"error": "no job", "code": "invalid_params"})) };
    let p = j.job.poll();
    if let Some(f) = p.finished {
        j.result = Some(f);
    }
    let mut v = json!({"done": p.done, "total": p.total, "label": p.label});
    if let Some(r) = &j.result {
        v["finished"] = job_finished(r);
    }
    out(&v)
}

/// Asks the job to stop; it finishes soon with `{error, code: "cancelled"}`.
///
/// # Safety
/// `job` is null or a live job.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vf_drawing_update_cancel(job: *mut VfDrawingJob) {
    // SAFETY: a null or live job, per the contract above.
    if let Some(j) = unsafe { job.as_ref() } {
        j.job.cancel();
    }
}

/// Takes a finished job's views into the drawing: `{"ok": {"updated": n}}`, or the job's error
/// (the drawing keeps its last good views), or an error when the job is still running.
///
/// # Safety
/// `h` and `job` are null or live handles.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vf_drawing_update_finish(h: *mut VfDrawing, job: *mut VfDrawingJob) -> *mut c_char {
    // SAFETY: null or live handles, per the contract above.
    let (Some(h), Some(j)) = (unsafe { h.as_mut() }, unsafe { job.as_mut() }) else { return out(&json!({"error": "no drawing or no job", "code": "invalid_params"})) };
    if j.result.is_none() {
        j.result = j.job.poll().finished;
    }
    match j.result.take() {
        None => out(&json!({"error": "the update is still running", "code": "invalid_params"})),
        Some(Ok(done)) => {
            let n = h.draw.finish_update(done);
            out(&json!({"ok": {"updated": n}}))
        }
        Some(Err(e)) => out(&json!({"error": e.message, "code": e.code})),
    }
}

/// Frees a job (cancelling it and waiting for its thread when still running).
///
/// # Safety
/// `job` is null or a live job, not used afterwards.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vf_drawing_update_free(job: *mut VfDrawingJob) {
    if !job.is_null() {
        // SAFETY: `job` came from `Box::into_raw` in `vf_drawing_update_start`.
        drop(unsafe { Box::from_raw(job) });
    }
}
