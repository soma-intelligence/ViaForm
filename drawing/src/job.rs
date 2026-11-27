//! The background update: views computed on their own thread with progress and a Stop that keeps
//! the last good views. The design is read on the caller's thread (the `Session` is not shared);
//! the job prepares the bodies when needed and computes each stale view.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use solidcraft_engine::geom::drawing_view::Scale;

use crate::engine::{Cached, Prep};
use crate::error::{DrawError, Result};
use crate::model::View;
use crate::source::BodySet;
use crate::views;

/// One view to compute: the view, the scale it is drawn at and its settings signature.
pub struct JobView {
    pub view: View,
    pub scale: Scale,
    pub sig: String,
    pub parent: Option<views::ParentCtx>,
}

/// What a finished job hands to [`crate::Draw::finish_update`].
pub struct UpdateDone {
    pub prep: Prep,
    pub lines: Vec<(String, Cached)>,
    /// Views left as they were because a body they name is gone: (view id, why, settings
    /// signature).
    pub orphaned: Vec<(String, String, String)>,
}

/// The state of a job.
pub struct JobPoll {
    pub done: u64,
    pub total: u64,
    pub label: String,
    /// The result, handed out once: the first poll after the job ends takes it.
    pub finished: Option<Result<UpdateDone>>,
}

struct Shared {
    done: AtomicU64,
    total: AtomicU64,
    cancel: AtomicBool,
    label: Mutex<String>,
    finished: Mutex<Option<Result<UpdateDone>>>,
}

/// A running update. Dropping it cancels it and waits for the thread.
pub struct UpdateJob {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

/// Where the job starts from: the body set read at the new revision and, when the design and the
/// bodies did not move, the bodies already prepared.
pub enum JobSource {
    Ready(Prep),
    Read { set: BodySet, also: Vec<String> },
}

impl UpdateJob {
    pub fn start(source: JobSource, todo: Vec<JobView>) -> UpdateJob {
        let shared = Arc::new(Shared {
            done: AtomicU64::new(0),
            total: AtomicU64::new(todo.len() as u64),
            cancel: AtomicBool::new(false),
            label: Mutex::new(String::from("Reading the design")),
            finished: Mutex::new(None),
        });
        let sh = shared.clone();
        let thread = std::thread::Builder::new()
            .name("viaform-drawing-update".into())
            .spawn(move || {
                let r = run(&sh, source, todo);
                *sh.finished.lock().unwrap_or_else(|e| e.into_inner()) = Some(r);
            })
            .ok();
        if thread.is_none() {
            *shared.finished.lock().unwrap_or_else(|e| e.into_inner()) = Some(Err(DrawError::io("the update thread could not start")));
        }
        UpdateJob { shared, thread }
    }

    pub fn poll(&self) -> JobPoll {
        let finished = self.shared.finished.lock().unwrap_or_else(|e| e.into_inner()).take();
        JobPoll {
            done: self.shared.done.load(Ordering::Acquire),
            total: self.shared.total.load(Ordering::Acquire),
            label: self.shared.label.lock().unwrap_or_else(|e| e.into_inner()).clone(),
            finished,
        }
    }

    /// Asks the job to stop; it ends soon with a `cancelled` error.
    pub fn cancel(&self) {
        self.shared.cancel.store(true, Ordering::Release);
    }
}

impl Drop for UpdateJob {
    fn drop(&mut self) {
        self.cancel();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn run(sh: &Shared, source: JobSource, todo: Vec<JobView>) -> Result<UpdateDone> {
    let cancel = || sh.cancel.load(Ordering::Acquire);
    let set_label = |s: String| *sh.label.lock().unwrap_or_else(|e| e.into_inner()) = s;
    let prep = match source {
        JobSource::Ready(p) => p,
        JobSource::Read { set, also } => {
            set_label("Preparing the bodies".into());
            let prepared = crate::hidden::prepare(&set, &cancel)?;
            Prep { rev: set.revision, also, set: Arc::new(set), prepared: Arc::new(prepared) }
        }
    };
    let total = todo.len();
    let mut lines = Vec::with_capacity(total);
    let mut orphaned = Vec::new();
    for (i, jv) in todo.into_iter().enumerate() {
        if cancel() {
            return Err(DrawError::cancelled());
        }
        set_label(format!("Updating views {} of {total}", i + 1));
        if let Some(why) = views::orphaned_by(&jv.view, jv.parent.as_ref(), &prep.set) {
            orphaned.push((jv.view.id.clone(), why, jv.sig));
            sh.done.store(i as u64 + 1, Ordering::Release);
            continue;
        }
        let l = views::compute_view(&jv.view, jv.parent.as_ref(), &prep.set, &prep.prepared, &jv.scale, &cancel)?;
        lines.push((jv.view.id.clone(), Cached { rev: prep.rev, sig: jv.sig, lines: l }));
        sh.done.store(i as u64 + 1, Ordering::Release);
    }
    if cancel() {
        return Err(DrawError::cancelled());
    }
    set_label(format!("Updated {total} views"));
    Ok(UpdateDone { prep, lines, orphaned })
}
