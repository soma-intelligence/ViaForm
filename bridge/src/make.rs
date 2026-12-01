//! The Make bundle (`viaform_make`) for the Swift app: a check, build or verify runs as a job on
//! a thread of its own from the saved project file; a build with a pipeline is also a job of
//! `make.bundle`, so the jobs list shows it and its Stop reaches the same flag. `make.json`
//! reads and writes through here too. Replies are JSON freed with `sc_string_free`; see
//! `viaform_make.h`. Nothing here orders, quotes or uploads anything.

use std::ffi::c_char;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use viaform_make::{MakeJob, Mode, Request, Settings};

use super::flow::VfFlow;
use super::{guard, out, text};

pub struct VfMakeJob {
    job: MakeJob,
    /// The result once taken from the job, kept so `vf_make_finish` answers the same twice.
    result: Option<Result<Value, String>>,
}

fn now() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64())
}

fn path_of(p: &Value, k: &str) -> Option<PathBuf> {
    p[k].as_str().filter(|s| !s.is_empty()).map(PathBuf::from)
}

/// The mode and request from `mode` and the params JSON.
fn parse(mode: &str, params: &str) -> Result<(Mode, Request), String> {
    let p: Value = serde_json::from_str(params).map_err(|e| format!("params: {e}"))?;
    let project = path_of(&p, "project").ok_or("params: `project` is the saved .viaform path")?;
    let built_on = p["built_on"].as_str().ok_or("params: `built_on` is the build date, YYYY-MM-DD")?.to_string();
    let settings = match p.get("settings").filter(|s| !s.is_null()) {
        Some(s) => Some(serde_json::from_value::<Settings>(s.clone()).map_err(|e| format!("settings: {e}"))?),
        None => None,
    };
    let mode = match mode {
        "check" => Mode::Check,
        "build" => Mode::Build,
        "verify" => Mode::Verify(path_of(&p, "bundle").ok_or("params: `bundle` is the bundle folder to verify")?),
        other => return Err(format!("unknown mode \"{other}\": check, build or verify")),
    };
    Ok((mode, Request { project, renders: path_of(&p, "renders"), out: path_of(&p, "out"), built_on, settings }))
}

/// Starts a Make job. `mode` is `check`, `build` or `verify`; `params_json` is
/// `{project, renders?, out?, built_on, settings?, bundle?}`. With a pipeline and mode `build`,
/// the job is also a `make.bundle` job. Null with `*error` set (`{"error", "code"}`) on bad
/// params.
///
/// # Safety
/// `mode` and `params_json` are null or NUL-terminated strings; `flow` is null or a live
/// pipeline; `error` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vf_make_start(mode: *const c_char, params_json: *const c_char, flow: *mut VfFlow, error: *mut *mut c_char) -> *mut VfMakeJob {
    // SAFETY: per the contract above.
    let (mode, params, flow) = unsafe { (text(mode), text(params_json), flow.as_mut()) };
    let set_error = |m: &str| {
        if !error.is_null() {
            // SAFETY: `error` is writable, per the contract above.
            unsafe { *error = out(&json!({"error": m, "code": "invalid_params"})) };
        }
    };
    let parsed = guard(Err("the Make job stopped on its params".to_string()), || parse(mode.unwrap_or(""), params.unwrap_or("")));
    let (mode, req) = match parsed {
        Ok(x) => x,
        Err(e) => {
            set_error(&e);
            return std::ptr::null_mut();
        }
    };
    guard(std::ptr::null_mut(), move || {
        let building = mode == Mode::Build;
        let job = MakeJob::start(mode, req);
        if building
            && let Some(f) = flow
            && let Ok(id) = f.flow.job_start(viaform_make::revisions::BUNDLE, "Packaging", "Make bundle", now())
        {
            let _ = f.flow.attach(id, Box::new(job.worker()));
        }
        Box::into_raw(Box::new(VfMakeJob { job, result: None }))
    })
}

/// `{state: running|done|failed|cancelled, done, total, label, error}`.
///
/// # Safety
/// `job` is null or a live job.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vf_make_poll(job: *const VfMakeJob) -> *mut c_char {
    // SAFETY: a null or live job, per the contract above.
    let Some(j) = (unsafe { job.as_ref() }) else { return out(&json!({"error": "no job", "code": "invalid_params"})) };
    out(&guard(json!({"error": "the Make job stopped", "code": "internal"}), || serde_json::to_value(j.job.poll()).unwrap_or(Value::Null)))
}

/// Asks the job to stop; it ends soon as `cancelled` and removes its partial folder.
///
/// # Safety
/// `job` is null or a live job.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vf_make_cancel(job: *mut VfMakeJob) {
    // SAFETY: a null or live job, per the contract above.
    if let Some(j) = unsafe { job.as_ref() } {
        j.job.cancel();
    }
}

