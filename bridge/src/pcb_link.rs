//! The board to 3D link entry points of the C ABI (`vf_link_*`), moved out of `lib.rs`.

use std::ffi::c_char;

use serde_json::json;

use super::{PcbSession, ScSession, guard, link_reply, out, text};

// MARK: Board to 3D link (viaform-core), the same code the Electron app runs

/// Builds or rebuilds the board of `pcb` as a component of the design `sc`.
///
/// # Safety
/// `sc` and `pcb` are live sessions.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vf_link_push(sc: *mut ScSession, pcb: *const PcbSession) -> *mut c_char {
    // SAFETY: the caller passes live sessions.
    let (Some(sc), Some(pcb)) = (unsafe { sc.as_mut() }, unsafe { pcb.as_ref() }) else { return out(&json!({"error": "no session"})) };
    link_reply(guard(Err("the engine stopped while building the board".into()), || viaform_core::link::push(&mut sc.session, &pcb.session)))
}

/// Seats the board on the face of `body` at `point` (xyz) with `normal` (xyz), with a rigid group.
///
/// # Safety
/// `sc` and `pcb` are live sessions; `body` is a NUL-terminated string; `point` and `normal`
/// point at three doubles each.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vf_link_mount(sc: *mut ScSession, pcb: *const PcbSession, body: *const c_char, point: *const f64, normal: *const f64) -> *mut c_char {
    // SAFETY: the caller passes live sessions, a string and two arrays of three doubles.
    let (Some(sc), Some(pcb), Some(body)) = (unsafe { sc.as_mut() }, unsafe { pcb.as_ref() }, unsafe { text(body) }) else {
        return out(&json!({"error": "no session"}));
    };
    if point.is_null() || normal.is_null() {
        return out(&json!({"error": "no point"}));
    }
    let (p, n) = unsafe { (*(point as *const [f64; 3]), *(normal as *const [f64; 3])) };
    link_reply(guard(Err("the engine stopped while mounting the board".into()), || viaform_core::link::mount(&mut sc.session, &pcb.session, body, p, n)))
}

/// The PCB revision the design's board was built from (or -1 when the design has none).
///
/// # Safety
/// `sc` and `pcb` are live sessions.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vf_link_revision(sc: *mut ScSession, pcb: *const PcbSession) -> i64 {
    // SAFETY: the caller passes live sessions.
    let (Some(sc), Some(pcb)) = (unsafe { sc.as_mut() }, unsafe { pcb.as_ref() }) else { return -1 };
    guard(None, || viaform_core::link::linked_revision(&mut sc.session, &pcb.session)).map_or(-1, |r| r as i64)
}
