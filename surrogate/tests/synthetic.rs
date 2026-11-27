//! End to end on synthetic cantilevers: SIMP solutions written as a `viaform.learn/1` store with
//! field files, a model trained on them, judged against the baselines, timed, and pushed out of
//! its domain.

use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::Instant;

use serde_json::json;
use viaform_learn::mirror::Process;
use viaform_surrogate::command::{self, dispatch};
use viaform_surrogate::nn::{Tensor, UNet};
use viaform_surrogate::rng::Rng;
use viaform_surrogate::{Dataset, FieldConfig, Problem, Query, SurrogateModel, TrainOptions, synth};

fn dir(name: &str) -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("surrogate-{name}"));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

struct Fixture {
    store: PathBuf,
    ds: Dataset,
    model: SurrogateModel,
    model_path: PathBuf,
}

fn options(epochs: usize) -> TrainOptions {
    TrainOptions { seed: 11, field: FieldConfig { epochs, ..FieldConfig::default() }, ..TrainOptions::default() }
}

fn fixture() -> &'static Fixture {
    static F: OnceLock<Fixture> = OnceLock::new();
    F.get_or_init(|| {
        let store = dir("store");
        assert_eq!(synth::write_store(&store, 140, 7, 32, 16, 60).unwrap(), 140);
        let ds = Dataset::from_store(&store, None).unwrap();
        assert_eq!(ds.examples.len(), 140);
        assert!(ds.rejected_fields.is_empty(), "{:?}", ds.rejected_fields);
        let model = SurrogateModel::train(&ds, &options(60)).unwrap();
        let model_path = store.join("model.json");
        model.save(&model_path).unwrap();
        Fixture { store, ds, model, model_path }
    })
}

fn cantilever(vf: f64) -> Problem {
    synth::problem(&synth::Case { load_t: 0.8, angle_deg: 10.0, volume_fraction: vf, force_n: 120.0 }, 32, 16)
}

#[test]
fn surrogate_beats_the_baselines() {
    let r = &fixture().model.report;
    println!("{}", serde_json::to_string_pretty(r).unwrap());
    assert_eq!(r.scalar.len(), 3);
    for s in &r.scalar {
        assert!(s.validation >= 15, "{}: {} validation examples", s.target, s.validation);
        assert!(s.model_rel_error < s.nearest_rel_error, "{}: model {} vs nearest {}", s.target, s.model_rel_error, s.nearest_rel_error);
        assert!(s.model_rel_error < s.mean_rel_error, "{}: model {} vs mean {}", s.target, s.model_rel_error, s.mean_rel_error);
        assert!(s.coverage_2sd >= 0.7, "{}: two-sigma band covers {}", s.target, s.coverage_2sd);
    }
    let f = r.field.as_ref().expect("field metrics");
    assert!(f.model_iou > f.nearest_iou && f.model_iou > f.mean_iou, "IoU model {} nearest {} mean {}", f.model_iou, f.nearest_iou, f.mean_iou);
    assert!(f.model_mae < f.nearest_mae && f.model_mae < f.mean_mae, "MAE model {} nearest {} mean {}", f.model_mae, f.nearest_mae, f.mean_mae);
    assert!(f.model_iou > 0.7, "IoU {}", f.model_iou);
    assert!(f.model_stress_rel_error.is_some());
    assert!(r.refused_share < 0.1, "validation queries refused: {}", r.refused_share);
}

#[test]
fn inference_takes_under_a_second() {
    let fx = fixture();
    let ex = fx.ds.examples.iter().find(|e| e.problem.is_some()).unwrap();
    let q = Query { brief: ex.brief.clone(), settings: ex.settings.clone(), problem: ex.problem.clone() };
    let t = Instant::now();
    let p = fx.model.predict(&q, true);
    let direct = t.elapsed().as_secs_f64();
    assert!(!p.refused && p.physics_required);
    assert!(p.scalars.as_ref().unwrap().contains_key("compliance_nmm"));
    assert!(p.field.as_ref().unwrap().stress_mpa.is_some());
    // Through the command, model file read and Gaussian processes refactored included.
    let t = Instant::now();
    let v = dispatch(command::PREDICT, &json!({ "model": fx.model_path, "brief": ex.brief, "settings": ex.settings, "problem": ex.problem })).unwrap();
    let with_load = t.elapsed().as_secs_f64();
    assert_eq!(v["refused"], false);
    assert_eq!(v["physics_required"], true);
    let t = Instant::now();
    let s = dispatch(command::SEED, &json!({ "model": fx.model_path, "problem": ex.problem })).unwrap();
    let seed = t.elapsed().as_secs_f64();
    assert_eq!(s["refused"], false);
    println!("predict {direct:.4} s, predict with load {with_load:.4} s, seed with load {seed:.4} s");
    assert!(direct < 1.0 && with_load < 1.0 && seed < 1.0);
}

#[test]
fn a_coarse_3d_net_also_runs_under_a_second() {
    let mut rng = Rng::new(1);
    let net = UNet::new(viaform_surrogate::problem::CHANNELS, 2, 8, true, &mut rng);
    let p = Problem { max: [64.0, 32.0, 32.0], ..cantilever(0.4) };
    let res = [32, 16, 16];
    assert!(net.fits(res));
    let t = Instant::now();
    let x: Tensor = p.encode(res);
    let y = net.forward(&x);
    let s = t.elapsed().as_secs_f64();
    assert_eq!(y.dims, res);
    println!("3D forward on {res:?}: {s:.3} s");
    assert!(s < 1.0);
}

