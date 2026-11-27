//! Domain "project": the local project history (history), one store per session, opened on a
//! directory. Files travel as text (`{path: content}`).

use std::collections::BTreeMap;

use serde_json::{Map, Value, json};
use viaform_history::{Head, NewCommit, Signature, Snapshot, Store};

use crate::registry::Registry;
use crate::sch::{self, b, i, o, out, s, sess};
use crate::{Cmd, Error, Res, opt_str, req_str, reset, session_of, to_value};

const D: &str = "project";

struct Hist {
    store: Store,
    /// Files staged by `history.snapshot`, committed by `history.commit`.
    staged: Option<Snapshot>,
}

static HISTORY: Registry<Hist> = Registry::new();

fn herr(e: viaform_history::Error) -> Error {
    use viaform_history::Error as E;
    let code = match &e {
        E::NotFound(_) | E::MissingObject(_) => "not_found",
        E::InvalidName(_) => "bad_params",
        _ => "failed",
    };
    Error::new(code, e.to_string())
}

fn files_in(p: &Value) -> Result<Snapshot, Error> {
    let m = p.get("files").and_then(Value::as_object).ok_or_else(|| Error::bad("`files` ({path: text}) is required"))?;
    m.iter()
        .map(|(k, v)| {
            let t = v.as_str().ok_or_else(|| Error::bad(format!("file `{k}`: content must be a string")))?;
            Ok((k.clone(), t.as_bytes().to_vec()))
        })
        .collect()
}

fn files_out(f: &Snapshot) -> Value {
    let mut m = Map::new();
    for (k, v) in f {
        let val = match std::str::from_utf8(v) {
            Ok(t) => json!(t),
            Err(_) => json!({"binary_bytes": v.len()}),
        };
        m.insert(k.clone(), val);
    }
    Value::Object(m)
}

fn head_json(h: &Head) -> Value {
    match h {
        Head::Branch(b) => json!({"branch": b}),
        Head::Detached(id) => json!({"detached": id.to_hex()}),
    }
}

fn need<R>(p: &Value, f: impl FnOnce(&mut Hist) -> Result<R, Error>) -> Result<R, Error> {
    let s = session_of(p);
    HISTORY.get(&s, f).unwrap_or_else(|| Err(Error::new("not_found", format!("no history open in session `{s}`: call history.init"))))
}

pub fn run(id: &str, p: &Value) -> Res {
    match id {
        "history.reset" => reset(&HISTORY, p),
        "history.init" => {
            let path = req_str(p, "path")?;
            let exists = Store::open(path).is_ok();
            let store = if exists {
                Store::open(path).map_err(herr)?
            } else {
                match opt_str(p, "branch") {
                    Some(b) => Store::init_with_branch(path, b),
                    None => Store::init(path),
                }
                .map_err(herr)?
            };
            let head = store.head().map_err(herr)?;
            let commit = store.head_commit().map_err(herr)?.map(|c| c.to_hex());
            HISTORY.put(&session_of(p), Hist { store, staged: None });
            Ok(json!({"path": path, "created": !exists, "head": head_json(&head), "commit": commit}))
        }
        "history.snapshot" => need(p, |h| {
            let files = files_in(p)?;
            let tree = h.store.write_snapshot(&files).map_err(herr)?;
            let n = files.len();
            h.staged = Some(files);
            Ok(json!({"tree": tree.to_hex(), "files": n}))
        }),
        "history.commit" => need(p, |h| {
            let files = match p.get("files") {
                Some(_) => files_in(p)?,
                None => h.staged.clone().ok_or_else(|| Error::bad("no `files` and nothing staged by history.snapshot"))?,
            };
            let new = NewCommit {
                author: Signature::now(opt_str(p, "author").unwrap_or("ViaForm"), opt_str(p, "email").unwrap_or("")),
                message: req_str(p, "message")?.to_string(),
                engine_revision: opt_str(p, "engine_revision").unwrap_or(env!("CARGO_PKG_VERSION")).to_string(),
            };
            let id = h.store.commit(&files, &new).map_err(herr)?;
            h.staged = None;
            Ok(json!({"commit": id.to_hex(), "head": head_json(&h.store.head().map_err(herr)?)}))
        }),
        "history.log" => need(p, |h| {
            let rev = opt_str(p, "rev").unwrap_or("HEAD");
            let limit = p.get("limit").and_then(Value::as_u64).map(|l| l as usize);
            to_value(&h.store.log(rev, limit).map_err(herr)?)
        }),
        "history.branch" => need(p, |h| {
            let created = match opt_str(p, "name") {
                Some(name) => {
                    if p.get("delete").and_then(Value::as_bool) == Some(true) {
                        h.store.delete_branch(name).map_err(herr)?;
                        None
                    } else {
                        Some(h.store.create_branch(name, opt_str(p, "at")).map_err(herr)?.to_hex())
                    }
                }
                None => None,
            };
            Ok(json!({"created": created, "branches": to_value(&h.store.branches().map_err(herr)?)?}))
        }),
        "history.checkout" => need(p, |h| {
            let c = h.store.checkout(req_str(p, "target")?).map_err(herr)?;
            Ok(json!({"commit": c.commit.to_hex(), "head": head_json(&c.head), "files": files_out(&c.files)}))
        }),
        "history.files" => need(p, |h| {
            let f = h.store.files(opt_str(p, "rev").unwrap_or("HEAD")).map_err(herr)?;
            Ok(json!({"files": files_out(&f)}))
        }),
        "history.diff" => need(p, |h| {
            let new = opt_str(p, "new").unwrap_or("HEAD");
            let changes = h.store.diff(req_str(p, "old")?, new).map_err(herr)?;
            Ok(json!({"changes": to_value(&changes)?}))
        }),
        "history.tag" => need(p, |h| {
            if let Some(name) = opt_str(p, "name") {
                h.store.create_tag(name, opt_str(p, "rev").unwrap_or("HEAD")).map_err(herr)?;
            }
            let tags: BTreeMap<String, String> = h.store.tags().map_err(herr)?.into_iter().map(|(k, v)| (k, v.to_hex())).collect();
            Ok(json!({"tags": tags}))
        }),
        _ => Err(Error::unknown(id)),
    }
}

