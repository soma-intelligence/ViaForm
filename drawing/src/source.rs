//! The design as the drawing sees it: the only file that touches the SolidCraft `Session`.
//! Bodies are read in process from the world state (placed through component occurrences):
//! exact B-rep records, persistent edge names in record order, meshes for occlusion.

use std::sync::Arc;

use solidcore_record::Vec3;
use solidcraft_engine::geom::prelude::*;
use solidcore_record::brep::Brep;
use solidcraft_engine::Session;
use solidcraft_engine::doc::naming;
use solidcraft_engine::geom::Mesh;
use solidcraft_engine::geom::brep::eval::CurveEval;
use solidcraft_engine::geom::hlr::Placement;

use crate::error::{DrawError, Result};

/// One body of the design, ready for the drawing (Send and Clone).
#[derive(Clone)]
pub struct BodySrc {
    pub name: String,
    /// The exact B-rep, placed in the world.
    pub record: Brep,
    /// Persistent edge names, one per record edge, in record order.
    pub edge_names: Vec<String>,
    /// False when some face's name was worked out from geometry rather than exact history.
    pub exact_names: bool,
    pub mesh: Arc<Mesh>,
    pub placement: Placement,
    /// The kernel body, for sections.
    pub body: solidcraft_engine::kernel::Body,
    /// Shown in the design (views with no body list draw the shown ones).
    pub visible: bool,
}

/// A cosmetic thread of the design (ISO metric reading: major diameter and pitch, mm).
#[derive(Clone, Debug)]
pub struct ThreadSrc {
    pub body: String,
    pub feature: u64,
    pub designation: String,
    pub major: f64,
    pub pitch: f64,
    pub internal: bool,
    pub axis_point: [f64; 3],
    pub axis: [f64; 3],
    pub start: f64,
    pub end: f64,
}

/// The bodies a drawing reads at one design revision.
#[derive(Clone, Default)]
pub struct BodySet {
    pub bodies: Vec<BodySrc>,
    pub revision: u64,
    /// Bodies left out because they have no exact B-rep (mesh bodies).
    pub skipped: Vec<String>,
    pub threads: Vec<ThreadSrc>,
    /// Hole features of the design, for callouts.
    pub holes: Vec<HoleSrc>,
    /// Bodies the views name that the design no longer has (their views are orphaned).
    pub missing: Vec<String>,
}

/// A hole feature: what the callout says.
#[derive(Clone, Debug)]
pub struct HoleSrc {
    pub feature: u64,
    pub diameter: f64,
    /// None: through all.
    pub depth: Option<f64>,
    pub kind: String,
    pub cb: Option<(f64, f64)>,
    pub cs: Option<(f64, f64)>,
    pub thread: Option<String>,
    pub thread_depth: Option<f64>,
    pub points: usize,
}

impl BodySet {
    pub fn index(&self, name: &str) -> Option<usize> {
        self.bodies.iter().position(|b| b.name == name)
    }
    pub fn placements(&self) -> Vec<Placement> {
        self.bodies.iter().map(|b| b.placement).collect()
    }
}

/// The bodies named in `wanted` (every visible body when empty) at design `revision`. An unknown
/// name is `not_found`, naming it; a body without exact B-rep is skipped and listed.
pub fn read(cad: &Session, wanted: &[String], revision: u64) -> Result<BodySet> {
    let set = read_where(cad, wanted, revision, &|name, visible| if wanted.is_empty() { visible } else { wanted.iter().any(|w| w == name) })?;
    match set.missing.first() {
        Some(w) => Err(DrawError::not_found(format!("no body named \"{w}\" in the design"))),
        None => Ok(set),
    }
}

/// Every visible body and the bodies named in `also` (shown or not). A name the design no
/// longer has is listed in `missing` rather than failing the read, so one view whose body was
/// deleted does not stop the others.
pub fn read_views(cad: &Session, also: &[String], revision: u64) -> Result<BodySet> {
    read_where(cad, also, revision, &|name, visible| visible || also.iter().any(|w| w == name))
}

fn read_where(cad: &Session, wanted: &[String], revision: u64, take: &dyn Fn(&str, bool) -> bool) -> Result<BodySet> {
    let st = cad.world_state().map_err(|e| DrawError::geometry(format!("the design cannot be read: {e}")))?;
    let mut set = BodySet { revision, ..BodySet::default() };
    set.missing = wanted.iter().filter(|w| st.body(w).is_none()).cloned().collect();
    for b in &st.bodies {
        let visible = cad.body_visible(&b.name);
        if !take(&b.name, visible) {
            continue;
        }
        let record = b.body.record();
        if b.body.is_mesh() || record.faces.is_empty() || record.edges.is_empty() {
            set.skipped.push(b.name.clone());
            continue;
        }
        let edge_names = naming::edge_names(b);
        let mesh = b.mesh();
        let exact_names = (0..record.faces.len()).all(|i| naming::face_name_exact(b, i));
        let index = set.bodies.len();
        set.bodies.push(BodySrc {
            name: b.name.clone(),
            record: record.clone(),
            edge_names,
            exact_names,
            mesh,
            placement: Placement { body: index, rotation: [Vec3::X, Vec3::Y, Vec3::Z], translation: Vec3::ZERO },
            body: b.body.clone(),
            visible,
        });
    }
    for t in &st.threads {
        if set.index(&t.body).is_none() {
            continue;
        }
        let a = t.axis.vec();
        set.threads.push(ThreadSrc {
            body: t.body.clone(),
            feature: t.feature,
            designation: t.designation.clone(),
            major: t.major_diameter,
            pitch: t.pitch,
            internal: t.internal,
            axis_point: [t.axis_point.x, t.axis_point.y, t.axis_point.z],
            axis: [a.x, a.y, a.z],
            start: t.start,
            end: t.end,
        });
    }
    set.holes = holes(cad);
    Ok(set)
}

