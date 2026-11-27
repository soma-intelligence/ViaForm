//! Domain "generative": smoothing (smooth), surrogate models (surrogate) and the generation
//! store with its judges and tuner (learn, in memory per session).

use serde_json::{Value, json};
use viaform_learn::{Aesthetic, Consent, Draft, GenerationRecord, Geometry, Panel, Smoothing, Weights};
use viaform_learn::{Brief, ResultSummary, Settings, TuneOptions};

use crate::registry::Registry;
use crate::sch::{self, b, i, n, o, obj, out, s, sess};
use crate::{Cmd, Error, Res, reset, session_of, strip_session, string_err, to_value, typed};

const D: &str = "generative";

pub fn run(domain: &str, id: &str, p: &Value) -> Res {
    match domain {
        "smooth" => smooth(id, p),
        "surrogate" => surrogate(id, p),
        "learn" => learn(id, p),
        _ => Err(Error::unknown(id)),
    }
}

pub fn commands() -> Vec<Cmd> {
    let mut v = smooth_commands();
    v.extend(surrogate_commands());
    v.extend(learn_commands());
    v
}

// ---------------------------------------------------------------- smooth

fn smooth(id: &str, p: &Value) -> Res {
    match id {
        "smooth.run" => viaform_smooth::command::dispatch(viaform_smooth::command::ID, &strip_session(p)).map_err(string_err),
        _ => Err(Error::unknown(id)),
    }
}

/// A 6x6x6 grid, 2 mm voxels, with a solid 4x4x4 block in the middle.
pub(crate) fn demo_grid() -> Value {
    let mut values = vec![0.0f64; 216];
    for k in 1..5 {
        for j in 1..5 {
            for i in 1..5 {
                values[i + 6 * (j + 6 * k)] = 1.0;
            }
        }
    }
    json!({"dims": [6, 6, 6], "voxel_mm": 2.0, "values": values})
}

fn smooth_commands() -> Vec<Cmd> {
    let s = viaform_smooth::command::schema();
    vec![
        Cmd::new("smooth.run", D, "Smooth a generated part (density grid or mesh): Taubin or fitted surface, with before/after metrics and the cost.",
            s["params"].clone(), s["result"].clone())
            .example(json!({"grid": demo_grid(), "method": {"kind": "taubin", "passes": 4}})),
    ]
}

// ---------------------------------------------------------------- surrogate

const SURROGATE: [(&str, &str); 4] = [
    ("surrogate.synth", "Write a synthetic store of 2D topology results to train on."),
    ("surrogate.train", "Train the surrogate on a store (and its fields) and save the model."),
    ("surrogate.predict", "Predict scalars (mass, compliance, stress) and the density field for a brief or problem, with trust."),
    ("surrogate.seed", "A starting density for the optimiser from the model (physics stays authoritative)."),
];

fn surrogate(id: &str, p: &Value) -> Res {
    if !SURROGATE.iter().any(|(c, _)| *c == id) {
        return Err(Error::unknown(id));
    }
    viaform_surrogate::command::dispatch(id, &strip_session(p)).map_err(string_err)
}

fn surrogate_commands() -> Vec<Cmd> {
    let s = viaform_surrogate::command::schema();
    SURROGATE
        .iter()
        .map(|(id, summary)| {
            let c = Cmd::new(*id, D, *summary, s[*id]["params"].clone(), s[*id]["result"].clone());
            if *id == "surrogate.synth" {
                c.example(json!({"dir": "/tmp/viaform-surrogate", "count": 8, "nelx": 16, "nely": 8, "iterations": 10}))
            } else {
                c
            }
        })
        .collect()
}

// ---------------------------------------------------------------- learn

static LEARN: Registry<Vec<GenerationRecord>> = Registry::new();

