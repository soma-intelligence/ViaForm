//! Voronoi lattice on a surface: seeds spread on the outer surface of a shell (dart throwing
//! with a graded spacing), the 3D Voronoi diagram of the seeds (nearest two seeds, distance to
//! their bisector plane), and the open cells as a shape to cut from the shell.

use std::sync::Arc;

use rayon::prelude::*;

use crate::geom::*;
use crate::sdf::Shape;

#[derive(Clone)]
pub struct Lattice {
    pub seeds: Vec<V3>,
    /// Spacing (cell size) at each seed, mm.
    pub size: Vec<f64>,
    /// Open cells (holes); a closed cell stays solid skin.
    pub open: Vec<bool>,
    cell: f64,
    grid: std::collections::HashMap<[i32; 3], Vec<u32>>,
}

/// Deterministic xorshift.
pub struct Rng(pub u64);
impl Rng {
    pub fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
}

fn grad(s: &Shape, p: V3) -> V3 {
    let e = 0.02;
    unit([0, 1, 2].map(|i| {
        let mut a = p;
        let mut b = p;
        a[i] += e;
        b[i] -= e;
        s.d(a) - s.d(b)
    }))
}

/// Projects `p` onto the zero set of `s` (a few Newton steps).
pub fn project(s: &Shape, mut p: V3) -> Option<V3> {
    for _ in 0..12 {
        let d = s.d(p);
        if d.abs() < 0.005 {
            return Some(p);
        }
        p = sub(p, scale(grad(s, p), d));
    }
    (s.d(p).abs() < 0.05).then_some(p)
}

impl Lattice {
    /// Seeds on the surface of `outer` inside `region` (negative inside), spacing given by
    /// `size(p)` (mm, the cell size).
    pub fn new(outer: &Shape, region: &Shape, size: &dyn Fn(V3) -> f64, seed: u64) -> Lattice {
        let b = outer.b.and_box(&region.b);
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let mut seeds: Vec<V3> = Vec::new();
        let mut sizes: Vec<f64> = Vec::new();
        let cell = 12.0;
        let mut grid: std::collections::HashMap<[i32; 3], Vec<u32>> = Default::default();
        let key = |p: V3| p.map(|v| (v / cell).floor() as i32);
        let sz = b.size();
        let area_est = 2.0 * (sz[0] * sz[1] + sz[1] * sz[2] + sz[0] * sz[2]);
        let tries = ((area_est / 4.0) as usize).clamp(2000, 400_000);
        let mut misses = 0;
        for _ in 0..tries {
            let q = [b.min[0] + rng.next() * sz[0], b.min[1] + rng.next() * sz[1], b.min[2] + rng.next() * sz[2]];
            let Some(p) = project(outer, q) else { continue };
            if region.d(p) > 0.0 {
                continue;
            }
            let r = size(p);
            let k = key(p);
            let mut ok = true;
            'n: for dx in -1..=1 {
                for dy in -1..=1 {
                    for dz in -1..=1 {
                        if let Some(v) = grid.get(&[k[0] + dx, k[1] + dy, k[2] + dz]) {
                            for &i in v {
                                let rr = 0.5 * (r + sizes[i as usize]);
                                if norm(sub(seeds[i as usize], p)) < rr {
                                    ok = false;
                                    break 'n;
                                }
                            }
                        }
                    }
                }
            }
            if ok {
                grid.entry(k).or_default().push(seeds.len() as u32);
                seeds.push(p);
                sizes.push(r);
                misses = 0;
            } else {
                misses += 1;
                if misses > 4000 {
                    break;
                }
            }
        }
        let open = vec![true; seeds.len()];
        Lattice { seeds, size: sizes, open, cell, grid }
    }

    /// Nearest two seeds' bisector distance at `p` (half the gap between the two nearest
    /// cells' walls when positive): the strut middle is where it is 0.
    pub fn wall_distance(&self, p: V3) -> f64 {
        self.nearest_wall(p).0
    }

    /// Closes the cells whose seed `closed` says so.
    pub fn close_where(&mut self, closed: &dyn Fn(V3) -> bool) {
        for (i, s) in self.seeds.iter().enumerate() {
            if closed(*s) {
                self.open[i] = false;
            }
        }
    }

    /// The bisector distance and the nearest seed.
    pub fn nearest_wall(&self, p: V3) -> (f64, usize) {
        let k = p.map(|v| (v / self.cell).floor() as i32);
        let (mut d1, mut d2) = (f64::INFINITY, f64::INFINITY);
        let (mut i1, mut i2) = (u32::MAX, u32::MAX);
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    if let Some(v) = self.grid.get(&[k[0] + dx, k[1] + dy, k[2] + dz]) {
                        for &i in v {
                            let d = norm(sub(self.seeds[i as usize], p));
                            if d < d1 {
                                d2 = d1;
                                i2 = i1;
                                d1 = d;
                                i1 = i;
                            } else if d < d2 {
                                d2 = d;
                                i2 = i;
                            }
                        }
                    }
                }
            }
        }
        if i2 == u32::MAX {
            return (10.0, i1 as usize);
        }
        let (a, b) = (self.seeds[i1 as usize], self.seeds[i2 as usize]);
        let ab = sub(b, a);
        let l = norm(ab);
        if l < 1e-9 {
            return (0.0, i1 as usize);
        }
        ((d2 * d2 - d1 * d1) / (2.0 * l), i1 as usize)
    }

    /// The open cells: inside a cell more than `strut / 2` from every wall.
    pub fn holes(self: &Arc<Self>, strut: f64, mask: Shape) -> Shape {
        let l = self.clone();
        let b = mask.b;
        let half = 0.5 * strut;
        Shape::new(b, move |p| {
            let m = mask.d(p);
            if m > 1.0 {
                return m;
            }
            let (w, i) = l.nearest_wall(p);
            if !l.open[i] {
                return (half - w).abs().max(0.5).max(m);
            }
            (half - w).max(m)
        })
    }
}

