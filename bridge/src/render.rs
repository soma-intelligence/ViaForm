//! Render job hosts for design sessions: the native CPU image worker and the Metal GPU path
//! tracer, which SolidCraft leaves to the application to install.
//!
//! One CPU host serves every session of the process (the engine's rule: one worker, at most two
//! queued inputs across documents). The GPU path tracer opens its own Metal device, which takes
//! a moment, so it is set up once on a background thread and registered on each session when it
//! is ready. `vf_render_install` is idempotent: the app calls it on every queue tick.

use std::ffi::c_char;
use std::panic::catch_unwind;
use std::sync::{Mutex, OnceLock};

use serde_json::{Value, json};
use solidcraft_engine::render::job::{CpuHost, ImageHost};

use crate::{ScSession, guard, out};

/// The GPU path tracer's setup, shared by every session.
enum GpuSetup {
    Preparing,
    Ready(ImageHost),
    Failed(String),
}

fn cpu_host() -> &'static Result<CpuHost, String> {
    static CPU: OnceLock<Result<CpuHost, String>> = OnceLock::new();
    CPU.get_or_init(|| CpuHost::for_platform().map_err(|e| e.to_string()))
}

fn open_gpu() -> Result<ImageHost, String> {
    match catch_unwind(solidcraft_gpu::path::host) {
        Ok(Ok(host)) => Ok(host),
        Ok(Err(e)) => Err(e.to_string()),
        Err(_) => Err("the GPU path tracer stopped while it was set up".into()),
    }
}

fn gpu_setup() -> &'static Mutex<GpuSetup> {
    static GPU: OnceLock<Mutex<GpuSetup>> = OnceLock::new();
    GPU.get_or_init(|| {
        let spawned = std::thread::Builder::new().name("viaform-gpu-path".into()).spawn(|| {
            let state = match open_gpu() {
                Ok(host) => GpuSetup::Ready(host),
                Err(e) => GpuSetup::Failed(if e.is_empty() { "the GPU path tracer is not available".into() } else { e }),
            };
            // The lock is created before this thread runs its first line: get_or_init returns first.
            if let Ok(mut slot) = gpu_setup().lock() {
                *slot = state;
            }
        });
        Mutex::new(match spawned {
            Ok(_) => GpuSetup::Preparing,
            Err(e) => GpuSetup::Failed(format!("could not start the GPU setup thread: {e}")),
        })
    })
}

fn install(s: &mut ScSession) -> Value {
    let mut reply = json!({});
    let mut errors: Vec<String> = Vec::new();
    match cpu_host() {
        Ok(host) => {
            let installed = s.session.render_job_host().is_some() || s.session.set_render_job_host(Some(host.clone())).map_err(|e| errors.push(e.to_string())).is_ok();
            reply["cpu"] = json!(if installed { "ready" } else { "failed" });
        }
        Err(e) => {
            reply["cpu"] = json!("failed");
            errors.push(e.clone());
        }
    }
    let gpu = match gpu_setup().lock() {
        Ok(state) => match &*state {
            GpuSetup::Preparing => "preparing",
            GpuSetup::Ready(host) => match s.session.register_render_job_host(host.clone()) {
                Ok(()) => "ready",
                Err(e) => {
                    errors.push(e.to_string());
                    "failed"
                }
            },
            GpuSetup::Failed(e) => {
                errors.push(e.clone());
                "failed"
            }
        },
        Err(_) => {
            errors.push("the GPU setup state is unavailable".into());
            "failed"
        }
    };
    reply["gpu"] = json!(gpu);
    if !errors.is_empty() {
        reply["error"] = json!(errors.join("; "));
    }
    reply
}