pub fn commands() -> Vec<Cmd> {
    let files = o("{path: text content} of the whole project");
    vec![
        Cmd::new("history.init", D, "Open the history in a directory, creating it (HEAD on main) when there is none.",
            sess(&[("path", s("Directory of the history")), ("branch", s("First branch when created (default main)"))], &["path"]),
            out("{path, created, head, commit}"))
            .example(json!({"path": "/tmp/viaform-history-demo"})),
        Cmd::new("history.snapshot", D, "Store the project files as a tree and stage them for the next commit.",
            sess(&[("files", files.clone())], &["files"]), out("{tree, files}"))
            .example(json!({"files": {"part.json": "{\"w\": 10}"}})),
        Cmd::new("history.commit", D, "Commit the given files (or the staged snapshot) on HEAD.",
            sess(&[("message", s("What changed")), ("files", files), ("author", s("Default ViaForm")), ("email", s("")), ("engine_revision", s(""))], &["message"]),
            out("{commit, head}"))
            .example(json!({"message": "first version"})),
        Cmd::new("history.log", D, "History reachable from a revision, newest first.",
            sess(&[("rev", s("HEAD (default), branch, tag or commit id")), ("limit", i("At most this many"))], &[]),
            out("[{id, commit: {tree, parents, author, message, engine_revision}}]"))
            .example(json!({"limit": 20})),
        Cmd::new("history.branch", D, "List branches; with `name`, create one at `at` (default HEAD), or delete it.",
            sess(&[("name", s("Branch to create")), ("at", s("Revision")), ("delete", b("Delete `name` instead"))], &[]),
            out("{created, branches: [{name, commit, current}]}")),
        Cmd::new("history.checkout", D, "Check out a branch, tag or commit: HEAD moves, the files come back.",
            sess(&[("target", s("Branch, tag or commit"))], &["target"]), out("{commit, head, files}")),
        Cmd::new("history.files", D, "Project files at a revision without moving HEAD.",
            sess(&[("rev", s("Default HEAD"))], &[]), out("{files}")),
        Cmd::new("history.diff", D, "File level diff between two revisions.",
            sess(&[("old", s("Older revision")), ("new", s("Newer revision (default HEAD)"))], &["old"]),
            out("{changes: [{path, kind, old, new}]}")),
        Cmd::new("history.tag", D, "List tags; with `name`, tag a revision (default HEAD).",
            sess(&[("name", s("Tag to create")), ("rev", s("Default HEAD"))], &[]), out("{tags}")),
        Cmd::new("history.reset", D, "Close the session's history (the files on disk stay).", sch::reset(), out("{dropped}")),
    ]
}
