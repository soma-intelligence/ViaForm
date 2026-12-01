//! `viaform-compat evidence`: records a check that ran outside ViaForm (a firmware test run, a
//! board check) as evidence on the versions of the items it covered, then commits the project.
//!
//! ```text
//! viaform-compat evidence --project <p.viaform> --history <dir> --check <id> \
//!     --items <a,b> --result pass|fail [--number k=v]...
//! ```
//!
//! Prints the new commit id and exits 0. On any problem it prints the reason on stderr and
//! exits 2.

use std::collections::BTreeMap;
use std::path::PathBuf;

use viaform_compat::model::{version_ref, Evidence, Outcome};
use viaform_compat::Entries;
use viaform_core::compat::{record, zipio};

const USAGE: &str = "usage: viaform-compat evidence --project <p.viaform> --history <dir> --check <id> --items <a,b> --result pass|fail [--number k=v]...";

struct Args {
    project: PathBuf,
    history: PathBuf,
    check: String,
    items: Vec<String>,
    result: Outcome,
    numbers: BTreeMap<String, f64>,
}

fn parse(args: &[String]) -> Result<Args, String> {
    if args.first().map(String::as_str) != Some("evidence") {
        return Err(USAGE.into());
    }
    let (mut project, mut history, mut check, mut items, mut result) = (None, None, None, None, None);
    let mut numbers = BTreeMap::new();
    let mut i = 1;
    while i < args.len() {
        let flag = args[i].as_str();
        let value = args.get(i + 1).ok_or_else(|| format!("{flag} needs a value\n{USAGE}"))?;
        match flag {
            "--project" => project = Some(PathBuf::from(value)),
            "--history" => history = Some(PathBuf::from(value)),
            "--check" => check = Some(value.clone()),
            "--items" => items = Some(value.split(',').map(str::trim).filter(|s| !s.is_empty()).map(String::from).collect::<Vec<_>>()),
            "--result" => {
                result = Some(match value.as_str() {
                    "pass" => Outcome::Pass,
                    "fail" => Outcome::Fail,
                    other => return Err(format!("--result must be pass or fail, not {other:?}")),
                })
            }
            "--number" => {
                let (k, v) = value.split_once('=').ok_or_else(|| format!("--number wants k=v, not {value:?}"))?;
                let n: f64 = v.parse().map_err(|_| format!("--number {k}: {v:?} is not a number"))?;
                if !n.is_finite() {
                    return Err(format!("--number {k}: {v:?} is not a finite number"));
                }
                numbers.insert(k.to_string(), n);
            }
            other => return Err(format!("unknown option {other:?}\n{USAGE}")),
        }
        i += 2;
    }
    let need = |what: &str| format!("{what} is required\n{USAGE}");
    let items = items.ok_or_else(|| need("--items"))?;
    if items.is_empty() {
        return Err("--items names no item".into());
    }
    Ok(Args {
        project: project.ok_or_else(|| need("--project"))?,
        history: history.ok_or_else(|| need("--history"))?,
        check: check.ok_or_else(|| need("--check"))?,
        items,
        result: result.ok_or_else(|| need("--result"))?,
        numbers,
    })
}

fn run(args: &[String]) -> Result<String, String> {
    let a = parse(args)?;
    let files = zipio::read_entries(&a.project)?;
    let entries = Entries::from_files(&files)?;
    let mut inputs = Vec::new();
    for id in &a.items {
        let state = entries.states.get(id).ok_or_else(|| format!("item {id:?} has no version in the project: save it with its compat stage first"))?;
        inputs.push(version_ref(id, &state.source_hash));
    }
    inputs.sort();
    inputs.dedup();
    let date = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    let mut added = Entries::default();
    added.add_evidence(Evidence { check: a.check.clone(), inputs, result: a.result, numbers: a.numbers, tool: "viaform-compat".into(), date });
    let mut out = viaform_history::Snapshot::new();
    added.write_files(&mut out);
    zipio::write_entries(&a.project, &out, &[])?;
    let commit = record::record(&a.project, &a.history, &format!("Evidence {}", a.check), "")?;
    Ok(commit.unwrap_or_else(|| "unchanged".into()))
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(commit) => println!("{commit}"),
        Err(e) => {
            eprintln!("viaform-compat: {e}");
            std::process::exit(2);
        }
    }
}
