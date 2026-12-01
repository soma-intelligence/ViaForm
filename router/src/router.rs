//! The interactive router: one route session at a time over a board, with undo by snapshots.
//!
//! `start` opens a session on a copy of the board; each `move` rebuilds the step from that
//! copy (so pushed tracks spring back when the cursor leaves), `via` freezes the current step
//! and changes layer, `commit` writes the session into the board (one undo step), `cancel`
//! drops it. Every accepted step has passed the internal clearance check, except in
//! `ignore` mode, which reports the violations it leaves.

use crate::drc::check_items;
use crate::geom::{Bbox, Nm, Posture, Pt, at_length, dogleg, polyline_length};
use crate::line::add_polyline;
use crate::model::{Board, Item, ItemId, NetId, Via};
use crate::pair;
use crate::shape::{Shape, distance};
use crate::shove::{ShoveCfg, ShoveError, ShoveStats, shove};
use crate::smooth::smooth;
use crate::tune::{TuneParams, TuneReport, tune};
use crate::view::{Changes, View};
use crate::walk::{Track, walkaround};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// Draw straight through obstacles (violations are reported, not prevented).
    Ignore,
    /// Shortest 45 degree path around obstacles.
    Walkaround,
    /// Push tracks and vias out of the way.
    #[default]
    Shove,
}

#[derive(Clone, Debug)]
pub struct PairStart {
    pub net_n: NetId,
    pub start_n: Pt,
    pub gap: Nm,
    pub rule: viaform_ecadpro::diffpair::Rule,
}

/// Parameters of `route.start` (already resolved to ids and nanometres).
#[derive(Clone, Debug)]
pub struct StartParams {
    pub at: Pt,
    pub layer: u8,
    pub net: Option<NetId>,
    pub width: Option<Nm>,
    pub mode: Mode,
    pub posture: Posture,
    pub smooth: bool,
    pub max_iterations: usize,
    /// Negative line start for a differential pair (the pair is looked up from the nets).
    pub pair_at: Option<Pt>,
    pub gap: Option<Nm>,
    pub rule: Option<viaform_ecadpro::diffpair::Rule>,
}

impl StartParams {
    pub fn new(at: Pt, layer: u8, mode: Mode) -> StartParams {
        StartParams {
            at,
            layer,
            net: None,
            width: None,
            mode,
            posture: Posture::StraightFirst,
            smooth: true,
            max_iterations: ShoveCfg::default().max_iterations,
            pair_at: None,
            gap: None,
            rule: None,
        }
    }
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct MoveReport {
    /// `ok`, or `blocked` when the cursor position could not be reached.
    pub status: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<ShoveError>,
    pub head: Vec<Pt>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub head_n: Option<Vec<Pt>>,
    /// The head ends at the cursor.
    pub reached: bool,
    pub length_mm: f64,
    pub stats: ShoveStats,
    /// Clearance violations the step leaves (always 0 outside `ignore` mode).
    pub violations: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pair: Option<Value>,
}

#[derive(Clone, Debug)]
pub struct Session {
    pub base: Board,
    pub net: NetId,
    pub layer: u8,
    pub width: Nm,
    pub start: Pt,
    pub mode: Mode,
    pub posture: Posture,
    pub cfg: ShoveCfg,
    pub pair: Option<PairStart>,
    pub changes: Changes,
    pub next_id: ItemId,
    pub head_ids: Vec<ItemId>,
    pub head: Vec<Pt>,
    pub head_n: Vec<Pt>,
    pub vias: Vec<ItemId>,
    pub last: Option<MoveReport>,
}

/// One computed step.
struct Step {
    changes: Changes,
    next_id: ItemId,
    head_ids: Vec<ItemId>,
    head: Vec<Pt>,
    head_n: Vec<Pt>,
    stats: ShoveStats,
}

#[derive(Clone, Debug, Default)]
pub struct Router {
    pub board: Board,
    undo: Vec<Board>,
    redo: Vec<Board>,
    session: Option<Session>,
}

impl Default for Board {
    fn default() -> Self {
        Board::new(vec!["F.Cu".into(), "B.Cu".into()])
    }
}

/// The net of the copper under a point on a layer (pads first, then vias, then track ends).
pub fn net_at(b: &Board, p: Pt, layer: u8) -> Option<NetId> {
    let v = View::new(b);
    let probe = Shape::Cap { a: p, b: p, r: 0.0 };
    let mut best: Option<(u8, ItemId, NetId)> = None;
    for id in v.query(b.all_layers(), Bbox { min: p, max: p }.grow(1), None) {
        let it = b.item(id)?;
        if it.layers(b.all_layers()) & (1 << layer) == 0 || !it.is_copper() || it.net() == 0 {
            continue;
        }
        let prio = match it {
            Item::Pad(_) => 0,
            Item::Via(_) => 1,
            _ => 2,
        };
        if distance(&probe, &it.shape()) <= 0.0 && best.is_none_or(|(bp, bi, _)| (prio, id) < (bp, bi)) {
            best = Some((prio, id, it.net()));
        }
    }
    best.map(|b| b.2)
}

impl Router {
    pub fn new(board: Board) -> Router {
        Router { board, undo: Vec::new(), redo: Vec::new(), session: None }
    }