fn panel(p: &Value) -> Result<Panel, Error> {
    let mut panel = match p.get("aesthetic") {
        Some(Value::Number(x)) => Panel::with_aesthetic(Aesthetic::scored(x.as_f64().unwrap_or(0.0), "person", Vec::new())),
        Some(v @ Value::Object(_)) => Panel::with_aesthetic(typed::<Aesthetic>(v, "aesthetic")?),
        _ => Panel::standard(),
    };
    if let Some(w) = p.get("weights") {
        panel.weights = typed::<Weights>(w, "weights")?;
    }
    Ok(panel)
}

fn brief_of(p: &Value) -> Result<Brief, Error> {
    p.get("brief").map(|b| typed::<Brief>(b, "brief")).transpose().map(Option::unwrap_or_default)
}

fn learn(id: &str, p: &Value) -> Res {
    let sess = session_of(p);
    match id {
        "learn.reset" => reset(&LEARN, p),
        "learn.score" => {
            let brief = brief_of(p)?;
            let result: ResultSummary = p.get("result").map(|r| typed(r, "result")).transpose()?.unwrap_or_default();
            let (notes, verdict) = panel(p)?.judge(&brief, &result);
            Ok(json!({"notes": to_value(&notes)?, "verdict": to_value(&verdict)?}))
        }
        "learn.add" => {
            let brief = brief_of(p)?;
            let result: ResultSummary = p.get("result").map(|r| typed(r, "result")).transpose()?.unwrap_or_default();
            let settings: Settings = match p.get("settings") {
                Some(s) => typed(s, "settings")?,
                None => Settings::for_brief(&brief),
            };
            let geometry: Geometry = p.get("geometry").map(|g| typed(g, "geometry")).transpose()?.unwrap_or_default();
            let smoothing: Smoothing = p.get("smoothing").map(|g| typed(g, "smoothing")).transpose()?.unwrap_or_default();
            let consent = match p.get("notice").and_then(Value::as_str) {
                Some(n) => Consent::pooled(n),
                None if p.get("local_only").and_then(Value::as_bool) == Some(true) => Consent::LocalOnly,
                None => Consent::current(),
            };
            let (notes, verdict) = panel(p)?.judge(&brief, &result);
            let draft = Draft {
                engine_version: p.get("engine_version").and_then(Value::as_str).unwrap_or(env!("CARGO_PKG_VERSION")).into(),
                brief,
                settings,
                geometry,
                smoothing,
                result,
                notes,
                verdict,
                measure: p.get("measure_id").and_then(Value::as_str).map(viaform_learn::MeasureLink::new),
                consent,
                label: p.get("label").and_then(Value::as_str).map(str::to_string),
            };
            let rec = match p.get("created_at_ms").and_then(Value::as_u64) {
                Some(ms) => GenerationRecord::new(draft, ms),
                None => GenerationRecord::now(draft),
            };
            let v = to_value(&rec)?;
            let count = LEARN.with(&sess, Vec::new, |st| {
                st.push(rec);
                st.len()
            });
            Ok(json!({"record": v, "count": count}))
        }
        "learn.list" => {
            let all = LEARN.get(&sess, |st| st.clone()).unwrap_or_default();
            let total = all.len();
            let mut list = all;
            if let Some(b) = p.get("brief") {
                let brief: Brief = typed(b, "brief")?;
                let d = p.get("max_distance").and_then(Value::as_f64).unwrap_or(1.0);
                list = viaform_learn::store::near(list, &brief, d);
            }
            if let Some(nb) = p.get("best").and_then(Value::as_u64) {
                list = viaform_learn::store::best(list, nb as usize);
            }
            Ok(json!({"total": total, "records": to_value(&list)?}))
        }
        "learn.export" => {
            let all = LEARN.get(&sess, |st| st.clone()).unwrap_or_default();
            let ms = p.get("created_at_ms").and_then(Value::as_u64).unwrap_or_else(viaform_learn::record::now_ms);
            Ok(json!({"batches": to_value(&viaform_learn::batches(&all, ms))?}))
        }
        "learn.tune" => {
            let all = LEARN.get(&sess, |st| st.clone()).unwrap_or_default();
            let brief = brief_of(p)?;
            let mut o = to_value(&TuneOptions::default())?;
            if let (Some(base), Some(given)) = (o.as_object_mut(), p.get("options").and_then(Value::as_object)) {
                for (k, v) in given {
                    base.insert(k.clone(), v.clone());
                }
            }
            let opts: TuneOptions = typed(&o, "options")?;
            to_value(&viaform_learn::propose(&all, &brief, &opts))
        }
        _ => Err(Error::unknown(id)),
    }
}

