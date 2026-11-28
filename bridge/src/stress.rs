//! Stress tests as jobs for the Swift app (`viaform_core::stress::StressJob`): start a test on a
//! part's mesh on its own thread, poll it, cancel it, read its report and its stress fields on
//! the part's vertices, write the report and pictures, pick a face. Every string returned here
//! is freed with `sc_string_free`, every mesh with `vf_generate_mesh_free`.

use std::ffi::c_char;

use serde_json::{Value, json};
use viaform_core::stress::{self, StressJob};

use super::generate::{VfGenMesh, mesh_in, mesh_out};
use super::{guard, link_reply, out, text};

pub struct VfStressJob {
    job: StressJob,
}

/// Starts a stress test on the mesh (flat arrays, or null with a `sample` or `mesh_path` in the
/// request). Null when it does not start; `error` (when not null) then receives `{"error"}`.
///
/// # Safety
/// The arrays hold `3 * vertex_count` floats and `index_count` indices, or are null; `request`
/// is a NUL-terminated string; `error` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vf_stress_start(positions: *const f32, vertex_count: u64, indices: *const u32, index_count: u64, request: *const c_char, error: *mut *mut c_char) -> *mut VfStressJob {
    // SAFETY: per the contract above.
    let (mesh, request) = unsafe { (mesh_in(positions, vertex_count, indices, index_count), text(request)) };
    let r = guard(Err("the engine stopped on this stress test".to_string()), || {
        let v: Value = serde_json::from_str(request.ok_or("no request")?).map_err(|e| format!("request: {e}"))?;
        StressJob::start(&v, mesh)
    });
    match r {
        Ok(job) => Box::into_raw(Box::new(VfStressJob { job })),
        Err(e) => {
            if !error.is_null() {
                // SAFETY: the caller passes writable storage or null.
                unsafe { *error = out(&json!({"error": e})) };
            }
            std::ptr::null_mut()
        }
    }
}

/// `{running, stage, case, cases, fraction, seconds}`; never waits.
///
/// # Safety
/// `job` is a live job.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vf_stress_progress(job: *const VfStressJob) -> *mut c_char {
    // SAFETY: the caller passes a live job.
    let Some(j) = (unsafe { job.as_ref() }) else { return out(&json!({"error": "no job"})) };
    out(&guard(json!({"error": "progress"}), || j.job.progress()))
}

/// Asks the test to stop after its current solve.
///
/// # Safety
/// `job` is a live job.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vf_stress_cancel(job: *const VfStressJob) {
    // SAFETY: the caller passes a live job.
    if let Some(j) = unsafe { job.as_ref() } {
        j.job.cancel();
    }
}

/// Waits, then `{"ok": report}` or `{"error"}` ("cancelled" when stopped).
///
/// # Safety
/// `job` is a live job.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vf_stress_report(job: *const VfStressJob) -> *mut c_char {
    // SAFETY: the caller passes a live job.
    let Some(j) = (unsafe { job.as_ref() }) else { return out(&json!({"error": "no job"})) };
    link_reply(guard(Err("the engine stopped on this stress test".into()), || j.job.report()))
}

/// Waits, then the part's mesh with a field per vertex in `stress`: `field` 0 von Mises (MPa),
/// 1 utilisation (1 / safety factor); `case` an index or -1 for the worst over the cases. Null
/// when the test failed.
///
/// # Safety
/// `job` is a live job.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vf_stress_field(job: *const VfStressJob, case: i64, field: u32) -> *mut VfGenMesh {
    // SAFETY: the caller passes a live job.
    let Some(j) = (unsafe { job.as_ref() }) else { return std::ptr::null_mut() };
    match guard(Err(String::new()), || j.job.field(usize::try_from(case).ok(), field)) {
        Ok(m) => mesh_out(m, 0, 0, 0),
        Err(_) => std::ptr::null_mut(),
    }
}

/// Writes the report JSON and the safety and von Mises pictures (PNG) into the folder `dir`:
/// `{"ok": [paths]}` or `{"error"}`.
///
/// # Safety
/// `job` is a live job; `dir` a NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vf_stress_write(job: *const VfStressJob, dir: *const c_char) -> *mut c_char {
    // SAFETY: the caller passes a live job and a string.
    let (Some(j), Some(d)) = (unsafe { job.as_ref() }, unsafe { text(dir) }) else { return out(&json!({"error": "no job or folder"})) };
    link_reply(guard(Err("the engine stopped writing the report".into()), || j.job.write(std::path::Path::new(d))))
}

/// Cancels a running test and frees the handle.
///
/// # Safety
/// `job` is null or a live job, freed once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vf_stress_free(job: *mut VfStressJob) {
    if !job.is_null() {
        // SAFETY: from `vf_stress_start`.
        let b = unsafe { Box::from_raw(job) };
        b.job.cancel();
        drop(b);
    }
}

/// The material presets: `[{name, e_xy, e_z, nu_xy, nu_z, g_z, density, yield_xy, yield_z,
/// shear_z, source}]`.
#[unsafe(no_mangle)]
pub extern "C" fn vf_stress_materials() -> *mut c_char {
    out(&guard(json!([]), stress::materials))
}

/// A built-in sample part ("bracket", "bar") as a mesh; null when there is none.
///
/// # Safety
/// `name` is a NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vf_stress_sample(name: *const c_char) -> *mut VfGenMesh {
    // SAFETY: NUL-terminated string.
    let Some(n) = (unsafe { text(name) }) else { return std::ptr::null_mut() };
    match guard(None, || stress::sample(n)) {
        Some(m) => mesh_out(m, 0, 0, 0),
        None => std::ptr::null_mut(),
    }
}

/// The triangles of the face picked at `point` (xyz, mesh frame): connected triangles whose
/// normal is within `angle` degrees of the picked one. `{"ok": [triangle indices]}`.
///
/// # Safety
/// The arrays are as in `vf_stress_start`; `point` holds three doubles.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vf_stress_pick_face(positions: *const f32, vertex_count: u64, indices: *const u32, index_count: u64, point: *const f64, angle: f64) -> *mut c_char {
    if point.is_null() {
        return out(&json!({"error": "no point"}));
    }
    // SAFETY: per the contract above.
    let (mesh, p) = unsafe { (mesh_in(positions, vertex_count, indices, index_count), std::slice::from_raw_parts(point, 3)) };
    let p = [p[0], p[1], p[2]];
    link_reply(guard(Err("the engine stopped picking".into()), || Ok(json!(stress::pick_face(&mesh, p, angle)))))
}