    pub fn session(&self) -> Option<&Session> {
        self.session.as_ref()
    }

    fn snapshot(&mut self) {
        self.undo.push(self.board.clone());
        self.redo.clear();
    }

    pub fn load(&mut self, b: Board) -> Result<(), String> {
        self.no_session()?;
        self.snapshot();
        self.board = b;
        Ok(())
    }

    fn no_session(&self) -> Result<(), String> {
        if self.session.is_some() { Err("a route is in progress: commit or cancel it first".into()) } else { Ok(()) }
    }

    pub fn undo(&mut self) -> Result<(), String> {
        self.no_session()?;
        let prev = self.undo.pop().ok_or("nothing to undo")?;
        self.redo.push(std::mem::replace(&mut self.board, prev));
        Ok(())
    }

    pub fn redo(&mut self) -> Result<(), String> {
        self.no_session()?;
        let next = self.redo.pop().ok_or("nothing to redo")?;
        self.undo.push(std::mem::replace(&mut self.board, next));
        Ok(())
    }

    pub fn start(&mut self, p: StartParams) -> Result<(), String> {
        self.no_session()?;
        let b = &self.board;
        if p.layer as usize >= b.layers.len() {
            return Err(format!("layer index {} out of range", p.layer));
        }
        let net = match p.net {
            Some(n) => n,
            None => net_at(b, p.at, p.layer).ok_or("no net under the start point: give net")?,
        };
        let width = p.width.unwrap_or_else(|| b.track_width(net));
        if width <= 0 {
            return Err("width must be > 0".into());
        }
        let pair = match p.pair_at {
            None => None,
            Some(at_n) => {
                if p.mode == Mode::Walkaround {
                    return Err("differential pairs route in shove or ignore mode".into());
                }
                let dp = b.pair_of(net).ok_or("the start net is not in a declared differential pair")?;
                let net_n = if dp.p == net { dp.n } else { dp.p };
                if let Some(found) = net_at(b, at_n, p.layer)
                    && found != net_n
                {
                    return Err("the second start point is not on the pair's other net".into());
                }
                let gap = p.rule.as_ref().map(|r| crate::geom::mm(r.gap)).or(p.gap).unwrap_or(dp.gap);
                let rule = p.rule.clone().unwrap_or_else(|| pair::gap_rule(gap));
                Some(PairStart { net_n, start_n: at_n, gap, rule })
            }
        };
        self.session = Some(Session {
            base: b.clone(),
            net,
            layer: p.layer,
            width,
            start: p.at,
            mode: p.mode,
            posture: p.posture,
            cfg: ShoveCfg { max_iterations: p.max_iterations, smooth: p.smooth },
            pair,
            changes: Changes::new(),
            next_id: b.next_id(),
            head_ids: Vec::new(),
            head: vec![p.at],
            head_n: Vec::new(),
            vias: Vec::new(),
            last: None,
        });
        Ok(())
    }

    fn track(s: &Session) -> Track {
        Track { net: s.net, layer: s.layer, width: s.width }
    }

