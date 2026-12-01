//! Smoothing results for the `viaform-learn` judges (P-D8).
//!
//! [`summary`] fills a `ResultSummary` with what the smoothed part measures (mass, volume
//! fraction, thinnest wall, bodies), so the standard panel judges the part that will be made,
//! not the voxels. Two more judges read the smoothing itself: [`Fidelity`] (physics: the part
//! still is the one the optimiser analysed) and [`Watertight`] (manufacturing: the mesh can be
//! sliced or machined).

use viaform_learn::judge::{Category, Context, Judge, JudgeNote, Panel, Verdict};
use viaform_learn::{Brief, ResultSummary};

use crate::Outcome;
use crate::mesh::Topology;

/// `base` (the optimiser's figures: stress, displacement, compliance) with the smoothed part's
/// mass, volume fraction of the design space, thinnest wall and body count.
pub fn summary(outcome: &Outcome, brief: &Brief, base: &ResultSummary) -> ResultSummary {
    let after = &outcome.after;
    let space = brief.space_mm3();
    ResultSummary {
        mass_g: after.volume_mm3 * brief.material.density_g_mm3,
        volume_fraction: if space > 0.0 { after.volume_mm3 / space } else { base.volume_fraction },
        min_wall_mm: after.min_thickness_mm.or(base.min_wall_mm),
        bodies: after.topology.bodies,
        ..base.clone()
    }
}

/// The smoothed part stays the analysed one: volume within `volume_tolerance` (a share, 0.02 =
/// 2 %) and no surface point further than `deviation_limit_mm` from the raw one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fidelity {
    /// |volume change| as a share.
    pub volume_change: f64,
    pub max_deviation_mm: f64,
    pub volume_tolerance: f64,
    pub deviation_limit_mm: f64,
}

impl Fidelity {
    /// Limits: 2 % of volume, one voxel of the brief (1 mm without one) of deviation.
    pub fn of(outcome: &Outcome, brief: &Brief) -> Self {
        let limit = if brief.voxel_mm > 0.0 { brief.voxel_mm } else { 1.0 };
        Self { volume_change: outcome.cost.volume_change_pct.abs() / 100.0, max_deviation_mm: outcome.cost.max_deviation_mm, volume_tolerance: 0.02, deviation_limit_mm: limit }
    }
}

impl Judge for Fidelity {
    fn name(&self) -> &str {
        "smoothing_fidelity"
    }
    fn category(&self) -> Category {
        Category::Physics
    }
    fn judge(&self, _cx: &Context) -> JudgeNote {
        let rv = self.volume_change / self.volume_tolerance.max(1e-9);
        let rd = self.max_deviation_mm / self.deviation_limit_mm.max(1e-9);
        let worst = rv.max(rd);
        let passed = worst <= 1.0;
        // 1 untouched, 0.5 at the limit, 0 at twice it.
        let score = (1.0 - 0.5 * worst).clamp(0.0, 1.0);
        JudgeNote {
            judge: self.name().into(),
            category: self.category(),
            score,
            passed,
            applicable: true,
            explanations: vec![format!(
                "smoothing changed the volume by {:.2} % (limit {:.1} %) and moved the surface up to {:.3} mm (limit {:.3} mm)",
                100.0 * self.volume_change,
                100.0 * self.volume_tolerance,
                self.max_deviation_mm,
                self.deviation_limit_mm
            )],
        }
    }
}

/// The smoothed mesh is closed, manifold and consistently oriented.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Watertight(pub Topology);

impl Judge for Watertight {
    fn name(&self) -> &str {
        "watertight"
    }
    fn category(&self) -> Category {
        Category::Manufacturing
    }
    fn judge(&self, _cx: &Context) -> JudgeNote {
        let t = self.0;
        let why = if t.watertight {
            format!("closed and manifold: {} bodies, {} cavities", t.bodies, t.cavities)
        } else {
            format!(
                "not watertight: {} open edges, {} non-manifold edges, {} flipped edges, {} non-manifold vertices, {} degenerate triangles",
                t.open_edges, t.nonmanifold_edges, t.misoriented_edges, t.nonmanifold_vertices, t.degenerate_triangles
            )
        };
        JudgeNote { judge: self.name().into(), category: self.category(), score: if t.watertight { 1.0 } else { 0.0 }, passed: t.watertight, applicable: true, explanations: vec![why] }
    }
}

/// The two smoothing judges for `outcome`.
pub fn judges(outcome: &Outcome, brief: &Brief) -> Vec<Box<dyn Judge>> {
    vec![Box::new(Fidelity::of(outcome, brief)), Box::new(Watertight(outcome.after.topology))]
}

/// The standard panel plus the two smoothing judges.
pub fn panel(outcome: &Outcome, brief: &Brief) -> Panel {
    let mut p = Panel::standard();
    p.judges.extend(judges(outcome, brief));
    p
}

/// Judges the smoothed part: its summary, the notes and the verdict, ready for a
/// `viaform_learn::Draft` (with `outcome.smoothing`).
pub fn judge(outcome: &Outcome, brief: &Brief, base: &ResultSummary) -> (ResultSummary, Vec<JudgeNote>, Verdict) {
    let s = summary(outcome, brief, base);
    let (notes, verdict) = panel(outcome, brief).judge(brief, &s);
    (s, notes, verdict)
}
