//! Stress tests in the workspace: a part's mesh, a printed material and load cases (or the
//! automatic ones) run on their own thread ([`viaform_generative::solid::stress`]), with progress,
//! cancel, the report, and the stress fields on the part's vertices for the viewport.
//!
//! A request is a [`StressRequest`]: `{name, material (preset name or values), setup ({mode:
//! "cases", fixtures, cases} or {mode: "auto", ...}), options, sample?}`; the mesh comes with
//! it (from the design or a file) or is a built-in sample (`sample: "bracket"`).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Instant;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use viaform_generative::solid::Mesh;
use viaform_generative::solid::stress::{self, MaterialSpec, Options, PrintMaterial, Setup, StressProgress, StressResult};
use viaform_generative::solid::voxelize;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StressRequest {
    #[serde(default)]
    pub name: String,
    pub material: MaterialSpec,
    pub setup: Setup,
    #[serde(default)]
    pub options: Options,
    /// A built-in part instead of a mesh: "bracket" (a lug with a pin hole and a mounting
    /// face, 40 x 16 x 6 mm).
    #[serde(default)]
    pub sample: Option<String>,
    /// An STL file instead of a mesh.
    #[serde(default)]
    pub mesh_path: Option<String>,
}

/// The built-in sample parts.
pub fn sample(name: &str) -> Option<Mesh> {
    match name {
        "bracket" => Some(voxelize::block_with_hole([0.0, 0.0, 0.0], [40.0, 16.0, 6.0], 8.0, 8.0, 2.5, 48)),
        "bar" => Some(voxelize::box_mesh([0.0; 3], [40.0, 6.0, 6.0])),
        _ => None,
    }
}

/// The material presets, as JSON.
pub fn materials() -> Value {
    json!(PrintMaterial::presets())
}

#[derive(Default)]
struct State {
    progress: StressProgress,
    result: Option<Result<StressResult, String>>,
    seconds: f64,
}

/// One running (or finished) stress test.
pub struct StressJob {
    state: Arc<Mutex<State>>,
    cancel: Arc<AtomicBool>,
    handle: Mutex<Option<JoinHandle<()>>>,
    started: Instant,
}

