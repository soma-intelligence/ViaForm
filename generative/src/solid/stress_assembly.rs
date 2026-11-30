//! Stress tests for every printed part of an assembly, from the assembly file the CAD writes
//! (`assembly.json`: parts with their STL in print orientation, occurrences placing each file in
//! the assembly frame, joints with their origin and axis in that frame, per-part pins and
//! material), so each part gets its automatic load cases ([`super::stress_auto`]) without anyone
//! placing them:
//!
//! - a joint whose child is the part's link is a support pin (the part hangs on it);
//! - a joint whose parent is the part's link is a load pin (the next link pushes on it);
//! - joints whose axis passes farther than 3 mm from the part's box are left out, and so are
//!   joints whose axis runs along the part (seat over twice the part's width across it: a
//!   pronation bearing at one end, not a pin through it);
//! - the part's material picks the preset (PETG, PLA+, TPU), PETG when unknown;
//! - the CAD's own generative study of the part (`studies/<part>.json` beside the assembly, in
//!   the link frame), when there is one, adds its load cases (rule 7);
//! - per-part rules from the parameters (substring matches on the part name) add hits, joint
//!   torques, or skip the part;
//! - tendons (`tendons`: sites and wrapping cylinders per link): each tendon passing on the
//!   part pulls on it at every site, with the resultant of its two segments there
//!   (T (u_in + u_out)), in each pose the file gives, one case per tendon and pose (rule 3);
//!   at a wrapping cylinder the resultant is a pressure over the arc of contact on the drum's
//!   surface (its radius, the angle between the two segments), or, when the cylinder is a
//!   bought pin of the link (`bought`, kind `pin`, coaxial, with the cylinder on the pin or a
//!   bought bearing riding it), a bearing load on the part's bores of that pin;
//! - fasteners (`fasteners`, screws and inserts) on the part take their preload (rule 6);
//! - a pad, skin or shell rests on the stiffer parts of its link (look Mech over Shell over
//!   Pad and Skin): the touching surface is held (rule 1c);
//! - a mate between two printed parts of one link and one stiffness (a split frame on its
//!   spigot) adds a job for the pair as one bonded body, `joint_<part>_on_<onto>`, with the
//!   loads and supports of both: the joint is reported as its own entry;
//! - where a tendon ends on the part (the last site of a branch, home pose) the part is also
//!   held in its pin, press and hit cases, and its other pins in every case but the screw
//!   preloads (rule 1d): no case hangs the part on one pin it could turn about.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::stress::{Case, Fixture, Infill, Load, Options, PrintMaterial, Target};
use super::stress_auto::{Anchor, AutoInput, AutoParams, Contact, Fastener, Hit, Pin, PinTorque, TendonEnd, Wrap, WrapPin};
use super::Region;

/// Rules for the parts whose name contains any of `matches`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PartRule {
    pub matches: Vec<String>,
    /// Extra hits (balls, drops) on these parts.
    pub hits: Vec<Hit>,
    /// Joint torques at stall: joint name to N mm.
    pub torques: Vec<JointTorque>,
    /// Override the press force.
    pub press_force: Option<f64>,
    /// Leave these parts out (with the reason).
    pub skip: Option<String>,
    /// Override the material preset.
    pub material: Option<String>,
    /// Override the infill (`Options::infill`) for these parts.
    pub infill: Option<Infill>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct JointTorque {
    pub joint: String,
    pub moment: f64,
    #[serde(default)]
    pub name: String,
}

/// Parameters for a whole assembly.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AssemblyParams {
    pub params: AutoParams,
    /// Force on a load pin (a pulley or joint carrying the tendon), N; none: the actuator peak.
    pub pin_force: Option<f64>,
    pub rules: Vec<PartRule>,
    pub options: Option<Options>,
    /// Read the CAD's generative studies as extra cases.
    #[serde(default = "yes")]
    pub cad_studies: bool,
    /// Tendon tension by actuator unit or tendon name (substring match, first wins); none
    /// matching: `params.actuator_force`.
    pub tendon_forces: Vec<TendonForce>,
    /// Poses whose tendon paths load the parts; empty: every pose in the file.
    pub tendon_poses: Vec<String>,
    /// Hold a pad, skin or shell where it rests on its link's stiffer parts (rule 1c).
    #[serde(default = "yes")]
    pub contacts: bool,
}

/// Tension of the tendons whose unit or name contains any of `matches`, N.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TendonForce {
    pub matches: Vec<String>,
    pub force: f64,
}

fn yes() -> bool {
    true
}

/// One part to test.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct PartJob {
    pub name: String,
    pub stl: PathBuf,
    pub material: PrintMaterial,
    pub input: AutoInput,
    /// Why it is skipped, when it is.
    pub skip: Option<String>,
    /// The part's own infill, over the run's options.
    pub infill: Option<Infill>,
    /// The mesh to test when it is not the STL alone (a joint pair, both parts in the first
    /// one's print frame).
    #[serde(skip)]
    pub mesh: Option<super::Mesh>,
}

type M34 = [f64; 12];

fn apply(m: &M34, p: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|r| m[4 * r] * p[0] + m[4 * r + 1] * p[1] + m[4 * r + 2] * p[2] + m[4 * r + 3])
}
fn rotate(m: &M34, v: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|r| m[4 * r] * v[0] + m[4 * r + 1] * v[1] + m[4 * r + 2] * v[2])
}
/// Inverse of a rigid 3 x 4.
fn invert(m: &M34) -> M34 {
    let mut o = [0.0; 12];
    for r in 0..3 {
        for c in 0..3 {
            o[4 * r + c] = m[4 * c + r];
        }
    }
    let t = [m[3], m[7], m[11]];
    for r in 0..3 {
        o[4 * r + 3] = -(o[4 * r] * t[0] + o[4 * r + 1] * t[1] + o[4 * r + 2] * t[2]);
    }
    o
}
fn compose(a: &M34, b: &M34) -> M34 {
    // a after b.
    let mut o = [0.0; 12];
    for r in 0..3 {
        for c in 0..4 {
            let mut s: f64 = (0..3).map(|k| a[4 * r + k] * b[4 * k + c]).sum();
            if c == 3 {
                s += a[4 * r + 3];
            }
            o[4 * r + c] = s;
        }
    }
    o
}

fn arr3(v: &Value) -> Option<[f64; 3]> {
    let a = v.as_array()?;
    Some([a.first()?.as_f64()?, a.get(1)?.as_f64()?, a.get(2)?.as_f64()?])
}
fn m34(v: &Value) -> Option<M34> {
    let a = v.as_array()?;
    if a.len() != 12 {
        return None;
    }
    let mut m = [0.0; 12];
    for (i, x) in a.iter().enumerate() {
        m[i] = x.as_f64()?;
    }
    Some(m)
}

