//! Moves, toolpaths, programs and the machining time estimate.

use crate::geom::{P2, P3};
use crate::tool::Tool;
use serde::{Deserialize, Serialize};

/// Kind of a move.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MoveKind {
    /// Rapid (G0), never in material.
    Rapid,
    /// Cutting move (G1, or an arc after fitting) at `feed`.
    Feed,
}

/// One straight move of the tool tip to `to`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Move {
    pub kind: MoveKind,
    pub to: P3,
    /// Feed in mm/min (ignored for rapids).
    #[serde(default)]
    pub feed: f64,
}

/// Side of a control (G41/G42) radius compensation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CompSide {
    /// Tool left of the path (G41).
    Left,
    /// Tool right of the path (G42).
    Right,
}

/// The moves of one operation with one tool.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Toolpath {
    pub name: String,
    pub tool: Tool,
    /// Spindle speed, rev/min.
    pub rpm: f64,
    #[serde(default)]
    pub coolant: bool,
    pub moves: Vec<Move>,
    /// Control radius compensation: the moves are the nominal profile and the post asks the
    /// controller to offset by the tool radius.
    #[serde(default)]
    pub compensation: Option<CompSide>,
    #[serde(default)]
    pub warnings: Vec<String>,
}

/// A machining program: toolpaths run in order from `start`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Program {
    pub name: String,
    /// Safe height for rapids between operations, mm.
    pub safe_z: f64,
    /// Rapid rate for the time estimate, mm/min.
    #[serde(default = "default_rapid")]
    pub rapid_rate: f64,
    /// Where the tool is when the program starts (default X0 Y0 at the safe height).
    #[serde(default)]
    pub start: Option<P3>,
    pub toolpaths: Vec<Toolpath>,
}

fn default_rapid() -> f64 {
    5000.0
}

/// Machining time estimate (straight moves at the programmed feeds, no acceleration).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TimeEstimate {
    pub feed_length: f64,
    pub rapid_length: f64,
    pub feed_seconds: f64,
    pub rapid_seconds: f64,
    /// One tool change counts this many seconds.
    pub tool_change_seconds: f64,
    pub total_seconds: f64,
}

/// Seconds counted per tool change in the estimate.
pub const TOOL_CHANGE_SECONDS: f64 = 10.0;

impl Program {
    pub fn new(name: impl Into<String>, safe_z: f64) -> Self {
        Program {
            name: name.into(),
            safe_z,
            rapid_rate: default_rapid(),
            start: None,
            toolpaths: Vec::new(),
        }
    }

    pub fn with(mut self, tp: Toolpath) -> Self {
        self.toolpaths.push(tp);
        self
    }

    pub fn start_point(&self) -> P3 {
        self.start.unwrap_or(P3::new(0.0, 0.0, self.safe_z))
    }

    /// Time estimate: length / feed for cutting moves, length / rapid rate for rapids, plus a
    /// fixed time per tool change.
    pub fn time(&self) -> TimeEstimate {
        let mut t = TimeEstimate::default();
        let mut pos = self.start_point();
        let mut last_tool: Option<u32> = None;
        for tp in &self.toolpaths {
            if last_tool.is_some_and(|id| id != tp.tool.id) {
                t.tool_change_seconds += TOOL_CHANGE_SECONDS;
            }
            last_tool = Some(tp.tool.id);
            for m in &tp.moves {
                let l = pos.dist(m.to);
                match m.kind {
                    MoveKind::Rapid => {
                        t.rapid_length += l;
                        t.rapid_seconds += l / self.rapid_rate.max(1e-9) * 60.0;
                    }
                    MoveKind::Feed => {
                        t.feed_length += l;
                        t.feed_seconds += l / m.feed.max(1e-9) * 60.0;
                    }
                }
                pos = m.to;
            }
        }
        t.total_seconds = t.feed_seconds + t.rapid_seconds + t.tool_change_seconds;
        t
    }
}

/// Builds a move list, tracking the tool position.
#[derive(Clone, Debug)]
pub struct PathBuilder {
    pub moves: Vec<Move>,
    pub pos: Option<P3>,
    pub safe_z: f64,
    pub feed: f64,
    pub plunge: f64,
}

impl PathBuilder {
    pub fn new(safe_z: f64, feed: f64, plunge: f64) -> Self {
        PathBuilder {
            moves: Vec::new(),
            pos: None,
            safe_z,
            feed,
            plunge,
        }
    }

    fn push(&mut self, kind: MoveKind, to: P3, feed: f64) {
        if let Some(p) = self.pos {
            if p.dist(to) < 1e-9 {
                return;
            }
        }
        self.moves.push(Move { kind, to, feed });
        self.pos = Some(to);
    }

    pub fn rapid(&mut self, to: P3) {
        self.push(MoveKind::Rapid, to, 0.0);
    }

    /// Cutting move at the cutting feed, or at the plunge feed when it goes mostly down.
    pub fn feed_to(&mut self, to: P3) {
        let f = match self.pos {
            Some(p) => {
                let dz = p.z - to.z;
                let dxy = p.xy().dist(to.xy());
                if dz > 1e-9 && dz > dxy {
                    self.plunge
                } else {
                    self.feed
                }
            }
            None => self.feed,
        };
        self.push(MoveKind::Feed, to, f);
    }

    pub fn plunge_to(&mut self, to: P3) {
        let f = self.plunge;
        self.push(MoveKind::Feed, to, f);
    }

    /// Rapid up to the safe height.
    pub fn retract(&mut self) {
        if let Some(p) = self.pos {
            if p.z < self.safe_z {
                self.rapid(P3::new(p.x, p.y, self.safe_z));
            }
        }
    }

    /// Retract, rapid over to `xy` and rapid down to `down_to`.
    pub fn travel(&mut self, xy: P2, down_to: f64) {
        match self.pos {
            Some(p) if p.xy().dist(xy) < 1e-9 && p.z >= down_to => {}
            Some(_) => {
                self.retract();
                self.rapid(P3::at(xy, self.safe_z));
            }
            None => self.rapid(P3::at(xy, self.safe_z)),
        }
        if down_to < self.safe_z {
            self.rapid(P3::at(xy, down_to));
        }
    }

    pub fn finish(mut self) -> Vec<Move> {
        self.retract();
        self.moves
    }
}
