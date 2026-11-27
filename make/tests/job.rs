mod fixture;

use std::time::{Duration, Instant};

use fixture::{Fixture, tmp};
use viaform_make::{MakeJob, Mode, Request};

fn wait(job: &MakeJob, state: &str) -> viaform_make::JobPoll {
    let t = Instant::now();
    loop {
        let p = job.poll();
        if p.state != "running" {
            assert_eq!(p.state, state, "{p:?}");
            return p;
        }
        assert!(t.elapsed() < Duration::from_secs(60), "the job did not end: {p:?}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn a_build_job_reports_progress_and_finishes_with_the_report() {
    let p = fixture::project(&tmp("job-build"), Fixture::all());
    let out = tmp("job-build-out").join("bundle");
    let job = MakeJob::start(Mode::Build, Request { project: p, renders: None, out: Some(out.clone()), built_on: "2026-11-27".into(), settings: None });
    let poll = wait(&job, "done");
    assert_eq!(poll.done, poll.total);
    assert!(poll.total > 2);
    let v = job.take().unwrap().unwrap();
    assert_eq!(v["errors"], 0);
    assert!(job.take().is_none(), "the result is given once");
    assert!(out.join("manifest.json").exists());
}

#[test]
fn cancelling_a_job_removes_the_partial_folder() {
    let p = fixture::project(&tmp("job-cancel"), Fixture::all());
    let out = tmp("job-cancel-out").join("bundle");
    let job = MakeJob::start(Mode::Build, Request { project: p, renders: None, out: Some(out.clone()), built_on: "2026-11-27".into(), settings: None });
    job.cancel();
    wait(&job, "cancelled");
    assert_eq!(job.take(), Some(Err("cancelled".to_string())));
    assert!(!out.exists());
    assert!(!std::path::PathBuf::from(format!("{}.part", out.display())).exists());
}

#[test]
fn a_verify_job_answers_the_comparison() {
    let p = fixture::project(&tmp("job-verify"), Fixture { bom: true, ..Fixture::default() });
    let out = tmp("job-verify-out").join("bundle");
    let req = Request { project: p, renders: None, out: Some(out.clone()), built_on: "2026-11-27".into(), settings: None };
    viaform_make::build(&req, &mut |_, _, _| true).unwrap();
    let job = MakeJob::start(Mode::Verify(out), req);
    wait(&job, "done");
    let v = job.take().unwrap().unwrap();
    assert_eq!(v["same"], true, "{v}");
}