/// A region moved by a rigid transform (a box becomes the box round its turned corners).
fn move_region(r: &Region, m: &M34) -> Region {
    match *r {
        Region::Box { min, max } => {
            let mut lo = [f64::INFINITY; 3];
            let mut hi = [f64::NEG_INFINITY; 3];
            for i in 0..8 {
                let c = std::array::from_fn(|a| if (i >> a) & 1 == 1 { max[a] } else { min[a] });
                let p = apply(m, c);
                for a in 0..3 {
                    lo[a] = lo[a].min(p[a]);
                    hi[a] = hi[a].max(p[a]);
                }
            }
            Region::Box { min: lo, max: hi }
        }
        Region::Sphere { center, radius } => Region::Sphere { center: apply(m, center), radius },
        Region::Cylinder { base, axis, radius, length } => Region::Cylinder { base: apply(m, base), axis: rotate(m, axis), radius, length },
        Region::Tube { base, axis, inner, outer, length } => Region::Tube { base: apply(m, base), axis: rotate(m, axis), inner, outer, length },
    }
}

/// The CAD study's load cases moved into the print frame.
fn study_cases(path: &Path, link_to_bed: &M34) -> Vec<Case> {
    let Ok(text) = std::fs::read_to_string(path) else { return Vec::new() };
    let Ok(study) = serde_json::from_str::<super::Study>(&text) else { return Vec::new() };
    let fixtures: Vec<Fixture> = study.supports.iter().map(|s| Fixture { name: "cad support".into(), target: Target::Region { region: move_region(&s.region, link_to_bed) }, fix: s.fix, optional: false }).collect();
    study
        .cases
        .iter()
        .map(|c| Case {
            name: format!("cad study: {}", c.name),
            note: "the CAD's own generative study case, moved to the print frame".into(),
            fixtures: fixtures.clone(),
            loads: c
                .loads
                .iter()
                .map(|l| match l {
                    super::Load::Force { region, force } => Load::Force { target: Target::Region { region: move_region(region, link_to_bed) }, force: rotate(link_to_bed, *force) },
                    super::Load::Torque { region, center, axis, moment } => Load::Torque { target: Target::Region { region: move_region(region, link_to_bed) }, center: apply(link_to_bed, *center), axis: rotate(link_to_bed, *axis), moment: *moment },
                    super::Load::Pressure { region, direction, pressure } => {
                        // As a force: pressure x the region's projected box area is not known
                        // here; take the pressure over a 1 mm² per node stand-in (rare in CAD
                        // studies).
                        Load::Force { target: Target::Region { region: move_region(region, link_to_bed) }, force: rotate(link_to_bed, direction.map(|d| d * pressure)) }
                    }
                })
                .collect(),
            acceleration: c.acceleration.map(|a| rotate(link_to_bed, a)),
        })
        .collect()
}

fn look_rank(look: &str) -> u8 {
    match look {
        "Mech" | "Core" => 3,
        "Shell" => 2,
        _ => 1,
    }
}

/// The hand-to-print-frame transform of one occurrence; `lo` is the shift of the file's frame
/// against the one `bed_file_to_hand` expects (zero when it maps the file as written).
fn hand_to_bed(b2h: &M34, lo: [f64; 3]) -> M34 {
    let mut h2b = invert(b2h);
    for r in 0..3 {
        h2b[4 * r + 3] += lo[r];
    }
    h2b
}

/// Points over a mesh about `spacing` apart, mapped by `m`, kept inside the box `lo..hi`.
fn surface_points(mesh: &super::Mesh, m: &M34, spacing: f64, lo: [f64; 3], hi: [f64; 3]) -> Vec<[f64; 3]> {
    let p = &mesh.positions;
    let v = |i: u32| -> [f64; 3] {
        let i = 3 * i as usize;
        apply(m, [p[i] as f64, p[i + 1] as f64, p[i + 2] as f64])
    };
    let inside = |q: &[f64; 3]| (0..3).all(|a| q[a] >= lo[a] && q[a] <= hi[a]);
    let mut out = Vec::new();
    for t in mesh.indices.chunks(3) {
        let (a, b, c) = (v(t[0]), v(t[1]), v(t[2]));
        let tlo: [f64; 3] = std::array::from_fn(|k| a[k].min(b[k]).min(c[k]));
        let thi: [f64; 3] = std::array::from_fn(|k| a[k].max(b[k]).max(c[k]));
        if (0..3).any(|k| thi[k] < lo[k] || tlo[k] > hi[k]) {
            continue;
        }
        let d = |x: [f64; 3], y: [f64; 3]| ((x[0] - y[0]).powi(2) + (x[1] - y[1]).powi(2) + (x[2] - y[2]).powi(2)).sqrt();
        let n = ((d(a, b).max(d(b, c)).max(d(c, a)) / spacing).ceil() as usize).clamp(1, 64);
        for i in 0..=n {
            for j in 0..=n - i {
                let (u, w) = (i as f64 / n as f64, j as f64 / n as f64);
                let q = std::array::from_fn(|k| a[k] + u * (b[k] - a[k]) + w * (c[k] - a[k]));
                if inside(&q) {
                    out.push(q);
                }
            }
        }
    }
    out
}

/// A link's frame at home from `links[]` (`frame_at_home_hand_m`: origin in m, rotation rows),
/// for a link no part file sits on.
fn link_frame_of_links(a: &Value, link: &str) -> Option<M34> {
    let l = a["links"].as_array()?.iter().find(|l| l["name"].as_str() == Some(link))?;
    let f = &l["frame_at_home_hand_m"];
    let o = arr3(&f["origin"])?;
    let r = f["rotation"].as_array()?;
    let row = |i: usize| r.get(i).and_then(arr3);
    let (r0, r1, r2) = (row(0)?, row(1)?, row(2)?);
    Some([r0[0], r0[1], r0[2], o[0] * 1000.0, r1[0], r1[1], r1[2], o[1] * 1000.0, r2[0], r2[1], r2[2], o[2] * 1000.0])
}

fn unit3(v: [f64; 3]) -> Option<[f64; 3]> {
    let n = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    (n > 1e-9).then(|| v.map(|x| x / n))
}

/// A pin's diameter from a spec that starts "D x L" ("3 x 8 mm ..."), mm.
fn pin_diameter(spec: &str) -> Option<f64> {
    let mut it = spec.split_whitespace();
    let d: f64 = it.next()?.parse().ok()?;
    (it.next()? == "x").then_some(d).filter(|d| *d > 0.0 && *d < 30.0)
}