fn learn_commands() -> Vec<Cmd> {
    let brief = o("viaform.learn/1 Brief (every field optional): method, objective, min, max, voxel_mm, material, peak_force_n, max_stress_mpa, safety_factor, max_displacement_mm, mass_target_g, volume_target, min_wall_mm, process...");
    let result = o("ResultSummary (every field optional): mass_g, volume_fraction, compliance, max_stress_mpa, max_displacement_mm, min_wall_mm, overhang_share, bodies, feasible, converged...");
    let judge = [
        ("aesthetic", json!({"description": "Aesthetic score 0..1 (number) or {score, source, threshold, reasons}"})),
        ("weights", o("{physics, manufacturing, aesthetics}; default 1, 1, 0.1")),
    ];
    let mut score_props = vec![("brief", brief.clone()), ("result", result.clone())];
    score_props.extend(judge.iter().cloned());
    let mut add_props = score_props.clone();
    add_props.extend([
        ("settings", o("Optimiser settings; default the engine defaults for the brief")),
        ("geometry", o("{fingerprint, triangles, vertices, mesh_path}")),
        ("smoothing", o("{kind: none|taubin|laplacian|surface, ...}")),
        ("notice", s("Id of the collection notice the user saw (pooled), a registered one or the record stays local; default the current notice")),
        ("local_only", b("Keep the record out of every export")),
        ("label", s("Free label, local only")),
        ("measure_id", s("viaform.measure/1 record of a real test")),
        ("engine_version", s("")),
        ("created_at_ms", i("Unix ms; default now")),
    ]);
    let example = json!({"brief": {"mass_target_g": 50, "max_displacement_mm": 0.5},
                         "result": {"mass_g": 48, "max_stress_mpa": 60, "max_displacement_mm": 0.3, "feasible": true, "converged": true}});
    vec![
        Cmd::new("learn.score", D, "Judge a generation result against its brief: stress, mass, deflection, wall, overhang (and aesthetic), composed into a verdict.",
            obj(&score_props, &[]), out("{notes: [{judge, category, score, passed, applicable, explanations}], verdict: {score, passed, failed, weights}}"))
            .example(example.clone()),
        Cmd::new("learn.add", D, "Score a generation and keep it in the session store.",
            sess(&add_props, &[]), out("{record, count}")).example(example),
        Cmd::new("learn.list", D, "Records of the session, optionally near a brief and the best n.",
            sess(&[("brief", brief.clone()), ("max_distance", n("Brief distance limit (default 1)")), ("best", i("Keep the n best"))], &[]),
            out("{total, records}")),
        Cmd::new("learn.export", D, "Shareable batches of the session records for the shared model (pooled consent only).",
            sess(&[("created_at_ms", i("Batch time; default now"))], &[]), out("{batches: [{schema, learn_version, created_at_ms, records}]}")),
        Cmd::new("learn.tune", D, "Propose the next optimiser settings for a brief from the session records.",
            sess(&[("brief", brief), ("options", o("{seed, max_distance, candidates, step, bandwidth, explore}"))], &[]),
            out("{settings, predicted, basis, used, rationale}")),
        Cmd::new("learn.reset", D, "Drop the session store.", sch::reset(), out("{dropped}")),
    ]
}