/// Installs the CPU image worker on the session (once) and registers the GPU path tracer when
/// its setup has finished. Answers `{"cpu": "ready"|"failed", "gpu": "preparing"|"ready"|
/// "failed", "error"?: text}`; the string is freed with `sc_string_free`.
///
/// # Safety
/// `s` is a live session from `sc_session_new`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vf_render_install(s: *mut ScSession) -> *mut c_char {
    // SAFETY: the caller passes a live session.
    let Some(s) = (unsafe { s.as_mut() }) else { return out(&json!({"cpu": "failed", "gpu": "failed", "error": "no session"})) };
    let reply = guard(json!({"cpu": "failed", "gpu": "failed", "error": "the render host setup stopped"}), || install(s));
    out(&reply)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ sc_execute, sc_session_free, sc_session_new, sc_string_free};
    use serde_json::{Value, json};
    use std::ffi::{CStr, CString};
    use std::path::PathBuf;
    use std::time::{Duration, Instant};

    fn take(r: *mut std::ffi::c_char) -> Value {
        // SAFETY: `r` came from this library and is NUL-terminated.
        let v = serde_json::from_str(unsafe { CStr::from_ptr(r) }.to_str().unwrap()).unwrap();
        // SAFETY: returned by this library, freed once.
        unsafe { sc_string_free(r) };
        v
    }

    fn try_exec(s: *mut ScSession, id: &str, p: Value) -> Result<Value, Value> {
        let (id, p) = (CString::new(id).unwrap(), CString::new(p.to_string()).unwrap());
        // SAFETY: live session and NUL-terminated strings.
        let v = take(unsafe { sc_execute(s, id.as_ptr(), p.as_ptr()) });
        match v.get("ok") {
            Some(ok) => Ok(ok.clone()),
            None => Err(v["error"].clone()),
        }
    }

    fn exec(s: *mut ScSession, id: &str, p: Value) -> Value {
        try_exec(s, id, p.clone()).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
    }

    fn install(s: *mut ScSession) -> Value {
        // SAFETY: live session.
        take(unsafe { vf_render_install(s) })
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("viaform-render-{tag}-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Polls `render.status` until the phase is terminal; prints phase changes when `log` is set.
    fn wait(s: *mut ScSession, job: &Value, limit: Duration, log: bool) -> (Value, Duration) {
        let start = Instant::now();
        let mut last = String::new();
        loop {
            let st = exec(s, "render.status", json!({"job": job}));
            let phase = st["progress"]["phase"].as_str().unwrap_or("").to_string();
            if log && phase != last {
                println!("{:8.2} s  {phase}", start.elapsed().as_secs_f64());
                last = phase.clone();
            }
            if matches!(phase.as_str(), "completed" | "failed" | "cancelled") {
                return (st, start.elapsed());
            }
            assert!(start.elapsed() < limit, "render did not finish within {limit:?}: {st}");
            std::thread::sleep(Duration::from_millis(if log { 100 } else { 20 }));
        }
    }

    #[test]
    fn install_gives_a_session_a_cpu_host_and_a_small_render_completes_and_exports() {
        let s = sc_session_new();
        exec(s, "solid.box", json!({"length": 40, "width": 20, "height": 10}));
        let reply = install(s);
        assert_eq!(reply["cpu"], "ready", "{reply}");
        exec(s, "render.scene", json!({}));
        let started = exec(s, "render.start", json!({"settings": {"width": 64, "height": 48}}));
        let job = started["job"].clone();
        let (st, _) = wait(s, &job, Duration::from_secs(30), false);
        assert_eq!(st["progress"]["phase"], "completed", "{st}");
        assert_eq!(st["frame"]["width"], 64);
        assert_eq!(st["frame"]["height"], 48);
        let dir = temp_dir("small");
        let path = dir.join("a.png");
        exec(s, "render.export", json!({"job": job, "path": path.to_str().unwrap()}));
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
        assert!(try_exec(s, "render.export", json!({"job": job, "path": path.to_str().unwrap()})).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        let _ = std::fs::remove_dir_all(dir);
        // SAFETY: from sc_session_new, freed once.
        unsafe { sc_session_free(s) };
    }

    #[test]
    fn install_is_idempotent_and_shares_one_cpu_host_across_sessions() {
        let (a, b) = (sc_session_new(), sc_session_new());
        for s in [a, b, a, b] {
            let reply = install(s);
            assert_eq!(reply["cpu"], "ready", "{reply}");
            assert!(reply.get("error").is_none_or(|e| reply["gpu"] == "failed" && e.is_string()), "{reply}");
        }
        // SAFETY: from sc_session_new, freed once each.
        unsafe {
            sc_session_free(a);
            sc_session_free(b);
        }
    }

    #[test]
    fn gpu_setup_settles_ready_or_failed_within_sixty_seconds() {
        let s = sc_session_new();
        let start = Instant::now();
        let reply = loop {
            let reply = install(s);
            if reply["gpu"] != "preparing" {
                break reply;
            }
            assert!(start.elapsed() < Duration::from_secs(60), "GPU setup still preparing after 60 s");
            std::thread::sleep(Duration::from_millis(50));
        };
        match reply["gpu"].as_str() {
            Some("ready") => {}
            Some("failed") => assert!(reply["error"].as_str().is_some_and(|e| !e.is_empty()), "{reply}"),
            other => panic!("unexpected gpu state {other:?}: {reply}"),
        }
        // SAFETY: from sc_session_new, freed once.
        unsafe { sc_session_free(s) };
    }

    #[test]
    #[ignore = "acceptance benchmark: run on the target machine, see docs/render-acceptance.md"]
    fn render_3840_by_2160_at_512_samples_finishes_under_three_minutes() {
        let s = sc_session_new();
        exec(s, "solid.box", json!({"length": 40, "width": 20, "height": 10, "center": [0, 0, 5]}));
        exec(s, "solid.cylinder", json!({"radius": 8, "height": 30, "base": [45, 0, 0], "operation": "new"}));
        exec(s, "solid.sphere", json!({"radius": 12, "center": [-45, 0, 12], "operation": "new"}));
        let start = Instant::now();
        let reply = loop {
            let reply = install(s);
            if reply["gpu"] != "preparing" {
                break reply;
            }
            assert!(start.elapsed() < Duration::from_secs(60), "GPU setup still preparing after 60 s");
            std::thread::sleep(Duration::from_millis(50));
        };
        assert_eq!(reply["gpu"], "ready", "the benchmark needs the GPU path tracer: {reply}");
        println!("gpu host ready after {:.2} s", start.elapsed().as_secs_f64());
        exec(s, "render.scene", json!({}));
        let started = exec(
            s,
            "render.start",
            json!({"settings": {"width": 3840, "height": 2160, "job": {"method": "gpu_path", "options": {
                "samples": 512, "max_depth": 8, "tone_map": "aces_fitted", "linear_exr": true}}}}),
        );
        let job = started["job"].clone();
        let (st, took) = wait(s, &job, Duration::from_secs(600), true);
        assert_eq!(st["progress"]["phase"], "completed", "{st}");
        assert_eq!(st["frame"]["width"], 3840);
        assert_eq!(st["frame"]["height"], 2160);
        let seconds = took.as_secs_f64();
        println!("RENDER 3840x2160 512 samples: {seconds:.2} s");
        let dir = temp_dir("bench");
        let (png, exr) = (dir.join("bench.png"), dir.join("bench.exr"));
        exec(s, "render.export", json!({"job": job, "path": png.to_str().unwrap()}));
        exec(s, "render.export", json!({"job": job, "path": exr.to_str().unwrap(), "format": "exr"}));
        let (png_len, exr_len) = (std::fs::metadata(&png).unwrap().len(), std::fs::metadata(&exr).unwrap().len());
        println!("PNG {png_len} bytes, EXR {exr_len} bytes in {}", dir.display());
        assert!(png_len > 0 && exr_len > 0);
        assert!(seconds < 180.0, "took {seconds:.2} s");
        // SAFETY: from sc_session_new, freed once.
        unsafe { sc_session_free(s) };
    }
}
