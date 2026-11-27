//! The palm: a grown PETG chassis (abduction caps for the four knuckles, the thumb's CMC cap,
//! the wrist lugs, the sheath exit plate, tendon guides, the wrist deviation lever), a dorsal
//! Voronoi cover and a TPU palm pad with the thenar and hypothenar pads. Built in the palm's
//! link frame (the hand frame moved 6 mm distal, to the deviation pin).

use std::sync::Arc;

use crate::geom::*;
use crate::hinge::Hinge;
use crate::model::*;
use crate::parts::*;
use crate::sdf::*;
use crate::voronoi::Lattice;

/// Hand frame to palm frame at the home pose.
pub fn hand_to_palm() -> Pose {
    Pose::trans([0.0, 0.0, -DEV_OFFSET])
}

/// Union of `shape` (in `other`'s frame) placed at each relative pose, grown by `gap`.
pub fn sweep(shape: &Shape, rel: &[Pose], gap: f64) -> Shape {
    let g = shape.offset(gap);
    union(rel.iter().map(|p| g.at(*p)).collect())
}

/// Poses of link `other` in the frame of link `base` over a grid of joint angles.
pub fn rel_poses(m: &Model, base: &str, other: &str, grid: &[Angles]) -> Vec<Pose> {
    grid.iter()
        .map(|a| {
            let p = m.poses(a);
            p[base].inverse().then(&p[other])
        })
        .collect()
}

pub fn linspace(a: f64, b: f64, n: usize) -> Vec<f64> {
    (0..n).map(|i| a + (b - a) * i as f64 / (n - 1).max(1) as f64).collect()
}

/// Every combination of the listed joints' values.
pub fn grid(axes: &[(&str, Vec<f64>)]) -> Vec<Angles> {
    let mut out = vec![Angles::new()];
    for (name, vals) in axes {
        let mut next = Vec::new();
        for a in &out {
            for v in vals {
                let mut b = a.clone();
                b.insert(name.to_string(), *v);
                next.push(b);
            }
        }
        out = next;
    }
    out
}

/// The outer skin of the palm before the moving neighbours are carved out (hand frame).
/// What the palm carries past its own skin at the wrist (palm frame): the deviation lugs, the
/// deviation lever and the sheath exit plate, padded. The forearm is carved clear of it.
pub fn wrist_keeps() -> Shape {
    let lugs = cylinder([0.0, -12.5, 0.0], [0.0, 12.5, 0.0], 7.0).union(&rbox([0.0, 0.0, 6.0], [7.0, 12.5, 6.5], 1.5));
    let plate = union(vec![rbox([19.6, 0.0, 14.0 - DEV_OFFSET + 3.0], [6.5, 10.0, 3.8], 1.5), rbox([-19.6, 0.0, 14.0 - DEV_OFFSET + 3.0], [6.5, 10.0, 3.8], 1.5)]);
    let to_palm = hand_to_palm();
    let lever = capsule(to_palm.point([-27.0, 0.0, 18.0]), to_palm.point([-28.0, 0.0, 2.0]), 4.4).union(&sphere(to_palm.point(crate::forearm::W2_LEVER_BALL), 5.0)).union(&cylinder(to_palm.point([-31.8, 0.0, 0.0]), to_palm.point([-24.2, 0.0, 0.0]), 4.6));
    union(vec![lugs, plate, lever])
}

