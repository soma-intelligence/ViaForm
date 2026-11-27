//! `spice.*` commands: JSON in, JSON out, input checked against the published schema before
//! anything runs. Netlist errors come back with their line and column.

use std::fmt;
use std::path::PathBuf;

use serde_json::{Value, json};

use crate::circuit::Method;
use crate::parse::{FsResolver, NoInclude, Resolver};
use crate::schema::*;
use crate::{SpiceError, parse_netlist, simulate};

pub const COMMANDS: [&str; 3] = ["spice.parse", "spice.run", "spice.schema"];

#[derive(Debug, Clone, PartialEq)]
pub struct CommandError {
    pub message: String,
    pub details: Vec<String>,
    pub spice: Option<Box<SpiceError>>,
}

impl CommandError {
    fn new(m: impl Into<String>) -> Self {
        CommandError { message: m.into(), details: Vec::new(), spice: None }
    }

    pub fn to_json(&self) -> Value {
        let mut v = json!({"error": self.message, "details": self.details});
        if let Some(e) = &self.spice {
            v["kind"] = json!(e.kind);
            if let Some(l) = e.line {
                v["line"] = json!(l);
            }
            if let Some(c) = e.column {
                v["column"] = json!(c);
            }
            if let Some(f) = &e.file {
                v["file"] = json!(f);
            }
        }
        v
    }
}

impl From<SpiceError> for CommandError {
    fn from(e: SpiceError) -> Self {
        CommandError { message: e.to_string(), details: Vec::new(), spice: Some(Box::new(e)) }
    }
}

impl fmt::Display for CommandError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)?;
        for d in &self.details {
            write!(f, "\n  {d}")?;
        }
        Ok(())
    }
}

impl std::error::Error for CommandError {}

fn netlist_props() -> Vec<(&'static str, Value)> {
    vec![
        ("netlist", string("SPICE netlist text; the first line is the title")),
        ("file", string("Name of the netlist in error messages")),
        (
            "base_dir",
            string("Directory for `.include` files; without it includes are refused"),
        ),
    ]
}

pub fn schema(id: &str) -> Option<Value> {
    Some(match id {
        "spice.parse" => object(
            netlist_props(),
            &["netlist"],
            "Parse and elaborate a netlist: nodes, elements, models, subcircuits, analyses and measures",
        ),
        "spice.run" => {
            let mut p = netlist_props();
            p.push((
                "options",
                object(
                    vec![
                        ("reltol", num_gt(0.0, "Relative tolerance (default 1e-3)")),
                        ("abstol", num_gt(0.0, "Current tolerance in A (default 1e-12)")),
                        ("vntol", num_gt(0.0, "Voltage tolerance in V (default 1e-6)")),
                        ("gmin", num_ge(0.0, "Conductance across junctions in S (default 1e-12)")),
                        ("itl1", int_ge(1, "DC iteration limit (default 100)")),
                        ("itl4", int_ge(1, "Iteration limit per time point (default 10)")),
                        ("method", one_of(&["trap", "gear"], "Integration method (default trap)")),
                        ("temp", num("Temperature in Celsius (thermal voltage only)")),
                    ],
                    &[],
                    "Overrides of `.options`",
                ),
            ));
            p.push(("format", one_of(&["json", "csv", "both"], "Trace output (default json)")));
            p.push(("signals", array(string("Trace name, e.g. v(out) or i(v1)"), "Keep only these traces")));
            object(p, &["netlist"], "Run every analysis of a netlist and evaluate its `.meas` lines")
        }
        "spice.schema" => object(vec![("command", one_of(&COMMANDS, "Command id"))], &[], "Command schemas"),
        _ => return None,
    })
}

pub fn schemas() -> Value {
    let mut m = serde_json::Map::new();
    for c in COMMANDS {
        if let Some(s) = schema(c) {
            m.insert(c.to_string(), s);
        }
    }
    Value::Object(m)
}

fn check(id: &str, params: &Value) -> Result<(), CommandError> {
    let s = schema(id).ok_or_else(|| CommandError::new(format!("unknown command `{id}`")))?;
    let errs = validate(&s, params);
    if errs.is_empty() {
        Ok(())
    } else {
        Err(CommandError { message: format!("invalid parameters for `{id}`"), details: errs, spice: None })
    }
}

fn load(params: &Value) -> Result<crate::Circuit, CommandError> {
    let text = params["netlist"].as_str().unwrap_or_default();
    let file = params.get("file").and_then(Value::as_str);
    let resolver: Box<dyn Resolver> = match params.get("base_dir").and_then(Value::as_str) {
        Some(d) => Box::new(FsResolver { base: Some(PathBuf::from(d)) }),
        None => Box::new(NoInclude),
    };
    Ok(parse_netlist(text, file, resolver.as_ref())?)
}

