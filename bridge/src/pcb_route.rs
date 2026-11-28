//! The autoroute job: `viaform_pcb::router::plan` runs on a thread of its own over a copy of the
//! project, with progress and a cancel flag, and its plan lands through `route.apply` as one
//! undo step. When the app passes its pipeline, the run is also a job of `electronics.board`
//! (a `core::flow::Worker`), so the jobs list shows it and its Stop reaches the same flag. The
//! job ends, and logs a board revision, only once the plan has landed: a plan refused as stale,
//! or dropped because another project replaced the board, ends it with an error instead.

use std::ffi::c_char;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use viaform_core::flow::{Poll, Worker};
use viaform_pcb::router::Plan;

use super::flow::VfFlow;
use super::{PcbSession, guard, out, text};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum RouteState {
    Running,
    /// Planned, waiting for `pcb_route_finish`.
    Done,
    /// Landed on the board: the pipeline job ends with `summary`.
    Applied,
    Cancelled,
    Failed,
}

impl RouteState {
    fn name(self) -> &'static str {
        match self {
            RouteState::Running => "running",
            RouteState::Done => "done",
            RouteState::Applied => "applied",
            RouteState::Cancelled => "cancelled",
            RouteState::Failed => "failed",
        }
    }
}

/// What the routing thread shares with the session and the pipeline worker.
pub(crate) struct RouteSlot {
    state: RouteState,
    done: usize,
    total: usize,
    error: Option<String>,
    plan: Option<Plan>,
    base_revision: u64,
    /// The engine session the plan was made on (`Session::instance`).
    base_session: u64,
    summary: Option<String>,
    cancel: Arc<AtomicBool>,
}

type Shared = Arc<Mutex<RouteSlot>>;

fn lock(s: &Shared) -> std::sync::MutexGuard<'_, RouteSlot> {
    s.lock().unwrap_or_else(|p| p.into_inner())
}

/// The pipeline's view of a running route.
struct RouteWorker {
    slot: Shared,
}

impl Worker for RouteWorker {
    fn poll(&mut self) -> Poll {
        // Only this worker holds the slot once the session dropped it without landing the plan.
        let orphan = Arc::strong_count(&self.slot) == 1;
        let s = lock(&self.slot);
        let finished = match s.state {
            RouteState::Running => None,
            RouteState::Done if orphan => Some(Err("The route was not applied: the board was replaced".to_string())),
            RouteState::Done => None,
            RouteState::Applied => Some(Ok(s.summary.clone())),
            RouteState::Cancelled => Some(Err("Routing was cancelled".to_string())),
            RouteState::Failed => Some(Err(s.error.clone().unwrap_or_else(|| "Routing failed".into()))),
        };
        Poll {
            done: Some(s.done as u64),
            total: Some(s.total as u64),
            progress: (s.total > 0).then(|| s.done as f64 / s.total as f64),
            label: Some(format!("Routing {} of {}", s.done, s.total)),
            finished,
        }
    }

    fn cancel(&mut self) {
        lock(&self.slot).cancel.store(true, Ordering::SeqCst);
    }
}

fn now() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64())
}

fn start(s: &mut PcbSession, flow: Option<&mut VfFlow>, params: &Value) -> Value {
    if let Some(r) = &s.route
        && lock(r).state == RouteState::Running
    {
        return json!({"error": "A route is already running", "code": "busy"});
    }
    let project = s.session.project.clone();
    let opt = match viaform_pcb::engine::route_options(&project, params) {
        Ok(o) => o,
        Err(e) => return json!({"error": e.message, "code": e.code}),
    };
    let cancel = Arc::new(AtomicBool::new(false));
    let slot: Shared = Arc::new(Mutex::new(RouteSlot {
        state: RouteState::Running,
        done: 0,
        total: 0,
        error: None,
        plan: None,
        base_revision: s.session.revision,
        base_session: s.session.instance(),
        summary: None,
        cancel: cancel.clone(),
    }));
    s.route = Some(slot.clone());
    let mut job = None;
    if let Some(f) = flow
        && let Ok(id) = f.flow.job_start("electronics.board", "Routing", "Autoroute", now())
        && f.flow.attach(id, Box::new(RouteWorker { slot: slot.clone() })).is_ok()
    {
        job = Some(id);
    }
    let thread_slot = slot.clone();
    let spawned = std::thread::Builder::new().name("viaform-autoroute".into()).spawn(move || {
        let tick_slot = thread_slot.clone();
        let mut tick = |done: usize, total: usize| {
            let mut s = lock(&tick_slot);
            s.done = done;
            s.total = total;
            !s.cancel.load(Ordering::SeqCst)
        };
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| viaform_pcb::router::plan(&project, &opt, &mut tick)));
        let mut s = lock(&thread_slot);
        match r {
            Ok(Ok(plan)) if !s.cancel.load(Ordering::SeqCst) => {
                s.state = RouteState::Done;
                s.plan = Some(plan);
            }
            Ok(Ok(_)) => s.state = RouteState::Cancelled,
            Ok(Err(e)) if e.code == "cancelled" => s.state = RouteState::Cancelled,
            Ok(Err(e)) => {
                s.state = RouteState::Failed;
                s.error = Some(e.message);
            }
            Err(_) => {
                s.state = RouteState::Failed;
                s.error = Some("The router stopped on this board".into());
            }
        }
    });
    if spawned.is_err() {
        let mut l = lock(&slot);
        l.state = RouteState::Failed;
        l.error = Some("Could not start the routing thread".into());
    }
    json!({"ok": {"job": job}})
}

