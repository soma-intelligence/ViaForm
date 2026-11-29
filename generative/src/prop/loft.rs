//! Loft of a rotor into a printable, watertight triangle mesh, in millimetres.
//!
//! Model, in plain terms:
//! - Sections: at each radius the two airfoils `Station::airfoil` names (Selig `.dat`, sampled
//!   on a cosine x/c grid) are blended with the station weight w, the heights are scaled so the thickness is the
//!   station t/c (`Station::tc`, which carries the hub thickening and the root chord floor of
//!   ruling R12), the polygon is scaled by the chord and placed in the rotor frame with
//!   `blade::section_point`, the convention the structure check uses: t along the direction of
//!   rotation, z along the thrust, the leading edge leading in t and higher for a positive
//!   pitch. The pitch axis is the quarter chord, moved by the sweep offset (-x_qc in t, as in the
//!   thickness noise sources) and the rake (z). Station values are linear in r between station
//!   centres and held past the ends.
//! - Trailing edge: the gap between the upper and lower trailing edge points is opened to
//!   `TE_MM` (0.3 mm, absolute) by adding a smoothstep ramp over the aft 40 % of the chord, half
//!   to each surface, so the edge prints and no two section vertices coincide. This holds on
//!   every true section; it is not enforced on the derived rings: the fillet rings blend the
//!   root loop (its 1.2x growth and hub fit change its gap) toward the true section, so their
//!   gap is whatever the blend gives (at least 0.300 mm on the test rotors, not guaranteed), and
//!   the tip cap rings shrink the last section, so their gap falls to cos(67.5 deg) of it
//!   (0.115 mm) just before the apex.
//! - Hub: a revolved profile, outer radius 6.5 mm, 6 mm thick (z from -3 to +3 mm), bore 5.0 mm
//!   (M5) through. The outer cylinder is cut into one sector per blade, the sector boundaries
//!   halfway between neighbouring blades; each sector carries an opening exactly matching the
//!   blade root loop (same vertices). Two rings part way out along the rays from the loop
//!   centroid to the sector rectangle, then an angle-ordered zipper to the rectangle, fill the
//!   sector; every hub triangle is checked counter-clockwise in its unrolled plane, which with
//!   the closed boundary rules out overlaps. Caps and bore are zippers and quads on shared
//!   vertices, so the union is stitched, not computed: no general CSG.
//! - Fillet: the loft starts on the hub cylinder. The root loop is the section at r/R 0.15 grown
//!   by `FILLET_GROW` about its centroid, then fitted inside the hub height (with a margin) and
//!   the narrowest sector, the same for every blade so uneven spacing keeps identical blades.
//!   From the hub to r/R 0.15 the loop runs straight out (if the blade's own hub radius is above
//!   6.5 mm this neck bridges the gap; below 6.5 mm the part of the blade inside the hub is
//!   dropped), from r/R 0.15 to 0.22 every vertex moves from the loop to the true section on a
//!   smoothstep, outboard of 0.22 the sections are the blade's.
//! - Tip: the last true section, at R minus `TIP_CAP_CHORDS` tip chords, is closed by
//!   `TIP_RINGS - 1` rings shrinking about its centroid on a quarter ellipse (scale cos theta,
//!   radius out by L sin theta) and an apex at R: rounded, no flat face.
//! - Guards: before any triangle, every ring (root loop, fillet, blade, tip) must be a simple
//!   polygon, and at every ring radius the blade's angular extent must leave at least
//!   `BLADE_CLEARANCE_MM` of arc across the narrowest inter-blade gap; otherwise Err.
//! - Frame fit (ruling R15): `frame_fit` on a mesh, or `frame_fit_rotor` from the rings alone,
//!   checks -3 <= z <= 3.8 mm (6.8 mm band over the bell top, the hub base) and radius <= 65.9 mm.
//! - Blades sit at `Rotor::azimuths`: a rotor frame point (r, t, z) of the blade at azimuth psi is
//!   (r cos psi - t sin psi, r sin psi + t cos psi, z). The rotor turns counter-clockwise seen
//!   from +z and thrusts toward +z.
//!
//! Output triangles are counter-clockwise seen from outside (`solid::Mesh` convention).

use std::f64::consts::PI;
use std::path::Path;

use super::blade::{section_point, Rotor, Station};
use super::structure::{airfoil_names, read_shape_on, AirfoilShape};
use super::{FRAME_BAND_M, FRAME_MAX_DIAMETER_M};
use crate::solid::Mesh;

/// Hub outer radius, mm (13 mm across).
pub const HUB_RADIUS_MM: f64 = 6.5;
/// Hub half thickness, mm (6 mm thick, centred on z = 0).
pub const HUB_HALF_HEIGHT_MM: f64 = 3.0;
/// Bore radius, mm (M5 clearance, 5.0 mm across).
pub const BORE_RADIUS_MM: f64 = 2.5;
/// Volume of the bare hub ring, mm^3.
pub const HUB_VOLUME_MM3: f64 =
    PI * (HUB_RADIUS_MM * HUB_RADIUS_MM - BORE_RADIUS_MM * BORE_RADIUS_MM) * 2.0 * HUB_HALF_HEIGHT_MM;
/// Trailing edge thickness, mm.
pub const TE_MM: f64 = 0.3;
/// r/R where the fillet blend starts (root loop inboard of it).
pub const FILLET_START: f64 = 0.15;
/// r/R where the fillet blend ends (true sections outboard of it).
pub const FILLET_END: f64 = 0.22;
/// Growth of the root loop over the section at `FILLET_START`, about its centroid.
const FILLET_GROW: f64 = 1.2;
/// Clearance between the root loop and the hub faces, mm.
const HUB_Z_MARGIN_MM: f64 = 0.6;
/// Share of the narrowest sector half width kept free on each side of the root loop.
const SECTOR_MARGIN: f64 = 0.15;
/// Rings across the fillet blend.
const FILLET_RINGS: usize = 6;
/// Tip cap: rings (the last is the apex) and length in tip chords.
const TIP_RINGS: usize = 4;
const TIP_CAP_CHORDS: f64 = 0.35;
/// Vertices around the bore.
const BORE_SEGMENTS: usize = 48;
/// Vertices up each sector boundary of the hub cylinder (segments).
const SIDE_SEGMENTS: usize = 6;
/// Largest spacing of the hub circle vertices, mm.
const HUB_EDGE_MM: f64 = 0.8;

fn smoothstep(s: f64) -> f64 {
    let s = s.clamp(0.0, 1.0);
    s * s * (3.0 - 2.0 * s)
}

/// Section values at one radius, SI as in `Station`; `af` and `w` are `Station::airfoil`.
#[derive(Clone, Copy, Debug)]
struct Params {
    af: (usize, usize),
    chord: f64,
    twist: f64,
    tc: f64,
    w: f64,
    x_qc: f64,
    z: f64,
}

impl Params {
    fn of(s: &Station) -> Params {
        Params { af: (s.airfoil.0, s.airfoil.1), chord: s.chord, twist: s.twist, tc: s.tc, w: s.airfoil.2, x_qc: s.x_qc, z: s.z }
    }
}

/// Station values at radius r (m), linear between station centres, held past the ends.
fn params_at(st: &[Station], r: f64) -> Params {
    let n = st.len();
    if r <= st[0].r {
        return Params::of(&st[0]);
    }
    if r >= st[n - 1].r {
        return Params::of(&st[n - 1]);
    }
    let k = st.partition_point(|s| s.r <= r).clamp(1, n - 1);
    let (a, b) = (Params::of(&st[k - 1]), Params::of(&st[k]));
    let u = (r - st[k - 1].r) / (st[k].r - st[k - 1].r);
    let l = |x: f64, y: f64| x + u * (y - x);
    // Airfoil indices are those of the inboard station (a blade keeps one pair along the span).
    Params { af: a.af, chord: l(a.chord, b.chord), twist: l(a.twist, b.twist), tc: l(a.tc, b.tc), w: l(a.w, b.w), x_qc: l(a.x_qc, b.x_qc), z: l(a.z, b.z) }
}

