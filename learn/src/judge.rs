//! Judges and their composition (roadmap decision P-D8).
//!
//! A judge reads a brief and a result summary and gives a note in 0..1, a pass or a fail, and
//! its reasons in words. Physical and manufacturing judges are computed here without any model.
//! The aesthetic judge is an interface: its score comes from outside (an AI model later).
//!
//! Composition: the global note is the weighted mean of the applicable judges' notes; the
//! aesthetic weight is low by default. The global verdict passes only when every applicable
//! physical and manufacturing judge passes: a failure there fails the part whatever the
//! aesthetic note, and the aesthetic judge never fails a part on its own. The aesthetic note
//! never rescues a part.

use serde::{Deserialize, Serialize};

use crate::mirror::{Brief, Process, ResultSummary};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    Physics,
    Manufacturing,
    Aesthetics,
}

impl Category {
    /// Categories whose failure fails the part.
    pub fn gates(self) -> bool {
        matches!(self, Category::Physics | Category::Manufacturing)
    }
}

/// One judge's note on one generation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct JudgeNote {
    pub judge: String,
    pub category: Category,
    /// 0..1, higher is better.
    pub score: f64,
    pub passed: bool,
    /// False when the brief or the result gives the judge nothing to read (no displacement
    /// limit, no wall measured): the note is left out of the verdict.
    pub applicable: bool,
    /// Why, in words.
    pub explanations: Vec<String>,
}

impl JudgeNote {
    fn new(judge: &str, category: Category, score: f64, passed: bool, why: String) -> Self {
        Self { judge: judge.into(), category, score: clamp01(score), passed, applicable: true, explanations: vec![why] }
    }

    fn skipped(judge: &str, category: Category, why: &str) -> Self {
        Self { judge: judge.into(), category, score: 0.0, passed: true, applicable: false, explanations: vec![why.into()] }
    }
}

fn clamp01(x: f64) -> f64 {
    if x.is_finite() { x.clamp(0.0, 1.0) } else { 0.0 }
}

/// What a judge reads.
pub struct Context<'a> {
    pub brief: &'a Brief,
    pub result: &'a ResultSummary,
}

pub trait Judge {
    fn name(&self) -> &str;
    fn category(&self) -> Category;
    fn judge(&self, cx: &Context) -> JudgeNote;
}

/// Stress margin: the stress limit over the worst stress. Passes at 1 and above. The note rises
/// to 1 at the limit and stays there up to a margin of 1.5, then eases to 0.6 for a part far
/// over-built (the mass judge weighs that too).
pub struct StressMargin;

impl Judge for StressMargin {
    fn name(&self) -> &str {
        "stress_margin"
    }
    fn category(&self) -> Category {
        Category::Physics
    }
    fn judge(&self, cx: &Context) -> JudgeNote {
        let limit = cx.brief.stress_limit();
        let s = cx.result.max_stress_mpa;
        if limit.is_nan() || limit <= 0.0 {
            return JudgeNote::skipped(self.name(), self.category(), "no stress limit");
        }
        let margin = if s > 0.0 { limit / s } else { f64::INFINITY };
        let passed = margin >= 1.0;
        let score = if !passed { 0.5 * margin } else if margin <= 1.5 { 1.0 } else { (1.0 - 0.1 * (margin - 1.5)).max(0.6) };
        let why = format!("worst stress {s:.1} MPa against a limit of {limit:.1} MPa: margin {margin:.2}");
        JudgeNote::new(self.name(), self.category(), score, passed, why)
    }
}

/// Mass target: the relative gap between the part and the brief's mass target (or volume
/// target). Passes within the brief's tolerance; for a mass objective, any part lighter than
/// the target passes too (the target is a cap).
pub struct MassTarget;

impl Judge for MassTarget {
    fn name(&self) -> &str {
        "mass_target"
    }
    fn category(&self) -> Category {
        Category::Physics
    }
    fn judge(&self, cx: &Context) -> JudgeNote {
        let (b, r) = (cx.brief, cx.result);
        let tol = b.mass_tolerance.max(1e-6);
        let (got, want, unit) = if let Some(t) = b.mass_target_g {
            (r.mass_g, t, "g")
        } else if let Some(t) = b.volume_target {
            (r.volume_fraction, t, "of the space")
        } else {
            return JudgeNote::skipped(self.name(), self.category(), "no mass or volume target");
        };
        if want.is_nan() || want <= 0.0 {
            return JudgeNote::skipped(self.name(), self.category(), "target is zero");
        }
        let gap = (got - want) / want;
        let cap = matches!(b.objective, crate::mirror::Objective::Mass);
        let err = if cap && gap < 0.0 { 0.0 } else { gap.abs() };
        let passed = err <= tol;
        // 1 on target, 0.5 at the tolerance, 0 at twice it.
        let score = 1.0 - 0.5 * err / tol;
        let why = format!("{got:.3} {unit} against a target of {want:.3} {unit}: {:+.1} %", 100.0 * gap);
        JudgeNote::new(self.name(), self.category(), score, passed, why)
    }
}