/// Stops and forgets the route of a board that another project replaced: its plan names the old
/// board's nets and must never land on the new one.
pub(crate) fn drop_route(s: &mut PcbSession) {
    if let Some(r) = s.route.take() {
        lock(&r).cancel.store(true, Ordering::SeqCst);
    }
}

fn poll(s: &PcbSession) -> Value {
    match &s.route {
        None => json!({"state": "idle", "done": 0, "total": 0}),
        Some(r) => {
            let r = lock(r);
            let mut v = json!({"state": r.state.name(), "done": r.done, "total": r.total});
            if let Some(e) = &r.error {
                v["error"] = json!(e);
            }
            v
        }
    }
}

fn finish(s: &mut PcbSession) -> Value {
    let Some(r) = s.route.clone() else { return json!({"ok": {"result": null}}) };
    let (state, plan, base, session) = {
        let l = lock(&r);
        (l.state, l.plan.clone(), l.base_revision, l.base_session)
    };
    match state {
        RouteState::Running => json!({"error": "The route is still running", "code": "busy"}),
        RouteState::Done => {
            s.route = None;
            let Some(plan) = plan else {
                lock(&r).state = RouteState::Failed;
                return json!({"ok": {"result": null}});
            };
            let summary = format!("Routed {} of {}", plan.report.routed, plan.report.connections);
            let reply = s.session.call("route.apply", &json!({"plan": plan, "base_revision": base, "session": session}));
            let mut l = lock(&r);
            match reply {
                Ok(v) => {
                    l.state = RouteState::Applied;
                    l.summary = Some(summary);
                    json!({"ok": v})
                }
                Err(e) => {
                    l.state = RouteState::Failed;
                    l.error = Some(e.message.clone());
                    json!({"error": e.message, "code": e.code})
                }
            }
        }
        RouteState::Applied | RouteState::Cancelled | RouteState::Failed => {
            s.route = None;
            json!({"ok": {"result": null}})
        }
    }
}

/// Starts routing a copy of the board (`params` as `route.auto`). `flow` may be null; when it
/// is a pipeline, the run is a job of `electronics.board`. Answers `{"ok": {"job": id|null}}`,
/// or `{"error", "code": "busy"}` when a route already runs.
///
/// # Safety
/// `s` is a live PCB session; `flow` is null or a live pipeline; `params_json` is null or a
/// NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pcb_route_start(s: *mut PcbSession, flow: *mut VfFlow, params_json: *const c_char) -> *mut c_char {
    // SAFETY: per the contract above.
    let (Some(s), flow, params) = (unsafe { s.as_mut() }, unsafe { flow.as_mut() }, unsafe { text(params_json) }) else {
        return out(&json!({"error": "no session", "code": "no_session"}));
    };
    out(&guard(json!({"error": "the router stopped", "code": "panic"}), || {
        let p: Value = match params.filter(|t| !t.trim().is_empty()).map(serde_json::from_str).transpose() {
            Ok(p) => p.unwrap_or_else(|| json!({})),
            Err(e) => return json!({"error": format!("Parameters are not JSON: {e}"), "code": "invalid_params"}),
        };
        start(s, flow, &p)
    }))
}

/// `{"state": "idle|running|done|cancelled|failed", "done", "total", "error"?}`.
///
/// # Safety
/// `s` is a live PCB session.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pcb_route_poll(s: *const PcbSession) -> *mut c_char {
    // SAFETY: per the contract above.
    let Some(s) = (unsafe { s.as_ref() }) else { return out(&json!({"state": "idle", "done": 0, "total": 0})) };
    out(&guard(json!({"state": "failed", "done": 0, "total": 0}), || poll(s)))
}