/// The airfoils the stations name (`Station::airfoil`), on a cosine x/c grid, by index in
/// `PolarSet::names()` order.
struct Sections {
    g: Vec<f64>,
    shapes: Vec<Option<AirfoilShape>>,
}

impl Sections {
    fn load(st: &[Station], airfoils: &Path, chordwise: usize) -> Result<Sections, String> {
        if chordwise < 5 {
            return Err(format!("loft: chordwise must be at least 5, got {chordwise}"));
        }
        let names = airfoil_names(airfoils)?;
        let file = |k: usize| -> Result<std::path::PathBuf, String> {
            names
                .get(k)
                .map(|n| airfoils.join(format!("{n}.dat")))
                .ok_or_else(|| format!("loft: airfoil index {k} not among the {} names", names.len()))
        };
        let g: Vec<f64> = (0..chordwise).map(|i| 0.5 * (1.0 - (PI * i as f64 / (chordwise - 1) as f64).cos())).collect();
        let mut shapes: Vec<Option<AirfoilShape>> = vec![None; names.len()];
        for s in st {
            for k in [s.airfoil.0, s.airfoil.1] {
                let path = file(k)?;
                if shapes[k].is_none() {
                    shapes[k] = Some(read_shape_on(&path, &g)?);
                }
            }
        }
        Ok(Sections { g, shapes })
    }

    /// Section polygon in the rotor frame (t, z), mm, counter-clockwise: the lower surface from
    /// the trailing edge to the leading edge, then the upper surface back to the trailing edge
    /// (2 chordwise - 1 vertices, the leading edge once, the trailing edge open by `TE_MM`).
    fn polygon(&self, p: &Params) -> Result<Vec<(f64, f64)>, String> {
        let n = self.g.len();
        let w = p.w.clamp(0.0, 1.0);
        let shape = |k: usize| self.shapes.get(k).and_then(|s| s.as_ref()).ok_or_else(|| format!("loft: airfoil index {k} not loaded"));
        let (ra, rb) = (shape(p.af.0)?, shape(p.af.1)?);
        let mut yu: Vec<f64> = (0..n).map(|i| (1.0 - w) * ra.yu[i] + w * rb.yu[i]).collect();
        let mut yl: Vec<f64> = (0..n).map(|i| (1.0 - w) * ra.yl[i] + w * rb.yl[i]).collect();
        let tmax = (0..n).map(|i| yu[i] - yl[i]).fold(0.0, f64::max);
        if !(tmax > 0.0 && p.tc > 0.0 && p.chord > 0.0) {
            return Err("loft: section has no thickness or chord".into());
        }
        let c_mm = p.chord * 1e3;
        let scale = p.tc / tmax;
        let gap = (yu[n - 1] - yl[n - 1]) * scale;
        let open = (TE_MM / c_mm - gap).max(0.0);
        for i in 0..n {
            let ramp = 0.5 * open * smoothstep((self.g[i] - 0.6) / 0.4);
            yu[i] = yu[i] * scale + ramp;
            yl[i] = yl[i] * scale - ramp;
        }
        if (1..n).any(|i| yu[i] - yl[i] <= 0.0) {
            return Err("loft: airfoil surfaces cross".into());
        }
        let (dt, dz) = (-p.x_qc * 1e3, p.z * 1e3);
        let place = |i: usize, y: f64| {
            let (t, z) = section_point(c_mm, p.twist, self.g[i] - 0.25, y);
            (t + dt, z + dz)
        };
        let mut poly = Vec::with_capacity(2 * n - 1);
        for i in (0..n).rev() {
            poly.push(place(i, yl[i]));
        }
        for i in 1..n {
            poly.push(place(i, yu[i]));
        }
        Ok(poly)
    }
}

fn centroid(p: &[(f64, f64)]) -> (f64, f64) {
    let (mut a2, mut sx, mut sy) = (0.0, 0.0, 0.0);
    for i in 0..p.len() {
        let (x0, y0) = p[i];
        let (x1, y1) = p[(i + 1) % p.len()];
        let cr = x0 * y1 - x1 * y0;
        a2 += cr;
        sx += (x0 + x1) * cr;
        sy += (y0 + y1) * cr;
    }
    (sx / (3.0 * a2), sy / (3.0 * a2))
}

/// Vertices and triangles under construction, mm.
#[derive(Default)]
struct Builder {
    v: Vec<[f64; 3]>,
    t: Vec<[u32; 3]>,
}

impl Builder {
    fn add(&mut self, p: [f64; 3]) -> u32 {
        self.v.push(p);
        (self.v.len() - 1) as u32
    }

    /// A ring of section points (t, z) at radius r of the blade at azimuth psi, plane section.
    fn ring(&mut self, poly: &[(f64, f64)], r: f64, psi: f64) -> Vec<u32> {
        let (s, c) = psi.sin_cos();
        poly.iter().map(|&(t, z)| self.add([r * c - t * s, r * s + t * c, z])).collect()
    }

    /// Side of a loft between two rings of the same length, both counter-clockwise in (t, z)
    /// with `b` farther out along the span: outward normals.
    fn strip(&mut self, a: &[u32], b: &[u32]) {
        let n = a.len();
        for i in 0..n {
            let j = (i + 1) % n;
            self.t.push([a[i], a[j], b[j]]);
            self.t.push([a[i], b[j], b[i]]);
        }
    }

    fn fan(&mut self, a: &[u32], apex: u32) {
        let n = a.len();
        for i in 0..n {
            self.t.push([a[i], a[(i + 1) % n], apex]);
        }
    }

    fn finish(self) -> Mesh {
        Mesh {
            positions: self.v.iter().flat_map(|p| p.map(|x| x as f32)).collect(),
            indices: self.t.iter().flatten().copied().collect(),
            stress: Vec::new(),
        }
    }
}

/// Triangulates the region between a closed inner curve and a closed outer curve, both
/// counter-clockwise and star-shaped about `c` (2D coordinates given), by merging their
/// vertices in angle order about `c`. Triangles come out counter-clockwise in those 2D
/// coordinates; the inner curve is used clockwise, the outer counter-clockwise. Err when a
/// curve is not star-shaped about `c` or a triangle would fold.
fn zipper(what: &str, inner: &[(u32, (f64, f64))], outer: &[(u32, (f64, f64))], c: (f64, f64), out: &mut Vec<[u32; 3]>) -> Result<(), String> {
    let ang = |p: (f64, f64)| (p.1 - c.1).atan2(p.0 - c.0);
    let phi0 = ang(outer[0].1);
    let rel = |p: (f64, f64)| (ang(p) - phi0).rem_euclid(2.0 * PI);
    let start = (0..inner.len()).min_by(|&i, &j| rel(inner[i].1).total_cmp(&rel(inner[j].1))).unwrap();
    let a: Vec<(u32, (f64, f64), f64)> =
        (0..inner.len()).map(|k| inner[(start + k) % inner.len()]).map(|(i, p)| (i, p, rel(p))).collect();
    let mut b: Vec<(u32, (f64, f64), f64)> = outer.iter().map(|&(i, p)| (i, p, rel(p))).collect();
    b[0].2 = 0.0;
    let increasing = |v: &[(u32, (f64, f64), f64)]| v.windows(2).all(|w| w[1].2 > w[0].2);
    if !increasing(&a) || !increasing(&b) {
        return Err(format!("loft: {what} is not star-shaped about its centre"));
    }
    let (n, m) = (a.len(), b.len());
    let angle_a = |i: usize| if i == n { a[0].2 + 2.0 * PI } else { a[i].2 };
    let angle_b = |j: usize| if j == m { 2.0 * PI } else { b[j].2 };
    let cross = |p: (f64, f64), q: (f64, f64), r: (f64, f64)| (q.0 - p.0) * (r.1 - p.1) - (q.1 - p.1) * (r.0 - p.0);
    let (mut i, mut j) = (0, 0);
    while i < n || j < m {
        let (ai, bj) = (a[i % n], b[j % m]);
        let step_a = (i < n).then(|| [ai, bj, a[(i + 1) % n]]);
        let step_b = (j < m).then(|| [ai, bj, b[(j + 1) % m]]);
        let ok = |t: &Option<[(u32, (f64, f64), f64); 3]>| t.map_or(false, |t| cross(t[0].1, t[1].1, t[2].1) > 0.0);
        // Angle order first; the other step when the preferred one would fold.
        let prefer_a = j == m || (i < n && angle_a(i + 1) <= angle_b(j + 1));
        let take_a = if prefer_a { ok(&step_a) || !ok(&step_b) } else { !ok(&step_b) && ok(&step_a) };
        let tri = if take_a { step_a } else { step_b };
        match tri {
            Some(t) if cross(t[0].1, t[1].1, t[2].1) > 0.0 => out.push([t[0].0, t[1].0, t[2].0]),
            _ => return Err(format!("loft: {what} zipper would fold a triangle")),
        }
        if take_a {
            i += 1;
        } else {
            j += 1;
        }
    }
    Ok(())
}

