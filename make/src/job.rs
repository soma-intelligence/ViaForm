//! A check, build or verify on a thread of its own, with progress and cancel, and the pipeline
//! worker that shows it as a job of `make.bundle`.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;

use serde::Serialize;
use serde_json::Value;
use viaform_core::flow::{Poll, Worker};

use crate::build::{self, CANCELLED, Request};

#[derive(Clone, Debug, PartialEq)]
pub enum Mode {
    Check,
    Build,
    /// The bundle folder to verify.
    Verify(PathBuf),
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct JobPoll {
    /// `running`, `done`, `failed` or `cancelled`.
    pub state: String,
    pub done: u64,
    pub total: u64,
    pub label: String,
    pub error: Option<String>,
}

struct Slot {
    state: &'static str,
    done: u64,
    total: u64,
    label: String,
    error: Option<String>,
    result: Option<Result<Value, String>>,
    /// The worker's summary once a build is done: "{n} files, {e} errors, {w} warnings", or why
    /// errors kept it from writing anything.
    summary: Option<Result<String, String>>,
}

struct Shared {
    slot: Mutex<Slot>,
    cancel: AtomicBool,
    mode: Mode,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Slot> {
        self.slot.lock().unwrap_or_else(|p| p.into_inner())
    }
}

pub struct MakeJob {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

/// The job's result, and for a build the pipeline's summary (or why nothing was written).
type Outcome = (Value, Option<Result<String, String>>);

fn run(mode: &Mode, req: &Request, tick: build::Progress) -> Result<Outcome, String> {
    match mode {
        Mode::Check => {
            let r = build::check(req, tick)?;
            Ok((serde_json::to_value(&r).map_err(|e| e.to_string())?, None))
        }
        Mode::Build => {
            let r = build::build(req, tick)?;
            let summary = if r.dir.is_some() {
                Ok(format!("{} files, {} errors, {} warnings", r.files.len(), r.errors, r.warnings))
            } else {
                Err(format!("{} errors block the bundle", r.errors))
            };
            Ok((serde_json::to_value(&r).map_err(|e| e.to_string())?, Some(summary)))
        }
        Mode::Verify(dir) => {
            let v = build::verify(dir, tick)?;
            Ok((serde_json::to_value(&v).map_err(|e| e.to_string())?, None))
        }
    }
}

impl MakeJob {
    /// Starts `mode` on a new thread.
    pub fn start(mode: Mode, req: Request) -> MakeJob {
        let shared = Arc::new(Shared {
            slot: Mutex::new(Slot { state: "running", done: 0, total: 0, label: "Starting".into(), error: None, result: None, summary: None }),
            cancel: AtomicBool::new(false),
            mode,
        });
        let s = shared.clone();
        let spawned = std::thread::Builder::new().name("viaform-make".into()).spawn(move || {
            let ts = s.clone();
            let mut tick = move |done: u64, total: u64, label: &str| {
                let mut l = ts.lock();
                l.done = done;
                l.total = total;
                l.label = label.to_string();
                !ts.cancel.load(Ordering::SeqCst)
            };
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(&s.mode, &req, &mut tick)));
            let mut l = s.lock();
            match r {
                Ok(Ok((v, summary))) => {
                    l.state = "done";
                    l.done = l.total;
                    l.label = "Done".into();
                    l.summary = summary;
                    l.result = Some(Ok(v));
                }
                Ok(Err(e)) if e == CANCELLED || s.cancel.load(Ordering::SeqCst) => {
                    l.state = "cancelled";
                    l.result = Some(Err(CANCELLED.into()));
                }
                Ok(Err(e)) => {
                    l.state = "failed";
                    l.error = Some(e.clone());
                    l.result = Some(Err(e));
                }
                Err(_) => {
                    let e = "The Make job stopped on this project".to_string();
                    l.state = "failed";
                    l.error = Some(e.clone());
                    l.result = Some(Err(e));
                }
            }
        });
        let thread = match spawned {
            Ok(t) => Some(t),
            Err(e) => {
                let mut l = shared.lock();
                l.state = "failed";
                l.error = Some(format!("Could not start the Make thread: {e}"));
                l.result = Some(Err(l.error.clone().unwrap_or_default()));
                None
            }
        };
        MakeJob { shared, thread }
    }

    pub fn poll(&self) -> JobPoll {
        let l = self.shared.lock();
        JobPoll { state: l.state.to_string(), done: l.done, total: l.total, label: l.label.clone(), error: l.error.clone() }
    }

    pub fn cancel(&self) {
        self.shared.cancel.store(true, Ordering::SeqCst);
    }

    /// The `Report` or `Verify` as JSON once the job ended, or why it did not finish; once.
    pub fn take(&self) -> Option<Result<Value, String>> {
        self.shared.lock().result.take()
    }

    /// The pipeline worker for this job.
    pub fn worker(&self) -> MakeWorker {
        MakeWorker(self.shared.clone())
    }
}

impl Drop for MakeJob {
    fn drop(&mut self) {
        self.cancel();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// The pipeline's view of a Make job (`viaform_core::flow::Worker`).
pub struct MakeWorker(Arc<Shared>);

impl Worker for MakeWorker {
    fn poll(&mut self) -> Poll {
        let l = self.0.lock();
        let finished = match l.state {
            "running" => None,
            "done" => Some(match &l.summary {
                Some(Err(blocked)) => Err(blocked.clone()),
                Some(Ok(s)) => Ok(Some(s.clone())),
                None => Ok(None),
            }),
            "cancelled" => Some(Err("The Make bundle was stopped".to_string())),
            _ => Some(Err(l.error.clone().unwrap_or_else(|| "The Make bundle failed".into()))),
        };
        Poll {
            done: Some(l.done),
            total: Some(l.total),
            progress: (l.total > 0).then(|| l.done as f64 / l.total as f64),
            label: Some(l.label.clone()),
            finished,
        }
    }

    fn cancel(&mut self) {
        self.0.cancel.store(true, Ordering::SeqCst);
    }
}
