//! Hidden lines: SolidCraft's exact orthographic hidden lines (`geom::hlr`) for the bodies of a
//! view, turned into paper lines with their line types.

use solidcore_record::{Seg2, Vec2};
use solidcraft_engine::geom::hlr::{self, HlrError, Options, Prepared, Source, View as HView, Visibility};
use solidcraft_engine::geom::prelude::*;

use crate::error::{DrawError, Result};
use crate::model::ViewStyle;
use crate::scene::{Layer, Seg};
use crate::source::BodySet;
use crate::views::Line2;

/// Chord tolerance on paper (mm).
pub const PAPER_TOL: f64 = 0.01;

/// Hidden-line options used for every view.
pub fn options() -> Options {
    Options { tangent_edges: true, ..Options::default() }
}

fn hlr_err(e: HlrError) -> DrawError {
    match e {
        HlrError::Cancelled => DrawError::cancelled(),
        e => DrawError::geometry(e.to_string()),
    }
}

/// Prepares every body of the set once (per design revision).
pub fn prepare(set: &BodySet, cancel: &dyn Fn() -> bool) -> Result<Vec<Prepared>> {
    let opts = options();
    set.bodies
        .iter()
        .map(|b| hlr::prepare_cancellable(&b.record, &opts, cancel).map_err(|e| DrawError::geometry(format!("body \"{}\": {}", b.name, hlr_err(e).message))))
        .collect()
}

/// A screen curve (model mm) on paper: `(p - centre) * factor`. Lines and circular arcs stay
/// exact; other curves become chords within [`PAPER_TOL`].
pub fn seg_to_paper(s: &Seg2, centre: [f64; 2], factor: f64, out: &mut Vec<Seg>) {
    let m = |p: Vec2| [(p.x - centre[0]) * factor, (p.y - centre[1]) * factor];
    match *s {
        Seg2::Line { a, b } => out.push(Seg::Line(m(a), m(b))),
        Seg2::Arc { center, radius, start, sweep } => {
            let (a0, a1) = if sweep >= 0.0 { (start, start + sweep) } else { (start + sweep, start) };
            out.push(Seg::Arc { c: m(center), r: radius * factor, a0: a0.to_degrees(), a1: a1.to_degrees() });
        }
        Seg2::Cubic { p0, p1, p2, p3 } => out.push(Seg::Cubic(m(p0), m(p1), m(p2), m(p3))),
        _ => {
            let pts = s.polyline(PAPER_TOL / factor.max(1e-9));
            for w in pts.windows(2) {
                out.push(Seg::Line(m(w[0]), m(w[1])));
            }
        }
    }
}

/// The lines of `bodies` seen through `hv`, on paper around `centre` at `factor`.
#[allow(clippy::too_many_arguments)]
pub fn view_lines(
    set: &BodySet,
    prepared: &[Prepared],
    bodies: &[usize],
    hv: &HView,
    style: &ViewStyle,
    centre: [f64; 2],
    factor: f64,
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<Line2>> {
    let scene: Vec<hlr::Placement> = bodies.iter().map(|i| set.bodies[*i].placement).collect();
    if scene.is_empty() {
        return Ok(Vec::new());
    }
    let drawing = hlr::hidden_lines(prepared, &scene, hv, &options(), cancel).map_err(hlr_err)?;
    let mut out = Vec::new();
    for line in &drawing.lines {
        let Some(p) = scene.get(line.placement) else { continue };
        let body = p.body;
        let (edge, tangent) = match line.source {
            Source::Edge { edge, tangent } => (Some(edge), tangent),
            Source::Silhouette { .. } => (None, false),
        };
        if tangent && !style.tangent {
            continue;
        }
        for piece in &line.pieces {
            if piece.covered {
                continue;
            }
            let layer = match piece.visibility {
                Visibility::Visible => {
                    if tangent {
                        Layer::Tangent
                    } else {
                        Layer::Visible
                    }
                }
                Visibility::Hidden | Visibility::Uncertain => continue,
            };
            let mut segs = Vec::new();
            for g in &piece.geometry {
                seg_to_paper(g, centre, factor, &mut segs);
            }
            if !segs.is_empty() {
                out.push(Line2 { layer, segs, body, edge });
            }
        }
    }
    Ok(out)
}