/// The hole features of the design with their evaluated sizes.
fn holes(cad: &Session) -> Vec<HoleSrc> {
    let doc = cad.design();
    let mut out = Vec::new();
    for f in &doc.features {
        if let solidcraft_engine::doc::FeatureKind::Hole { .. } = &f.kind {
            let v = serde_json::to_value(&f.kind).unwrap_or_default();
            let h = v.get("Hole").cloned().unwrap_or(v);
            let num = |k: &str| h.get(k).and_then(expr_number);
            let kind_v = h.get("hole").cloned().unwrap_or_default();
            let (kind, inner) = match &kind_v {
                serde_json::Value::String(s) => (s.to_lowercase(), serde_json::Value::Null),
                // Stored with its tag inside: `{"type": "counterbore", "cb_diameter": ..}`.
                serde_json::Value::Object(o) => match o.get("type").and_then(|t| t.as_str()) {
                    Some(t) => (t.to_lowercase(), kind_v.clone()),
                    None => o.iter().next().map(|(k, v)| (k.to_lowercase(), v.clone())).unwrap_or(("simple".into(), serde_json::Value::Null)),
                },
                _ => ("simple".into(), serde_json::Value::Null),
            };
            let inum = |k: &str| inner.get(k).and_then(expr_number).or_else(|| num(k));
            let points = h.get("points").and_then(|p| p.as_array()).map_or(1, |a| a.len().max(1));
            out.push(HoleSrc {
                feature: f.id,
                diameter: num("diameter").unwrap_or(0.0),
                depth: num("depth"),
                cb: inum("cb_diameter").or_else(|| inum("diameter").filter(|_| kind == "counterbore")).zip(inum("cb_depth").or_else(|| inum("depth").filter(|_| kind == "counterbore"))),
                cs: inum("cs_diameter").or_else(|| inum("diameter").filter(|_| kind == "countersink")).zip(inum("cs_angle").or_else(|| inum("angle").filter(|_| kind == "countersink"))),
                kind,
                thread: h.get("thread").and_then(|x| x.as_str()).map(str::to_string),
                thread_depth: num("thread_depth"),
                points,
            });
        }
    }
    out
}

/// A number from a stored expression: a number, `"6.6"`, `"6.6 mm"` or `{"value": ..}`.
fn expr_number(v: &serde_json::Value) -> Option<f64> {
    match v {
        serde_json::Value::Number(n) => n.as_f64(),
        serde_json::Value::String(s) => s.trim().trim_end_matches("mm").trim_end_matches("deg").trim().parse().ok(),
        serde_json::Value::Object(o) => o.get("value").and_then(expr_number).or_else(|| o.get("expr").and_then(expr_number)),
        _ => None,
    }
}

/// A point on record edge `index` at parameter `t`.
pub fn edge_point(rec: &Brep, index: usize, t: f64) -> Option<[f64; 3]> {
    let e = rec.edges.get(index)?;
    let c = CurveEval::new(e.parameters()).ok()?;
    c.point(t).map(|p| [p.x, p.y, p.z])
}

/// The distance from `p` to record edge `index` (within its interval).
pub fn distance_to_edge(rec: &Brep, index: usize, p: [f64; 3]) -> Option<f64> {
    let e = rec.edges.get(index)?;
    let c = CurveEval::new(e.parameters()).ok()?;
    let [t0, t1] = e.interval;
    let q = Vec3::new(p[0], p[1], p[2]);
    let d = |t: f64| c.point(t).map_or(f64::MAX, |x| (x - q).len());
    let n = 256;
    let (mut best, mut bt) = (f64::MAX, t0);
    for i in 0..=n {
        let t = t0 + (t1 - t0) * i as f64 / n as f64;
        let v = d(t);
        if v < best {
            best = v;
            bt = t;
        }
    }
    let step = (t1 - t0) / n as f64;
    let (mut a, mut b) = ((bt - step).max(t0), (bt + step).min(t1));
    for _ in 0..100 {
        let m1 = a + (b - a) / 3.0;
        let m2 = b - (b - a) / 3.0;
        if d(m1) < d(m2) {
            b = m2;
        } else {
            a = m1;
        }
    }
    Some(best.min(d((a + b) / 2.0)))
}

impl std::fmt::Debug for BodySet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let names: Vec<&str> = self.bodies.iter().map(|b| b.name.as_str()).collect();
        f.debug_struct("BodySet").field("bodies", &names).field("revision", &self.revision).field("skipped", &self.skipped).finish()
    }
}
