//! Every command's minimal parameters run: the example script top to bottom in one session,
//! then every other published example on a fresh session.

use std::collections::{HashMap, HashSet};

use serde_json::{Value, json};
use viaform_pro::examples::{DIR, script};
use viaform_pro::{run, schemas};

fn resolve(v: &Value, saved: &HashMap<&str, Value>) -> Value {
    match v {
        Value::String(s) if s.starts_with('@') => {
            let mut parts = s[1..].split('.');
            let name = parts.next().unwrap();
            let mut cur = saved.get(name).unwrap_or_else(|| panic!("nothing saved as {name}")).clone();
            for p in parts {
                cur = cur[p].clone();
            }
            cur
        }
        Value::Array(a) => Value::Array(a.iter().map(|x| resolve(x, saved)).collect()),
        Value::Object(o) => Value::Object(o.iter().map(|(k, x)| (k.clone(), resolve(x, saved))).collect()),
        other => other.clone(),
    }
}

#[test]
fn script_runs_and_covers_every_command() {
    let _ = std::fs::remove_dir_all(DIR);
    std::fs::create_dir_all(DIR).unwrap();
    let mut saved: HashMap<&str, Value> = HashMap::new();
    let mut covered = HashSet::new();
    let mut failures = Vec::new();
    for step in script() {
        let mut p = resolve(&step.params, &saved);
        p["session"] = json!("examples-script");
        let r = run(step.id, &p);
        covered.insert(step.id.to_string());
        match r.get("ok") {
            Some(v) => {
                if let Some(name) = step.save {
                    saved.insert(name, v.clone());
                }
                if (step.id == "measure.create" || step.id == "measure.validate") && v["valid"] != true {
                    failures.push(format!("{}: record not valid: {}", step.id, v["errors"]));
                }
            }
            None => failures.push(format!("{} {}: {r}", step.id, step.params)),
        }
    }
    let s = schemas();
    for c in s["commands"].as_array().unwrap() {
        let id = c["id"].as_str().unwrap();
        if covered.contains(id) {
            continue;
        }
        let ex = c.get("example").unwrap_or_else(|| panic!("{id}: neither in the script nor with an example"));
        let mut p = ex.clone();
        p["session"] = json!(format!("examples-{id}"));
        let r = run(id, &p);
        if r.get("ok").is_none() {
            failures.push(format!("{id} (published example): {r}"));
        }
    }
    assert!(failures.is_empty(), "{} failures:\n{}", failures.len(), failures.join("\n"));
}