/// Asks the running route to stop; the board is left as it was.
///
/// # Safety
/// `s` is a live PCB session.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pcb_route_cancel(s: *mut PcbSession) {
    // SAFETY: per the contract above.
    if let Some(s) = unsafe { s.as_mut() }
        && let Some(r) = &s.route
    {
        lock(r).cancel.store(true, Ordering::SeqCst);
    }
}

/// Lands a finished route through `route.apply` (refused with `stale_plan` when the board
/// changed meanwhile) and clears the slot; a cancelled or failed route answers a null result.
///
/// # Safety
/// `s` is a live PCB session.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pcb_route_finish(s: *mut PcbSession) -> *mut c_char {
    // SAFETY: per the contract above.
    let Some(s) = (unsafe { s.as_mut() }) else { return out(&json!({"error": "no session", "code": "no_session"})) };
    out(&guard(json!({"error": "the router stopped", "code": "panic"}), || finish(s)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pcb::tests::{call, checks, inspect, take};
    use crate::pcb::{pcb_session_free, pcb_session_new};
    use std::ffi::CString;

    fn start_(s: *mut PcbSession, flow: *mut VfFlow, params: &str) -> Value {
        let p = CString::new(params).unwrap();
        take(unsafe { pcb_route_start(s, flow, p.as_ptr()) })
    }

    fn poll_(s: *mut PcbSession) -> Value {
        take(unsafe { pcb_route_poll(s) })
    }

    fn finish_(s: *mut PcbSession) -> Value {
        take(unsafe { pcb_route_finish(s) })
    }

    fn wait_until(s: *mut PcbSession, state: &str, secs: f64) {
        let t = std::time::Instant::now();
        while poll_(s)["state"] != state {
            assert!(t.elapsed().as_secs_f64() < secs, "still {}", poll_(s));
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }

    #[test]
    fn route_job_routes_the_sample_and_applies_once() {
        let s = pcb_session_new(true);
        assert!(start_(s, std::ptr::null_mut(), "{}")["ok"].is_object());
        wait_until(s, "done", 60.0);
        let r = finish_(s);
        assert_eq!(r["ok"]["result"]["routed"], json!(23), "{r}");
        assert!(checks(s)["airwires"].as_array().unwrap().is_empty());
        assert_eq!(poll_(s)["state"], "idle");
        call(s, "undo", "{}");
        assert_eq!(checks(s)["airwires"].as_array().unwrap().len(), 23);
        unsafe { pcb_session_free(s) };
    }

    #[test]
    fn route_job_cancel_leaves_the_board_unchanged() {
        let s = pcb_session_new(true);
        let before = inspect(s);
        start_(s, std::ptr::null_mut(), "{}");
        assert_eq!(start_(s, std::ptr::null_mut(), "{}")["code"], "busy");
        unsafe { pcb_route_cancel(s) };
        let t = std::time::Instant::now();
        while poll_(s)["state"] == "running" {
            assert!(t.elapsed().as_secs() < 60);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(poll_(s)["state"], "cancelled");
        assert_eq!(finish_(s)["ok"]["result"], Value::Null);
        assert_eq!(inspect(s), before);
        unsafe { pcb_session_free(s) };
    }

    #[test]
    fn finish_after_an_edit_is_refused_as_stale() {
        let s = pcb_session_new(true);
        start_(s, std::ptr::null_mut(), "{}");
        wait_until(s, "done", 60.0);
        let f = inspect(s)["project"]["board"]["footprints"][0]["id"].clone();
        call(s, "footprint.move", &json!({"id": f, "position": {"x": 5, "y": 5}}).to_string());
        let r = finish_(s);
        assert_eq!(r["code"], "stale_plan", "{r}");
        assert!(inspect(s)["project"]["board"]["tracks"].as_array().unwrap().is_empty());
        unsafe { pcb_session_free(s) };
    }

    #[test]
    fn route_job_reports_progress_through_the_flow() {
        let flow = crate::flow::vf_flow_new_sample();
        let s = pcb_session_new(true);
        let job = start_(s, flow, "{}")["ok"]["job"].as_u64().expect("a job on electronics.board");
        let t = std::time::Instant::now();
        while poll_(s)["state"] == "running" {
            assert!(!tick_ended(flow, job), "the job ends only once the plan is applied");
            assert!(t.elapsed().as_secs() < 60, "route never ended");
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let st = poll_(s);
        assert_eq!(st["done"], st["total"], "{st}");
        assert_eq!(finish_(s)["ok"]["result"]["routed"], json!(23));
        assert!(tick_ended(flow, job));

        // A second run, on a fresh board, stopped from the pipeline's job list.
        let s2 = pcb_session_new(true);
        let job2 = start_(s2, flow, "{}")["ok"]["job"].as_u64().unwrap();
        // SAFETY: a live pipeline.
        let f = unsafe { flow.as_mut() }.unwrap();
        f.flow.job_cancel(job2).unwrap();
        let t = std::time::Instant::now();
        while poll_(s2)["state"] == "running" {
            assert!(t.elapsed().as_secs() < 60);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(poll_(s2)["state"], "cancelled");
        unsafe {
            pcb_session_free(s);
            pcb_session_free(s2);
            crate::flow::vf_flow_free(flow);
        }
    }

    fn tick_ended(flow: *mut VfFlow, job: u64) -> bool {
        let ended = take(unsafe { crate::flow::vf_flow_tick(flow) });
        ended["ended"].as_array().unwrap().iter().any(|j| j.as_u64() == Some(job))
    }

    #[test]
    fn a_refused_plan_logs_no_board_revision() {
        let flow = crate::flow::vf_flow_new_sample();
        let s = pcb_session_new(true);
        // SAFETY: a live pipeline.
        let rev0 = unsafe { flow.as_ref() }.unwrap().flow.revision("electronics.board");
        let job = start_(s, flow, "{}")["ok"]["job"].as_u64().unwrap();
        wait_until(s, "done", 60.0);
        // Done but not applied: the job keeps running and no revision is logged yet.
        for _ in 0..3 {
            assert!(!tick_ended(flow, job));
        }
        let f = inspect(s)["project"]["board"]["footprints"][0]["id"].clone();
        call(s, "footprint.move", &json!({"id": f, "position": {"x": 5, "y": 5}}).to_string());
        assert_eq!(finish_(s)["code"], "stale_plan");
        assert!(tick_ended(flow, job));
        let f = unsafe { flow.as_ref() }.unwrap();
        assert_eq!(f.flow.revision("electronics.board"), rev0);

        // An applied plan logs exactly one revision, after the apply.
        let job = start_(s, flow, "{}")["ok"]["job"].as_u64().unwrap();
        wait_until(s, "done", 60.0);
        assert!(!tick_ended(flow, job));
        assert!(finish_(s)["ok"]["result"]["routed"].as_u64().unwrap() > 0);
        assert!(tick_ended(flow, job));
        let f = unsafe { flow.as_ref() }.unwrap();
        assert_eq!(f.flow.revision("electronics.board"), rev0 + 1);
        unsafe {
            pcb_session_free(s);
            crate::flow::vf_flow_free(flow);
        }
    }

    #[test]
    fn opening_a_project_drops_the_route_of_the_old_board() {
        use crate::bom::{vf_bom_call, vf_bom_free, vf_bom_new};
        let dir = std::env::temp_dir().join(format!("vf-route-open-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("other.viaform");
        let bom_call = |b, sc, pcb, m: &str, p: &Value| {
            let (m, p) = (CString::new(m).unwrap(), CString::new(p.to_string()).unwrap());
            take(unsafe { vf_bom_call(b, sc, pcb, m.as_ptr(), p.as_ptr()) })
        };
        // Project B: the same sample board, saved at the same revision as A.
        let (b, sc_b, pcb_b) = (vf_bom_new(), crate::sc_session_new(), pcb_session_new(true));
        assert!(bom_call(b, sc_b, pcb_b, "save_project", &json!({"path": path.to_str().unwrap()}))["ok"].is_object());

        let flow = crate::flow::vf_flow_new_sample();
        let (a, sc_a, pcb_a) = (vf_bom_new(), crate::sc_session_new(), pcb_session_new(true));
        let job = start_(pcb_a, flow, "{}")["ok"]["job"].as_u64().unwrap();
        wait_until(pcb_a, "done", 60.0);
        let r = bom_call(a, sc_a, pcb_a, "open_project", &json!({"path": path.to_str().unwrap()}));
        assert!(r["ok"].is_object(), "{r}");
        assert_eq!(poll_(pcb_a)["state"], "idle");
        assert_eq!(finish_(pcb_a)["ok"]["result"], Value::Null);
        assert!(inspect(pcb_a)["project"]["board"]["tracks"].as_array().unwrap().is_empty());
        assert!(tick_ended(flow, job));
        unsafe {
            crate::flow::vf_flow_free(flow);
            vf_bom_free(a);
            vf_bom_free(b);
            crate::sc_session_free(sc_a);
            crate::sc_session_free(sc_b);
            pcb_session_free(pcb_a);
            pcb_session_free(pcb_b);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
