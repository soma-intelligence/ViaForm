//! Meanders: lengthen a track to a target inside an allowed zone.
//!
//! Two styles: **trombone** (rectangular U bumps, optional 45 degree chamfers) and **sawtooth**
//! (triangular teeth). Bumps sit on fixed slots along the track's straight segments, all at one
//! common amplitude (clipped per slot by the zone and the obstacles) solved so the track
//! reaches the target length; fewer bumps are used when the amplitude would get too small.
//!
//! Spacing rule (self-coupling): two points of the meander centreline that are at least
//! `pi/2 * D` apart along the track must be at least `D = width + spacing` apart in the plane.
//! That keeps every parallel run at `spacing` edge to edge and passes 90 degree corners and
//! U-turns, while it rejects sharp V teeth whose legs would couple. The result is checked again
//! as a whole: self-spacing, no self-intersection, zone containment and obstacle clearance.

use crate::geom::{self, P, length, segment_segment, segments_intersect};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::f64::consts::{FRAC_PI_2, SQRT_2};

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum Style {
    #[default]
    Trombone,
    Sawtooth,
}

/// Side of the track the bumps go to, looking along the track with y up ("left" is the
/// +90 degree normal). On the board, whose y axis points down, left and right swap visually.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Left,
    Right,
    #[default]
    Auto,
}

/// Largest trombone chamfer fraction: at 1 the two top chamfers meet in a 90 degree V and
/// the legs just below it come closer than `width + spacing` along the spacing rule.
pub const MAX_MITER: f64 = 0.75;

fn d_miter() -> f64 {
    0.5
}
fn d_tol() -> f64 {
    0.01
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Options {
    #[serde(default)]
    pub style: Style,
    #[serde(default)]
    pub side: Side,
    /// Edge-to-edge spacing between runs of the meander (mm).
    pub spacing: f64,
    /// Edge-to-edge clearance to obstacles (mm); default = spacing.
    #[serde(default)]
    pub clearance: Option<f64>,
    /// Copper margin inside the zone edge (mm).
    #[serde(default)]
    pub zone_margin: f64,
    /// Largest bump height (mm); default 20 x (width + spacing).
    #[serde(default)]
    pub max_amplitude: Option<f64>,
    /// Smallest bump height worth drawing (mm); default width + spacing.
    #[serde(default)]
    pub min_amplitude: Option<f64>,
    /// Trombone: leg pitch; sawtooth: tooth base (mm). Defaults: D and 1.45 D.
    #[serde(default)]
    pub pitch: Option<f64>,
    /// Trombone chamfer as a fraction of half the leg pitch (0 = square corners), at most
    /// [`MAX_MITER`].
    #[serde(default = "d_miter")]
    pub miter: f64,
    /// Length tolerance (mm).
    #[serde(default = "d_tol")]
    pub tolerance: f64,
}

impl Options {
    pub fn new(spacing: f64) -> Self {
        Options {
            style: Style::Trombone,
            side: Side::Auto,
            spacing,
            clearance: None,
            zone_margin: 0.0,
            max_amplitude: None,
            min_amplitude: None,
            pitch: None,
            miter: d_miter(),
            tolerance: d_tol(),
        }
    }
}

/// Copper that the meander must keep clear of.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Obstacle {
    pub points: Vec<P>,
    #[serde(default)]
    pub width: f64,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Outcome {
    pub points: Vec<P>,
    pub length_before: f64,
    pub length_after: f64,
    pub target: f64,
    pub error: f64,
    pub reached: bool,
    pub bumps: usize,
    pub amplitude: f64,
    pub violations: Vec<String>,
}

struct Ctx<'a> {
    w: f64,
    zone: Option<&'a [P]>,
    zone_margin: f64,
    obstacles: Vec<(P, P, f64)>, // segment + required centre distance
}