pub fn run(id: &str, params: &Value) -> Result<Value, CommandError> {
    check(id, params)?;
    match id {
        "spice.schema" => match params.get("command").and_then(Value::as_str) {
            Some(c) => Ok(schema(c).unwrap_or(Value::Null)),
            None => Ok(schemas()),
        },
        "spice.parse" => {
            let ckt = load(params)?;
            let elements: Vec<Value> = ckt
                .elements
                .iter()
                .map(|e| {
                    let nodes: Vec<&str> = e.terminals().iter().map(|&n| ckt.nodes[n].as_str()).collect();
                    json!({"name": e.name(), "kind": e.kind(), "nodes": nodes})
                })
                .collect();
            let nodes: Vec<&String> =
                ckt.nodes.iter().enumerate().skip(1).filter(|(i, _)| !ckt.internal[*i]).map(|(_, n)| n).collect();
            let models: Vec<Value> = ckt.model_names.iter().map(|(n, t)| json!({"name": n, "type": t})).collect();
            Ok(json!({
                "title": ckt.title,
                "nodes": nodes,
                "elements": elements,
                "models": models,
                "subckts": ckt.subckt_names,
                "analyses": ckt.analyses,
                "measures": ckt.measures,
                "unknowns": ckt.unknowns(),
                "warnings": ckt.warnings,
            }))
        }
        "spice.run" => {
            let mut ckt = load(params)?;
            if let Some(o) = params.get("options") {
                let opt = &mut ckt.options;
                let f = |k: &str| o.get(k).and_then(Value::as_f64);
                if let Some(v) = f("reltol") {
                    opt.reltol = v;
                }
                if let Some(v) = f("abstol") {
                    opt.abstol = v;
                }
                if let Some(v) = f("vntol") {
                    opt.vntol = v;
                }
                if let Some(v) = f("gmin") {
                    opt.gmin = v;
                }
                if let Some(v) = f("itl1") {
                    opt.itl1 = v as usize;
                }
                if let Some(v) = f("itl4") {
                    opt.itl4 = v as usize;
                }
                if let Some(v) = f("temp") {
                    opt.temp = v;
                }
                if let Some(m) = o.get("method").and_then(Value::as_str) {
                    opt.method = if m == "gear" { Method::Gear } else { Method::Trap };
                }
            }
            let mut res = simulate(&ckt)?;
            if let Some(sig) = params.get("signals").and_then(Value::as_array) {
                let names: Vec<String> = sig.iter().filter_map(Value::as_str).map(str::to_string).collect();
                for d in &mut res.datasets {
                    if d.analysis != "noise" {
                        d.retain(&names);
                    }
                }
            }
            let format = params.get("format").and_then(Value::as_str).unwrap_or("json");
            let mut out = json!({
                "title": res.title,
                "op": res.op,
                "measures": res.measures,
                "warnings": res.warnings,
            });
            if format != "csv" {
                out["datasets"] = json!(res.datasets);
            }
            if format != "json" {
                let csv: Vec<Value> =
                    res.datasets.iter().map(|d| json!({"analysis": d.analysis, "csv": d.to_csv()})).collect();
                out["csv"] = json!(csv);
            }
            Ok(out)
        }
        _ => Err(CommandError::new(format!("unknown command `{id}`"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_reports_line_and_column() {
        let e = run("spice.parse", &json!({"netlist": "t\nR1 a b 1k\nQ1 c b e nomodel\n.op\n"})).unwrap_err();
        let j = e.to_json();
        assert_eq!(j["line"], 3);
        assert_eq!(j["column"], 10);
        assert!(j["error"].as_str().unwrap().contains("nomodel"));
    }

    #[test]
    fn run_returns_traces_and_csv() {
        let v = run(
            "spice.run",
            &json!({"netlist": "rc\nV1 in 0 1\nR1 in out 1k\nC1 out 0 1u\n.ac dec 5 10 10k\n", "format": "both", "signals": ["v(out)"]}),
        )
        .unwrap();
        assert_eq!(v["datasets"][0]["traces"].as_array().unwrap().len(), 1);
        assert!(v["csv"][0]["csv"].as_str().unwrap().starts_with("frequency,v(out)_db"));
    }

    #[test]
    fn schema_rejects_unknown_fields() {
        let e = run("spice.run", &json!({"netlist": "t", "bogus": 1})).unwrap_err();
        assert!(e.details.iter().any(|d| d.contains("bogus")));
    }
}