/// `{"ok": report | verify}` once the job ended, else `{"error", "code"}`: `running` while it
/// runs, `cancelled` after a stop, `failed` with the reason.
///
/// # Safety
/// `job` is null or a live job.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vf_make_finish(job: *mut VfMakeJob) -> *mut c_char {
    // SAFETY: a null or live job, per the contract above.
    let Some(j) = (unsafe { job.as_mut() }) else { return out(&json!({"error": "no job", "code": "invalid_params"})) };
    out(&guard(json!({"error": "the Make job stopped", "code": "internal"}), || {
        if j.result.is_none() {
            j.result = j.job.take();
        }
        match &j.result {
            None => json!({"error": "The Make job is still running", "code": "running"}),
            Some(Ok(v)) => json!({"ok": v}),
            Some(Err(e)) if e == viaform_make::CANCELLED => json!({"error": "The Make job was stopped", "code": "cancelled"}),
            Some(Err(e)) => json!({"error": e, "code": "failed"}),
        }
    }))
}

/// Stops the job if it still runs, waits for its thread, frees it.
///
/// # Safety
/// `job` is null or came from `vf_make_start`, and is not used afterwards.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vf_make_free(job: *mut VfMakeJob) {
    if !job.is_null() {
        // SAFETY: `job` came from `Box::into_raw` in `vf_make_start`.
        drop(unsafe { Box::from_raw(job) });
    }
}

/// `{"ok": settings}` from the project's `make.json`, the defaults when it has none.
///
/// # Safety
/// `project` is null or a NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vf_make_settings_read(project: *const c_char) -> *mut c_char {
    // SAFETY: per the contract above.
    let Some(project) = (unsafe { text(project) }) else { return out(&json!({"error": "no project path", "code": "invalid_params"})) };
    out(&guard(json!({"error": "could not read make.json", "code": "internal"}), || match viaform_make::settings::read_from(Path::new(project)) {
        Ok(s) => json!({"ok": s.unwrap_or_default()}),
        Err(e) => json!({"error": e, "code": "io"}),
    }))
}

/// The last step of a whole-project save (`viaform_core::project::finish_save`): moves the
/// project written at `staging` onto `dest` with one rename, every entry of `source` (null for
/// none) the save did not write carried along, except those `drop_json` (a JSON array of entry
/// names, a trailing `/` naming a folder) names. `staging` is removed either way.
/// `{"ok": {"saved", "carried"}}` or `{"error", "code"}`.
///
/// # Safety
/// Every argument is null or a NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vf_project_finish_save(staging: *const c_char, source: *const c_char, dest: *const c_char, drop_json: *const c_char) -> *mut c_char {
    // SAFETY: per the contract above.
    let (staging, source, dest, drop_json) = unsafe { (text(staging), text(source), text(dest), text(drop_json)) };
    let (Some(staging), Some(dest)) = (staging, dest) else { return out(&json!({"error": "no staging or destination path", "code": "invalid_params"})) };
    out(&guard(json!({"error": "the project could not be moved into place", "code": "internal"}), || {
        let drop: Vec<String> = match drop_json.filter(|d| !d.trim().is_empty()).map(serde_json::from_str).transpose() {
            Ok(d) => d.unwrap_or_default(),
            Err(e) => return json!({"error": format!("drop: {e}"), "code": "invalid_params"}),
        };
        let drop: Vec<&str> = drop.iter().map(String::as_str).collect();
        match viaform_core::project::finish_save(Path::new(staging), source.map(Path::new), Path::new(dest), &drop) {
            Ok(v) => json!({"ok": v}),
            Err(e) => json!({"error": e, "code": "io"}),
        }
    }))
}

/// Writes `settings_json` into the project as `make.json`, keeping every other entry.
/// `{"ok": true}` or `{"error", "code"}`.
///
/// # Safety
/// `project` and `settings_json` are null or NUL-terminated strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vf_make_settings_write(project: *const c_char, settings_json: *const c_char) -> *mut c_char {
    // SAFETY: per the contract above.
    let (Some(project), Some(s)) = (unsafe { text(project) }, unsafe { text(settings_json) }) else {
        return out(&json!({"error": "no project path or settings", "code": "invalid_params"}));
    };
    out(&guard(json!({"error": "could not write make.json", "code": "internal"}), || {
        let settings: Settings = match serde_json::from_str(s) {
            Ok(v) => v,
            Err(e) => return json!({"error": format!("settings: {e}"), "code": "invalid_params"}),
        };
        if let Err(e) = settings.validate() {
            return json!({"error": e, "code": "invalid_params"});
        }
        match viaform_make::settings::write_into(Path::new(project), &settings) {
            Ok(()) => json!({"ok": true}),
            Err(e) => json!({"error": e, "code": "io"}),
        }
    }))
}