impl Ctx<'_> {
    /// Whether a piece of centreline keeps to the zone and away from obstacles.
    fn clear_of(&self, pts: &[P]) -> bool {
        for w in pts.windows(2) {
            if let Some(z) = self.zone {
                if !geom::in_polygon(w[0], z) || !geom::in_polygon(w[1], z) {
                    return false;
                }
                if geom::segment_polygon_distance(w[0], w[1], z)
                    < self.w / 2.0 + self.zone_margin - 1e-9
                {
                    return false;
                }
            }
            for (a, b, need) in &self.obstacles {
                if segment_segment(w[0], w[1], *a, *b) < need - 1e-9 {
                    return false;
                }
            }
        }
        true
    }
}

/// One bump in local coordinates (x along the slot, y towards the side), without the
/// baseline before and after.
fn bump_local(style: Style, slot: f64, a: f64, chamfer: f64) -> Vec<(f64, f64)> {
    match style {
        Style::Trombone => {
            let d = slot / 2.0;
            let (x1, x2) = (d / 2.0, 1.5 * d);
            let c = chamfer.min(a / 2.0).max(0.0);
            if c > 0.0 {
                vec![
                    (x1 - c, 0.0),
                    (x1, c),
                    (x1, a - c),
                    (x1 + c, a),
                    (x2 - c, a),
                    (x2, a - c),
                    (x2, c),
                    (x2 + c, 0.0),
                ]
            } else {
                vec![(x1, 0.0), (x1, a), (x2, a), (x2, 0.0)]
            }
        }
        Style::Sawtooth => vec![(0.0, 0.0), (slot / 2.0, a), (slot, 0.0)],
    }
}

/// Length a bump adds over the straight slot.
fn extra(style: Style, slot: f64, a: f64, chamfer: f64) -> f64 {
    if a <= 0.0 {
        return 0.0;
    }
    match style {
        Style::Trombone => {
            let c = chamfer.min(a / 2.0).max(0.0);
            2.0 * a - 4.0 * c * (2.0 - SQRT_2)
        }
        Style::Sawtooth => 2.0 * (slot * slot / 4.0 + a * a).sqrt() - slot,
    }
}

struct Slot {
    seg: usize,
    start: f64, // arc offset along the segment
    amax: f64,
    side: f64,
}

