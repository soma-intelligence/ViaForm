//! 3-axis operations on a mesh: roughing by Z levels and parallel (raster) finishing, both on
//! the drop cutter.

use crate::geom::{P2, P3};
use crate::mesh::{DropCutter, Mesh};
use crate::ops2d::{chain_rows, depth_levels, enter_line, Cut, Entry};
use crate::path::{PathBuilder, Toolpath};
use crate::sim::Stock;
use crate::tool::{Tool, ToolKind};
use crate::{invalid, non_negative, positive, Result};
use serde::{Deserialize, Serialize};

fn d_sample() -> f64 {
    0.25
}
fn d_tol() -> f64 {
    0.005
}
fn d_clear() -> f64 {
    1.0
}

/// Undercut tolerance of the reach check, degrees (as the generative `tool_access` check).
pub const UNDERCUT_TOLERANCE: f64 = 2.0;

fn undercut_warning(mesh: &Mesh, warnings: &mut Vec<String>) {
    let a = mesh.undercut_area(UNDERCUT_TOLERANCE);
    if a > 1e-6 {
        warnings.push(format!(
            "{a:.1} mm2 of the mesh faces down: out of reach of a 3-axis tool from +Z (undercut)"
        ));
    }
}

/// Roughing by Z levels: at each level the tool clears, row by row, every place where the drop
/// cutter (plus the stock to leave) is at or below the level.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Rough3dParams {
    pub mesh: Mesh,
    pub stock: Stock,
    /// `top` is usually the stock top, `bottom` the lowest level.
    pub cut: Cut,
    /// Distance between rows, mm.
    pub stepover: f64,
    /// Material left over the mesh, mm (vertical).
    #[serde(default)]
    pub stock_to_leave: f64,
    /// Sampling step along the rows, mm (at most the tool radius).
    #[serde(default = "d_sample")]
    pub sample: f64,
    #[serde(default)]
    pub entry: Entry,
}