/// True when the closed polygon turns strictly counter-clockwise about `c` (every vertex seen
/// at an increasing angle, one full turn).
fn star_shaped(p: &[(f64, f64)], c: (f64, f64)) -> bool {
    let n = p.len();
    let turn: f64 = (0..n)
        .map(|i| {
            let (a, b) = (p[i], p[(i + 1) % n]);
            let (ua, ub) = ((a.0 - c.0, a.1 - c.1), (b.0 - c.0, b.1 - c.1));
            (ua.0 * ub.1 - ua.1 * ub.0).atan2(ua.0 * ub.0 + ua.1 * ub.1)
        })
        .try_fold(0.0, |acc, d| if d > 0.0 { Some(acc + d) } else { None })
        .unwrap_or(0.0);
    (turn - 2.0 * PI).abs() < 1e-6
}

/// Centre for the root loop's rays and zipper: its centroid when the loop is star-shaped about
/// it, else the nearest point of a 61 x 61 grid over the loop's bounding box about which it is
/// (a thick cambered root squashed into the hub height can graze its centroid along the lower
/// trailing edge). Err when no grid point sees the whole loop.
fn root_centre(p: &[(f64, f64)]) -> Result<(f64, f64), String> {
    let c0 = centroid(p);
    if star_shaped(p, c0) {
        return Ok(c0);
    }
    let (mut lo, mut hi) = ((f64::MAX, f64::MAX), (f64::MIN, f64::MIN));
    for q in p {
        lo = (lo.0.min(q.0), lo.1.min(q.1));
        hi = (hi.0.max(q.0), hi.1.max(q.1));
    }
    const N: usize = 60;
    let mut best: Option<(f64, (f64, f64))> = None;
    for i in 1..N {
        for j in 1..N {
            let c = (lo.0 + (hi.0 - lo.0) * i as f64 / N as f64, lo.1 + (hi.1 - lo.1) * j as f64 / N as f64);
            let dist = (c.0 - c0.0).hypot(c.1 - c0.1);
            if best.is_some_and(|b| b.0 <= dist) {
                continue;
            }
            if star_shaped(p, c) {
                best = Some((dist, c));
            }
        }
    }
    best.map(|b| b.1).ok_or_else(|| "loft: root loop is not star-shaped about any point".to_string())
}

/// Where the ray from `c` through `p` leaves the box `[u.0, u.1] x [z.0, z.1]` (c inside).
fn ray_to_box(c: (f64, f64), p: (f64, f64), u: (f64, f64), z: (f64, f64)) -> (f64, f64) {
    let d = (p.0 - c.0, p.1 - c.1);
    let exit = |d: f64, lo: f64, hi: f64, x: f64| if d > 0.0 { (hi - x) / d } else if d < 0.0 { (lo - x) / d } else { f64::INFINITY };
    let k = exit(d.0, u.0, u.1, c.0).min(exit(d.1, z.0, z.1, c.1));
    (c.0 + k * d.0, c.1 + k * d.1)
}

/// Fewest stations the loft interpolates its sections from. The rings of `mesh` sit at their own
/// radii (fillet rings, `spanwise` sine spaced rings, tip cap), so the station table only has
/// to be dense enough for linear interpolation; a small `spanwise` still interpolates from at
/// least this many stations.
const INTERP_STATIONS_MIN: usize = 40;

/// Stations for interpolation (at least `INTERP_STATIONS_MIN`), inputs checked.
fn stations_for(rotor: &Rotor, spanwise: usize) -> Result<Vec<Station>, String> {
    if spanwise < 2 {
        return Err(format!("loft: spanwise must be at least 2, got {spanwise}"));
    }
    if rotor.azimuths.is_empty() {
        return Err("loft: rotor has no blades".into());
    }
    let b = &rotor.blade;
    if !(b.radius > b.hub_radius && b.hub_radius >= 0.0) {
        return Err("loft: blade radius must exceed the hub radius".into());
    }
    Ok(rotor.stations(spanwise.max(INTERP_STATIONS_MIN)))
}

/// Section polygons (t, z) in mm at the station radii (mm) of `rotor.stations(spanwise)`, with
/// no fillet and no tip cap: what `blade_mesh` lofts.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn station_sections(rotor: &Rotor, airfoils: &Path, spanwise: usize, chordwise: usize) -> Result<Vec<(f64, Vec<(f64, f64)>)>, String> {
    stations_for(rotor, spanwise)?;
    let st = rotor.stations(spanwise);
    let secs = Sections::load(&st, airfoils, chordwise)?;
    st.iter().map(|s| Ok((s.r * 1e3, secs.polygon(&Params::of(s))?))).collect()
}

/// One blade alone at azimuth 0, lofted through the station sections and closed by flat root
/// and tip caps: no hub, fillet or rounded tip. Its volume checks the loft against the section
/// areas.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn blade_mesh(rotor: &Rotor, airfoils: &Path, spanwise: usize, chordwise: usize) -> Result<Mesh, String> {
    let secs = station_sections(rotor, airfoils, spanwise, chordwise)?;
    let mut bld = Builder::default();
    let rings: Vec<Vec<u32>> = secs.iter().map(|(r, p)| bld.ring(p, *r, 0.0)).collect();
    for w in rings.windows(2) {
        bld.strip(&w[0], &w[1]);
    }
    let n = chordwise;
    // Flat caps as strips between the lower (index n - 1 - i) and upper (n - 1 + i) points at
    // the same x/c, oriented by their (t, z) area: root faces -r, tip faces +r.
    for (ring, poly, outward) in [(&rings[0], &secs[0].1, false), (&rings[rings.len() - 1], &secs[secs.len() - 1].1, true)] {
        let (lo, up) = (|i: usize| n - 1 - i, |i: usize| n - 1 + i);
        let mut tris: Vec<[usize; 3]> = vec![[lo(0), lo(1), up(1)]];
        for i in 1..n - 1 {
            tris.push([lo(i), lo(i + 1), up(i + 1)]);
            tris.push([lo(i), up(i + 1), up(i)]);
        }
        for t in tris {
            let (p, q, r) = (poly[t[0]], poly[t[1]], poly[t[2]]);
            let ccw = (q.0 - p.0) * (r.1 - p.1) - (q.1 - p.1) * (r.0 - p.0) > 0.0;
            let t = if ccw == outward { t } else { [t[0], t[2], t[1]] };
            bld.t.push(t.map(|k| ring[k]));
        }
    }
    Ok(bld.finish())
}