/// Deflection: the largest displacement over the brief's limit. Passes at 1 and below.
pub struct Deflection;

impl Judge for Deflection {
    fn name(&self) -> &str {
        "deflection"
    }
    fn category(&self) -> Category {
        Category::Physics
    }
    fn judge(&self, cx: &Context) -> JudgeNote {
        let Some(limit) = cx.brief.max_displacement_mm.filter(|l| *l > 0.0) else {
            return JudgeNote::skipped(self.name(), self.category(), "no displacement limit");
        };
        let d = cx.result.max_displacement_mm;
        let ratio = d / limit;
        let passed = ratio <= 1.0;
        let score = if passed { 1.0 - 0.3 * ratio } else { 0.5 / ratio };
        let why = format!("largest displacement {d:.3} mm against a limit of {limit:.3} mm");
        JudgeNote::new(self.name(), self.category(), score, passed, why)
    }
}

/// Thinnest wall: the measured wall over the brief's limit. Passes at 1 and above.
pub struct MinWall;

impl Judge for MinWall {
    fn name(&self) -> &str {
        "min_wall"
    }
    fn category(&self) -> Category {
        Category::Manufacturing
    }
    fn judge(&self, cx: &Context) -> JudgeNote {
        let limit = cx.brief.wall_limit();
        let Some(w) = cx.result.min_wall_mm else {
            return JudgeNote::skipped(self.name(), self.category(), "no wall measured");
        };
        if limit.is_nan() || limit <= 0.0 {
            return JudgeNote::skipped(self.name(), self.category(), "no wall limit");
        }
        let ratio = w / limit;
        let passed = ratio >= 1.0;
        let score = if passed { 0.7 + 0.3 * ((ratio - 1.0) / 0.5).min(1.0) } else { 0.5 * ratio };
        let why = format!("thinnest wall {w:.2} mm against a minimum of {limit:.2} mm");
        JudgeNote::new(self.name(), self.category(), score, passed, why)
    }
}

/// Overhang, for printed parts: the share of the surface overhanging beyond the process limit,
/// against the brief's allowance. Passes at or under it.
pub struct Overhang;

impl Judge for Overhang {
    fn name(&self) -> &str {
        "overhang"
    }
    fn category(&self) -> Category {
        Category::Manufacturing
    }
    fn judge(&self, cx: &Context) -> JudgeNote {
        let Process::Additive { overhang_deg } = cx.brief.process else {
            return JudgeNote::skipped(self.name(), self.category(), "not a printed part");
        };
        let Some(share) = cx.result.overhang_share else {
            return JudgeNote::skipped(self.name(), self.category(), "no overhang measured");
        };
        let allow = cx.brief.max_overhang_share.max(0.0);
        let passed = share <= allow;
        // 1 with no overhang, 0.5 at the allowance, 0 at four times it.
        let score = if share <= allow {
            if allow > 0.0 { 1.0 - 0.5 * share / allow } else { 1.0 }
        } else if allow > 0.0 {
            0.5 - 0.5 * ((share - allow) / (3.0 * allow)).min(1.0)
        } else {
            0.0
        };
        let why = format!("{:.1} % of the surface overhangs past {overhang_deg:.0}°, {:.1} % allowed", 100.0 * share, 100.0 * allow);
        JudgeNote::new(self.name(), self.category(), score, passed, why)
    }
}

/// The aesthetic judge: a score handed in from outside (a model, a person), with its source and
/// reasons. Without a score it is not applicable. Its own pass is informative only (score at or
/// over `threshold`); the composition never lets it fail or rescue a part.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Aesthetic {
    pub score: Option<f64>,
    /// Who scored it ("model:<name>@<version>", "person").
    pub source: String,
    pub threshold: f64,
    pub reasons: Vec<String>,
}

impl Aesthetic {
    pub fn unscored() -> Self {
        Self { score: None, source: String::new(), threshold: 0.5, reasons: Vec::new() }
    }

    pub fn scored(score: f64, source: &str, reasons: Vec<String>) -> Self {
        Self { score: Some(score), source: source.into(), threshold: 0.5, reasons }
    }
}

impl Judge for Aesthetic {
    fn name(&self) -> &str {
        "aesthetic"
    }
    fn category(&self) -> Category {
        Category::Aesthetics
    }
    fn judge(&self, _cx: &Context) -> JudgeNote {
        let Some(s) = self.score else {
            return JudgeNote::skipped(self.name(), self.category(), "no aesthetic score given");
        };
        let s = clamp01(s);
        let mut explanations = vec![format!("scored {s:.2} by {}", if self.source.is_empty() { "an outside judge" } else { &self.source })];
        explanations.extend(self.reasons.iter().cloned());
        JudgeNote { judge: self.name().into(), category: self.category(), score: s, passed: s >= self.threshold, applicable: true, explanations }
    }
}