/// Z-level roughing toolpath.
pub fn rough_levels(p: &Rough3dParams) -> Result<Toolpath> {
    p.cut.validate()?;
    p.stock.validate()?;
    positive("stepover", p.stepover)?;
    positive("sample", p.sample)?;
    non_negative("stock_to_leave", p.stock_to_leave)?;
    let tool = &p.cut.tool;
    let r = tool.radius();
    let mut warnings = Vec::new();
    match tool.kind {
        ToolKind::Flat => {}
        ToolKind::Bull { .. } => warnings.push(
            "bull nose placed as a flat end mill: a little more material left on slopes".into(),
        ),
        ToolKind::Ball => {}
        _ => return invalid("roughing needs a flat, bull nose or ball end mill"),
    }
    let sample = p.sample.min(r);
    let mut s = p.stepover;
    if s > r * 1.9 {
        warnings.push(format!("stepover {s} mm cut to {:.3} mm", r * 1.9));
        s = r * 1.9;
    }
    undercut_warning(&p.mesh, &mut warnings);
    let dc = DropCutter::new(&p.mesh, f64::NEG_INFINITY)?;
    let allow = p.stock_to_leave;
    let cl = |x: f64, y: f64| -> f64 {
        dc.height(tool, x, y)
            .map(|h| h + allow)
            .unwrap_or(f64::INFINITY)
    };
    let margin = r + 0.5;
    let (x0, x1) = (p.stock.min.x - margin, p.stock.max.x + margin);
    let (y0, y1) = (p.stock.min.y - r * 0.5, p.stock.max.y + r * 0.5);
    let nxs = ((x1 - x0) / sample).ceil().max(1.0) as usize;
    let xs: Vec<f64> = (0..=nxs)
        .map(|i| x0 + (x1 - x0) * i as f64 / nxs as f64)
        .collect();
    let nrows = ((y1 - y0) / s).ceil().max(1.0) as usize;
    let ys: Vec<f64> = (0..=nrows)
        .map(|j| y0 + (y1 - y0) * j as f64 / nrows as f64)
        .collect();
    let grid: Vec<Vec<f64>> = ys
        .iter()
        .map(|&y| xs.iter().map(|&x| cl(x, y)).collect())
        .collect();
    let cut = &p.cut;
    let mut b = PathBuilder::new(cut.safe_z, cut.feed, cut.plunge);
    let mut z_prev = cut.top;
    for z in depth_levels(cut.top, cut.bottom, cut.stepdown) {
        let rows: Vec<(f64, Vec<(f64, f64)>)> = ys
            .iter()
            .enumerate()
            .map(|(j, &y)| {
                let mut iv = Vec::new();
                let mut start: Option<usize> = None;
                for i in 0..=xs.len() {
                    let ok = i < xs.len() && grid[j][i] <= z + 1e-9;
                    match (ok, start) {
                        (true, None) => start = Some(i),
                        (false, Some(st)) => {
                            if i - 1 > st {
                                iv.push((xs[st], xs[i - 1]));
                            }
                            start = None;
                        }
                        _ => {}
                    }
                }
                (y, iv)
            })
            .collect();
        let link_ok = |a: P2, e: P2| -> bool {
            let n = (a.dist(e) / (sample * 0.5)).ceil().max(1.0) as usize;
            (0..=n).all(|k| {
                let q = a.lerp(e, k as f64 / n as f64);
                cl(q.x, q.y) <= z + 1e-9
            })
        };
        for ch in chain_rows(&rows, &link_ok) {
            enter_line(
                &mut b,
                ch[0].0,
                ch[0].1,
                z_prev + cut.clearance,
                z,
                &p.entry,
                cut.clearance,
            );
            for &(a, e) in &ch {
                b.feed_to(P3::at(a, z));
                b.feed_to(P3::at(e, z));
            }
            b.retract();
        }
        z_prev = z;
    }
    Ok(Toolpath {
        name: "rough_levels".into(),
        tool: tool.clone(),
        rpm: cut.rpm,
        coolant: cut.coolant,
        moves: b.finish(),
        compensation: None,
        warnings,
    })
}

/// Parallel finishing along X with a ball (or flat) end mill on the drop cutter.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Finish3dParams {
    pub mesh: Mesh,
    pub tool: Tool,
    pub rpm: f64,
    pub feed: f64,
    pub plunge: f64,
    pub safe_z: f64,
    /// Top of the material (the tool rapids down to this plus the clearance).
    pub top: f64,
    /// Distance between rows, mm.
    pub stepover: f64,
    /// Sampling step along the rows, mm.
    #[serde(default = "d_sample")]
    pub sample: f64,
    /// Points closer than this to the chord are dropped, mm.
    #[serde(default = "d_tol")]
    pub tolerance: f64,
    /// Area finished (default the mesh bounds).
    #[serde(default)]
    pub min: Option<P2>,
    #[serde(default)]
    pub max: Option<P2>,
    /// Lowest tip height (default the bottom of the mesh).
    #[serde(default)]
    pub floor: Option<f64>,
    #[serde(default = "d_clear")]
    pub clearance: f64,
    #[serde(default)]
    pub coolant: bool,
}