/// Signed volume enclosed by a closed mesh, mm^3 (positive for outward normals).
pub fn volume_mm3(mesh: &Mesh) -> f64 {
    let p = |i: u32| {
        let k = 3 * i as usize;
        [mesh.positions[k] as f64, mesh.positions[k + 1] as f64, mesh.positions[k + 2] as f64]
    };
    mesh.indices
        .chunks_exact(3)
        .map(|t| {
            let (a, b, c) = (p(t[0]), p(t[1]), p(t[2]));
            a[0] * (b[1] * c[2] - b[2] * c[1]) - a[1] * (b[0] * c[2] - b[2] * c[0]) + a[2] * (b[0] * c[1] - b[1] * c[0])
        })
        .sum::<f64>()
        / 6.0
}

/// The rings of one blade, shared by every blade, before any triangle exists.
struct Plan {
    /// Blade azimuths, increasing, in [0, 2 pi).
    az: Vec<f64>,
    /// Gap from blade k to the next, rad.
    gaps: Vec<f64>,
    /// Root loop (t, z), mm, wrapped on the hub cylinder, and the centre it is star-shaped about
    /// (its centroid unless that one fails, see `root_centre`).
    root: Vec<(f64, f64)>,
    rc: (f64, f64),
    /// Plane rings (radius mm, polygon (t, z) mm) from the fillet start out to the last tip ring.
    rings: Vec<(f64, Vec<(f64, f64)>)>,
    /// Centroid of the last true section (the apex sits on it, at distance R from the axis).
    lc: (f64, f64),
    r_tip: f64,
}

impl Plan {
    /// Apex in the blade frame (radial, t, z), mm.
    fn apex(&self) -> (f64, f64, f64) {
        ((self.r_tip * self.r_tip - self.lc.0 * self.lc.0).max(0.0).sqrt(), self.lc.0, self.lc.1)
    }
}

/// True when the closed polygon has no two non-adjacent edges that touch or cross and no two
/// equal vertices (O(n^2) segment tests).
fn simple_polygon(p: &[(f64, f64)]) -> bool {
    let n = p.len();
    let orient = |a: (f64, f64), b: (f64, f64), c: (f64, f64)| (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0);
    let on_seg = |a: (f64, f64), b: (f64, f64), c: (f64, f64)| {
        c.0 >= a.0.min(b.0) && c.0 <= a.0.max(b.0) && c.1 >= a.1.min(b.1) && c.1 <= a.1.max(b.1)
    };
    let meet = |a: (f64, f64), b: (f64, f64), c: (f64, f64), d: (f64, f64)| {
        let (o1, o2, o3, o4) = (orient(a, b, c), orient(a, b, d), orient(c, d, a), orient(c, d, b));
        if o1 * o2 < 0.0 && o3 * o4 < 0.0 {
            return true;
        }
        (o1 == 0.0 && on_seg(a, b, c)) || (o2 == 0.0 && on_seg(a, b, d)) || (o3 == 0.0 && on_seg(c, d, a)) || (o4 == 0.0 && on_seg(c, d, b))
    };
    for i in 0..n {
        for j in i + 1..n {
            if p[i] == p[j] {
                return false;
            }
            if j == i + 1 || (i == 0 && j == n - 1) {
                continue;
            }
            if meet(p[i], p[(i + 1) % n], p[j], p[(j + 1) % n]) {
                return false;
            }
        }
    }
    true
}

/// Angle spanned by a ring of points (t, z) at radius r seen from the axis, rad: a plane ring
/// (`wrapped` false) at angle atan2(t, r), a ring on the hub cylinder at t / r.
fn angular_extent(p: &[(f64, f64)], r: f64, wrapped: bool) -> f64 {
    let a = |t: f64| if wrapped { t / r } else { t.atan2(r) };
    let lo = p.iter().map(|q| a(q.0)).fold(f64::MAX, f64::min);
    let hi = p.iter().map(|q| a(q.0)).fold(f64::MIN, f64::max);
    hi - lo
}

/// Smallest free arc between neighbouring blades at any ring, mm, that `plan` accepts.
pub const BLADE_CLEARANCE_MM: f64 = 0.2;

/// Builds the rings and checks them: every ring a simple polygon, and at every ring radius the
/// blade's angular extent leaves at least `BLADE_CLEARANCE_MM` of arc to the next blade across
/// the narrowest gap (identical blades, so this is the whole blade to blade check at that
/// radius; between rings the loft is linear). Err names the first failing ring.
fn plan(rotor: &Rotor, airfoils: &Path, spanwise: usize, chordwise: usize) -> Result<Plan, String> {
    let st = stations_for(rotor, spanwise)?;
    let secs = Sections::load(&st, airfoils, chordwise)?;
    let r_tip = rotor.blade.radius * 1e3;
    let r_o = HUB_RADIUS_MM;
    let r_a = (FILLET_START * r_tip).max(r_o + 0.5);
    let r_b = (FILLET_END * r_tip).max(r_a + 0.5);
    let true_at = |r_mm: f64| secs.polygon(&params_at(&st, r_mm * 1e-3));
    let cap_len = TIP_CAP_CHORDS * params_at(&st, rotor.blade.radius).chord * 1e3;
    let r_e = r_tip - cap_len;
    if r_e <= r_b + 0.5 {
        return Err(format!("loft: blade too short for the fillet and tip cap (tip {r_tip:.1} mm)"));
    }

    // Blade azimuths in increasing order, and the sector boundaries halfway between them.
    let mut az: Vec<f64> = rotor.azimuths.iter().map(|a| a.rem_euclid(2.0 * PI)).collect();
    az.sort_by(f64::total_cmp);
    let nb = az.len();
    let gap = |k: usize| if nb == 1 { 2.0 * PI } else { (az[(k + 1) % nb] - az[k]).rem_euclid(2.0 * PI) };
    if (0..nb).any(|k| gap(k) < 1e-6) {
        return Err("loft: two blades share an azimuth".into());
    }
    let half_min = (0..nb).map(|k| 0.5 * gap(k)).fold(f64::MAX, f64::min) * r_o;

    // Root loop: section at r_a grown about its centroid, fitted in the hub height and the
    // narrowest sector.
    let base = true_at(r_a)?;
    let c0 = centroid(&base);
    let mut root: Vec<(f64, f64)> = base.iter().map(|&(t, z)| (c0.0 + FILLET_GROW * (t - c0.0), c0.1 + FILLET_GROW * (z - c0.1))).collect();
    let fit = |v: &mut Vec<(f64, f64)>, lim: f64, get: fn(&(f64, f64)) -> f64, set: fn(&mut (f64, f64), f64)| {
        let lo = v.iter().map(get).fold(f64::MAX, f64::min);
        let hi = v.iter().map(get).fold(f64::MIN, f64::max);
        let k = if hi - lo > 2.0 * lim { 2.0 * lim / (hi - lo) } else { 1.0 };
        let mid = 0.5 * (lo + hi);
        let (lo2, hi2) = (mid + k * (lo - mid), mid + k * (hi - mid));
        let shift = if hi2 > lim { lim - hi2 } else if lo2 < -lim { -lim - lo2 } else { 0.0 };
        for p in v.iter_mut() {
            let x = get(p);
            set(p, mid + k * (x - mid) + shift);
        }
    };
    fit(&mut root, HUB_HALF_HEIGHT_MM - HUB_Z_MARGIN_MM, |p| p.1, |p, x| p.1 = x);
    fit(&mut root, (1.0 - SECTOR_MARGIN) * half_min, |p| p.0, |p, x| p.0 = x);
    let rc = root_centre(&root)?;

    // Ring radii and polygons, shared by every blade.
    let mut plan: Vec<(f64, Vec<(f64, f64)>)> = vec![(r_a, root.clone())];
    let mut kinds: Vec<&'static str> = vec!["fillet"];
    for j in 1..=FILLET_RINGS {
        let r = r_a + (r_b - r_a) * j as f64 / FILLET_RINGS as f64;
        let s = smoothstep((r - r_a) / (r_b - r_a));
        let tp = true_at(r)?;
        plan.push((r, root.iter().zip(&tp).map(|(a, b)| (a.0 + s * (b.0 - a.0), a.1 + s * (b.1 - a.1))).collect()));
        kinds.push("fillet");
    }
    for j in 1..=spanwise {
        let r = r_b + (r_e - r_b) * (0.5 * PI * j as f64 / spanwise as f64).sin();
        plan.push((r, true_at(r)?));
        kinds.push("blade");
    }
    let last = plan[plan.len() - 1].1.clone();
    let lc = centroid(&last);
    for k in 1..TIP_RINGS {
        let th = 0.5 * PI * k as f64 / TIP_RINGS as f64;
        let s = th.cos();
        plan.push((r_e + cap_len * th.sin(), last.iter().map(|p| (lc.0 + s * (p.0 - lc.0), lc.1 + s * (p.1 - lc.1))).collect()));
        kinds.push("tip");
    }

    // Guards: simple rings, and room between neighbouring blades at every ring radius.
    let gap_min = (0..nb).map(gap).fold(f64::MAX, f64::min);
    let check = |what: &str, poly: &[(f64, f64)], r: f64, wrapped: bool| -> Result<(), String> {
        if !simple_polygon(poly) {
            return Err(format!("loft: {what} ring at r {r:.2} mm intersects itself"));
        }
        let free = (gap_min - angular_extent(poly, r, wrapped)) * r;
        if nb > 1 && free < BLADE_CLEARANCE_MM {
            return Err(format!(
                "loft: blades overlap or touch at the {what} ring at r {r:.2} mm ({free:.2} mm free arc, {BLADE_CLEARANCE_MM} mm needed)"
            ));
        }
        Ok(())
    };
    check("hub root loop", &root, r_o, true)?;
    for ((r, poly), kind) in plan.iter().zip(&kinds) {
        check(kind, poly, *r, false)?;
    }
    Ok(Plan { gaps: (0..nb).map(gap).collect(), az, root, rc, rings: plan, lc, r_tip })
}