pub fn palm_outer_hand() -> Shape {
    // Front edge (the knuckle line, a little past the abduction pins), by x.
    // Look critique 4: the dorsal shell runs over the knuckle blocks to the MCP line (the
    // knuckles' and proximal phalanges' sweeps are carved out of it afterwards).
    let front = [(-55.0, 50.0), (-41.0, 65.0), (-21.0, 77.0), (0.0, 81.0), (22.0, 78.0), (36.0, 66.0), (44.0, 52.0)];
    let zf = move |x: f64| {
        let x = x.clamp(front[0].0, front[front.len() - 1].0);
        for w in front.windows(2) {
            if x <= w[1].0 {
                let t = (x - w[0].0) / (w[1].0 - w[0].0);
                return lerp(w[0].1, w[1].1, t);
            }
        }
        front[front.len() - 1].1
    };
    let z0 = 13.0;
    let core = Shape::new(Aabb::new([-54.0, -20.0, z0 - 2.0], [46.0, 18.0, 86.0]), move |p| {
        let z = p[2];
        let t = clamp01((z - z0) / 42.0);
        let s = smoothstep(0.0, 1.0, t);
        // 86 mm across at the knuckles (SPEC breadth, critique 4).
        let xr = lerp(26.0, 35.5, s);
        let xu = lerp(-28.0, -50.5, s);
        let yd = lerp(13.5, 13.0, s);
        let yp = lerp(-14.0, -13.0, s);
        let (xc, a) = (0.5 * (xr + xu), 0.5 * (xr - xu));
        let (yc, b) = (0.5 * (yd + yp), 0.5 * (yd - yp));
        // Flat palmar face, a rounded dorsal crown (exponents meet at y = yc, so the field is
        // continuous).
        let n = if p[1] > yc { 2.4 } else { 3.2 };
        let d = superellipse(p[0] - xc, p[1] - yc, a, b, n);
        let k = 7.0;
        let ends = -smin(-(z0 - z), -(z - zf(p[0])), 0.0);
        -smin(-d, -ends, k)
    });
    // Thenar and hypothenar eminences and the palmar pad under the MCP heads (critique 4):
    // the palm reads about 100 mm long on its palmar side, to the finger webs.
    let hypothenar = ellipsoid([-37.0, -10.0, 38.0], [12.0, 8.0, 27.0]);
    let thenar = ellipsoid([23.0, -17.0, 33.0], [17.0, 13.0, 21.0]);
    let mcp_pad = capsule([-44.0, -9.0, 68.0], [28.0, -9.0, 75.0], 4.8);
    // The collar the wrist bellows grips (critique 3).
    let collar = Shape::new(Aabb::new([-36.0, -16.0, 2.0], [28.0, 15.5, 19.0]), crate::forearm::collar_d);
    core.smooth_union(&hypothenar, 6.0).smooth_union(&thenar, 7.0).smooth_union(&mcp_pad, 8.0).smooth_union(&collar, 3.0)
}

pub struct PalmBuild {
    pub core: PartDef,
    pub cover: PartDef,
    pub pad: PartDef,
    pub lattice: Arc<Lattice>,
    /// Tendon lines in the palm frame: (name, plate hole, guide entry).
    pub lines: Vec<(String, V3, V3)>,
    /// Ball centre of the deviation lever, palm frame.
    pub dev_ball: V3,
    /// For growing the chassis: design space, keep-in, cuts.
    pub space: Shape,
    pub keep: Shape,
    pub cuts: Shape,
}

/// Sheath holes of one cluster at the palm base (palm frame): 3 columns, 6 rows.
fn cluster(side: f64) -> Vec<V3> {
    let mut v = Vec::new();
    for c in 0..3 {
        for r in 0..6 {
            let x = side * (16.8 + 2.8 * c as f64);
            let y = -7.0 + 2.8 * r as f64;
            v.push([x, y, 14.0 - DEV_OFFSET]);
        }
    }
    v
}