#[cfg(test)]
mod tests {
    use std::ffi::{CStr, CString};
    use std::time::{Duration, Instant};

    use super::*;

    fn take(p: *mut c_char) -> Value {
        assert!(!p.is_null());
        // SAFETY: a string this module returned.
        let v = serde_json::from_str(unsafe { CStr::from_ptr(p) }.to_str().unwrap()).unwrap();
        // SAFETY: freed once.
        unsafe { crate::sc_string_free(p) };
        v
    }

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("vf-ffi-make-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// A saved project with one box.
    fn project(dir: &Path) -> PathBuf {
        let mut ws = viaform_core::Workspace::default();
        ws.cad_execute("solid.box", &json!({"length": 20, "width": 20, "height": 10, "body_name": "Block"})).unwrap();
        let p = dir.join("Block.viaform");
        viaform_core::project::save(&mut ws, &p).unwrap();
        p
    }

    #[test]
    fn make_job_registers_on_the_pipeline() {
        let dir = tmp("flow");
        let p = project(&dir);
        let flow = crate::flow::vf_flow_new_sample();
        // SAFETY: a live pipeline.
        let before = unsafe { (*flow).flow.revision(viaform_make::revisions::BUNDLE) };
        let params = CString::new(json!({"project": p, "out": dir.join("bundle"), "built_on": "2026-11-27"}).to_string()).unwrap();
        let mode = CString::new("build").unwrap();
        let mut err: *mut c_char = std::ptr::null_mut();
        // SAFETY: valid strings, a live pipeline, a writable error.
        let job = unsafe { vf_make_start(mode.as_ptr(), params.as_ptr(), flow, &mut err) };
        assert!(!job.is_null(), "{:?}", if err.is_null() { Value::Null } else { take(err) });
        // SAFETY: a live pipeline.
        let state = unsafe { (*flow).flow.state() };
        let job_id = state["jobs"].as_array().unwrap().iter().find(|j| j["artifact"] == "make.bundle").and_then(|j| j["id"].as_u64()).expect("a make.bundle job");
        let t = Instant::now();
        loop {
            // SAFETY: a live pipeline.
            let ended = take(unsafe { crate::flow::vf_flow_tick(flow) });
            if ended["ended"].as_array().unwrap().iter().any(|e| e.as_u64() == Some(job_id)) {
                break;
            }
            assert!(t.elapsed() < Duration::from_secs(60), "the job never ended");
            std::thread::sleep(Duration::from_millis(20));
        }
        // SAFETY: a live pipeline.
        assert_eq!(unsafe { (*flow).flow.revision(viaform_make::revisions::BUNDLE) }, before + 1);
        // SAFETY: a live job.
        let fin = take(unsafe { vf_make_finish(job) });
        assert_eq!(fin["ok"]["errors"], 0, "{fin}");
        // SAFETY: a live job: the second answer is the same.
        assert_eq!(take(unsafe { vf_make_finish(job) }), fin);
        // SAFETY: freed once.
        unsafe {
            vf_make_free(job);
            crate::flow::vf_flow_free(flow);
        }
    }

    #[test]
    fn bad_params_answer_an_error() {
        let mode = CString::new("build").unwrap();
        let params = CString::new("{\"project\": \"/x.viaform\"}").unwrap();
        let mut err: *mut c_char = std::ptr::null_mut();
        // SAFETY: valid strings, a writable error.
        let job = unsafe { vf_make_start(mode.as_ptr(), params.as_ptr(), std::ptr::null_mut(), &mut err) };
        assert!(job.is_null());
        let e = take(err);
        assert!(e["error"].as_str().unwrap().contains("built_on"), "{e}");
    }

    #[test]
    fn settings_round_trip_through_the_bridge() {
        let dir = tmp("settings");
        let p = project(&dir);
        let path = CString::new(p.to_str().unwrap()).unwrap();
        // SAFETY: a valid string.
        let read = take(unsafe { vf_make_settings_read(path.as_ptr()) });
        assert_eq!(read["ok"]["nozzle_mm"], 0.4);
        let mut s = read["ok"].clone();
        s["nozzle_mm"] = json!(0.6);
        s["printer"] = json!("Bench 220");
        let text = CString::new(s.to_string()).unwrap();
        // SAFETY: valid strings.
        assert_eq!(take(unsafe { vf_make_settings_write(path.as_ptr(), text.as_ptr()) }), json!({"ok": true}));
        // SAFETY: a valid string.
        assert_eq!(take(unsafe { vf_make_settings_read(path.as_ptr()) })["ok"], s);
        s["nozzle_mm"] = json!(0);
        let bad = CString::new(s.to_string()).unwrap();
        // SAFETY: valid strings.
        let e = take(unsafe { vf_make_settings_write(path.as_ptr(), bad.as_ptr()) });
        assert_eq!(e["code"], "invalid_params", "{e}");
    }
}