/// Fit of a rotor in the frame (ruling R15, spec 4.7 "a 6.8 mm height band over the bell"),
/// mm. The band starts at the hub base (the bell top, z = -3 mm) and is `FRAME_BAND_M` high, so
/// every point needs -3 <= z <= -3 + 6.8 = 3.8 mm, and every point stays within
/// `FRAME_MAX_DIAMETER_M` / 2 of the axis.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameFit {
    pub z_min: f64,
    pub z_max: f64,
    /// Largest distance from the rotor axis, mm.
    pub r_max: f64,
    pub ok: bool,
}

/// Rounding allowed on the limits, mm (mesh positions are f32).
const FIT_TOL_MM: f64 = 1e-4;

impl FrameFit {
    fn judge(z_min: f64, z_max: f64, r_max: f64) -> FrameFit {
        let base = -HUB_HALF_HEIGHT_MM;
        let top = base + FRAME_BAND_M * 1e3;
        let r_lim = 0.5 * FRAME_MAX_DIAMETER_M * 1e3;
        let ok = z_min >= base - FIT_TOL_MM && z_max <= top + FIT_TOL_MM && r_max <= r_lim + FIT_TOL_MM;
        FrameFit { z_min, z_max, r_max, ok }
    }
}

/// `FrameFit` of a mesh from `mesh` (every vertex).
pub fn frame_fit(mesh: &Mesh) -> FrameFit {
    let (mut z_min, mut z_max, mut r_max) = (f64::MAX, f64::MIN, 0.0f64);
    for p in mesh.positions.chunks_exact(3) {
        let (x, y, z) = (p[0] as f64, p[1] as f64, p[2] as f64);
        z_min = z_min.min(z);
        z_max = z_max.max(z);
        r_max = r_max.max(x.hypot(y));
    }
    FrameFit::judge(z_min, z_max, r_max)
}

/// `FrameFit` of the rotor `mesh` would build, from its rings alone (no triangles, no export):
/// the hub, every blade ring and the apex. Distance from the axis does not depend on the blade
/// azimuth, so one blade is enough. Same Err as `mesh` for a rotor that cannot be lofted.
pub fn frame_fit_rotor(rotor: &Rotor, airfoils: &Path, spanwise: usize, chordwise: usize) -> Result<FrameFit, String> {
    let pl = plan(rotor, airfoils, spanwise, chordwise)?;
    let h = HUB_HALF_HEIGHT_MM;
    let (mut z_min, mut z_max, mut r_max) = (-h, h, HUB_RADIUS_MM);
    for p in &pl.root {
        z_min = z_min.min(p.1);
        z_max = z_max.max(p.1);
    }
    for (r, poly) in &pl.rings {
        for p in poly {
            z_min = z_min.min(p.1);
            z_max = z_max.max(p.1);
            r_max = r_max.max(r.hypot(p.0));
        }
    }
    let (ra, ta, za) = pl.apex();
    Ok(FrameFit::judge(z_min.min(za), z_max.max(za), r_max.max(ra.hypot(ta))))
}