pub fn build_palm(m: &Model, knuckles: &[BlockSpec], prox: &[Seg], yoke: &BlockSpec, metacarpal: &Seg, cross: &Shape, tines: &Shape) -> PalmBuild {
    let to_palm = hand_to_palm();
    let outer0 = palm_outer_hand().at(to_palm);
    // What moves past the palm: the knuckles, the proximal phalanges, the thumb's yoke and
    // metacarpal, the wrist cross and the forearm's fork.
    let mut carve: Vec<Shape> = Vec::new();
    let mut keep: Vec<Shape> = Vec::new();
    let mut guides: Vec<Shape> = Vec::new();
    let mut entries: Vec<(String, V3)> = Vec::new();
    let mc_sweep: Shape;
    for (fi, k) in knuckles.iter().enumerate() {
        let n = FINGERS[fi].name;
        let ja = m.joint(&format!("{n}_abd"));
        let [lo, hi] = ja.limits;
        let g = grid(&[(&format!("{n}_abd"), linspace(lo - 2.0, hi + 2.0, 9))]);
        carve.push(sweep(&block_solid(k), &rel_poses(m, "palm", &k.link, &g), 0.5));
        let g2 = grid(&[(&format!("{n}_abd"), vec![lo - 2.0, 0.5 * (lo + hi), hi + 2.0]), (&format!("{n}_mcp"), linspace(MCP[0] - 2.0, MCP[1] + 2.0, 12))]);
        carve.push(sweep(&prox[fi].envelope(), &rel_poses(m, "palm", &prox[fi].link, &g2), 0.6));
        // The abduction cap and the tendon guide in front of it.
        let kf = ja.origin;
        keep.push(k.parent.cap().at(kf));
        guides.push(rbox([0.0, 0.0, -9.0], [0.5 * k.w - 1.0, 0.5 * k.h + 1.0, 3.6], 0.8).at(kf));
        for l in &k.lines {
            if l.knot.is_none() {
                entries.push((l.name.clone(), kf.point(l.pts[0])));
            } else {
                // The abduction pair arrives along the knuckle's z, tangent to its drum.
                let t = l.pts[0];
                entries.push((l.name.clone(), kf.point([t[0], t[1], -9.0])));
            }
        }
    }
    {
        let jf = m.joint("thumb_cmc_flex");
        let [lo, hi] = jf.limits;
        let g = grid(&[("thumb_cmc_flex", linspace(lo - 2.0, hi + 2.0, 9))]);
        carve.push(sweep(&block_solid(yoke), &rel_poses(m, "palm", "thumb_cmc", &g), 0.5));
        let g2 = grid(&[("thumb_cmc_flex", linspace(lo - 2.0, hi + 2.0, 6)), ("thumb_cmc_abd", linspace(CMC_ABD[0] - 2.0, CMC_ABD[1] + 2.0, 8))]);
        // The envelope and the proximal tongue (it reaches behind the abduction pin).
        let mc_body = match &metacarpal.prox {
            Some(h) => metacarpal.envelope().union(&h.tongue(h.drum_r, h.r_cap + h.gap + 3.0)),
            None => metacarpal.envelope(),
        };
        mc_sweep = sweep(&mc_body, &rel_poses(m, "palm", "thumb_metacarpal", &g2), 0.6);
        carve.push(mc_sweep.clone());
        let yf = jf.origin;
        keep.push(yoke.parent.cap().at(yf));
        guides.push(rbox([0.0, 0.0, -8.0], [0.5 * yoke.w - 1.0, 0.5 * yoke.h, 3.4], 0.8).at(yf.then(&Pose { t: [0.0; 3], ..yoke.parent.frame })));
        for l in &yoke.lines {
            if l.knot.is_none() {
                let p = l.pts[0];
                entries.push((l.name.clone(), yf.point([p[0], p[1], -6.5])));
            } else {
                let t = yoke.parent.frame.inverse().point(l.pts[0]);
                entries.push((l.name.clone(), yf.point(yoke.parent.frame.point([t[0], t[1], -8.0]))));
            }
        }
    }
    // Wrist: the cross turns about the deviation pin in the palm, the forearm's fork about both.
    let gw = grid(&[("wrist_dev", linspace(WRIST_DEV[0] - 2.0, WRIST_DEV[1] + 2.0, 7))]);
    let cross_sweep = sweep(cross, &rel_poses(m, "palm", "wrist_cross", &gw), 0.6);
    carve.push(cross_sweep.clone());
    let gf = grid(&[("wrist_flex", linspace(WRIST_FLEX[0] - 2.0, WRIST_FLEX[1] + 2.0, 9)), ("wrist_dev", linspace(WRIST_DEV[0] - 2.0, WRIST_DEV[1] + 2.0, 6))]);
    carve.push(sweep(tines, &rel_poses(m, "palm", "forearm", &gf), 0.8));
    let carve = union(carve);
    // Wrist lugs round the deviation pin (palm origin, along y).
    let mut lugs = Vec::new();
    for s in [-1.0, 1.0] {
        let y0 = s * 7.1;
        let y1 = s * 12.0;
        let cap = cylinder([0.0, y0, 0.0], [0.0, y1, 0.0], 6.5);
        let web = rbox([0.0, 0.5 * (y0 + y1), 6.0], [6.5, 0.5 * (y1 - y0).abs(), 6.0], 1.5);
        // A spine from the lug forward into the palm body, between the forearm's tines.
        // The dorsal lug has no tray under it, so its spine runs down to the palmar tray above
        // the cross, clear of everything that turns at the wrist.
        let (ya, yb) = if s > 0.0 { (-2.0, y1 - 0.4) } else { (y1 + 0.4, y0) };
        let spine = rbox([0.0, 0.5 * (ya + yb), 14.0], [5.0, 0.5 * (yb - ya).abs(), 9.0], 1.5).and(&outer0.offset(-(SHELL_T + 0.6))).minus(&carve.offset(0.5));
        lugs.push(cap.smooth_union(&web, 2.0).smooth_union(&spine, 1.5));
    }
    let lugs = union(lugs);
    // Deviation lever: an arm off the ulnar base to a ball stud boss on the flexion axis.
    let dev_ball = to_palm.point([-31.0, 0.0, 0.0]);
    let lever = capsule(to_palm.point([-27.0, 0.0, 18.0]), to_palm.point([-28.0, 0.0, 2.0]), 4.0).smooth_union(&cylinder(to_palm.point([-31.5, 0.0, 0.0]), to_palm.point([-24.5, 0.0, 0.0]), 4.2), 2.0);
    // Sheath exit plate: two clusters (radial, ulnar) at the base.
    let holes_r = cluster(1.0);
    let holes_u = cluster(-1.0);
    let plate = union(vec![
        rbox([19.6, 0.0, 14.0 - DEV_OFFSET + 3.0], [6.0, 9.6, 3.4], 1.5),
        rbox([-19.6, 0.0, 14.0 - DEV_OFFSET + 3.0], [6.0, 9.6, 3.4], 1.5),
    ]);
    // Assign lines to holes: radial cluster takes the index, the middle abduction pair and the
    // thumb; ulnar the rest. Holes sorted to match their lines' targets (no crossing).
    let radial = |name: &str| name.starts_with("index") || name.starts_with("thumb") || name.starts_with("middle_abd");
    let mut lines = Vec::new();
    for (side_radial, holes) in [(true, &holes_r), (false, &holes_u)] {
        let mut e: Vec<&(String, V3)> = entries.iter().filter(|(n, _)| radial(n) == side_radial).collect();
        e.sort_by(|a, b| a.1[0].partial_cmp(&b.1[0]).unwrap());
        let mut h = holes.clone();
        h.sort_by(|a, b| a[0].partial_cmp(&b[0]).unwrap());
        // Within each column of three... sort by x then y in groups of 6.
        for (ci, chunk) in e.chunks(6).enumerate() {
            let mut cc: Vec<&&(String, V3)> = chunk.iter().collect();
            cc.sort_by(|a, b| a.1[1].partial_cmp(&b.1[1]).unwrap());
            let mut col: Vec<V3> = h[ci * 6..(ci * 6 + 6).min(h.len())].to_vec();
            col.sort_by(|a, b| a[1].partial_cmp(&b[1]).unwrap());
            for (l, hp) in cc.iter().zip(col) {
                lines.push((l.0.clone(), hp, l.1));
            }
        }
    }
    // Cover screw pillars (from the palmar face up to the cover's bosses), four.
    let pillars_xz = [[-30.0, 30.0], [18.0, 30.0], [-22.0, 56.0], [10.0, 62.0]];
    let pillar_pts: Vec<V3> = pillars_xz.iter().map(|[x, z]| to_palm.point([*x, 0.0, *z])).collect();
    // Shapes.
    let outer = outer0.minus(&carve);
    let inner_cover = outer.offset(-SHELL_T);
    let split_y = -1.5;
    let split = Shape::new(outer.b.pad(2.0), move |p| split_y - p[1]);
    // The palm keeps the 0.25 mm skin gap of R2: at 0.4 the little knuckle's cap lost its
    // link to the tray. The cover and pad are cut by the chassis itself instead (build.rs).
    let core_space = outer.offset(-(SHELL_T + 0.25));
    let wall = 2.6;
    // The tendon guides stay under the skin (they used to break through the cover).
    let guides: Vec<Shape> = guides.iter().map(|g| g.and(&core_space)).collect();
    let mut keeps = vec![keep.clone(), vec![lugs.clone(), lever.clone(), plate.clone()], guides.clone()].concat();
    for p in &pillar_pts {
        // Down to the palmar wall whatever its depth (a pillar ended short of it once).
        keeps.push(cylinder([p[0], -25.0, p[2]], [p[0], 9.0, p[2]], 3.6).and(&core_space));
    }
    // A solid base joins the lugs, the plate, the lever and the tray.
    // (Above the bellows collar: the sheaths and the wrist levers pass inside it.)
    keeps.push(core_space.and(&half_space([0.0, 0.0, 15.0 - DEV_OFFSET], [0.0, 0.0, 1.0])).and(&half_space([0.0, 0.0, 12.0 - DEV_OFFSET], [0.0, 0.0, -1.0])));
    let keeps_u = union(keeps);
    // An open tray: the palmar wall and the sides; the cover closes the dorsal side.
    let hollow = core_space.minus(&core_space.offset(-wall)).and(&half_space([0.0, 3.0, 0.0], [0.0, 1.0, 0.0]));
    let keep_in = keeps_u.and(&outer0.offset(4.0));
    let core_base = hollow.union(&keep_in);
    // Cuts: bores, sheath seats, channels, pillar access, pegs.
    let mut cuts: Vec<Shape> = Vec::new();
    for k in knuckles {
        let kf = m.joint(&k.joints[0]).origin;
        let b = k.parent.bore(press_bore()).at(kf);
        cuts.push(b);
        // The knuckle tongue's slot through the cap.
        let ja = m.joint(&k.joints[0]);
        let g = grid(&[(ja.name.as_str(), linspace(ja.limits[0] - 2.0, ja.limits[1] + 2.0, 9))]);
        cuts.push(sweep(&block_tongue(k), &rel_poses(m, "palm", &k.link, &g), 0.5));
    }
    {
        let jf = m.joint("thumb_cmc_flex");
        cuts.push(yoke.parent.bore(press_bore()).at(jf.origin));
        let g = grid(&[("thumb_cmc_flex", linspace(jf.limits[0] - 2.0, jf.limits[1] + 2.0, 9))]);
        cuts.push(sweep(&block_tongue(yoke), &rel_poses(m, "palm", "thumb_cmc", &g), 0.5));
    }
    cuts.push(cylinder([0.0, -14.0, 0.0], [0.0, 14.0, 0.0], 0.5 * press_bore()));
    cuts.push(cylinder(add(dev_ball, [-1.0, 0.0, 0.0]), add(dev_ball, [9.0, 0.0, 0.0]), 0.5 * M3_CLEAR));
    for (_, hole, entry) in &lines {
        // Sheath seat from below, then the tendon's free path to its guide.
        cuts.push(cylinder(add(*hole, [0.0, 0.0, -2.0]), add(*hole, [0.0, 0.0, 4.2]), 1.08));
        cuts.push(capsule(*hole, *entry, 0.65));
    }
    for p in &pillar_pts {
        cuts.push(cylinder([p[0], -20.0, p[2]], [p[0], 6.0, p[2]], 2.3));
        cuts.push(cylinder([p[0], 5.0, p[2]], [p[0], 12.0, p[2]], 0.5 * M2_CLEAR));
    }
    let cuts_u = union(cuts);
    // The kept solids (base, plate, lugs) are not carved with the skin: clear them of the
    // thumb metacarpal's and the cross's sweeps too (ROM: chassis vs metacarpal, cross).
    let core_shape = core_base.minus(&cuts_u).minus(&mc_sweep).minus(&cross_sweep).and(&outer0.offset(4.0));
    // Cover: dorsal skin with the Voronoi texture; bosses under the pillars.
    let mut cover = outer.minus(&inner_cover).and(&split);
    for p in &pillar_pts {
        let top = 20.0;
        // M2 x 3 heat-set insert (E2): 3.2 mm hole, 4 mm deep, 1.3 mm wall at least.
        let boss = cylinder([p[0], 9.4, p[2]], [p[0], top, p[2]], 0.5 * M2_INSERT_D + 1.4).and(&outer.offset(-0.6));
        cover = cover.union(&boss);
        cover = cover.minus(&cylinder([p[0], 8.0, p[2]], [p[0], 9.4 + M2_INSERT_L + 1.0, p[2]], 0.5 * M2_INSERT_D));
    }
    cover = cover.minus(&keeps_u.offset(0.3));
    // Lattice on the cover: cells closed near the edges, the knuckle carve and the bosses.
    let o2 = outer.clone();
    let c2 = carve.clone();
    let pil = pillar_pts.clone();
    let mask = Shape::new(outer.b, move |p| {
        let mut d = 3.0 - p[1];
        // Away from the carved knuckle faces and the wrist end.
        d = d.max(4.0 - c2.d(p));
        d = d.max((14.0 - DEV_OFFSET + 7.0) - p[2]);
        let _ = &o2;
        for q in &pil {
            d = d.max(5.5 - (p[0] - q[0]).hypot(p[2] - q[2]));
        }
        d
    });
    let size = |p: V3| {
        // Finer toward the knuckles (more curvature, more load) and the edges.
        let t = clamp01((p[2] - 10.0) / 55.0);
        lerp(9.6, 7.0, t)
    };
    let mut lattice = Lattice::new(&outer, &split.and(&outer.offset(1.0)), &size, 77);
    let m2 = mask.clone();
    lattice.close_where(&|p| m2.d(p) > -2.0);
    let lattice = Arc::new(lattice);
    let holes = lattice.holes(STRUT, mask.offset(-0.4));
    cover = cover.smooth_minus(&holes.and(&outer.offset(1.0)), 0.5);
    // Pad: palmar skin (thenar and hypothenar), clear of the lugs, lever, plate and guides.
    // As thick as the shells (SHELL_T), so the skin gap to the chassis stays SKIN_GAP.
    let mut pad = outer.minus(&outer.offset(-SHELL_T)).minus(&split).minus(&keeps_u.offset(0.3));
    let pegs = [[-26.0, 30.0], [8.0, 26.0], [-12.0, 52.0], [24.0, 44.0]];
    let mut peg_cuts = Vec::new();
    for [x, z] in pegs {
        let p = to_palm.point([x, 0.0, z]);
        // Find the palmar face below.
        let mut y = -2.0;
        while outer.d([p[0], y, p[2]]) < 0.0 && y > -30.0 {
            y -= 0.25;
        }
        let a = [p[0], y + 1.6, p[2]];
        pad = pad.union(&cylinder(a, add(a, [0.0, 3.4, 0.0]), 1.2).and(&outer));
        peg_cuts.push(cylinder(add(a, [0.0, 0.1, 0.0]), add(a, [0.0, 3.9, 0.0]), 1.1));
    }
    let peg_u = union(peg_cuts);
    let core_shape = core_shape.minus(&peg_u);
    let g_space = core_space.and(&half_space([0.0, 3.0, 0.0], [0.0, 1.0, 0.0])).union(&keep_in);
    let palmar_wall = core_space.minus(&core_space.offset(-2.0)).and(&half_space([0.0, -5.0, 0.0], [0.0, 1.0, 0.0]));
    let g_keep = keep_in.union(&palmar_wall);
    let g_cuts = cuts_u.union(&peg_u);
    let print_core = Pose::from_axes([1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0], [0.0; 3]).inverse();
    let core = PartDef {
        name: "palm_chassis".into(),
        link: "palm".into(),
        look: Look::Core,
        material: "PETG",
        shape: core_shape,
        res: 0.3,
        print: print_core,
        print_note: "dorsal side up: the abduction and wrist bores lie flat (ream to size), the long tendon channels print as bridges; tree supports under the palmar ribs".into(),
        grow: None,
        pins: vec![("wrist_dev".into(), 24.0)],
        screws: vec!["ISO 4762 M2x6 (cover, into M2x3 heat-set inserts, from the palm side) x4".into(), "M3 ball stud (W2 lever) + ISO 10511 M3 nyloc nut".into()],
        qty: 1,
    };
    let cover = PartDef {
        name: "palm_cover".into(),
        link: "palm".into(),
        look: Look::Shell,
        material: "PETG",
        shape: cover,
        res: 0.25,
        print: Pose::from_axes([1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0], [0.0; 3]).inverse(),
        print_note: "open side down, the dorsal dome up: the outer face never touches a support; tree supports only under the inner ceiling".into(),
        grow: None,
        pins: vec![],
        screws: vec![],
        qty: 1,
    };
    let pad = PartDef {
        name: "palm_pad".into(),
        link: "palm".into(),
        look: Look::Pad,
        material: "TPU 95A",
        shape: pad,
        res: 0.25,
        print: Pose::from_axes([1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, -1.0, 0.0], [0.0; 3]).inverse(),
        print_note: "open side down, grip face up; supports only inside".into(),
        grow: None,
        pins: vec![],
        screws: vec![],
        qty: 1,
    };
    let _ = Hinge::cap;
    PalmBuild { core, cover, pad, lattice, lines, dev_ball, space: g_space, keep: g_keep, cuts: g_cuts }
}
