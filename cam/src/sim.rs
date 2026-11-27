//! Machining simulation on a heightmap (one Z dexel per cell): material removal, rapids in
//! material, shank and holder collisions with the stock, time and remaining material.

use crate::geom::{P2, P3};
use crate::path::{MoveKind, Program, TimeEstimate};
use crate::{invalid, positive, Result};
use serde::{Deserialize, Serialize};

/// A box of raw material, mm.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Stock {
    pub min: P3,
    pub max: P3,
}

impl Stock {
    pub fn new(min: P3, max: P3) -> Stock {
        Stock { min, max }
    }

    pub fn validate(&self) -> Result<()> {
        if !(self.min.is_finite()
            && self.max.is_finite()
            && self.max.x > self.min.x
            && self.max.y > self.min.y
            && self.max.z > self.min.z)
        {
            return invalid("stock box is empty or not finite");
        }
        Ok(())
    }

    pub fn volume(&self) -> f64 {
        (self.max.x - self.min.x) * (self.max.y - self.min.y) * (self.max.z - self.min.z)
    }
}

/// Top height of the material per cell (cell centres), mm.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HeightMap {
    pub origin: P2,
    pub cell: f64,
    pub nx: usize,
    pub ny: usize,
    /// Row-major, `ny` rows of `nx`.
    pub z: Vec<f64>,
    /// Bottom of the stock (material never goes below).
    pub floor: f64,
}

impl HeightMap {
    /// A heightmap over the stock, at its top.
    pub fn new(stock: &Stock, cell: f64) -> HeightMap {
        let nx = ((stock.max.x - stock.min.x) / cell).ceil().max(1.0) as usize;
        let ny = ((stock.max.y - stock.min.y) / cell).ceil().max(1.0) as usize;
        HeightMap {
            origin: stock.min.xy(),
            cell,
            nx,
            ny,
            z: vec![stock.max.z; nx * ny],
            floor: stock.min.z,
        }
    }

    /// Centre of cell (i, j).
    pub fn xy(&self, i: usize, j: usize) -> P2 {
        P2::new(
            self.origin.x + (i as f64 + 0.5) * self.cell,
            self.origin.y + (j as f64 + 0.5) * self.cell,
        )
    }

    pub fn at(&self, i: usize, j: usize) -> f64 {
        self.z[j * self.nx + i]
    }

    /// Height of the cell holding (x, y), none outside.
    pub fn sample(&self, x: f64, y: f64) -> Option<f64> {
        let i = ((x - self.origin.x) / self.cell).floor();
        let j = ((y - self.origin.y) / self.cell).floor();
        (i >= 0.0 && j >= 0.0 && (i as usize) < self.nx && (j as usize) < self.ny)
            .then(|| self.at(i as usize, j as usize))
    }

    pub fn volume(&self) -> f64 {
        self.z
            .iter()
            .map(|z| (z - self.floor).max(0.0))
            .sum::<f64>()
            * self.cell
            * self.cell
    }

    pub fn range(&self) -> (f64, f64) {
        self.z
            .iter()
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), &z| {
                (lo.min(z), hi.max(z))
            })
    }
}

/// Simulation settings.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SimOptions {
    /// Heightmap cell, mm.
    pub cell: f64,
}

impl Default for SimOptions {
    fn default() -> Self {
        SimOptions { cell: 0.25 }
    }
}

/// A problem found while simulating.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Event {
    /// `rapid_in_material`, `shank` (non-cutting part of the tool) or `holder`.
    pub kind: String,
    pub toolpath: usize,
    pub move_index: usize,
    pub at: P3,
    /// How deep into the material, mm.
    pub depth: f64,
}

/// Result of a simulation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SimReport {
    pub time: TimeEstimate,
    pub stock_volume: f64,
    pub removed_volume: f64,
    pub remaining_volume: f64,
    /// Volume removed by rapids (should be zero).
    pub rapid_volume: f64,
    pub collisions: Vec<Event>,
    pub min_height: f64,
    pub max_height: f64,
    pub notes: Vec<String>,
}

/// Material left above a target surface.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Remaining {
    /// Volume above the target, mm3.
    pub volume: f64,
    /// Thickest material left, mm.
    pub max_thickness: f64,
    /// Deepest cut below the target (gouge), mm.
    pub max_gouge: f64,
    /// Cells with more than `tolerance` left.
    pub cells_over: usize,
}

/// Compares the heightmap with a target surface (cells where `target` is none are skipped).
pub fn remaining(
    hm: &HeightMap,
    target: &dyn Fn(f64, f64) -> Option<f64>,
    tolerance: f64,
) -> Remaining {
    let mut out = Remaining {
        volume: 0.0,
        max_thickness: 0.0,
        max_gouge: 0.0,
        cells_over: 0,
    };
    let a = hm.cell * hm.cell;
    for j in 0..hm.ny {
        for i in 0..hm.nx {
            let p = hm.xy(i, j);
            let Some(t) = target(p.x, p.y) else { continue };
            let t = t.max(hm.floor);
            let d = hm.at(i, j) - t;
            if d > 0.0 {
                out.volume += d * a;
                out.max_thickness = out.max_thickness.max(d);
                if d > tolerance {
                    out.cells_over += 1;
                }
            } else {
                out.max_gouge = out.max_gouge.max(-d);
            }
        }
    }
    out
}