/// The printable rotor: hub with M5 bore and every blade fused to it, mm, closed and outward.
/// `spanwise` rings between the fillet and the tip cap, `chordwise` points per airfoil side.
/// Err when a ring intersects itself or neighbouring blades overlap (see `plan`).
pub fn mesh(rotor: &Rotor, airfoils: &Path, spanwise: usize, chordwise: usize) -> Result<Mesh, String> {
    let pl = plan(rotor, airfoils, spanwise, chordwise)?;
    let (az, root, rc) = (&pl.az, &pl.root, pl.rc);
    let nb = az.len();
    let gap = |k: usize| pl.gaps[k];
    let r_o = HUB_RADIUS_MM;

    let mut bld = Builder::default();
    // Hub circles: per sector k, from its left boundary (between k - 1 and k) toward its right.
    let left = |k: usize| az[k] - 0.5 * gap((k + nb - 1) % nb);
    let right = |k: usize| az[k] + 0.5 * gap(k);
    let seg: Vec<usize> = (0..nb).map(|k| (((right(k) - left(k)) * r_o / HUB_EDGE_MM).ceil() as usize).max(8)).collect();
    let on_cyl = |th: f64, z: f64| [r_o * th.cos(), r_o * th.sin(), z];
    let h = HUB_HALF_HEIGHT_MM;
    // Per sector: (angle, top id, bottom id) for j = 0..seg[k] (j = 0 at the left boundary).
    let mut circ: Vec<Vec<(f64, u32, u32)>> = Vec::with_capacity(nb);
    for k in 0..nb {
        let mut row = Vec::with_capacity(seg[k]);
        for j in 0..seg[k] {
            let th = left(k) + (right(k) - left(k)) * j as f64 / seg[k] as f64;
            row.push((th, bld.add(on_cyl(th, h)), bld.add(on_cyl(th, -h))));
        }
        circ.push(row);
    }
    // Interior points up each boundary; boundary k lies between sector k and k + 1.
    let sides: Vec<Vec<u32>> = (0..nb)
        .map(|k| {
            let th = right(k);
            (1..SIDE_SEGMENTS).map(|i| bld.add(on_cyl(th, -h + 2.0 * h * i as f64 / SIDE_SEGMENTS as f64))).collect()
        })
        .collect();

    for k in 0..nb {
        let psi = az[k];
        let next = (k + 1) % nb;
        // Sector rectangle, counter-clockwise in (u, z), u = r_o (theta - psi).
        let u = |th: f64| r_o * (th - psi);
        let (ul, ur) = (u(left(k)), u(right(k)));
        let mut rect: Vec<(u32, (f64, f64))> = Vec::new();
        for &(th, _, bot) in &circ[k] {
            rect.push((bot, (u(th), -h)));
        }
        rect.push((circ[next][0].2, (ur, -h)));
        for (i, &id) in sides[k].iter().enumerate() {
            rect.push((id, (ur, -h + 2.0 * h * (i + 1) as f64 / SIDE_SEGMENTS as f64)));
        }
        rect.push((circ[next][0].1, (ur, h)));
        for &(th, top, _) in circ[k].iter().rev() {
            rect.push((top, (u(th), h)));
        }
        let prev = (k + nb - 1) % nb;
        for (i, &id) in sides[prev].iter().enumerate().rev() {
            rect.push((id, (ul, -h + 2.0 * h * (i + 1) as f64 / SIDE_SEGMENTS as f64)));
        }
        // Root loop wrapped on the cylinder (arc length t).
        let loop_ids: Vec<(u32, (f64, f64))> =
            root.iter().map(|&(t, z)| (bld.add(on_cyl(psi + t / r_o, z)), (t, z))).collect();
        // Two rings part way out along the rays from the loop centre to the rectangle: quads
        // between rings on the same rays cannot fold, and the zipper from a ring strictly
        // inside the convex rectangle cannot fold either.
        // `plan` picked rc so that the root loop is star-shaped about it.
        debug_assert!(star_shaped(root, rc));
        let hits: Vec<(f64, f64)> = root.iter().map(|&p| ray_to_box(rc, p, (ul, ur), (-h, h))).collect();
        let mut inner = loop_ids.clone();
        for s in [1.0 / 3.0, 2.0 / 3.0] {
            let ring: Vec<(u32, (f64, f64))> = root
                .iter()
                .zip(&hits)
                .map(|(a, b)| {
                    let q = (a.0 + s * (b.0 - a.0), a.1 + s * (b.1 - a.1));
                    (bld.add(on_cyl(psi + q.0 / r_o, q.1)), q)
                })
                .collect();
            let n = ring.len();
            for i in 0..n {
                let j = (i + 1) % n;
                bld.t.push([inner[i].0, ring[i].0, inner[j].0]);
                bld.t.push([inner[j].0, ring[i].0, ring[j].0]);
            }
            inner = ring;
        }
        let mut hub_tris = Vec::new();
        zipper("hub sector", &inner, &rect, rc, &mut hub_tris)?;
        bld.t.extend(hub_tris);
        // Blade: wrapped loop, then the plan rings, then the apex.
        let mut prev_ring: Vec<u32> = loop_ids.iter().map(|p| p.0).collect();
        for (r, poly) in &pl.rings {
            let ring = bld.ring(poly, *r, psi);
            bld.strip(&prev_ring, &ring);
            prev_ring = ring;
        }
        let (s, c) = psi.sin_cos();
        // Apex on the tip circle: its distance from the axis is exactly R.
        let (r_apex, t_apex, z_apex) = pl.apex();
        let apex = bld.add([r_apex * c - t_apex * s, r_apex * s + t_apex * c, z_apex]);
        bld.fan(&prev_ring, apex);
    }

    // Top and bottom annuli between the bore and the hub circle, and the bore wall.
    let bore: Vec<(u32, u32, f64)> = (0..BORE_SEGMENTS)
        .map(|i| {
            let th = 2.0 * PI * i as f64 / BORE_SEGMENTS as f64;
            let p = [BORE_RADIUS_MM * th.cos(), BORE_RADIUS_MM * th.sin()];
            (bld.add([p[0], p[1], h]), bld.add([p[0], p[1], -h]), th)
        })
        .collect();
    let xy = |th: f64, r: f64| (r * th.cos(), r * th.sin());
    let outer: Vec<&(f64, u32, u32)> = circ.iter().flatten().collect();
    for top in [true, false] {
        let inner: Vec<(u32, (f64, f64))> = bore.iter().map(|b| (if top { b.0 } else { b.1 }, xy(b.2, BORE_RADIUS_MM))).collect();
        let out: Vec<(u32, (f64, f64))> = outer.iter().map(|o| (if top { o.1 } else { o.2 }, xy(o.0, r_o))).collect();
        let mut tris = Vec::new();
        zipper("hub face", &inner, &out, (0.0, 0.0), &mut tris)?;
        if !top {
            for t in &mut tris {
                t.swap(1, 2);
            }
        }
        bld.t.extend(tris);
    }
    for i in 0..BORE_SEGMENTS {
        let (a, b) = (bore[i], bore[(i + 1) % BORE_SEGMENTS]);
        bld.t.push([a.1, a.0, b.0]);
        bld.t.push([a.1, b.0, b.1]);
    }
    Ok(bld.finish())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prop::bemt::BemtOptions;
    use crate::prop::blade::{even_azimuths, gemfan_51466_identified, modulated_azimuths, Bezier4, Blade};
    use crate::prop::motor::Motor;
    use crate::prop::polar::PolarSet;
    use crate::prop::{Air, FRAME_BAND_M, FRAME_MAX_DIAMETER_M};
    use std::collections::HashMap;
    use std::path::PathBuf;
    use std::sync::OnceLock;

    const SPAN: usize = 40;
    const CHORD: usize = 40;

    fn docs() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../docs/generative/prop5")
    }

    fn airfoils() -> PathBuf {
        docs().join("airfoils")
    }

    fn polars() -> &'static PolarSet {
        static P: OnceLock<PolarSet> = OnceLock::new();
        P.get_or_init(|| PolarSet::load(&docs().join("polars.json")).expect("polars.json loads"))
    }

    /// The identified Gemfan 51466 (one BEMT identification for all tests).
    fn identified() -> &'static Rotor {
        static R: OnceLock<Rotor> = OnceLock::new();
        R.get_or_init(|| {
            let (air, o, motor) = (Air::sea_level(), BemtOptions::default(), Motor::xing2_2306_1755());
            gemfan_51466_identified(polars(), &motor, &air, &o).expect("51466 identifies").0
        })
    }

    fn clark() -> usize {
        polars().names().iter().position(|n| n == "clarky").expect("clarky in polars.json")
    }

    /// A low pitch 5 inch blade that should sit inside the 6.8 mm band: Clark Y, 25 deg at the
    /// root down to 12 deg at the tip, default hub thickening and root chord floor.
    fn low_pitch(azimuths: Vec<f64>) -> Rotor {
        Rotor {
            blade: Blade {
                radius: 0.0659,
                hub_radius: 0.0065,
                chord: Bezier4([0.11, 0.12, 0.10, 0.07]),
                twist: Bezier4([25.0, 20.0, 15.0, 12.0]),
                airfoil_root: clark(),
                airfoil_tip: clark(),
                tc_root: 0.12,
                tc_tip: 0.10,
                tc_hub: Blade::DEFAULT_TC_HUB,
                root_chord_min: Blade::DEFAULT_ROOT_CHORD_MIN,
                hub_ramp_end: crate::prop::blade::HUB_BLEND_END,
                tip_start: 0.8,
                sweep_deg: 15.0,
                rake: 0.0005,
                table: None,
            },
            azimuths,
        }
    }

    fn verts(m: &Mesh) -> Vec<[f64; 3]> {
        m.positions.chunks_exact(3).map(|p| [p[0] as f64, p[1] as f64, p[2] as f64]).collect()
    }

    /// Every undirected edge is used by exactly two triangles, once in each direction (closed,
    /// consistently oriented 2-manifold). Answers the number of bad edges.
    fn bad_edges(m: &Mesh) -> usize {
        let mut directed: HashMap<(u32, u32), usize> = HashMap::new();
        for t in m.indices.chunks_exact(3) {
            for k in 0..3 {
                *directed.entry((t[k], t[(k + 1) % 3])).or_default() += 1;
            }
        }
        directed.iter().filter(|(k, n)| **n != 1 || directed.get(&(k.1, k.0)) != Some(&1)).count()
    }

    fn tri_areas(m: &Mesh) -> Vec<f64> {
        let v = verts(m);
        m.indices
            .chunks_exact(3)
            .map(|t| {
                let (a, b, c) = (v[t[0] as usize], v[t[1] as usize], v[t[2] as usize]);
                let (u, w) = ([b[0] - a[0], b[1] - a[1], b[2] - a[2]], [c[0] - a[0], c[1] - a[1], c[2] - a[2]]);
                let n = [u[1] * w[2] - u[2] * w[1], u[2] * w[0] - u[0] * w[2], u[0] * w[1] - u[1] * w[0]];
                0.5 * (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt()
            })
            .collect()
    }

    fn rotors() -> Vec<(&'static str, Rotor)> {
        vec![
            ("51466 identified", identified().clone()),
            ("low pitch 3 blades", low_pitch(even_azimuths(3))),
            ("low pitch 5 blades uneven", low_pitch(modulated_azimuths(5, 0.15))),
            ("low pitch 6 blades", low_pitch(even_azimuths(6))),
            ("low pitch 6 blades uneven", low_pitch(modulated_azimuths(6, 0.15))),
        ]
    }

    #[test]
    fn mesh_is_watertight() {
        for (name, r) in rotors() {
            let m = mesh(&r, &airfoils(), SPAN, CHORD).unwrap();
            assert!(!m.indices.is_empty(), "{name}: empty mesh");
            assert_eq!(bad_edges(&m), 0, "{name}: open or flipped edges");
            let b = blade_mesh(&r, &airfoils(), SPAN, CHORD).unwrap();
            assert_eq!(bad_edges(&b), 0, "{name}: blade alone is not closed");
        }
    }

    #[test]
    fn no_degenerate_triangles() {
        for (name, r) in rotors() {
            let m = mesh(&r, &airfoils(), SPAN, CHORD).unwrap();
            let amin = tri_areas(&m).into_iter().fold(f64::MAX, f64::min);
            assert!(amin > 1e-6, "{name}: smallest triangle {amin} mm^2");
            for t in m.indices.chunks_exact(3) {
                assert!(t[0] != t[1] && t[1] != t[2] && t[0] != t[2], "{name}: repeated vertex in {t:?}");
            }
        }
    }

    #[test]
    fn outward_normals() {
        for (name, r) in rotors() {
            let m = mesh(&r, &airfoils(), SPAN, CHORD).unwrap();
            let v = volume_mm3(&m);
            assert!(v > 0.0, "{name}: signed volume {v}");
            let b = blade_mesh(&r, &airfoils(), SPAN, CHORD).unwrap();
            assert!(volume_mm3(&b) > 0.0, "{name}: blade alone inside out");
        }
    }

    #[test]
    fn total_volume_exceeds_hub() {
        let hub = std::f64::consts::PI * (6.5f64.powi(2) - 2.5f64.powi(2)) * 6.0;
        assert!((HUB_VOLUME_MM3 - hub).abs() < 1e-9, "{HUB_VOLUME_MM3} vs {hub}");
        for (name, r) in rotors() {
            let m = mesh(&r, &airfoils(), SPAN, CHORD).unwrap();
            let v = volume_mm3(&m);
            assert!(v > HUB_VOLUME_MM3, "{name}: total {v} mm^3 not above the hub {HUB_VOLUME_MM3}");
        }
    }

    #[test]
    fn hub_dimensions() {
        let m = mesh(&low_pitch(even_azimuths(3)), &airfoils(), SPAN, CHORD).unwrap();
        let v = verts(&m);
        let rmin = v.iter().map(|p| p[0].hypot(p[1])).fold(f64::MAX, f64::min);
        assert!((rmin - 2.5).abs() < 1e-3, "bore radius {rmin}");
        let near = |r: f64| v.iter().filter(|p| (p[0].hypot(p[1]) - r).abs() < 1e-3).count();
        assert!(near(6.5) > 0, "no vertex on the hub outer cylinder");
        let (zmin, zmax) = (v.iter().map(|p| p[2]).fold(f64::MAX, f64::min), v.iter().map(|p| p[2]).fold(f64::MIN, f64::max));
        assert!(zmin <= -3.0 + 1e-4 && zmax >= 3.0 - 1e-4, "hub z {zmin}..{zmax}");
    }

    #[test]
    fn fits_frame_band() {
        // Ruling R15: z from the hub base -3 mm to -3 + 6.8 = 3.8 mm, radius <= 65.9 mm.
        assert_eq!((FRAME_BAND_M, FRAME_MAX_DIAMETER_M), (0.0068, 0.1318));
        for (name, r) in rotors().into_iter().skip(1) {
            let m = mesh(&r, &airfoils(), SPAN, CHORD).unwrap();
            let f = frame_fit(&m);
            println!("{name}: {f:?}");
            assert!(f.ok, "{name}: {f:?}");
            assert!(f.z_min >= -3.0 - 1e-4 && f.z_max <= 3.8 + 1e-4 && f.r_max <= 65.9 + 1e-4, "{name}: {f:?}");
            let g = frame_fit_rotor(&r, &airfoils(), SPAN, CHORD).unwrap();
            assert!(g.ok, "{name}: ring fit {g:?}");
            for (a, b) in [(f.z_min, g.z_min), (f.z_max, g.z_max), (f.r_max, g.r_max)] {
                assert!((a - b).abs() < 1e-3, "{name}: mesh {f:?} vs rings {g:?}");
            }
        }
        // The identified 51466 (aero-equivalent geometry, ruling R14) dips below the bell top.
        let m = mesh(identified(), &airfoils(), SPAN, CHORD).unwrap();
        let f = frame_fit(&m);
        println!("51466 identified: {f:?}");
        assert!(!f.ok, "51466 identified must not fit: {f:?}");
        assert!(f.z_min > -3.85 && f.z_min < -3.70, "51466 z_min {}", f.z_min);
        assert!(f.z_max <= 3.8 && f.r_max <= 65.9 + 1e-4, "51466 only fails at the bottom: {f:?}");
        let g = frame_fit_rotor(identified(), &airfoils(), SPAN, CHORD).unwrap();
        assert!(!g.ok && (g.z_min - f.z_min).abs() < 1e-3, "rings {g:?} vs mesh {f:?}");
    }

    #[test]
    fn sections_anchor_to_station() {
        // Each station polygon (mm): LE to TE (mid trailing edge) along the chord line is the
        // station chord in mm, and the largest upper-minus-lower distance normal to the chord is
        // t/c times that chord. Would fail with t/c applied twice or the chord left in metres.
        for (name, r) in rotors() {
            let st = r.stations(SPAN);
            let secs = station_sections(&r, &airfoils(), SPAN, CHORD).unwrap();
            assert_eq!(st.len(), secs.len());
            for (s, (rr, p)) in st.iter().zip(&secs) {
                assert!((rr - s.r * 1e3).abs() < 1e-9);
                let c_mm = s.chord * 1e3;
                let (sb, cb) = s.twist.sin_cos();
                let (dir, nrm) = ((-cb, -sb), (-sb, cb));
                let n = CHORD;
                let le = p[n - 1];
                let te = (0.5 * (p[0].0 + p[2 * n - 2].0), 0.5 * (p[0].1 + p[2 * n - 2].1));
                let chord = (te.0 - le.0) * dir.0 + (te.1 - le.1) * dir.1;
                assert!((chord - c_mm).abs() / c_mm < 0.01, "{name} r {rr:.2}: chord {chord} vs {c_mm} mm");
                let thick = (1..n)
                    .map(|i| {
                        let (u, l) = (p[n - 1 + i], p[n - 1 - i]);
                        (u.0 - l.0) * nrm.0 + (u.1 - l.1) * nrm.1
                    })
                    .fold(0.0, f64::max);
                let want = s.tc * c_mm;
                assert!((thick - want).abs() / want < 0.01, "{name} r {rr:.2}: thickness {thick} vs t/c c {want} mm");
            }
        }
    }

    /// A wide, flat root: 6 blades cannot share the hub without touching.
    fn wide_root(azimuths: Vec<f64>) -> Rotor {
        let mut r = low_pitch(azimuths);
        r.blade.chord = Bezier4([0.36, 0.36, 0.16, 0.08]);
        r.blade.twist = Bezier4([12.0, 12.0, 12.0, 10.0]);
        r
    }

    #[test]
    fn overlapping_blades_error() {
        let e = match mesh(&wide_root(even_azimuths(6)), &airfoils(), SPAN, CHORD) {
            Ok(_) => panic!("six wide roots must not mesh"),
            Err(e) => e,
        };
        println!("wide root, 6 blades: {e}");
        assert!(e.contains("overlap"), "{e}");
        assert!(frame_fit_rotor(&wide_root(even_azimuths(6)), &airfoils(), SPAN, CHORD).is_err());
        // The same blade three times has room.
        mesh(&wide_root(even_azimuths(3)), &airfoils(), SPAN, CHORD).unwrap();
        // A 51466-like root at 6 blades: report whichever answer the guard gives, it must not panic.
        let mut six = identified().clone();
        six.azimuths = even_azimuths(6);
        match mesh(&six, &airfoils(), SPAN, CHORD) {
            Ok(m) => {
                println!("51466 identified, 6 blades: meshes, {:?}", frame_fit(&m));
                assert_eq!(bad_edges(&m), 0);
            }
            Err(e) => println!("51466 identified, 6 blades: {e}"),
        }
    }

    #[test]
    fn self_intersecting_ring_is_caught() {
        assert!(simple_polygon(&[(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)]));
        assert!(!simple_polygon(&[(0.0, 0.0), (1.0, 1.0), (1.0, 0.0), (0.0, 1.0)]), "bow tie");
        assert!(!simple_polygon(&[(0.0, 0.0), (1.0, 0.0), (0.0, 0.0), (0.0, 1.0)]), "repeated vertex");
    }

    #[test]
    fn blade_mass_matches_sections() {
        for (name, r) in rotors() {
            let b = blade_mesh(&r, &airfoils(), SPAN, CHORD).unwrap();
            let secs = station_sections(&r, &airfoils(), SPAN, CHORD).unwrap();
            let area = |p: &[(f64, f64)]| {
                0.5 * (0..p.len()).map(|i| p[i].0 * p[(i + 1) % p.len()].1 - p[(i + 1) % p.len()].0 * p[i].1).sum::<f64>()
            };
            let a: Vec<f64> = secs.iter().map(|s| area(&s.1)).collect();
            assert!(a.iter().all(|&x| x > 0.0), "{name}: sections must be counter-clockwise in (t, z)");
            let integral: f64 = (1..secs.len()).map(|i| 0.5 * (a[i - 1] + a[i]) * (secs[i].0 - secs[i - 1].0)).sum();
            let v = volume_mm3(&b);
            println!("{name}: blade {v:.2} mm^3, section integral {integral:.2} mm^3");
            assert!((v - integral).abs() / integral < 0.03, "{name}: {v} vs {integral}");
        }
    }

    #[test]
    fn leading_edge_leads_and_rises() {
        // Blade 0 at azimuth 0: tangential is +y. Near 0.75 R the leading edge (largest y) sits
        // higher than the trailing edge (smallest y) for a positive pitch.
        let r = low_pitch(vec![0.0, 2.0 * std::f64::consts::PI / 3.0, 4.0 * std::f64::consts::PI / 3.0]);
        let m = mesh(&r, &airfoils(), SPAN, CHORD).unwrap();
        let v = verts(&m);
        let band: Vec<&[f64; 3]> = v.iter().filter(|p| p[0] > 0.0 && p[1].abs() < 20.0 && (p[0] - 0.75 * 65.9).abs() < 1.5).collect();
        assert!(!band.is_empty());
        let le = band.iter().max_by(|a, b| a[1].total_cmp(&b[1])).unwrap();
        let te = band.iter().min_by(|a, b| a[1].total_cmp(&b[1])).unwrap();
        assert!(le[2] > te[2], "leading edge z {} not above trailing edge z {}", le[2], te[2]);
    }

    #[test]
    fn trailing_edge_is_printable() {
        for (name, r) in rotors() {
            for (rr, p) in station_sections(&r, &airfoils(), SPAN, CHORD).unwrap() {
                let (a, b) = (p[0], p[p.len() - 1]);
                let gap = (a.0 - b.0).hypot(a.1 - b.1);
                assert!(gap >= 0.3 - 1e-9, "{name}: trailing edge {gap} mm at r {rr} mm");
            }
        }
    }

    #[test]
    fn exports_stl_and_3mf() {
        let m = mesh(&low_pitch(even_azimuths(3)), &airfoils(), SPAN, CHORD).unwrap();
        let dir = std::env::temp_dir();
        for fmt in ["stl", "3mf"] {
            let path = dir.join(format!("viaform-prop5-loft-test-{}.{fmt}", std::process::id()));
            let n = crate::solid::export::write(&m, fmt, "prop5", &path).unwrap();
            let bytes = std::fs::read(&path).unwrap();
            assert!(n > 0 && bytes.len() == n, "{fmt}: wrote {n}, file {}", bytes.len());
            if fmt == "stl" {
                let count = u32::from_le_bytes(bytes[80..84].try_into().unwrap()) as usize;
                assert_eq!(count, m.indices.len() / 3, "STL header triangle count");
                assert_eq!(bytes.len(), 84 + 50 * count);
            }
            let _ = std::fs::remove_file(&path);
        }
    }

    #[test]
    fn root_centre_leaves_the_centroid_only_when_needed() {
        // Root loop of the full-run chosen rotor (SD7037 root, 16 points per side): a grazing
        // lower trailing edge makes it not star-shaped about its centroid by 5e-4 rad.
        let root: Vec<(f64, f64)> = vec![(-3.159,-2.400), (-3.094,-2.346), (-2.897,-2.206), (-2.570,-2.004), (-2.124,-1.764), (-1.575,-1.506), (-0.944,-1.255), (-0.255,-1.032), (0.452,-0.814), (1.142,-0.595), (1.782,-0.374), (2.338,-0.144), (2.782,0.105), (3.088,0.380), (3.239,0.682), (3.213,1.050), (3.018,1.449), (2.646,1.918), (2.165,2.252), (1.607,2.400), (1.000,2.346), (0.368,2.098), (-0.264,1.678), (-0.874,1.123), (-1.446,0.493), (-1.967,-0.142), (-2.411,-0.764), (-2.762,-1.335), (-3.019,-1.779), (-3.181,-2.042), (-3.239,-2.122)];
        assert!(!star_shaped(&root, centroid(&root)));
        let c = root_centre(&root).unwrap();
        assert!(star_shaped(&root, c));
        let c0 = centroid(&root);
        assert!((c.0 - c0.0).hypot(c.1 - c0.1) < 1.0, "{c:?} far from {c0:?}");
        // A star-shaped loop keeps its centroid.
        let sq = vec![(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)];
        assert_eq!(root_centre(&sq).unwrap(), centroid(&sq));
        // A thin C shape has no kernel: Err.
        let cee = vec![(0.0, 0.0), (3.0, 0.0), (3.0, 0.2), (0.2, 0.2), (0.2, 2.8), (3.0, 2.8), (3.0, 3.0), (0.0, 3.0)];
        assert!(root_centre(&cee).is_err());
    }
}