trait AndBox {
    fn and_box(&self, o: &Aabb) -> Aabb;
}
impl AndBox for Aabb {
    fn and_box(&self, o: &Aabb) -> Aabb {
        Aabb::new([0, 1, 2].map(|i| self.min[i].max(o.min[i])), [0, 1, 2].map(|i| self.max[i].min(o.max[i])))
    }
}

/// A flat, tileable graded Voronoi pattern (periodic seeds on a square of side `side` mm):
/// cell polygons inset by half the strut, for the SVG; and a raster mask (1 = strut).
pub struct FlatPattern {
    pub side: f64,
    pub seeds: Vec<[f64; 2]>,
    pub cells: Vec<Vec<[f64; 2]>>,
}

pub fn flat_pattern(side: f64, size: &dyn Fn(f64, f64) -> f64, strut: f64, seed: u64) -> FlatPattern {
    let mut rng = Rng(seed | 1);
    let mut seeds: Vec<[f64; 2]> = Vec::new();
    let mut sizes: Vec<f64> = Vec::new();
    let wrap = |a: f64| a - side * (a / side).round();
    for _ in 0..200_000 {
        let p = [rng.next() * side, rng.next() * side];
        let r = size(p[0], p[1]);
        if seeds.iter().zip(&sizes).all(|(q, rq)| wrap(q[0] - p[0]).hypot(wrap(q[1] - p[1])) >= 0.5 * (r + rq)) {
            seeds.push(p);
            sizes.push(r);
        }
    }
    // Cells by clipping a square round each seed against the bisectors of the 3x3 copies.
    let mut cells = Vec::new();
    for (i, s) in seeds.iter().enumerate() {
        let r0 = sizes[i] * 2.0;
        let mut poly = vec![[s[0] - r0, s[1] - r0], [s[0] + r0, s[1] - r0], [s[0] + r0, s[1] + r0], [s[0] - r0, s[1] + r0]];
        for (j, q0) in seeds.iter().enumerate() {
            for ox in -1..=1 {
                for oy in -1..=1 {
                    if i == j && ox == 0 && oy == 0 {
                        continue;
                    }
                    let q = [q0[0] + ox as f64 * side, q0[1] + oy as f64 * side];
                    let d = [q[0] - s[0], q[1] - s[1]];
                    let l = d[0].hypot(d[1]);
                    if l > 3.0 * r0 {
                        continue;
                    }
                    let n = [d[0] / l, d[1] / l];
                    // Keep points with (x - s).n <= l/2 - strut/2.
                    let c = 0.5 * l - 0.5 * strut;
                    poly = clip(&poly, n, c + n[0] * s[0] + n[1] * s[1]);
                    if poly.is_empty() {
                        break;
                    }
                }
            }
        }
        cells.push(poly);
    }
    FlatPattern { side, seeds, cells }
}