/// Lengthen `track` (a polyline of `width`) to `target` mm.
pub fn tune(
    track: &[P],
    width: f64,
    target: f64,
    zone: Option<&[P]>,
    obstacles: &[Obstacle],
    opt: &Options,
) -> Result<Outcome, String> {
    let track = geom::simplify(track);
    if track.len() < 2 {
        return Err("the track needs two distinct points".into());
    }
    if !(width > 0.0 && opt.spacing > 0.0 && target > 0.0) {
        return Err("width, spacing and target must be > 0".into());
    }
    if let Some(z) = zone
        && z.len() < 3
    {
        return Err("the zone needs at least three vertices".into());
    }
    let big_d = width + opt.spacing;
    let clear = opt.clearance.unwrap_or(opt.spacing);
    let l0 = length(&track);
    let need = target - l0;
    let unchanged = |reached: bool, msg: Option<String>| Outcome {
        points: track.iter().map(|p| p.snap()).collect(),
        length_before: l0,
        length_after: l0,
        target,
        error: l0 - target,
        reached,
        bumps: 0,
        amplitude: 0.0,
        violations: msg.into_iter().collect(),
    };
    if need.abs() <= opt.tolerance {
        return Ok(unchanged(true, None));
    }
    if need < 0.0 {
        return Ok(unchanged(
            false,
            Some(format!(
                "track is {:.3} mm longer than the target: meanders only add length",
                -need
            )),
        ));
    }
    let style = opt.style;
    let slot = match style {
        Style::Trombone => 2.0 * opt.pitch.unwrap_or(big_d).max(big_d),
        Style::Sawtooth => opt.pitch.unwrap_or(1.45 * big_d).max(1.45 * big_d),
    };
    let chamfer = match style {
        Style::Trombone => opt.miter.clamp(0.0, MAX_MITER) * slot / 4.0,
        Style::Sawtooth => 0.0,
    };
    // Sawtooth teeth deeper than this break the pi/2 D rule at the apex (sin(half angle) >= 2/pi).
    let shape_cap = match style {
        Style::Trombone => f64::INFINITY,
        Style::Sawtooth => 0.5 * slot / (2.0 / std::f64::consts::PI).asin().tan() * 0.999,
    };
    let a_cap = opt.max_amplitude.unwrap_or(20.0 * big_d).min(shape_cap);
    let a_min = opt.min_amplitude.unwrap_or(big_d).min(a_cap);

    let mut obst: Vec<(P, P, f64)> = Vec::new();
    for o in obstacles {
        for w in o.points.windows(2) {
            obst.push((w[0], w[1], width / 2.0 + o.width / 2.0 + clear));
        }
        if o.points.len() == 1 {
            obst.push((
                o.points[0],
                o.points[0],
                width / 2.0 + o.width / 2.0 + clear,
            ));
        }
    }
    let base = Ctx {
        w: width,
        zone,
        zone_margin: opt.zone_margin,
        obstacles: obst,
    };

    // Slots on every segment long enough, with their largest clear amplitude per side.
    let margin = big_d;
    let mut slots: Vec<Slot> = Vec::new();
    for k in 0..track.len() - 1 {
        let (a, b) = (track[k], track[k + 1]);
        let len = a.dist(b);
        let avail = len - 2.0 * margin;
        if avail < slot {
            continue;
        }
        let n = (avail / slot).floor() as usize;
        let off = margin + 0.5 * (avail - n as f64 * slot);
        let u = b.minus(a).unit();
        // The rest of the track is an obstacle at the self-spacing distance.
        let mut ctx = Ctx {
            obstacles: base.obstacles.clone(),
            ..base
        };
        for (j, w) in track.windows(2).enumerate() {
            if j != k {
                ctx.obstacles.push((w[0], w[1], big_d));
            }
        }
        let sides: Vec<f64> = match opt.side {
            Side::Left => vec![1.0],
            Side::Right => vec![-1.0],
            Side::Auto => vec![1.0, -1.0],
        };
        let mut best: Option<Vec<Slot>> = None;
        let mut best_sum = -1.0;
        for side in sides {
            let v = u.perp().scale(side);
            let mut row = Vec::new();
            let mut sum = 0.0;
            for i in 0..n {
                let start = off + i as f64 * slot;
                let o = a.plus(u.scale(start));
                let pts_at = |amp: f64| -> Vec<P> {
                    bump_local(style, slot, amp, chamfer)
                        .iter()
                        .map(|(x, y)| o.plus(u.scale(*x)).plus(v.scale(*y)))
                        .collect()
                };
                let ok = |amp: f64| ctx.clear_of(&pts_at(amp));
                let amax = if ok(a_cap) {
                    a_cap
                } else if !ok(a_min.min(a_cap) * 0.5) {
                    0.0
                } else {
                    let (mut lo, mut hi) = (a_min.min(a_cap) * 0.5, a_cap);
                    for _ in 0..40 {
                        let mid = 0.5 * (lo + hi);
                        if ok(mid) { lo = mid } else { hi = mid }
                    }
                    lo
                };
                sum += extra(style, slot, amax, chamfer);
                row.push(Slot {
                    seg: k,
                    start,
                    amax,
                    side,
                });
            }
            if sum > best_sum {
                best_sum = sum;
                best = Some(row);
            }
        }
        slots.extend(best.unwrap_or_default());
    }

    // Order usable slots: longest segments first, centre of each segment first.
    let seg_len = |k: usize| track[k].dist(track[k + 1]);
    let mut usable: Vec<&Slot> = slots.iter().filter(|s| s.amax >= a_min - 1e-12).collect();
    usable.sort_by(|p, q| {
        seg_len(q.seg).total_cmp(&seg_len(p.seg)).then_with(|| {
            let cp = (p.start + slot / 2.0 - seg_len(p.seg) / 2.0).abs();
            let cq = (q.start + slot / 2.0 - seg_len(q.seg) / 2.0).abs();
            cp.total_cmp(&cq)
        })
    });
    let total = |chosen: &[&Slot], amp: f64| -> f64 {
        chosen
            .iter()
            .map(|s| extra(style, slot, amp.min(s.amax), chamfer))
            .sum()
    };
    let mut chosen: Vec<&Slot> = Vec::new();
    let mut amp = 0.0;
    let mut reached = false;
    for n in 1..=usable.len() {
        let c = &usable[..n];
        let top = c.iter().map(|s| s.amax).fold(0.0, f64::max);
        if total(c, top) + 1e-12 < need {
            continue;
        }
        let (mut lo, mut hi) = (0.0, top);
        for _ in 0..100 {
            let mid = 0.5 * (lo + hi);
            if total(c, mid) < need {
                lo = mid
            } else {
                hi = mid
            }
        }
        chosen = c.to_vec();
        amp = hi;
        reached = true;
        break;
    }
    if !reached {
        chosen = usable.clone();
        amp = chosen.iter().map(|s| s.amax).fold(0.0, f64::max);
    }
    // A bump whose amplitude is clipped below a_min is dropped (it would be a stub).
    let mut bumps_by_seg: HashMap<usize, Vec<(f64, f64, f64)>> = HashMap::new();
    for s in &chosen {
        let a = amp.min(s.amax);
        if a > 0.0 {
            bumps_by_seg
                .entry(s.seg)
                .or_default()
                .push((s.start, a, s.side));
        }
    }
    let mut out = vec![track[0]];
    for k in 0..track.len() - 1 {
        let (a, b) = (track[k], track[k + 1]);
        if let Some(list) = bumps_by_seg.get_mut(&k) {
            list.sort_by(|p, q| p.0.total_cmp(&q.0));
            let u = b.minus(a).unit();
            for (start, amp_k, side) in list.iter() {
                let o = a.plus(u.scale(*start));
                let v = u.perp().scale(*side);
                for (x, y) in bump_local(style, slot, *amp_k, chamfer) {
                    out.push(o.plus(u.scale(x)).plus(v.scale(y)));
                }
            }
        }
        out.push(b);
    }
    let out: Vec<P> = geom::simplify(&out).iter().map(|p| p.snap()).collect();
    let l1 = length(&out);
    let reached = reached && (l1 - target).abs() <= opt.tolerance;
    let mut violations = validate(
        &out,
        width,
        opt.spacing,
        zone,
        opt.zone_margin,
        obstacles,
        clear,
    );
    if !reached && violations.is_empty() {
        violations.push(format!(
            "zone too small: reached {l1:.3} mm of {target:.3} mm"
        ));
    }
    Ok(Outcome {
        bumps: bumps_by_seg.values().map(Vec::len).sum(),
        points: out,
        length_before: l0,
        length_after: l1,
        target,
        error: l1 - target,
        reached,
        amplitude: amp,
        violations,
    })
}