/// Raster finishing toolpath.
pub fn finish_raster(p: &Finish3dParams) -> Result<Toolpath> {
    p.tool.validate()?;
    positive("rpm", p.rpm)?;
    positive("feed", p.feed)?;
    positive("plunge", p.plunge)?;
    positive("stepover", p.stepover)?;
    positive("sample", p.sample)?;
    positive("tolerance", p.tolerance)?;
    let mut warnings = Vec::new();
    match p.tool.kind {
        ToolKind::Ball | ToolKind::Flat => {}
        ToolKind::Bull { .. } => warnings.push("bull nose placed as a flat end mill".into()),
        _ => return invalid("finishing needs a ball, flat or bull nose end mill"),
    }
    undercut_warning(&p.mesh, &mut warnings);
    let (lo, hi) = p.mesh.bbox();
    let floor = p.floor.unwrap_or(lo.z);
    if p.safe_z < p.top + p.clearance {
        return invalid("safe_z must be at least clearance above top");
    }
    let min = p.min.unwrap_or(lo.xy());
    let max = p.max.unwrap_or(hi.xy());
    if !(max.x > min.x && max.y >= min.y) {
        return invalid("finishing area is empty");
    }
    let dc = DropCutter::new(&p.mesh, floor)?;
    let tool = &p.tool;
    let h = |x: f64, y: f64| dc.height(tool, x, y);
    let nx = ((max.x - min.x) / p.sample).ceil().max(1.0) as usize;
    let ny = ((max.y - min.y) / p.stepover).ceil().max(1.0) as usize;
    let mut b = PathBuilder::new(p.safe_z, p.feed, p.plunge);
    for j in 0..=ny {
        let y = min.y + (max.y - min.y) * j as f64 / ny as f64;
        let fwd = j % 2 == 0;
        let mut row = Vec::with_capacity(nx + 1);
        for i in 0..=nx {
            let t = i as f64 / nx as f64;
            let x = if fwd {
                min.x + (max.x - min.x) * t
            } else {
                max.x - (max.x - min.x) * t
            };
            row.push(P3::new(x, y, h(x, y)?));
        }
        if j == 0 {
            b.travel(row[0].xy(), p.top + p.clearance);
            b.plunge_to(row[0]);
        } else {
            // Link along Y at the row end, on the drop cutter too.
            let from = b.pos.unwrap();
            let n = ((y - from.y).abs() / p.sample).ceil().max(1.0) as usize;
            let mut link = vec![from];
            for k in 1..=n {
                let yy = from.y + (y - from.y) * k as f64 / n as f64;
                link.push(P3::new(from.x, yy, h(from.x, yy)?));
            }
            for q in simplify(&link, p.tolerance).into_iter().skip(1) {
                b.feed_to(q);
            }
        }
        for q in simplify(&row, p.tolerance).into_iter().skip(1) {
            b.feed_to(q);
        }
    }
    Ok(Toolpath {
        name: "finish_raster".into(),
        tool: tool.clone(),
        rpm: p.rpm,
        coolant: p.coolant,
        moves: b.finish(),
        compensation: None,
        warnings,
    })
}

fn seg_dist3(p: P3, a: P3, b: P3) -> f64 {
    let ab = b - a;
    let l2 = ab.x * ab.x + ab.y * ab.y + ab.z * ab.z;
    let t = if l2 > 0.0 {
        ((p.x - a.x) * ab.x + (p.y - a.y) * ab.y + (p.z - a.z) * ab.z) / l2
    } else {
        0.0
    };
    p.dist(a.lerp(b, t.clamp(0.0, 1.0)))
}

/// Douglas-Peucker simplification of a polyline (keeps both ends).
pub fn simplify(pts: &[P3], tol: f64) -> Vec<P3> {
    if pts.len() <= 2 {
        return pts.to_vec();
    }
    let mut keep = vec![false; pts.len()];
    keep[0] = true;
    keep[pts.len() - 1] = true;
    let mut stack = vec![(0usize, pts.len() - 1)];
    while let Some((i, j)) = stack.pop() {
        let mut best = (0.0, 0usize);
        for k in i + 1..j {
            let d = seg_dist3(pts[k], pts[i], pts[j]);
            if d > best.0 {
                best = (d, k);
            }
        }
        if best.0 > tol {
            keep[best.1] = true;
            stack.push((i, best.1));
            stack.push((best.1, j));
        }
    }
    pts.iter()
        .zip(keep)
        .filter(|(_, k)| *k)
        .map(|(p, _)| *p)
        .collect()
}