    /// Heads for a cursor: the main line, and the negative line of a pair.
    fn heads(s: &Session, cursor: Pt, posture: Posture) -> (Vec<Pt>, Vec<Pt>) {
        match &s.pair {
            None => (dogleg(s.start, cursor, posture), Vec::new()),
            Some(pp) => pair::pair_heads(s.start, pp.start_n, cursor, s.width, pp.gap, posture),
        }
    }

    fn place<'s>(s: &'s Session, head: &[Pt], head_n: &[Pt]) -> (View<'s>, Vec<ItemId>) {
        let mut v = View::new(&s.base);
        let mut ids = add_polyline(&mut v, head, s.net, s.layer, s.width);
        if let Some(pp) = &s.pair {
            ids.extend(add_polyline(&mut v, head_n, pp.net_n, s.layer, s.width));
        }
        (v, ids)
    }

    fn try_shove(s: &Session, cursor: Pt, posture: Posture) -> Result<Step, ShoveError> {
        let (head, head_n) = Self::heads(s, cursor, posture);
        let (mut v, ids) = Self::place(s, &head, &head_n);
        let stats = shove(&mut v, &ids, &Self::roots(s), &s.cfg)?;
        Ok(Step { next_id: v.next_id, changes: v.changes, head_ids: ids, head, head_n, stats })
    }

    fn roots(s: &Session) -> Vec<Pt> {
        let mut r = vec![s.start];
        r.extend(s.pair.as_ref().map(|p| p.start_n));
        r
    }

    fn centre_start(s: &Session) -> Pt {
        match &s.pair {
            None => s.start,
            Some(pp) => Pt::new((s.start.x + pp.start_n.x).div_euclid(2), (s.start.y + pp.start_n.y).div_euclid(2)),
        }
    }