/// True when surface points `pts` ring a pin (centre `c`, axis `axis`, length `len`) within
/// `reach` of its axis on at least half the turn (four of eight 45 degree sectors): the part
/// holds the pin in a bore or a fork, it does not only pass by it.
fn rings_pin(pts: &[[f64; 3]], c: [f64; 3], axis: [f64; 3], len: f64, reach: f64) -> bool {
    let Some(a) = unit3(axis) else { return false };
    let seed = if a[0].abs() < 0.9 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
    let s0 = seed[0] * a[0] + seed[1] * a[1] + seed[2] * a[2];
    let Some(u) = unit3(std::array::from_fn(|k| seed[k] - s0 * a[k])) else { return false };
    let v = [a[1] * u[2] - a[2] * u[1], a[2] * u[0] - a[0] * u[2], a[0] * u[1] - a[1] * u[0]];
    let mut sectors = [false; 8];
    for p in pts {
        let d = [p[0] - c[0], p[1] - c[1], p[2] - c[2]];
        let s = d[0] * a[0] + d[1] * a[1] + d[2] * a[2];
        if s.abs() > 0.5 * len {
            continue;
        }
        let (x, y) = (d[0] * u[0] + d[1] * u[1] + d[2] * u[2], d[0] * v[0] + d[1] * v[1] + d[2] * v[2]);
        if x * x + y * y > reach * reach {
            continue;
        }
        let k = ((y.atan2(x) + std::f64::consts::PI) / (std::f64::consts::PI / 4.0)).floor() as usize;
        sectors[k.min(7)] = true;
    }
    sectors.iter().filter(|s| **s).count() >= 4
}

/// A set screw by its spec ("set screw", ISO 4026 to 4029, DIN 913 to 916): no head.
fn is_set_screw(spec: &str) -> bool {
    let s = spec.to_ascii_lowercase();
    s.contains("set screw") || s.contains("grub screw") || ["iso 4026", "iso 4027", "iso 4028", "iso 4029", "din 913", "din 914", "din 915", "din 916"].iter().any(|k| s.contains(k))
}

/// Hole radius from a fastener's spec ("M3", "M6", "1/4-20"), mm.
fn hole_radius_of(spec: &str) -> f64 {
    if spec.contains("1/4") {
        return 3.3;
    }
    let digits: String = spec.split('M').nth(1).map(|r| r.chars().take_while(|c| c.is_ascii_digit()).collect()).unwrap_or_default();
    digits.parse::<f64>().map(|d| d / 2.0 + 0.1).unwrap_or(1.6)
}