fn clip(poly: &[[f64; 2]], n: [f64; 2], c: f64) -> Vec<[f64; 2]> {
    let mut out = Vec::new();
    let m = poly.len();
    for i in 0..m {
        let a = poly[i];
        let b = poly[(i + 1) % m];
        let da = a[0] * n[0] + a[1] * n[1] - c;
        let db = b[0] * n[0] + b[1] * n[1] - c;
        if da <= 0.0 {
            out.push(a);
        }
        if (da <= 0.0) != (db <= 0.0) {
            let t = da / (da - db);
            out.push([a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])]);
        }
    }
    out
}

impl FlatPattern {
    pub fn svg(&self, title: &str) -> String {
        let mut s = format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{0}mm\" height=\"{0}mm\" viewBox=\"0 0 {0} {0}\">\n<title>{1}</title>\n<rect width=\"{0}\" height=\"{0}\" fill=\"#1c1d1f\"/>\n",
            self.side, title
        );
        for c in &self.cells {
            if c.len() < 3 {
                continue;
            }
            // Each cell drawn with its periodic copies so the tile wraps.
            for ox in -1..=1 {
                for oy in -1..=1 {
                    let pts: Vec<String> = c.iter().map(|p| format!("{:.3},{:.3}", p[0] + ox as f64 * self.side, p[1] + oy as f64 * self.side)).collect();
                    s.push_str(&format!("<polygon points=\"{}\" fill=\"#ffffff\"/>\n", pts.join(" ")));
                }
            }
        }
        s.push_str("</svg>\n");
        s
    }
    /// Raster: 255 on struts, 0 in open cells; and a height map with rounded struts.
    pub fn raster(&self, px: usize, strut: f64) -> (Vec<u8>, Vec<u8>) {
        let mut mask = vec![0u8; px * px];
        let mut height = vec![0u8; px * px];
        let h = self.side / px as f64;
        let side = self.side;
        mask.par_chunks_mut(px).zip(height.par_chunks_mut(px)).enumerate().for_each(|(j, (row, hrow))| {
            for i in 0..px {
                let p = [(i as f64 + 0.5) * h, (j as f64 + 0.5) * h];
                let (mut d1, mut d2) = (f64::INFINITY, f64::INFINITY);
                let (mut a, mut b) = ([0.0; 2], [0.0; 2]);
                for s in &self.seeds {
                    for ox in -1..=1 {
                        for oy in -1..=1 {
                            let q = [s[0] + ox as f64 * side, s[1] + oy as f64 * side];
                            let d = (q[0] - p[0]).hypot(q[1] - p[1]);
                            if d < d1 {
                                d2 = d1;
                                b = a;
                                d1 = d;
                                a = q;
                            } else if d < d2 {
                                d2 = d;
                                b = q;
                            }
                        }
                    }
                }
                let l = (b[0] - a[0]).hypot(b[1] - a[1]).max(1e-9);
                let w = (d2 * d2 - d1 * d1) / (2.0 * l);
                let half = 0.5 * strut;
                row[i] = if w < half { 255 } else { 0 };
                let t = (1.0 - w / half).clamp(0.0, 1.0);
                hrow[i] = (255.0 * (1.0 - (1.0 - t) * (1.0 - t)).sqrt()) as u8;
            }
        });
        (mask, height)
    }
}