/// Weight of each category in the global note.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Weights {
    pub physics: f64,
    pub manufacturing: f64,
    pub aesthetics: f64,
}

impl Default for Weights {
    /// Physics and manufacturing count fully, aesthetics a tenth (P-D8: low weight).
    fn default() -> Self {
        Self { physics: 1.0, manufacturing: 1.0, aesthetics: 0.1 }
    }
}

impl Weights {
    pub fn of(&self, c: Category) -> f64 {
        match c {
            Category::Physics => self.physics,
            Category::Manufacturing => self.manufacturing,
            Category::Aesthetics => self.aesthetics,
        }
        .max(0.0)
    }
}

/// The global verdict on one generation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Verdict {
    /// Weighted mean of the applicable notes, 0..1.
    pub score: f64,
    /// Every applicable physical and manufacturing judge passed.
    pub passed: bool,
    /// Names of the gating judges that failed.
    pub failed: Vec<String>,
    pub weights: Weights,
}

impl Verdict {
    /// Ordering key: passing parts first, then by note.
    pub fn rank(&self) -> (bool, f64) {
        (self.passed, self.score)
    }
}

/// Composes notes into a verdict under P-D8.
pub fn compose(notes: &[JudgeNote], weights: Weights) -> Verdict {
    let mut sum = 0.0;
    let mut total = 0.0;
    let mut failed = Vec::new();
    for n in notes.iter().filter(|n| n.applicable) {
        let w = weights.of(n.category);
        sum += w * clamp01(n.score);
        total += w;
        if n.category.gates() && !n.passed {
            failed.push(n.judge.clone());
        }
    }
    let score = if total > 0.0 { sum / total } else { 0.0 };
    Verdict { score, passed: failed.is_empty(), failed, weights }
}

/// A set of judges with the composition weights.
pub struct Panel {
    pub judges: Vec<Box<dyn Judge>>,
    pub weights: Weights,
}

impl Panel {
    /// The five computed judges, no aesthetic one.
    pub fn standard() -> Self {
        Self { judges: vec![Box::new(StressMargin), Box::new(MassTarget), Box::new(Deflection), Box::new(MinWall), Box::new(Overhang)], weights: Weights::default() }
    }

    /// The five computed judges and an aesthetic score from outside.
    pub fn with_aesthetic(aesthetic: Aesthetic) -> Self {
        let mut p = Self::standard();
        p.judges.push(Box::new(aesthetic));
        p
    }