/// Runs the program over the stock.
pub fn simulate(
    program: &Program,
    stock: &Stock,
    opts: &SimOptions,
) -> Result<(HeightMap, SimReport)> {
    stock.validate()?;
    positive("cell", opts.cell)?;
    let mut hm = HeightMap::new(stock, opts.cell);
    if hm.nx * hm.ny > 64_000_000 {
        return invalid("heightmap too large: use a bigger cell");
    }
    let stock_volume = hm.volume();
    let mut removed = 0.0;
    let mut rapid_volume = 0.0;
    let mut events: Vec<Event> = Vec::new();
    let mut notes = Vec::new();
    let mut pos = program.start_point();
    let top = stock.max.z;
    let area = opts.cell * opts.cell;
    for (ti, tp) in program.toolpaths.iter().enumerate() {
        if tp.compensation.is_some() {
            notes.push(format!(
                "toolpath {ti} ({}) uses control compensation: simulated on the uncompensated path",
                tp.name
            ));
        }
        let tool = &tp.tool;
        let r = tool.radius();
        let rcells = (r / opts.cell).ceil() as i64 + 1;
        let hr = tool.holder_diameter * 0.5;
        let hcells = (hr / opts.cell).ceil() as i64 + 1;
        // Cell offsets the tool can cover.
        let mut kernel: Vec<(i64, i64)> = Vec::new();
        for dj in -rcells..=rcells {
            for di in -rcells..=rcells {
                let rho = ((di * di + dj * dj) as f64).sqrt() * opts.cell;
                if rho <= r + 0.75 * opts.cell {
                    kernel.push((di, dj));
                }
            }
        }
        for (mi, m) in tp.moves.iter().enumerate() {
            let a = pos;
            let e = m.to;
            pos = e;
            if a.z >= top && e.z >= top {
                continue;
            }
            let len = a.dist(e);
            let n = (len / (opts.cell * 0.5)).ceil().max(1.0) as usize;
            let rapid = m.kind == MoveKind::Rapid;
            let mut flagged = [false; 3];
            for k in 1..=n {
                let p = a.lerp(e, k as f64 / n as f64);
                if p.z >= top {
                    continue;
                }
                let ci = ((p.x - hm.origin.x) / opts.cell - 0.5).round() as i64;
                let cj = ((p.y - hm.origin.y) / opts.cell - 0.5).round() as i64;
                let off = P2::new(
                    p.x - hm.xy(0, 0).x - ci as f64 * opts.cell,
                    p.y - hm.xy(0, 0).y - cj as f64 * opts.cell,
                );
                // Shank: material above the flutes, inside the tool radius.
                let shank_z = p.z + tool.flute_length;
                if shank_z < top && !flagged[1] {
                    let mut worst = 0.0f64;
                    for &(di, dj) in &kernel {
                        let (i, j) = (ci + di, cj + dj);
                        if i < 0 || j < 0 || i >= hm.nx as i64 || j >= hm.ny as i64 {
                            continue;
                        }
                        worst = worst.max(hm.at(i as usize, j as usize) - shank_z);
                    }
                    if worst > 1e-6 {
                        flagged[1] = true;
                        events.push(Event {
                            kind: "shank".into(),
                            toolpath: ti,
                            move_index: mi,
                            at: p,
                            depth: worst,
                        });
                    }
                }
                let holder_z = p.z + tool.stickout;
                if holder_z < top && !flagged[2] {
                    let mut worst = 0.0f64;
                    for dj in -hcells..=hcells {
                        for di in -hcells..=hcells {
                            let (i, j) = (ci + di, cj + dj);
                            if i < 0 || j < 0 || i >= hm.nx as i64 || j >= hm.ny as i64 {
                                continue;
                            }
                            let rho = P2::new(
                                di as f64 * opts.cell - off.x,
                                dj as f64 * opts.cell - off.y,
                            )
                            .len();
                            if rho <= hr {
                                worst = worst.max(hm.at(i as usize, j as usize) - holder_z);
                            }
                        }
                    }
                    if worst > 1e-6 {
                        flagged[2] = true;
                        events.push(Event {
                            kind: "holder".into(),
                            toolpath: ti,
                            move_index: mi,
                            at: p,
                            depth: worst,
                        });
                    }
                }
                let mut cut_here = 0.0;
                let mut deepest = 0.0f64;
                for &(di, dj) in &kernel {
                    let (i, j) = (ci + di, cj + dj);
                    if i < 0 || j < 0 || i >= hm.nx as i64 || j >= hm.ny as i64 {
                        continue;
                    }
                    let rho =
                        P2::new(di as f64 * opts.cell - off.x, dj as f64 * opts.cell - off.y).len();
                    let Some(h) = tool.profile(rho) else { continue };
                    let bottom = (p.z + h).max(hm.floor);
                    let idx = j as usize * hm.nx + i as usize;
                    let d = hm.z[idx] - bottom;
                    if d > 1e-9 {
                        cut_here += d * area;
                        deepest = deepest.max(d);
                        hm.z[idx] = bottom;
                    }
                }
                removed += cut_here;
                if rapid && cut_here > 0.0 {
                    rapid_volume += cut_here;
                    if !flagged[0] && deepest > 1e-6 {
                        flagged[0] = true;
                        events.push(Event {
                            kind: "rapid_in_material".into(),
                            toolpath: ti,
                            move_index: mi,
                            at: p,
                            depth: deepest,
                        });
                    }
                }
            }
        }
    }
    let (lo, hi) = hm.range();
    let report = SimReport {
        time: program.time(),
        stock_volume,
        removed_volume: removed,
        remaining_volume: hm.volume(),
        rapid_volume,
        collisions: events,
        min_height: lo,
        max_height: hi,
        notes,
    };
    Ok((hm, report))
}
