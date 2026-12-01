//! `handkit-sim <command>` (see docs/handkit/sim/README.md):
//! validate | pose | episode | diag | cemq | train | eval | sil | mujoco | export | record.

use handkit_sim::*;

fn arg<T: std::str::FromStr>(args: &[String], i: usize, d: T) -> T {
    args.get(i).and_then(|s| s.parse().ok()).unwrap_or(d)
}

/// `name=value` policy overrides from the command line.
fn overrides(pol: &mut catch::Policy, args: &[String]) {
    for a in args {
        if let Some((k, v)) = a.split_once('=') {
            pol.set(k, v.parse().expect("value"));
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let cmd = args.get(1).map(String::as_str).unwrap_or("validate");
    let repo = repo_root();
    let spec = spec::HandSpec::load(&repo);
    eprintln!("spec source: {}", spec.source);
    eprintln!("CAD: assembly.json sha256 {} ({} hulls)", &model::cad().assembly_sha256[..12], model::cad().links.iter().map(|l| l.hulls.len()).sum::<usize>());
    match cmd {
        "validate" => {
            let v = validate::run_all(&spec);
            eval::write_json(&repo, "validation.json", &v);
            println!("{}", serde_json::to_string_pretty(&v).unwrap());
        }
        "wristtest" => {
            let b = if args.get(4).is_some() { model::hand_only(&spec) } else { model::build(&spec, &model::BuildOpts::default()) };
            let mut w = viaform_phys::World::new(b.phys.clone(), viaform_phys::Settings::default());
            let gf: f64 = args.get(2).and_then(|x| x.parse().ok()).unwrap_or(0.5);
            let gd: f64 = args.get(3).and_then(|x| x.parse().ok()).unwrap_or(0.3);
            for k in 0..400 {
                w.set_control(b.layout.hand_act[16], gf);
                w.set_control(b.layout.hand_act[17], gd);
                w.set_control(b.layout.hand_act[1], 0.5);
                w.run(1).unwrap();
                if k % 20 == 0 {
                    let q = w.q.clone();
                    eprintln!("k {k} t {:.3} hand_q {:?} wrist {:.3} {:.3} eff {:.3}", w.t, &b.layout.hand_q[..3], q[b.layout.hand_q[0]], q[b.layout.hand_q[1]], 0.0);
                }
            }
            eprintln!("lim {:?} act {:?} mcp q {:.3}", b.phys.kin.joints[1].limits, b.phys.kin.actuators[b.layout.hand_act[16]].limits, w.q[b.layout.hand_q[3]]);
            eprintln!("coup {:?}", b.phys.kin.couplings.iter().filter(|c| c.joints.contains(&1) || c.joints.contains(&2)).map(|c| (&c.name, &c.actuators, &c.joints, &c.matrix)).collect::<Vec<_>>());
            eprintln!("joint0 {:?} qo {:?}", b.phys.kin.joints.iter().take(3).map(|j| (&j.name, format!("{:?}", j.kind))).collect::<Vec<_>>(), b.phys.joints.iter().take(4).map(|j| j.qo).collect::<Vec<_>>());
        }
        "posetest" => {
            let b = model::build(&spec, &model::BuildOpts::default());
            let mut w = viaform_phys::World::new(b.phys.clone(), viaform_phys::Settings::default());
            let (pre, _) = catch::hand_poses(&catch::Policy::scripted());
            let act = catch::joint_to_act(&pre);
            for _ in 0..500 {
                for s in 0..18 {
                    w.set_control(b.layout.hand_act[s], act[s]);
                }
                w.run(1).unwrap();
            }
            for j in 0..22 {
                eprintln!("{:>18} target {:6.1} q {:6.1}", b.phys.kin.joints[j + 1].name, pre[j] / std::f64::consts::PI * 180.0, w.q[b.layout.hand_q[j]] / std::f64::consts::PI * 180.0);
            }
            for s in 0..18 {
                eprintln!("servo {s} joint {:?} act {:.3} ctrl q {:.3}", model::servo_joint(s), act[s], w.q[b.layout.hand_q[model::servo_joint(s).0]]);
            }
        }
        "rebound" => {
            println!("{}", serde_json::to_string_pretty(&serde_json::json!({"rebound": validate::rebound(&spec), "close_time": validate::close_time(&spec)})).unwrap());
        }
        "pose" => {
            eval::write_pose_files(&spec, &repo);
            let v = serde_json::to_value(validate::cad_check(&spec)).unwrap();
            println!("{}", serde_json::to_string_pretty(&v).unwrap());
        }
        "episode" => {
            // episode [n] [seed offset] [tuned|scripted] [name=value...]: quick per-episode lines.
            let n: usize = arg(&args, 2, 10);
            let off: u64 = arg(&args, 3, 0);
            let kin = catch::Kinematics::new(&spec);
            let mut pol = if args.get(4).map(String::as_str) == Some("tuned") { eval::tuned() } else { catch::Policy::scripted() };
            overrides(&mut pol, &args[5.min(args.len())..]);
            let eps = train::episodes(2 * n, off, &[model::BallKind::Tennis, model::BallKind::Foam], true);
            let kinsil = std::sync::Arc::new(catch::Kinematics::new(&spec));
            let t0 = std::time::Instant::now();
            let mut ok = 0;
            for e in &eps {
                // HK_EP_SIL=1: the same episode with fw-core in the loop.
                let o = if std::env::var_os("HK_EP_SIL").is_some() { handkit_sim::sil::run_episode_sil(&spec, &kinsil, &pol, None, e).0 } else { catch::run_episode(&spec, &kin, &pol, None, e, None) };
                ok += o.success as usize;
                println!("{} {:?} {} wrist {:.0} {:.0} plan_miss {:.0} mm min {:.0} mm first {} tc {:?} t* {:?} contact {:.0} ms d {:.3} v {:.1} local [{:.0} {:.0} {:.0}] mm vrel {:.1} vn {:.1}", e.throw_seed, e.dr.ball, o.category(), o.diag.plan_wrist_deg[0], o.diag.plan_wrist_deg[1], o.diag.plan_miss * 1e3, o.diag.min_cup_dist * 1e3, o.diag.first_link, o.t_contact.map(|x| (x * 1000.0).round()), o.t_star.map(|x| (x * 1000.0).round()), o.diag.contact_time * 1e3, o.final_dist, o.throw.unwrap().speed, o.diag.first_local[0] * 1e3, o.diag.first_local[1] * 1e3, o.diag.first_local[2] * 1e3, o.diag.rel_speed, o.diag.rel_normal);
            }
            println!("success {ok}/{} in {:.1} s", eps.len(), t0.elapsed().as_secs_f64());
        }
        "diag" => {
            // diag [n per ball] [scripted|tuned] [offset] [name=value...]: failure table.
            let n: usize = arg(&args, 2, 200);
            let mut pol = if args.get(3).map(String::as_str) == Some("tuned") { eval::tuned() } else { catch::Policy::scripted() };
            let off: u64 = arg(&args, 4, eval::HELD_OUT_OFFSET);
            overrides(&mut pol, &args[5.min(args.len())..]);
            let t0 = std::time::Instant::now();
            let r = eval::failure_modes(&spec, &pol, None, n, off);
            println!("{}", serde_json::to_string_pretty(&r).unwrap());
            eprintln!("{:.1} s", t0.elapsed().as_secs_f64());
        }
        "cemq" | "train" => {
            // cemq iters pop episodes [tuned]: CEM, then a failure table on 150 held-out per
            // ball. train: the full run, writes trained.rs and docs/handkit/sim/train.
            let kin = catch::Kinematics::new(&spec);
            let full = cmd == "train";
            let co = if full {
                train::CemOpts { iters: arg(&args, 2, 12), pop: arg(&args, 3, 32), elite: 7, episodes: arg(&args, 4, 96), seed: 11 }
            } else {
                let pop = arg(&args, 3, 24);
                train::CemOpts { iters: arg(&args, 2, 6), pop, elite: (pop / 5).max(3), episodes: arg(&args, 4, 64), seed: 11 }
            };
            let mut start = if args.iter().any(|a| a == "tuned") { eval::tuned() } else { catch::Policy::scripted() };
            overrides(&mut start, &args[2.min(args.len())..]);
            let mut log = vec![];
            let t0 = std::time::Instant::now();
            let pol = train::cem(&spec, &kin, &start, &co, &mut log);
            println!("{}", serde_json::to_string(&pol.named()).unwrap());
            if full {
                let out = repo.join("docs/handkit/sim/train");
                std::fs::create_dir_all(&out).unwrap();
                std::fs::write(out.join("policy.json"), serde_json::to_string_pretty(&serde_json::json!({"params": pol.named(), "x": pol.x, "spec_source": spec.source, "cad_sha256": model::cad().assembly_sha256})).unwrap()).unwrap();
                std::fs::write(out.join("train_log.json"), serde_json::to_string_pretty(&serde_json::json!({"cem": log, "seconds": t0.elapsed().as_secs_f64(), "cem_opts": {"iters": co.iters, "pop": co.pop, "elite": co.elite, "episodes": co.episodes}})).unwrap()).unwrap();
                let rs = trained_gen::generate(&pol);
                std::fs::write(repo.join("handkit/sim/src/trained.rs"), &rs).unwrap();
                std::fs::write(out.join("trained.rs"), &rs).unwrap();
                let _ = std::fs::remove_file(out.join("net.json"));
                eprintln!("training done in {:.0} s", t0.elapsed().as_secs_f64());
            } else {
                let r = eval::failure_modes(&spec, &pol, None, 150, eval::HELD_OUT_OFFSET);
                println!("{}", serde_json::to_string_pretty(&r).unwrap());
            }
        }
        "eval" => {
            let n: usize = arg(&args, 2, 500);
            let r = eval::held_out_table(&spec, n);
            eval::write_json(&repo, "eval.json", &r);
            println!("{}", serde_json::to_string_pretty(&r).unwrap());
        }
        "window" => {
            let n: usize = arg(&args, 2, 500);
            // window [n per ball] [radius mm ...]: default 20, 30, 40, 50 mm.
            let mut radii: Vec<f64> = args.iter().skip(3).filter_map(|a| a.parse().ok()).collect();
            if radii.is_empty() {
                radii = vec![20.0, 30.0, 40.0, 50.0];
            }
            let r = eval::window_sweep(&spec, n, &radii);
            eval::write_json(&repo, "window.json", &r);
            println!("{}", serde_json::to_string_pretty(&r).unwrap());
        }
        "sil" => {
            let n: usize = arg(&args, 2, 250);
            let r = eval::sil_compare(&spec, n);
            eval::write_json(&repo, "sil.json", &r);
            println!("{}", serde_json::to_string_pretty(&r).unwrap());
        }
        #[cfg(feature = "mujoco")]
        "mujoco" => {
            let n: usize = arg(&args, 2, 250);
            let r = eval::mujoco_compare(&spec, n);
            eval::write_json(&repo, "mujoco.json", &r);
            println!("{}", serde_json::to_string_pretty(&r).unwrap());
        }
        "export" => eval::export_mjcf(&spec, &repo),
        "record" => eval::record_episodes(&spec, &repo),
        other => {
            eprintln!("unknown command {other}");
            std::process::exit(2);
        }
    }
}
