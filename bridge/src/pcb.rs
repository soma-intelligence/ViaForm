//! The PCB entry points of the C ABI (`pcb_*`) on the clean-room viaform-pcb engine.
//!
//! The bridge holds a `viaform_pcb::Session` (one project with its undo history and revision)
//! and runs `Session::execute`, the engine's C ABI reply shape. The stateless `viaform_pcb::call`
//! facade reloads the project on every call and keeps no history, so it does not fit an editor.

use std::ffi::c_char;

use serde_json::{Value, json};

use super::{guard, out, text};

// MARK: PCB (viaform-pcb engine, MIT OR Apache-2.0)

/// An open PCB project: schematic, board, rules and libraries.
pub struct PcbSession {
    pub(crate) session: viaform_pcb::Session,
    /// An old `board.pcbcraft` the migration could not read (see `viaform_core::Workspace`).
    pub(crate) legacy_board: Option<Vec<u8>>,
    /// The running or finished autoroute, if any (`pcb_route_*`).
    pub(crate) route: Option<std::sync::Arc<std::sync::Mutex<super::pcb_route::RouteSlot>>>,
}

/// A new PCB project, empty or the engine's sample (the drone flight controller).
#[unsafe(no_mangle)]
pub extern "C" fn pcb_session_new(sample: bool) -> *mut PcbSession {
    guard(std::ptr::null_mut(), || {
        let session = if sample { viaform_pcb::Session::sample() } else { viaform_pcb::Session::default() };
        Box::into_raw(Box::new(PcbSession { session, legacy_board: None, route: None }))
    })
}

/// # Safety
/// `s` is null or came from `pcb_session_new` and was not freed yet.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pcb_session_free(s: *mut PcbSession) {
    if !s.is_null() {
        // SAFETY: `s` came from `Box::into_raw` in `pcb_session_new`.
        drop(unsafe { Box::from_raw(s) });
    }
}

/// Runs one PCB command. Answers `{"ok": reply}` or `{"error": message, "code": code}`.
/// The engine handles `undo`, `redo` and the file commands (`file.open` of a `.vfpcb` or
/// `.kicad_pcb`, `file.save` as `.vfpcb`, `file.export_kicad`), each with `{"path": ...}`.
///
/// # Safety
/// `s` is a live PCB session; `id` and `params` are NUL-terminated strings (`params` may be null).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pcb_execute(s: *mut PcbSession, id: *const c_char, params: *const c_char) -> *mut c_char {
    // SAFETY: the caller passes a live session.
    let Some(s) = (unsafe { s.as_mut() }) else { return out(&json!({"error": "no session", "code": "no_session"})) };
    // SAFETY: NUL-terminated strings, per the contract above.
    let (id, params) = unsafe { (text(id), text(params)) };
    let reply = guard(json!({"error": "the PCB engine stopped on this command", "code": "panic"}), || {
        let Some(id) = id else { return json!({"error": "no command id", "code": "invalid_params"}) };
        serde_json::from_str(&s.session.execute(id, params.unwrap_or("{}"))).unwrap_or(Value::Null)
    });
    out(&reply)
}

/// The whole project (schematic, board, rules, libraries) with history counts.
///
/// # Safety
/// `s` is a live PCB session.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pcb_inspect(s: *const PcbSession) -> *mut c_char {
    // SAFETY: the caller passes a live session.
    let Some(s) = (unsafe { s.as_ref() }) else { return out(&Value::Null) };
    out(&guard(Value::Null, || s.session.inspect()))
}

/// ERC, DRC and airwires.
///
/// # Safety
/// `s` is a live PCB session.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pcb_checks(s: *const PcbSession) -> *mut c_char {
    // SAFETY: the caller passes a live session.
    let Some(s) = (unsafe { s.as_ref() }) else { return out(&Value::Null) };
    out(&guard(Value::Null, || s.session.checks()))
}

/// The PCB command registry: id, group, label, parameters and whether each command changes
/// the project.
#[unsafe(no_mangle)]
pub extern "C" fn pcb_commands() -> *mut c_char {
    out(&guard(json!([]), viaform_pcb::commands))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::sc_string_free;
    use std::ffi::{CStr, CString};

    pub(crate) fn take(p: *mut c_char) -> Value {
        assert!(!p.is_null());
        // SAFETY: `p` is a string this library returned.
        let v = serde_json::from_str(unsafe { CStr::from_ptr(p) }.to_str().unwrap()).unwrap();
        unsafe { sc_string_free(p) };
        v
    }

    pub(crate) fn call(s: *mut PcbSession, id: &str, params: &str) -> Value {
        let (id, params) = (CString::new(id).unwrap(), CString::new(params).unwrap());
        take(unsafe { pcb_execute(s, id.as_ptr(), params.as_ptr()) })
    }

    pub(crate) fn inspect(s: *mut PcbSession) -> Value {
        take(unsafe { pcb_inspect(s) })
    }

    pub(crate) fn checks(s: *mut PcbSession) -> Value {
        take(unsafe { pcb_checks(s) })
    }

    fn commands_ids() -> Vec<String> {
        take(pcb_commands()).as_array().unwrap().iter().filter_map(|c| c["id"].as_str().map(String::from)).collect()
    }

    #[test]
    fn pcb_execute_runs_viaform_pcb_with_undo() {
        let s = pcb_session_new(false);
        let r = call(s, "component.add", r#"{"kind":"resistor","position":{"x":1,"y":2}}"#);
        assert!(r["ok"]["result"]["id"].is_u64(), "{r}");
        assert_eq!(inspect(s)["project"]["components"].as_array().unwrap().len(), 1);
        call(s, "undo", "{}");
        assert!(inspect(s)["project"]["components"].as_array().unwrap().is_empty());
        let e = call(s, "object.delete", r#"{"id":99999}"#);
        assert!(e["error"].is_string() && e["code"].is_string(), "{e}");
        unsafe { pcb_session_free(s) };
    }

    #[test]
    fn pcb_commands_list_the_new_engine() {
        let ids = commands_ids();
        for want in ["route.auto", "route.apply", "zone.add", "rules.set", "netclass.set", "board.outline.set"] {
            assert!(ids.contains(&want.to_string()), "{want}");
        }
    }

    #[test]
    fn the_sample_is_the_drone_flight_controller() {
        let s = pcb_session_new(true);
        assert_eq!(inspect(s)["project"]["name"], json!("Flight controller"));
        assert!(!checks(s)["airwires"].as_array().unwrap().is_empty());
        unsafe { pcb_session_free(s) };
    }
}