    pub fn judge(&self, brief: &Brief, result: &ResultSummary) -> (Vec<JudgeNote>, Verdict) {
        let cx = Context { brief, result };
        let notes: Vec<JudgeNote> = self.judges.iter().map(|j| j.judge(&cx)).collect();
        let verdict = compose(&notes, self.weights);
        (notes, verdict)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn brief() -> Brief {
        Brief {
            mass_target_g: Some(50.0),
            max_displacement_mm: Some(0.5),
            min_wall_mm: Some(1.0),
            process: Process::Additive { overhang_deg: 45.0 },
            ..Brief::default()
        }
    }

    fn good() -> ResultSummary {
        ResultSummary {
            mass_g: 51.0,
            max_stress_mpa: 100.0,
            max_displacement_mm: 0.3,
            min_wall_mm: Some(1.4),
            overhang_share: Some(0.005),
            bodies: 1,
            feasible: true,
            converged: true,
            ..ResultSummary::default()
        }
    }

    #[test]
    fn good_part_passes_every_judge() {
        let (notes, v) = Panel::standard().judge(&brief(), &good());
        assert_eq!(notes.len(), 5);
        assert!(notes.iter().all(|n| n.applicable && n.passed), "{notes:#?}");
        assert!(v.passed);
        assert!(v.score > 0.7, "{}", v.score);
        assert!(v.failed.is_empty());
    }

    #[test]
    fn stress_over_limit_fails_physics() {
        // Limit 180 / 1.5 = 120 MPa.
        let mut r = good();
        r.max_stress_mpa = 150.0;
        let n = StressMargin.judge(&Context { brief: &brief(), result: &r });
        assert!(!n.passed);
        assert!((n.score - 0.4).abs() < 1e-9);
        r.max_stress_mpa = 119.0;
        assert!(StressMargin.judge(&Context { brief: &brief(), result: &r }).passed);
    }

    #[test]
    fn mass_target_tolerance_and_cap() {
        let mut b = brief();
        let mut r = good();
        r.mass_g = 56.0; // +12 %
        assert!(!MassTarget.judge(&Context { brief: &b, result: &r }).passed);
        r.mass_g = 30.0; // far lighter
        assert!(!MassTarget.judge(&Context { brief: &b, result: &r }).passed);
        b.objective = crate::mirror::Objective::Mass;
        let n = MassTarget.judge(&Context { brief: &b, result: &r });
        assert!(n.passed && n.score == 1.0, "a mass objective treats the target as a cap");
    }

    #[test]
    fn deflection_wall_overhang() {
        let b = brief();
        let mut r = good();
        r.max_displacement_mm = 0.8;
        assert!(!Deflection.judge(&Context { brief: &b, result: &r }).passed);
        r.min_wall_mm = Some(0.6);
        let w = MinWall.judge(&Context { brief: &b, result: &r });
        assert!(!w.passed && w.category == Category::Manufacturing);
        r.overhang_share = Some(0.1);
        let o = Overhang.judge(&Context { brief: &b, result: &r });
        assert!(!o.passed && o.score < 0.5);
    }

    #[test]
    fn judges_without_data_are_not_applicable() {
        let b = Brief::default();
        let r = ResultSummary { max_stress_mpa: 10.0, ..ResultSummary::default() };
        let (notes, v) = Panel::standard().judge(&b, &r);
        let applicable: Vec<_> = notes.iter().filter(|n| n.applicable).map(|n| n.judge.as_str()).collect();
        assert_eq!(applicable, ["stress_margin"]);
        assert!(v.passed);
    }

    #[test]
    fn aesthetic_weight_is_low_by_default() {
        let w = Weights::default();
        assert!(w.aesthetics < 0.25 * w.physics);
        assert!(w.aesthetics < 0.25 * w.manufacturing);
        // A perfect aesthetic note barely moves a middling physical one.
        let base = Panel::standard().judge(&brief(), &good()).1.score;
        let pretty = Panel::with_aesthetic(Aesthetic::scored(1.0, "test", vec![])).judge(&brief(), &good()).1.score;
        let ugly = Panel::with_aesthetic(Aesthetic::scored(0.0, "test", vec![])).judge(&brief(), &good()).1.score;
        assert!(pretty - ugly < 0.05, "{pretty} vs {ugly}");
        assert!(pretty >= base && ugly <= base);
    }

    #[test]
    fn physics_failure_fails_whatever_the_aesthetic() {
        let mut r = good();
        r.max_stress_mpa = 500.0;
        for weights in [Weights::default(), Weights { physics: 0.01, manufacturing: 0.01, aesthetics: 1000.0 }] {
            let mut p = Panel::with_aesthetic(Aesthetic::scored(1.0, "test", vec![]));
            p.weights = weights;
            let (_, v) = p.judge(&brief(), &r);
            assert!(!v.passed, "aesthetics must never rescue a physics failure");
            assert_eq!(v.failed, ["stress_margin"]);
        }
    }

    #[test]
    fn manufacturing_failure_fails_whatever_the_aesthetic() {
        let mut r = good();
        r.overhang_share = Some(0.5);
        let mut p = Panel::with_aesthetic(Aesthetic::scored(1.0, "test", vec![]));
        p.weights.aesthetics = 1e6;
        let (_, v) = p.judge(&brief(), &r);
        assert!(!v.passed);
        assert_eq!(v.failed, ["overhang"]);
        assert!(v.score > 0.99, "the note may be high, the verdict still fails");
    }

    #[test]
    fn aesthetic_failure_alone_never_fails_the_part() {
        let (notes, v) = Panel::with_aesthetic(Aesthetic::scored(0.0, "test", vec!["blocky".into()])).judge(&brief(), &good());
        let a = notes.iter().find(|n| n.category == Category::Aesthetics).unwrap();
        assert!(!a.passed);
        assert!(v.passed);
        assert!(a.explanations.iter().any(|e| e == "blocky"));
    }

    #[test]
    fn unscored_aesthetic_is_left_out() {
        let (notes, v) = Panel::with_aesthetic(Aesthetic::unscored()).judge(&brief(), &good());
        let base = Panel::standard().judge(&brief(), &good()).1;
        assert!(!notes.last().unwrap().applicable);
        assert_eq!(v.score, base.score);
    }

    #[test]
    fn compose_is_weighted_mean() {
        let n = |c, s, p| JudgeNote { judge: "j".into(), category: c, score: s, passed: p, applicable: true, explanations: vec![] };
        let v = compose(&[n(Category::Physics, 1.0, true), n(Category::Manufacturing, 0.5, true), n(Category::Aesthetics, 0.0, false)], Weights { physics: 1.0, manufacturing: 1.0, aesthetics: 2.0 });
        assert!((v.score - 1.5 / 4.0).abs() < 1e-12);
        assert!(v.passed);
    }
}