/// Every rule a meandered track breaks (empty when clean). Tolerance 10 nm for rounding.
pub fn validate(
    pts: &[P],
    width: f64,
    spacing: f64,
    zone: Option<&[P]>,
    zone_margin: f64,
    obstacles: &[Obstacle],
    clearance: f64,
) -> Vec<String> {
    const EPS: f64 = 1e-5;
    let mut v = Vec::new();
    let big_d = width + spacing;
    let lmin = FRAC_PI_2 * big_d;
    let n = pts.len();
    // Arc position of each vertex.
    let mut arc = vec![0.0; n];
    for i in 1..n {
        arc[i] = arc[i - 1] + pts[i - 1].dist(pts[i]);
    }
    // Self-intersection between non-adjacent segments.
    'outer: for i in 0..n.saturating_sub(1) {
        for j in i + 2..n - 1 {
            if segments_intersect(pts[i], pts[i + 1], pts[j], pts[j + 1]) {
                v.push(format!("self-intersection between segments {i} and {j}"));
                break 'outer;
            }
        }
    }
    // Exact: segments separated along the track by at least lmin.
    'exact: for i in 0..n.saturating_sub(1) {
        for j in i + 1..n - 1 {
            if arc[j] - arc[i + 1] < lmin {
                continue;
            }
            let d = segment_segment(pts[i], pts[i + 1], pts[j], pts[j + 1]);
            if d < big_d - EPS {
                v.push(format!(
                    "spacing: segments {i} and {j} are {:.4} mm apart edge to edge (min {spacing})",
                    d - width
                ));
                break 'exact;
            }
        }
    }
    // Sampled: catches closer-in-path pairs (corners, teeth).
    if v.is_empty() {
        let step = big_d / 16.0;
        let mut samples: Vec<(P, f64)> = Vec::new();
        for i in 0..n.saturating_sub(1) {
            let l = pts[i].dist(pts[i + 1]);
            let m = (l / step).ceil().max(1.0) as usize;
            for k in 0..m {
                let t = k as f64 / m as f64;
                samples.push((
                    pts[i].plus(pts[i + 1].minus(pts[i]).scale(t)),
                    arc[i] + t * l,
                ));
            }
        }
        if let Some(&last) = pts.last() {
            samples.push((last, arc[n - 1]));
        }
        let cell = big_d;
        let key = |p: P| ((p.x / cell).floor() as i64, (p.y / cell).floor() as i64);
        let mut grid: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
        for (i, (p, _)) in samples.iter().enumerate() {
            grid.entry(key(*p)).or_default().push(i);
        }
        'samp: for (i, (p, s)) in samples.iter().enumerate() {
            let (cx, cy) = key(*p);
            for dx in -1..=1 {
                for dy in -1..=1 {
                    if let Some(list) = grid.get(&(cx + dx, cy + dy)) {
                        for &j in list {
                            let (q, t) = samples[j];
                            if j > i && (t - s).abs() >= lmin && p.dist(q) < big_d - EPS {
                                v.push(format!(
                                    "spacing: points at {s:.3} mm and {t:.3} mm along the track are {:.4} mm apart edge to edge (min {spacing})",
                                    p.dist(q) - width
                                ));
                                break 'samp;
                            }
                        }
                    }
                }
            }
        }
    }
    if let Some(z) = zone {
        for w in pts.windows(2) {
            if !geom::in_polygon(w[0], z)
                || !geom::in_polygon(w[1], z)
                || geom::segment_polygon_distance(w[0], w[1], z) < width / 2.0 + zone_margin - EPS
            {
                v.push(format!(
                    "leaves the zone near ({:.3}, {:.3})",
                    w[0].x, w[0].y
                ));
                break;
            }
        }
    }
    'obs: for o in obstacles {
        let need = width / 2.0 + o.width / 2.0 + clearance;
        let segs: Vec<(P, P)> = if o.points.len() == 1 {
            vec![(o.points[0], o.points[0])]
        } else {
            o.points.windows(2).map(|w| (w[0], w[1])).collect()
        };
        for w in pts.windows(2) {
            for (a, b) in &segs {
                let d = segment_segment(w[0], w[1], *a, *b);
                if d < need - EPS {
                    v.push(format!(
                        "clearance: {:.4} mm to an obstacle (min {clearance})",
                        d - width / 2.0 - o.width / 2.0
                    ));
                    break 'obs;
                }
            }
        }
    }
    v
}