#[test]
fn seed_is_a_starting_density_on_the_optimiser_grid() {
    let fx = fixture();
    let p = cantilever(0.42);
    let s = fx.model.seed(&p, 1e-3);
    assert!(!s.refused && s.physics_required);
    let g = s.grid.unwrap();
    assert_eq!(g.dims, p.grid().dims);
    let mean = g.values.iter().map(|&v| v as f64).sum::<f64>() / g.values.len() as f64;
    assert!((mean - 0.42).abs() < 2e-3, "mean density {mean}");
    assert!(g.values.iter().all(|v| (1e-3..=1.0).contains(v)));
    // The seed is much closer to the SIMP answer than the uniform start the optimiser uses.
    let truth = synth::solve(&synth::Case { load_t: 0.8, angle_deg: 10.0, volume_fraction: 0.42, force_n: 120.0 }, 32, 16, 60).unwrap();
    let err = |v: &[f32]| v.iter().zip(&truth.density).map(|(a, b)| (a - b).abs() as f64).sum::<f64>() / v.len() as f64;
    let uniform = vec![0.42f32; g.values.len()];
    assert!(err(&g.values) < 0.6 * err(&uniform), "seed error {} vs uniform {}", err(&g.values), err(&uniform));
}

#[test]
fn refuses_outside_the_training_domain() {
    let fx = fixture();
    let ex = fx.ds.examples.iter().find(|e| e.problem.is_some()).unwrap();
    let ask = |p: Problem| fx.model.predict(&Query { brief: None, settings: ex.settings.clone(), problem: Some(p) }, true);

    let full = ask(cantilever(0.9));
    assert!(full.refused && full.field.is_none() && full.scalars.is_none());
    assert!(full.field_trust.as_ref().unwrap().reasons.iter().any(|r| r.contains("p_volume_target")), "{:?}", full.field_trust);

    let mut left = cantilever(0.4);
    left.loads[0].region = viaform_surrogate::Aabb { min: [0.0, 8.0, 0.0], max: [0.0, 8.0, 1.0] };
    let r = ask(left.clone());
    assert!(r.refused, "a load on the clamped edge was never seen");
    assert!(fx.model.seed(&left, 1e-3).refused);

    let printed = Problem { process: Process::Additive { overhang_deg: 45.0 }, ..cantilever(0.4) };
    let r = ask(printed);
    assert!(r.refused && r.field_trust.unwrap().reasons.iter().any(|r| r.contains("process_additive")));

    let solid = Problem { max: [32.0, 16.0, 16.0], ..cantilever(0.4) };
    assert!(ask(solid.clone()).refused, "a 3D part to a plate model");
    assert!(fx.model.seed(&solid, 1e-3).refused);

    let broken = Problem { loads: vec![], ..cantilever(0.4) };
    assert!(fx.model.seed(&broken, 1e-3).refused);

    // Unseen problems from the same family are accepted.
    let accepted = synth::cases(40, 99).iter().filter(|c| !fx.model.seed(&synth::problem(c, 32, 16), 1e-3).refused).count();
    assert!(accepted >= 36, "{accepted} of 40 in-family problems accepted");
}

#[test]
fn training_is_deterministic_for_a_seed() {
    let fx = fixture();
    let quick = |seed: u64| SurrogateModel::train(&fx.ds, &TrainOptions { seed, ..options(2) }).unwrap().to_json().unwrap();
    let a = quick(5);
    assert_eq!(a, quick(5));
    assert_ne!(a, quick(6));
}

#[test]
fn model_file_round_trips_and_checks_its_schema() {
    let fx = fixture();
    let text = std::fs::read_to_string(&fx.model_path).unwrap();
    let back = SurrogateModel::from_json(&text).unwrap();
    assert_eq!(back, fx.model);
    let p = cantilever(0.4);
    assert_eq!(back.seed(&p, 1e-3), fx.model.seed(&p, 1e-3));
    let wrong = text.replacen("viaform.surrogate.model/1", "viaform.surrogate.model/9", 1);
    assert!(SurrogateModel::from_json(&wrong).unwrap_err().contains("model/9"));
}

#[test]
fn commands_train_predict_seed_and_describe_themselves() {
    let fx = fixture();
    let out = dir("command").join("m.json");
    let v = dispatch(command::TRAIN, &json!({ "store": fx.store, "out": out, "seed": 3, "field": { "epochs": 1, "base": 4 } })).unwrap();
    assert_eq!(v["examples"], 140);
    assert_eq!(v["field"], true);
    assert!(out.exists());
    let p = cantilever(0.4);
    let s = dispatch(command::SEED, &json!({ "model": out, "problem": p, "out": out.with_file_name("seed.json") })).unwrap();
    assert_eq!(s["schema"], "viaform.surrogate.seed/1");
    assert!(out.with_file_name("seed.json").exists());
    assert!(dispatch(command::PREDICT, &json!({ "model": out, "nonsense": 1 })).unwrap_err().contains("bad parameters"));
    assert!(dispatch("surrogate.nope", &json!({})).is_err());
    let schema = command::schema();
    for id in [command::TRAIN, command::PREDICT, command::SEED] {
        assert!(schema[id]["params"]["properties"].is_object(), "{id}");
        assert!(schema[id]["result"].is_object(), "{id}");
    }
}