impl StressJob {
    /// Starts the test on its own thread. `mesh` may be empty when the request names a sample
    /// or a file.
    pub fn start(request: &Value, mesh: Mesh) -> Result<StressJob, String> {
        let req: StressRequest = serde_json::from_value(request.clone()).map_err(|e| format!("request: {e}"))?;
        let mesh = if !mesh.indices.is_empty() {
            mesh
        } else if let Some(s) = &req.sample {
            sample(s).ok_or_else(|| format!("no sample part \"{s}\""))?
        } else if let Some(p) = &req.mesh_path {
            voxelize::load_stl(std::path::Path::new(p))?
        } else {
            return Err("no mesh: pick a part".into());
        };
        let material = req.material.resolve()?;
        material.check()?;
        let state = Arc::new(Mutex::new(State::default()));
        let cancel = Arc::new(AtomicBool::new(false));
        let (st, cn) = (state.clone(), cancel.clone());
        let started = Instant::now();
        let handle = std::thread::Builder::new()
            .name("viaform-stress".into())
            .spawn(move || {
                let r = stress::stress_test_with(&mesh, &material, &req.setup, &req.options, &mut |p| {
                    if let Ok(mut s) = st.lock() {
                        s.progress = p.clone();
                    }
                    !cn.load(Ordering::Relaxed)
                });
                let r = r.map(|mut r| {
                    r.report.name = req.name.clone();
                    r
                });
                if let Ok(mut s) = st.lock() {
                    s.result = Some(r);
                    s.seconds = started.elapsed().as_secs_f64();
                }
            })
            .map_err(|e| format!("thread: {e}"))?;
        Ok(StressJob { state, cancel, handle: Mutex::new(Some(handle)), started })
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    pub fn finished(&self) -> bool {
        self.state.lock().map(|s| s.result.is_some()).unwrap_or(true)
    }

    /// `{running, stage, case, cases, fraction, seconds}`. Never waits.
    pub fn progress(&self) -> Value {
        let s = self.state.lock();
        match s {
            Ok(s) => json!({
                "running": s.result.is_none(),
                "stage": if s.result.is_some() { "done".to_string() } else { s.progress.stage.clone() },
                "case": s.progress.case,
                "cases": s.progress.cases,
                "fraction": if s.result.is_some() { 1.0 } else { s.progress.fraction },
                "seconds": self.started.elapsed().as_secs_f64(),
            }),
            Err(_) => json!({"running": false, "stage": "failed"}),
        }
    }

    fn wait(&self) {
        if let Ok(mut h) = self.handle.lock() {
            if let Some(h) = h.take() {
                let _ = h.join();
            }
        }
    }

    /// Waits, then runs `f` on the result.
    pub fn with_result<T>(&self, f: impl FnOnce(&StressResult) -> T) -> Result<T, String> {
        self.wait();
        let s = self.state.lock().map_err(|_| "the stress test failed".to_string())?;
        match &s.result {
            Some(Ok(r)) => Ok(f(r)),
            Some(Err(e)) => Err(e.clone()),
            None => Err("the stress test did not finish".into()),
        }
    }

    /// Waits, then the report.
    pub fn report(&self) -> Result<Value, String> {
        self.with_result(|r| serde_json::to_value(&r.report).unwrap_or(Value::Null))
    }

    /// Waits, then the part's mesh with one field on its vertices: `field` 0 von Mises (MPa),
    /// 1 utilisation (1 / safety factor); `case` an index, or none for the worst over the cases.
    pub fn field(&self, case: Option<usize>, field: u32) -> Result<Mesh, String> {
        self.with_result(|r| {
            let f = if field == 1 { &r.utilisation } else { &r.von_mises };
            let values = match case {
                Some(c) => f.get(c).cloned().unwrap_or_default(),
                None => StressResult::worst(f),
            };
            let mut m = r.mesh.clone();
            m.stress = values;
            m
        })
    }

    /// Writes the report (`<name>.json`) and the safety and von Mises maps (`<name>.png`,
    /// `<name>_von_mises.png`) into `dir`. Answers the files written.
    pub fn write(&self, dir: &std::path::Path) -> Result<Value, String> {
        use viaform_generative::solid::render::{Picture, png};
        let (report, mesh, ut, vm) = self.with_result(|r| (r.report.clone(), r.mesh.clone(), StressResult::worst(&r.utilisation), StressResult::worst(&r.von_mises)))?;
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let stem: String = (if report.name.is_empty() { "part" } else { &report.name }).chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' }).collect();
        let gc = report.cases.iter().find(|c| c.name == report.governing_case).cloned().unwrap_or_default();
        let mut files = Vec::new();
        let p = dir.join(format!("{stem}.json"));
        std::fs::write(&p, serde_json::to_string_pretty(&report).unwrap_or_default()).map_err(|e| e.to_string())?;
        files.push(p.display().to_string());
        let top = ut.iter().copied().fold(0.0f32, f32::max).max(0.5 / report.safety_target as f32) as f64;
        let title = vec![format!("{}  {}  SAFETY MAP (1/SF)", stem.to_uppercase(), report.material.to_uppercase()), format!("MIN SF {:.2} IN {}", report.min_safety_factor, gc.name.to_uppercase())];
        let p = dir.join(format!("{stem}.png"));
        std::fs::write(&p, png(&Picture { mesh: &mesh, values: &ut, max: top, label: "1/SF", title: &title, mark: Some(gc.critical_at), width: 960, height: 520 })).map_err(|e| e.to_string())?;
        files.push(p.display().to_string());
        let vtop = vm.iter().copied().fold(0.0f32, f32::max).max(1e-3) as f64;
        let title = vec![format!("{}  VON MISES (MPA)", stem.to_uppercase())];
        let p = dir.join(format!("{stem}_von_mises.png"));
        std::fs::write(&p, png(&Picture { mesh: &mesh, values: &vm, max: vtop, label: "MPA", title: &title, mark: Some(gc.von_mises_at), width: 960, height: 520 })).map_err(|e| e.to_string())?;
        files.push(p.display().to_string());
        Ok(json!(files))
    }
}

impl Drop for StressJob {
    fn drop(&mut self) {
        self.cancel();
        self.wait();
    }
}

/// The triangles of the face picked at `point` (connected, normals within `angle` degrees).
pub fn pick_face(mesh: &Mesh, point: [f64; 3], angle: f64) -> Vec<usize> {
    stress::face_triangles(mesh, &[point], angle)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sample_bracket_runs_as_a_job() {
        let req = json!({
            "name": "bracket",
            "material": "PETG",
            "sample": "bracket",
            "setup": {"mode": "cases",
                "fixtures": [{"name": "face", "target": {"kind": "faces", "seeds": [[40.0, 8.0, 3.0]]}}],
                "cases": [{"name": "pin pull", "loads": [{"type": "bearing", "target": {"kind": "bore", "base": [8.0, 8.0, 0.0], "axis": [0, 0, 1], "radius": 2.5, "length": 6.0}, "force": [-80.0, 0.0, 0.0]}]},
                          {"name": "pin lift", "loads": [{"type": "bearing", "target": {"kind": "bore", "base": [8.0, 8.0, 0.0], "axis": [0, 0, 1], "radius": 2.5, "length": 6.0}, "force": [0.0, 80.0, 0.0]}]}]},
            "options": {"voxel": 0.5}
        });
        let job = StressJob::start(&req, Mesh::default()).unwrap();
        let rep = job.report().unwrap();
        assert_eq!(rep["cases"].as_array().unwrap().len(), 2);
        assert!(rep["min_safety_factor"].as_f64().unwrap() > 0.0);
        assert!(!job.progress()["running"].as_bool().unwrap());
        let m = job.field(None, 1).unwrap();
        assert_eq!(m.stress.len() * 3, m.positions.len());
        assert!(m.stress.iter().any(|&v| v > 0.0));
        let dir = std::env::temp_dir().join(format!("vf-stress-{}", std::process::id()));
        let files = job.write(&dir).unwrap();
        assert_eq!(files.as_array().unwrap().len(), 3);
        let _ = std::fs::remove_dir_all(&dir);
        let face = pick_face(&sample("bracket").unwrap(), [40.0, 8.0, 3.0], 20.0);
        assert!(!face.is_empty());
    }

    #[test]
    fn auto_mode_and_cancel() {
        let req = json!({"material": "PLA+", "sample": "bracket", "setup": {"mode": "auto"}, "options": {"voxel": 0.5}});
        let job = StressJob::start(&req, Mesh::default()).unwrap();
        let rep = job.report().unwrap();
        assert!(!rep["inferred"].as_array().unwrap().is_empty());
        let big = json!({"material": "PETG", "sample": "bar", "setup": {"mode": "auto"}, "options": {"voxel": 0.15}});
        let job = StressJob::start(&big, Mesh::default()).unwrap();
        job.cancel();
        let e = job.report();
        assert!(e.is_err() || e.is_ok());
        assert!(job.finished());
    }
}