    fn compute(s: &Session, cursor: Pt) -> (Step, MoveReport) {
        let t = Self::track(s);
        let report = |step: &Step, status: &'static str, reached: bool, err: Option<ShoveError>, viol: usize| MoveReport {
            status,
            reason: err.as_ref().map(|e| e.to_string()),
            error: err,
            head: step.head.clone(),
            head_n: s.pair.as_ref().map(|_| step.head_n.clone()),
            reached,
            length_mm: polyline_length(&step.head) / 1e6,
            stats: step.stats.clone(),
            violations: viol,
            pair: None,
        };
        match s.mode {
            Mode::Ignore => {
                let (head, head_n) = Self::heads(s, cursor, s.posture);
                let (v, ids) = Self::place(s, &head, &head_n);
                let viol = check_items(&v, &ids).len();
                let step = Step { next_id: v.next_id, changes: v.changes, head_ids: ids, head, head_n, stats: ShoveStats::default() };
                let r = report(&step, "ok", true, None, viol);
                (step, r)
            }
            Mode::Walkaround => {
                let v0 = View::new(&s.base);
                let w = walkaround(&v0, &t, s.start, cursor, &|_| false);
                let path = if s.cfg.smooth { smooth(&v0, &t, &w.path) } else { w.path.clone() };
                let (v, ids) = Self::place(s, &path, &[]);
                let viol = check_items(&v, &ids).len();
                let step = Step { next_id: v.next_id, changes: v.changes, head_ids: ids, head: path, head_n: Vec::new(), stats: ShoveStats::default() };
                let r = report(&step, if w.reached { "ok" } else { "blocked" }, w.reached, None, viol);
                (step, r)
            }
            Mode::Shove => {
                let mut first_err = None;
                for posture in [s.posture, s.posture.other()] {
                    match Self::try_shove(s, cursor, posture) {
                        Ok(step) => {
                            let r = report(&step, "ok", true, None, 0);
                            return (step, r);
                        }
                        Err(e) => {
                            first_err.get_or_insert(e);
                        }
                    }
                }
                // Retreat: the furthest point along the wanted path that still works.
                let centre = dogleg(Self::centre_start(s), cursor, s.posture);
                let total = polyline_length(&centre);
                let (mut lo, mut hi) = (0.0f64, total);
                let mut best: Option<Step> = None;
                for _ in 0..12 {
                    if hi - lo < 1_000.0 {
                        break;
                    }
                    let mid = 0.5 * (lo + hi);
                    let (c, _) = at_length(&centre, mid);
                    match Self::try_shove(s, c, s.posture) {
                        Ok(step) => {
                            lo = mid;
                            best = Some(step);
                        }
                        Err(_) => hi = mid,
                    }
                }
                let step = best.unwrap_or_else(|| {
                    let (head, head_n) = Self::heads(s, Self::centre_start(s), s.posture);
                    let (head, head_n) = if s.pair.is_some() { (head, head_n) } else { (vec![s.start], Vec::new()) };
                    Step { changes: Changes::new(), next_id: s.base.next_id(), head_ids: Vec::new(), head, head_n, stats: ShoveStats::default() }
                });
                let r = report(&step, "blocked", false, first_err, 0);
                (step, r)
            }
        }
    }

    /// Move the head to `cursor`.
    pub fn move_to(&mut self, cursor: Pt) -> Result<MoveReport, String> {
        let s = self.session.as_mut().ok_or("no route in progress")?;
        let (step, mut report) = Self::compute(s, cursor);
        if let Some(pp) = &s.pair
            && step.head.len() >= 2
            && step.head_n.len() >= 2
        {
            report.pair = pair::check(&step.head, &step.head_n, s.width, &pp.rule)
                .ok()
                .map(|r| serde_json::json!({"gap_min": r.gap_min, "gap_max": r.gap_max, "skew": r.skew, "coupled_length": r.coupled_length}));
        }
        s.changes = step.changes;
        s.next_id = step.next_id;
        s.head_ids = step.head_ids;
        s.head = step.head;
        s.head_n = step.head_n;
        s.last = Some(report.clone());
        Ok(report)
    }

    /// Place a via at the head end and continue on `layer`.
    pub fn via(&mut self, layer: u8) -> Result<Pt, String> {
        let s = self.session.as_mut().ok_or("no route in progress")?;
        if s.pair.is_some() {
            return Err("layer changes are not supported for differential pairs".into());
        }
        if layer as usize >= s.base.layers.len() || layer == s.layer {
            return Err("give another existing layer".into());
        }
        let at = *s.head.last().unwrap_or(&s.start);
        let (dia, drill) = s.base.via_size(s.net);
        let mut v = View::with(&s.base, s.changes.clone(), s.next_id);
        let via = v.add(Item::Via(Via { net: s.net, at, diameter: dia, drill, locked: false }));
        match s.mode {
            Mode::Shove => {
                let mut head = s.head_ids.clone();
                head.push(via);
                shove(&mut v, &head, &Self::roots(s), &s.cfg).map_err(|e| format!("via refused: {e}"))?;
            }
            Mode::Walkaround => {
                if let Some(x) = check_items(&v, &[via]).first() {
                    return Err(format!("via refused: it would touch item {}", x.b));
                }
            }
            Mode::Ignore => {}
        }
        let (changes, next) = (v.changes, v.next_id);
        s.base.apply(&changes, next);
        s.changes = Changes::new();
        s.next_id = s.base.next_id();
        s.vias.push(via);
        s.start = at;
        s.layer = layer;
        s.head = vec![at];
        s.head_ids.clear();
        Ok(at)
    }

    /// Write the session into the board.
    pub fn commit(&mut self) -> Result<Value, String> {
        let s = self.session.take().ok_or("no route in progress")?;
        let mut base = s.base;
        base.apply(&s.changes, s.next_id);
        self.snapshot();
        self.board = base;
        Ok(serde_json::json!({
            "net": s.net,
            "head_items": s.head_ids,
            "vias": s.vias,
            "items": self.board.items().len(),
        }))
    }

    pub fn cancel(&mut self) -> Result<(), String> {
        self.session.take().ok_or("no route in progress")?;
        Ok(())
    }

    /// The board as it would be if the session were committed now.
    pub fn preview(&self) -> Board {
        match &self.session {
            None => self.board.clone(),
            Some(s) => {
                let mut b = s.base.clone();
                b.apply(&s.changes, s.next_id);
                b
            }
        }
    }

    /// Interactive length tuning of a track or a pair (one undo step).
    pub fn tune(&mut self, p: &TuneParams) -> Result<TuneReport, String> {
        self.no_session()?;
        let (changes, next, report) = tune(&self.board, p)?;
        self.snapshot();
        self.board.apply(&changes, next);
        Ok(report)
    }
}