/// Reads the assembly and lays out a job per printed part (one per part design, not per copy).
pub fn jobs(assembly: &Path, params: &AssemblyParams) -> Result<Vec<PartJob>, String> {
    let dir = assembly.parent().unwrap_or(Path::new("."));
    let text = std::fs::read_to_string(assembly).map_err(|e| format!("{}: {e}", assembly.display()))?;
    let a: Value = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", assembly.display()))?;
    let parts = a["parts"].as_array().ok_or("assembly: no parts")?;
    let mut occ = a["occurrences"].as_array().cloned().unwrap_or_default();
    // Joints between two printed parts of one link and one stiffness (a frame split for the
    // bed, mated by a spigot): neither rests on the other (rule 1c), so the pair is also tested
    // as one body, bonded at the mate, with the loads and supports of both (`joint_<a>_on_<b>`).
    let mut pairs: Vec<(Value, String, String)> = Vec::new();
    for m in a["mates"].as_array().cloned().unwrap_or_default() {
        let (Some(pa), Some(pb)) = (m["part"].as_str(), m["onto"].as_str()) else { continue };
        let (Some(qa), Some(qb)) = (parts.iter().find(|q| q["name"].as_str() == Some(pa)), parts.iter().find(|q| q["name"].as_str() == Some(pb))) else { continue };
        if qa["link"] != qb["link"] || look_rank(qa["look"].as_str().unwrap_or("")) != look_rank(qb["look"].as_str().unwrap_or("")) {
            continue;
        }
        let jname = format!("joint_{pa}_on_{pb}");
        let mut v = qa.clone();
        v["name"] = Value::String(jname.clone());
        v["_merge"] = serde_json::json!([pa, pb, m["type"].as_str().unwrap_or("mate")]);
        if v["files"]["stl"].is_null() {
            v["files"] = serde_json::json!({"stl": format!("parts/{pa}.stl")});
        }
        let extra: Vec<Value> = occ.iter().filter(|o| o["part"].as_str() == Some(pa)).map(|o| {
            let mut o = o.clone();
            o["part"] = Value::String(jname.clone());
            o
        }).collect();
        occ.extend(extra);
        pairs.push((v, pa.to_string(), pb.to_string()));
    }
    let occ = occ;
    let joints = a["joints"].as_array().cloned().unwrap_or_default();
    let tendons = a["tendons"].as_array().cloned().unwrap_or_default();
    let fasteners = a["fasteners"].as_array().cloned().unwrap_or_default();
    let bought = a["bought"].as_array().cloned().unwrap_or_default();
    // The bought pin a wrapping cylinder is (link frame): coaxial within 0.6 mm, the cylinder's
    // plane on the pin, and the cylinder the pin itself (its radius within 0.6 mm of the pin's,
    // from a "D x L" spec, or 2 mm and under when the spec gives no size) or a bought bearing
    // centred on the pin there. Its middle, axis, length and radius.
    let pin_of = |link: &str, c: [f64; 3], axis: [f64; 3], radius: f64| -> Option<([f64; 3], [f64; 3], f64, Option<f64>)> {
        let ax = unit3(axis)?;
        let off_axis = |q: [f64; 3], o: [f64; 3], pa: [f64; 3]| -> (f64, f64) {
            let d = [q[0] - o[0], q[1] - o[1], q[2] - o[2]];
            let s = d[0] * pa[0] + d[1] * pa[1] + d[2] * pa[2];
            ((d[0] * d[0] + d[1] * d[1] + d[2] * d[2] - s * s).max(0.0).sqrt(), s)
        };
        bought.iter().filter(|b| b["kind"].as_str() == Some("pin") && b["link"].as_str() == Some(link)).find_map(|b| {
            let (o, pa) = (arr3(&b["com_link_mm"])?, unit3(arr3(&b["axis_link"])?)?);
            if (pa[0] * ax[0] + pa[1] * ax[1] + pa[2] * ax[2]).abs() < 0.999 {
                return None;
            }
            let len = b["length_mm"].as_f64().unwrap_or(6.0);
            let (r, s) = off_axis(c, o, pa);
            if r > 0.6 || s.abs() > 0.5 * len + 1.0 {
                return None;
            }
            let pin_r = pin_diameter(b["spec"].as_str().unwrap_or_default()).map(|d| 0.5 * d);
            let on_pin = match pin_r {
                Some(pr) => radius <= pr + 0.6,
                None => radius <= 2.0,
            };
            let on_bearing = bought.iter().filter(|q| q["kind"].as_str() == Some("bearing") && q["link"].as_str() == Some(link)).any(|q| {
                arr3(&q["com_link_mm"]).is_some_and(|qc| {
                    let (qr, qs) = off_axis(qc, o, pa);
                    let (_, cs) = off_axis(c, o, pa);
                    qr < 0.6 && (qs - cs).abs() < 0.5 * len
                })
            });
            (on_pin || on_bearing).then_some((o, pa, len, pin_r))
        })
    };
    let mut poses: Vec<String> = Vec::new();
    for o in &occ {
        let pose = o["pose"].as_str().unwrap_or("home").to_string();
        if !poses.contains(&pose) && (params.tendon_poses.is_empty() || params.tendon_poses.contains(&pose)) {
            poses.push(pose);
        }
    }
    // A link's frame in a pose (from any occurrence on it).
    let link_frame = |link: &str, pose: &str| -> Option<M34> {
        occ.iter().find(|o| o["link"].as_str() == Some(link) && o["pose"].as_str().unwrap_or("home") == pose).and_then(|o| m34(&o["link_to_hand"]))
    };
    let stl_of = |q: &Value| -> PathBuf {
        let n = q["name"].as_str().unwrap_or_default();
        q["files"]["stl"].as_str().map(|s| dir.join(s)).unwrap_or_else(|| dir.join("parts").join(format!("{n}.stl")))
    };
    // Which file frame `bed_file_to_hand` maps: the file as written (CAD R5), or the file with
    // its lowest corner moved to the origin (pass 14, before the bed centring). The joints of
    // each part's link must fall in its box: the reading that puts more of them there wins.
    let shift_files = {
        let (mut as_written, mut cornered) = (0usize, 0usize);
        for p in parts {
            let (n, link) = (p["name"].as_str().unwrap_or_default(), p["link"].as_str().unwrap_or_default());
            let Some(b2h) = occ.iter().find(|o| o["part"].as_str() == Some(n)).and_then(|o| m34(&o["bed_file_to_hand"])) else { continue };
            let js: Vec<[f64; 3]> = joints.iter().filter(|j| j["child"].as_str() == Some(link) || j["parent"].as_str() == Some(link)).filter_map(|j| arr3(&j["origin_hand_at_home_m"])).collect();
            if js.is_empty() {
                continue;
            }
            let Ok(m) = super::voxelize::load_stl(&stl_of(p)) else { continue };
            let (lo, hi) = super::voxelize::bounds(&m);
            let inside = |h2b: &M34| js.iter().filter(|o| {
                let q = apply(h2b, o.map(|x| x * 1000.0));
                (0..3).all(|i| q[i] >= lo[i] - 3.0 && q[i] <= hi[i] + 3.0)
            }).count();
            as_written += inside(&hand_to_bed(&b2h, [0.0; 3]));
            cornered += inside(&hand_to_bed(&b2h, lo));
        }
        cornered > as_written
    };
    let corner = |lo: [f64; 3]| if shift_files { lo } else { [0.0; 3] };
    let mut out = Vec::new();
    let all: Vec<Value> = parts.iter().cloned().chain(pairs.iter().map(|p| p.0.clone())).collect();
    // A part's file frame in the hand (home pose), with the cornering the files need.
    let file_to_hand = |q: &Value, lo: [f64; 3]| -> Option<M34> {
        let qn = q["name"].as_str().unwrap_or_default();
        let mut q2h = occ.iter().find(|o| o["part"].as_str() == Some(qn) && o["pose"].as_str().unwrap_or("home") == "home").or_else(|| occ.iter().find(|o| o["part"].as_str() == Some(qn))).and_then(|o| m34(&o["bed_file_to_hand"]))?;
        let shift = rotate(&q2h, corner(lo));
        for r in 0..3 {
            q2h[4 * r + 3] -= shift[r];
        }
        Some(q2h)
    };
    for p in &all {
        let name = p["name"].as_str().unwrap_or_default().to_string();
        let link = p["link"].as_str().unwrap_or_default();
        let stl = stl_of(p);
        let rule_for = |f: &dyn Fn(&PartRule) -> bool| params.rules.iter().filter(|r| r.matches.iter().any(|m| name.contains(m.as_str())) && f(r)).cloned().collect::<Vec<_>>();
        let rules = rule_for(&|_| true);
        let mat_name = rules.iter().find_map(|r| r.material.clone()).unwrap_or_else(|| p["material"].as_str().unwrap_or("PETG").to_string());
        let material = PrintMaterial::preset(&mat_name).unwrap_or_else(|| PrintMaterial::preset("PETG").expect("preset"));
        let mut skip = rules.iter().find_map(|r| r.skip.clone());
        let mut merged: Option<super::Mesh> = None;
        if !stl.exists() {
            skip = Some(format!("no STL at {}", stl.display()));
        }
        let o = occ.iter().find(|o| o["part"].as_str() == Some(&name) && o["pose"].as_str().unwrap_or("home") == "home").or_else(|| occ.iter().find(|o| o["part"].as_str() == Some(&name)));
        let bed_to_hand = o.and_then(|o| m34(&o["bed_file_to_hand"]));
        let link_to_hand = o.and_then(|o| m34(&o["link_to_hand"]));
        let mut input = AutoInput { params: params.params.clone(), ..AutoInput::default() };
        if let Some(f) = rules.iter().find_map(|r| r.press_force) {
            input.params.press_force = f;
        }
        for r in &rules {
            input.params.hits.extend(r.hits.iter().cloned());
        }
        let covered = p["look"].as_str() == Some("Core") && parts.iter().any(|q| q["link"].as_str() == Some(link) && matches!(q["look"].as_str(), Some("Shell") | Some("Pad")));
        if covered {
            input.params.contact_at = "between_pins".into();
        }
        if let Some(b2h) = bed_to_hand {
            // The part's box in the print frame, for the joint filter.
            let file = super::voxelize::load_stl(&stl).ok();
            let h2b = hand_to_bed(&b2h, corner(file.as_ref().map(|m| super::voxelize::bounds(m).0).unwrap_or([0.0; 3])));
            // A joint pair: the other part's mesh moved into this one's frame and added.
            let own = match (&file, p["_merge"][1].as_str()) {
                (Some(m), Some(pb)) => {
                    let qb = parts.iter().find(|q| q["name"].as_str() == Some(pb));
                    let other = qb.map(|q| stl_of(q)).and_then(|f| super::voxelize::load_stl(&f).ok());
                    match (qb, other) {
                        (Some(qb), Some(om)) => {
                            let q2h = file_to_hand(qb, super::voxelize::bounds(&om).0);
                            q2h.map(|q2h| {
                                let q2b = compose(&h2b, &q2h);
                                let mut mm = m.clone();
                                let base = (mm.positions.len() / 3) as u32;
                                for v in om.positions.chunks(3) {
                                    let w = apply(&q2b, [v[0] as f64, v[1] as f64, v[2] as f64]);
                                    mm.positions.extend(w.iter().map(|&x| x as f32));
                                }
                                mm.indices.extend(om.indices.iter().map(|&i| i + base));
                                mm
                            })
                        }
                        _ => None,
                    }
                }
                _ => file.clone(),
            };
            if p["_merge"].is_array() {
                merged = own.clone();
                if merged.is_none() {
                    skip = Some("the joint's two parts could not be read".into());
                }
            }
            let bbox = own.as_ref().map(super::voxelize::bounds);
            // A pad or skin rests on its link's stiffer parts and takes no joint of its own.
            let soft = matches!(p["look"].as_str(), Some("Pad") | Some("Skin"));
            for j in joints.iter().filter(|_| !soft) {
                let (parent, child) = (j["parent"].as_str().unwrap_or_default(), j["child"].as_str().unwrap_or_default());
                let role = if child == link { "support" } else if parent == link { "load" } else { continue };
                let (Some(o), Some(ax)) = (arr3(&j["origin_hand_at_home_m"]), arr3(&j["axis_hand_at_home"])) else { continue };
                let mut jname = j["name"].as_str().unwrap_or_default().to_string();
                // A joint carried by a pin elsewhere (`carried_by`: an abduction that rocks the
                // MCP pin in its bore, with no pin of its own) loads the part through that bought
                // pin: its middle, axis and length, placed by the pin's own link at home.
                let carrier = j["carried_by"]["pin"].as_str().and_then(|pn| {
                    let b = bought.iter().find(|b| b["name"].as_str() == Some(pn) && b["kind"].as_str() == Some("pin"))?;
                    let bl = b["link"].as_str()?;
                    let l2h = link_frame(bl, "home").or_else(|| link_frame_of_links(&a, bl))?;
                    let (pc, pa) = (arr3(&b["com_link_mm"])?, arr3(&b["axis_link"])?);
                    Some((pn.to_string(), apply(&l2h, pc), rotate(&l2h, pa), b["length_mm"].as_f64().unwrap_or(6.0)))
                });
                let (c, axis) = match &carrier {
                    Some((pn, pc, pa, _)) => {
                        jname = format!("{jname} via {pn}");
                        (apply(&h2b, *pc), rotate(&h2b, *pa))
                    }
                    None => (apply(&h2b, o.map(|x| x * 1000.0)), rotate(&h2b, ax)),
                };
                if let Some((lo, hi)) = bbox {
                    // Distance from the box to the axis line, sampled along it.
                    let close = (-40..=40).any(|k| {
                        let q: [f64; 3] = std::array::from_fn(|i| c[i] + axis[i] * k as f64);
                        (0..3).all(|i| q[i] >= lo[i] - 3.0 && q[i] <= hi[i] + 3.0)
                    });
                    if !close {
                        continue;
                    }
                }
                // A pin runs through the whole part: its seat spans the part's extent along the
                // axis (the wall filter keeps only the material round it: fork prongs, drums); a
                // carrying pin keeps its own length.
                let (center, length) = match bbox {
                    _ if carrier.is_some() => (c, carrier.as_ref().map(|x| x.3)),
                    Some((lo, hi)) => {
                        let a = super::grid::unit(axis);
                        let proj: Vec<f64> = (0..8).map(|i| (0..3).map(|k| (if (i >> k) & 1 == 1 { hi[k] } else { lo[k] } - c[k]) * a[k]).sum::<f64>()).collect();
                        let (t0, t1) = (proj.iter().copied().fold(f64::INFINITY, f64::min), proj.iter().copied().fold(f64::NEG_INFINITY, f64::max));
                        let tm = 0.5 * (t0 + t1);
                        (std::array::from_fn(|k| c[k] + a[k] * tm), Some(t1 - t0))
                    }
                    None => (c, p["pins"].as_array().and_then(|ps| ps.iter().find(|x| x["joint"].as_str() == Some(&jname))).and_then(|x| x["length_mm"].as_f64())),
                };
                // A joint whose axis runs along the part (a pronation bearing down a forearm) is
                // not a pin through it: the part turns on a bearing at one end. It is left out,
                // so the part hangs at that end (rule 1b, the end away from its load pins).
                if let (Some((lo, hi)), Some(len), None) = (bbox, length, &carrier) {
                    let a = super::grid::unit(axis);
                    let across = (0..3).map(|k| (hi[k] - lo[k]) * (1.0 - a[k] * a[k]).max(0.0).sqrt()).fold(0.0, f64::max);
                    if len > 2.0 * across && bbox.is_some() {
                        continue;
                    }
                }
                // Two joints on one pin (an abduction carried by the MCP pin of the same part)
                // are one seat: the first one keeps it.
                let a = super::grid::unit(axis);
                let same = input.pins.iter().any(|q| {
                    let d = [center[0] - q.center[0], center[1] - q.center[1], center[2] - q.center[2]];
                    let s = d[0] * a[0] + d[1] * a[1] + d[2] * a[2];
                    let qa = super::grid::unit(q.axis);
                    (qa[0] * a[0] + qa[1] * a[1] + qa[2] * a[2]).abs() > 0.999 && (d[0] * d[0] + d[1] * d[1] + d[2] * d[2] - s * s).max(0.0).sqrt() < 0.6
                });
                if same {
                    continue;
                }
                input.pins.push(Pin {
                    name: jname,
                    center,
                    axis,
                    radius: None,
                    length,
                    role: role.into(),
                    force: if role == "load" { params.pin_force } else { None },
                });
            }
            // A part on a link with no joint of its own hangs on its bores; a pad or skin hangs
            // on what it rests on (its holes are not pins).
            input.params.detect_bores = input.pins.is_empty() && !soft;
            for r in &rules {
                for t in &r.torques {
                    if let Some(p) = input.pins.iter().find(|p| p.name == t.joint || p.name.starts_with(&format!("{} via ", t.joint))) {
                        input.params.torques.push(PinTorque { pin: p.name.clone(), moment: t.moment, name: t.name.clone() });
                    }
                }
            }
            if params.cad_studies {
                if let Some(l2h) = link_to_hand {
                    let l2b = compose(&h2b, &l2h);
                    input.extra_cases = study_cases(&dir.join("studies").join(format!("{name}.json")), &l2b);
                }
            }
            if let Some((lo, hi)) = bbox {
                // The part's own surface, hashed by 2 mm cells: a site or a screw belongs to the
                // part when its surface is within reach (the box alone takes in whatever a hollow
                // sleeve or cap encloses).
                let id: M34 = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];
                let skin_pts = own.as_ref().map(|m| surface_points(m, &id, 1.0, lo.map(|x| x - 1.0), hi.map(|x| x + 1.0))).unwrap_or_default();
                let mut cells: std::collections::HashMap<[i64; 3], Vec<[f64; 3]>> = std::collections::HashMap::new();
                for q in &skin_pts {
                    cells.entry(q.map(|x| (x / 2.0).floor() as i64)).or_default().push(*q);
                }
                let near = |q: [f64; 3], m: f64| -> bool {
                    let k = q.map(|x| (x / 2.0).floor() as i64);
                    let r = (m / 2.0).ceil() as i64 + 1;
                    for dx in -r..=r {
                        for dy in -r..=r {
                            for dz in -r..=r {
                                if let Some(l) = cells.get(&[k[0] + dx, k[1] + dy, k[2] + dz]) {
                                    if l.iter().any(|p| (0..3).map(|i| (p[i] - q[i]).powi(2)).sum::<f64>() <= m * m) {
                                        return true;
                                    }
                                }
                            }
                        }
                    }
                    false
                };
                // Rule 1c: the stiffer parts of the link this one rests on.
                if params.contacts {
                    let rank = look_rank(p["look"].as_str().unwrap_or(""));
                    for q in parts.iter().filter(|q| q["link"].as_str() == Some(link) && q["name"] != p["name"] && look_rank(q["look"].as_str().unwrap_or("")) > rank) {
                        let qn = q["name"].as_str().unwrap_or_default();
                        let Some(qb2h) = occ.iter().find(|o| o["part"].as_str() == Some(qn) && o["pose"].as_str().unwrap_or("home") == "home").or_else(|| occ.iter().find(|o| o["part"].as_str() == Some(qn))).and_then(|o| m34(&o["bed_file_to_hand"])) else { continue };
                        let Ok(qm) = super::voxelize::load_stl(&stl_of(q)) else { continue };
                        let (qlo, _) = super::voxelize::bounds(&qm);
                        // Their file to the hand, then into this part's print frame.
                        let mut q2h = qb2h;
                        let shift = rotate(&qb2h, corner(qlo));
                        for r in 0..3 {
                            q2h[4 * r + 3] -= shift[r];
                        }
                        let q2b = compose(&h2b, &q2h);
                        let pts = surface_points(&qm, &q2b, 0.5, lo.map(|x| x - 1.0), hi.map(|x| x + 1.0));
                        if pts.len() >= 8 {
                            input.contacts.push(Contact { name: qn.to_string(), points: pts, reach: None });
                        }
                    }
                }
                // A site or screw within reach of a stiffer part of the link belongs to that part
                // (a sleeve over the frame, a pad over its shell), unless named after this one.
                let stiffer: Vec<[f64; 3]> = input.contacts.iter().flat_map(|c| c.points.iter().copied()).collect();
                let mut scells: std::collections::HashMap<[i64; 3], Vec<[f64; 3]>> = std::collections::HashMap::new();
                for q in &stiffer {
                    scells.entry(q.map(|x| (x / 2.0).floor() as i64)).or_default().push(*q);
                }
                let by_stiffer = |q: [f64; 3], m: f64| -> bool {
                    let k = q.map(|x| (x / 2.0).floor() as i64);
                    let r = (m / 2.0).ceil() as i64 + 1;
                    (-r..=r).any(|dx| (-r..=r).any(|dy| (-r..=r).any(|dz| scells.get(&[k[0] + dx, k[1] + dy, k[2] + dz]).is_some_and(|l| l.iter().any(|p| (0..3).map(|i| (p[i] - q[i]).powi(2)).sum::<f64>() <= m * m)))))
                };
                // Rule 3: the tendons passing on the part, in each pose.
                for pose in &poses {
                    let Some(pb2h) = occ.iter().find(|o| o["part"].as_str() == Some(&name) && o["pose"].as_str().unwrap_or("home") == pose).and_then(|o| m34(&o["bed_file_to_hand"])) else { continue };
                    let ph2b = hand_to_bed(&pb2h, corner(lo));
                    for t in &tendons {
                        let tname = t["name"].as_str().unwrap_or_default();
                        let unit_name = t["unit"].as_str().unwrap_or_default();
                        let tension = params.tendon_forces.iter().find(|f| f.matches.iter().any(|m| (!unit_name.is_empty() && unit_name.contains(m.as_str())) || tname.contains(m.as_str()))).map(|f| f.force).unwrap_or(params.params.actuator_force);
                        for (bi, b) in t["branches"].as_array().cloned().unwrap_or_default().iter().enumerate() {
                            let div = b["divisor"].as_f64().unwrap_or(1.0).max(1e-6);
                            let els = b["elements"].as_array().cloned().unwrap_or_default();
                            // The path in the hand frame (a cylinder by the point where the tendon leaves it).
                            let pts: Vec<Option<[f64; 3]>> = els
                                .iter()
                                .map(|e| {
                                    let l2h = link_frame(e["link"].as_str()?, pose)?;
                                    let at = arr3(&e["pos_link_mm"]).or_else(|| arr3(&e["sidesite_link_mm"])).or_else(|| arr3(&e["centre_link_mm"]))?;
                                    Some(apply(&l2h, at))
                                })
                                .collect();
                            for (i, e) in els.iter().enumerate() {
                                if e["link"].as_str() != Some(link) {
                                    continue;
                                }
                                let Some(at) = pts[i] else { continue };
                                // The tendon ends here (its insertion): a hold in the other cases.
                                if i + 1 == els.len() && pose == &poses[0] && !soft {
                                    let point = apply(&ph2b, at);
                                    if near(point, 3.0) && !by_stiffer(point, 3.0) {
                                        input.tendon_ends.push(TendonEnd { name: format!("{tname}{}", if t["branches"].as_array().map(|v| v.len()).unwrap_or(1) > 1 { format!(" branch {}", bi + 1) } else { String::new() }), point });
                                    }
                                }
                                let mut f = [0.0; 3];
                                let mut legs: Vec<[f64; 3]> = Vec::new();
                                for k in [i.wrapping_sub(1), i + 1] {
                                    if let Some(Some(q)) = pts.get(k) {
                                        if let Some(u) = unit3([q[0] - at[0], q[1] - at[1], q[2] - at[2]]) {
                                            legs.push(u);
                                            for c in 0..3 {
                                                f[c] += u[c] * tension / div;
                                            }
                                        }
                                    }
                                }
                                let mag = (f[0] * f[0] + f[1] * f[1] + f[2] * f[2]).sqrt();
                                // A wrapping cylinder: the load goes on the drum's arc of contact
                                // or, for a bought pin, on its bores; the anchor point is where it
                                // meets the part (not the side site off the surface).
                                let mut wrap: Option<Wrap> = None;
                                let mut point = apply(&ph2b, at);
                                if e["type"].as_str() == Some("cylinder") {
                                    if let (Some(c), Some(ax), Some(r), Some(l2h)) = (arr3(&e["centre_link_mm"]), arr3(&e["axis_link"]), e["radius_mm"].as_f64(), link_frame(link, pose)) {
                                        let l2b = compose(&ph2b, &l2h);
                                        let angle = match legs.as_slice() {
                                            [u, v] => 180.0 - (u[0] * v[0] + u[1] * v[1] + u[2] * v[2]).clamp(-1.0, 1.0).acos().to_degrees(),
                                            _ => 90.0,
                                        };
                                        let (cb, axb) = (apply(&l2b, c), rotate(&l2b, ax));
                                        let fb = rotate(&ph2b, f);
                                        let fu = unit3(fb).unwrap_or([0.0, 0.0, 1.0]);
                                        let a_u = unit3(axb).unwrap_or([0.0, 0.0, 1.0]);
                                        let s = fu[0] * a_u[0] + fu[1] * a_u[1] + fu[2] * a_u[2];
                                        let across = unit3([fu[0] - s * a_u[0], fu[1] - s * a_u[1], fu[2] - s * a_u[2]]).unwrap_or(fu);
                                        match pin_of(link, c, ax, r) {
                                            Some((pc, pa, plen, pr)) => {
                                                let pcb = apply(&l2b, pc);
                                                let rr = pr.unwrap_or(r);
                                                // The pin loads this part only when the part
                                                // holds it: its surface rings the pin (a bore or
                                                // a fork) on at least half the turn. A pin that
                                                // only passes by the part belongs to another, and
                                                // the site is noted as skipped here.
                                                let passes_by = !rings_pin(&skin_pts, pcb, rotate(&l2b, pa), plen, rr + 1.0);
                                                point = std::array::from_fn(|k| cb[k] + across[k] * rr);
                                                wrap = Some(Wrap { center: cb, axis: rotate(&l2b, pa), radius: r, angle_deg: angle, pin: Some(WrapPin { center: pcb, length: plen, radius: pr, passes_by }) });
                                            }
                                            None => {
                                                point = std::array::from_fn(|k| cb[k] - across[k] * r);
                                                wrap = Some(Wrap { center: cb, axis: a_u, radius: r, angle_deg: angle, pin: None });
                                            }
                                        }
                                    }
                                }
                                if mag < 1.0 || soft || !near(point, 3.0) || by_stiffer(point, 3.0) {
                                    continue;
                                }
                                let branch = if t["branches"].as_array().map(|v| v.len()).unwrap_or(1) > 1 { format!(" branch {}", bi + 1) } else { String::new() };
                                input.anchors.push(Anchor {
                                    name: format!("{tname}{branch} at {}", e["name"].as_str().unwrap_or("site")),
                                    point,
                                    direction: rotate(&ph2b, f),
                                    force: Some(mag),
                                    group: Some(format!("tendon {tname} {:.0} N ({pose})", tension / div)),
                                    legs: if wrap.is_none() { legs.iter().map(|u| rotate(&ph2b, *u)).collect() } else { Vec::new() },
                                    wrap,
                                });
                            }
                        }
                    }
                }
                // Rule 6: screws and inserts in the part.
                if let Some(l2h) = link_to_hand {
                    let l2b = compose(&h2b, &l2h);
                    for f in fasteners.iter().filter(|f| f["link"].as_str() == Some(link) && matches!(f["kind"].as_str(), Some("screw") | Some("insert"))) {
                        let (Some(c), Some(d)) = (arr3(&f["centre_link_mm"]), arr3(&f["insertion_direction_link"])) else { continue };
                        let (c, d) = (apply(&l2b, c), rotate(&l2b, d));
                        let len = f["length_mm"].as_f64().unwrap_or(6.0);
                        let a = unit3(d).unwrap_or([0.0, 0.0, 1.0]);
                        let r = hole_radius_of(f["spec"].as_str().unwrap_or("M3"));
                        // The hole runs through this part: its wall at the head end or the middle.
                        let head: [f64; 3] = std::array::from_fn(|k| c[k] - a[k] * len / 2.0);
                        let fname = f["name"].as_str().unwrap_or_default();
                        // A screw named after another part (screw_forearm_frame_3) is that part's.
                        let others_name = parts.iter().filter_map(|q| q["name"].as_str()).any(|n| n != name && n.len() > name.len().min(4) && fname.contains(n) && !name.contains(n));
                        if !(near(head, r + 1.0) || near(c, r + 1.0)) || (!fname.contains(name.as_str()) && (others_name || by_stiffer(head, r + 1.0))) {
                            continue;
                        }
                        input.fasteners.push(Fastener {
                            name: f["name"].as_str().unwrap_or_default().to_string(),
                            base: std::array::from_fn(|k| c[k] - a[k] * len / 2.0),
                            axis: a,
                            length: len,
                            radius: hole_radius_of(f["spec"].as_str().unwrap_or("M3")),
                            preload: None,
                            insert: f["kind"].as_str() == Some("insert"),
                            set_screw: is_set_screw(f["spec"].as_str().unwrap_or_default()),
                        });
                    }
                }
            }
        }
        let infill = rules.iter().find_map(|r| r.infill);
        out.push(PartJob { name, stl, material, input, skip, infill, mesh: merged });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transforms_invert() {
        let c = (0.3f64).cos();
        let s = (0.3f64).sin();
        let m: M34 = [c, -s, 0.0, 5.0, s, c, 0.0, -2.0, 0.0, 0.0, 1.0, 7.0];
        let p = [1.0, 2.0, 3.0];
        let back = apply(&invert(&m), apply(&m, p));
        for a in 0..3 {
            assert!((back[a] - p[a]).abs() < 1e-12);
        }
        let id = compose(&invert(&m), &m);
        assert!((id[0] - 1.0).abs() < 1e-12 && id[3].abs() < 1e-12);
    }

    #[test]
    fn a_pin_belongs_to_the_part_that_rings_it() {
        // A bore wall of radius 1.6 round a pin along z, and a flat face that only passes by it.
        let bore: Vec<[f64; 3]> = (0..24).flat_map(|i| {
            let t = i as f64 * std::f64::consts::TAU / 24.0;
            [-2.0, 0.0, 2.0].map(|z| [1.6 * t.cos(), 1.6 * t.sin(), z])
        }).collect();
        let face: Vec<[f64; 3]> = (-4..=4).flat_map(|x| (-4..=4).map(move |z| [x as f64 * 0.5, 2.2, z as f64 * 0.5])).collect();
        assert!(rings_pin(&bore, [0.0; 3], [0.0, 0.0, 1.0], 8.0, 2.5));
        assert!(!rings_pin(&face, [0.0; 3], [0.0, 0.0, 1.0], 8.0, 2.5));
        assert!(!rings_pin(&bore, [0.0, 0.0, 20.0], [0.0, 0.0, 1.0], 8.0, 2.5));
    }

    #[test]
    fn an_assembly_file_gives_jobs() {
        let dir = std::env::temp_dir().join(format!("vf-asm-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("parts")).unwrap();
        let m = super::super::voxelize::block_with_hole([0.0; 3], [30.0, 10.0, 6.0], 5.0, 5.0, 1.6, 32);
        std::fs::write(dir.join("parts/link_a.stl"), super::super::export::stl(&m, "a")).unwrap();
        let id = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];
        let a = serde_json::json!({
            "parts": [{"name": "link_a", "link": "a", "material": "PLA+", "files": {"stl": "parts/link_a.stl"}, "pins": [{"joint": "j0", "length_mm": 6.0}]}],
            "occurrences": [{"part": "link_a", "pose": "home", "bed_file_to_hand": id, "link_to_hand": id}],
            "joints": [
                {"name": "j0", "parent": "base", "child": "a", "origin_hand_at_home_m": [0.005, 0.005, 0.003], "axis_hand_at_home": [0.0, 0.0, 1.0]},
                {"name": "far", "parent": "a", "child": "b", "origin_hand_at_home_m": [0.5, 0.5, 0.5], "axis_hand_at_home": [0.0, 0.0, 1.0]}
            ]
        });
        std::fs::write(dir.join("assembly.json"), a.to_string()).unwrap();
        let jobs = jobs(&dir.join("assembly.json"), &AssemblyParams::default()).unwrap();
        assert_eq!(jobs.len(), 1);
        let j = &jobs[0];
        assert_eq!(j.material.name, "PLA+");
        assert_eq!(j.input.pins.len(), 1, "{:?}", j.input.pins);
        assert_eq!(j.input.pins[0].role, "support");
        assert!((j.input.pins[0].center[0] - 5.0).abs() < 1e-9);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Tendons, fasteners and a pad on its shell, from the file alone.
    #[test]
    fn tendons_fasteners_and_contacts_come_from_the_file() {
        let dir = std::env::temp_dir().join(format!("vf-asm2-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("parts")).unwrap();
        let shell = super::super::voxelize::block_with_hole([0.0; 3], [30.0, 10.0, 6.0], 5.0, 5.0, 1.6, 32);
        let pad = super::super::voxelize::box_mesh([0.0, 0.0, 0.0], [10.0, 10.0, 2.0]);
        std::fs::write(dir.join("parts/s.stl"), super::super::export::stl(&shell, "s")).unwrap();
        std::fs::write(dir.join("parts/p.stl"), super::super::export::stl(&pad, "p")).unwrap();
        let id = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];
        // The pad sits on the shell's top face at x 18..28.
        let pad_place = [1.0, 0.0, 0.0, 18.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 6.0];
        let a = serde_json::json!({
            "parts": [
                {"name": "s", "link": "a", "look": "Shell", "material": "PETG", "files": {"stl": "parts/s.stl"}},
                {"name": "p", "link": "a", "look": "Pad", "material": "TPU 95A", "files": {"stl": "parts/p.stl"}}
            ],
            "occurrences": [
                {"part": "s", "link": "a", "pose": "home", "bed_file_to_hand": id, "link_to_hand": id},
                {"part": "p", "link": "a", "pose": "home", "bed_file_to_hand": pad_place, "link_to_hand": id},
                {"link": "base", "part": "x", "pose": "home", "bed_file_to_hand": id, "link_to_hand": id}
            ],
            "joints": [{"name": "j0", "parent": "base", "child": "a", "origin_hand_at_home_m": [0.005, 0.005, 0.003], "axis_hand_at_home": [0.0, 0.0, 1.0]}],
            "tendons": [{"name": "fdp", "unit": "FDP2", "branches": [{"divisor": 1.0, "elements": [
                {"link": "base", "name": "spool", "pos_link_mm": [-40.0, 5.0, 3.0], "type": "site"},
                {"link": "a", "name": "guide", "pos_link_mm": [15.0, 0.0, 3.0], "type": "site"},
                {"link": "a", "name": "insertion", "pos_link_mm": [28.0, 5.0, 3.0], "type": "site"}
            ]}]}],
            "fasteners": [{"name": "m3", "kind": "screw", "link": "a", "spec": "ISO 4762 M3x6", "centre_link_mm": [25.0, 5.0, 3.0], "insertion_direction_link": [0.0, 0.0, -1.0], "length_mm": 6.0}]
        });
        std::fs::write(dir.join("assembly.json"), a.to_string()).unwrap();
        let params = AssemblyParams { tendon_forces: vec![TendonForce { matches: vec!["FDP".into()], force: 100.0 }], contacts: true, ..AssemblyParams::default() };
        let jobs = jobs(&dir.join("assembly.json"), &params).unwrap();
        let s = jobs.iter().find(|j| j.name == "s").unwrap();
        // Two sites on the shell, one tendon case; the guide turns the tendon, the end pulls back.
        assert_eq!(s.input.anchors.len(), 2, "{:?}", s.input.anchors);
        assert!(s.input.anchors.iter().all(|a| a.group.as_deref() == Some("tendon fdp 100 N (home)")));
        let end = s.input.anchors.iter().find(|a| a.name.contains("insertion")).unwrap();
        assert!((end.force.unwrap() - 100.0).abs() < 1e-6 && end.direction[0] < 0.0);
        assert_eq!(s.input.fasteners.len(), 1);
        assert!((s.input.fasteners[0].radius - 1.6).abs() < 1e-9);
        assert!(s.input.contacts.is_empty(), "the shell rests on nothing stiffer");
        let p = jobs.iter().find(|j| j.name == "p").unwrap();
        assert_eq!(p.input.contacts.len(), 1);
        // The shell's top face, in the pad's frame, is its bottom face (z = 0).
        assert!(p.input.contacts[0].points.iter().any(|q| q[2].abs() < 1e-6 && q[0] > 1.0 && q[0] < 9.0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_split_part_is_also_tested_as_one_joined_body() {
        // Two Mech halves of one link, the second spigoted onto the first: each is a job, and the
        // pair is one more job whose mesh holds both, the second moved into the first's frame.
        let dir = std::env::temp_dir().join(format!("vf-asm3-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("parts")).unwrap();
        let half = super::super::voxelize::box_mesh([0.0; 3], [10.0, 10.0, 20.0]);
        std::fs::write(dir.join("parts/lo.stl"), super::super::export::stl(&half, "lo")).unwrap();
        std::fs::write(dir.join("parts/hi.stl"), super::super::export::stl(&half, "hi")).unwrap();
        let id = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];
        let up = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 20.0];
        let a = serde_json::json!({
            "parts": [
                {"name": "lo", "link": "a", "look": "Mech", "material": "PETG", "files": {"stl": "parts/lo.stl"}},
                {"name": "hi", "link": "a", "look": "Mech", "material": "PETG", "files": {"stl": "parts/hi.stl"}}
            ],
            "occurrences": [
                {"part": "lo", "link": "a", "pose": "home", "bed_file_to_hand": id, "link_to_hand": id},
                {"part": "hi", "link": "a", "pose": "home", "bed_file_to_hand": up, "link_to_hand": id}
            ],
            "mates": [{"part": "hi", "onto": "lo", "type": "spigot"}, {"part": "x", "onto": "lo", "type": "spigot"}]
        });
        std::fs::write(dir.join("assembly.json"), a.to_string()).unwrap();
        let jobs = jobs(&dir.join("assembly.json"), &AssemblyParams::default()).unwrap();
        assert_eq!(jobs.len(), 3, "{:?}", jobs.iter().map(|j| &j.name).collect::<Vec<_>>());
        let pair = jobs.iter().find(|j| j.name == "joint_hi_on_lo").unwrap();
        let m = pair.mesh.as_ref().unwrap();
        assert_eq!(m.indices.len(), 2 * half.indices.len());
        // In hi's frame, lo sits below it: z from -20 to 20.
        let (lo, hi) = super::super::voxelize::bounds(m);
        assert!((lo[2] + 20.0).abs() < 1e-4 && (hi[2] - 20.0).abs() < 1e-4, "{lo:?} {hi:?}");
        assert!(pair.skip.is_none() && jobs.iter().filter(|j| j.mesh.is_none()).count() == 2);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
