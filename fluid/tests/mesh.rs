//! Triangle mesh geometry (VF-49): STL parsing, inside test, voxelisation and wall distances
//! against the analytic primitives, a real propeller file, transforms.

use std::collections::HashMap;
use std::time::Instant;

use viaform_fluid::geometry::{self, Shape};
use viaform_fluid::lattice::CF;
use viaform_fluid::mesh::{self, Mesh, MeshRef, Transform};
use viaform_fluid::{Collision, Config, Face, Profile, Solver};

type V3 = [f64; 3];

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn norm(a: V3) -> f64 {
    dot(a, a).sqrt()
}

/// Icosphere of `levels` subdivisions, vertices on the sphere (inscribed polyhedron).
fn icosphere(center: V3, r: f64, levels: usize) -> (Vec<V3>, Vec<[u32; 3]>) {
    let t = (1.0 + 5f64.sqrt()) / 2.0;
    let mut v: Vec<V3> = vec![
        [-1.0, t, 0.0],
        [1.0, t, 0.0],
        [-1.0, -t, 0.0],
        [1.0, -t, 0.0],
        [0.0, -1.0, t],
        [0.0, 1.0, t],
        [0.0, -1.0, -t],
        [0.0, 1.0, -t],
        [t, 0.0, -1.0],
        [t, 0.0, 1.0],
        [-t, 0.0, -1.0],
        [-t, 0.0, 1.0],
    ];
    let mut f: Vec<[u32; 3]> = vec![
        [0, 11, 5],
        [0, 5, 1],
        [0, 1, 7],
        [0, 7, 10],
        [0, 10, 11],
        [1, 5, 9],
        [5, 11, 4],
        [11, 10, 2],
        [10, 7, 6],
        [7, 1, 8],
        [3, 9, 4],
        [3, 4, 2],
        [3, 2, 6],
        [3, 6, 8],
        [3, 8, 9],
        [4, 9, 5],
        [2, 4, 11],
        [6, 2, 10],
        [8, 6, 7],
        [9, 8, 1],
    ];
    for p in &mut v {
        let n = norm(*p);
        *p = p.map(|x| x / n);
    }
    for _ in 0..levels {
        let mut mid: HashMap<(u32, u32), u32> = HashMap::new();
        let mut nf = Vec::with_capacity(f.len() * 4);
        for tri in &f {
            let mut m = [0u32; 3];
            for e in 0..3 {
                let (a, b) = (tri[e], tri[(e + 1) % 3]);
                m[e] = *mid.entry((a.min(b), a.max(b))).or_insert_with(|| {
                    let (pa, pb) = (v[a as usize], v[b as usize]);
                    let p = [pa[0] + pb[0], pa[1] + pb[1], pa[2] + pb[2]];
                    let n = norm(p);
                    v.push(p.map(|x| x / n));
                    (v.len() - 1) as u32
                });
            }
            nf.push([tri[0], m[0], m[2]]);
            nf.push([tri[1], m[1], m[0]]);
            nf.push([tri[2], m[2], m[1]]);
            nf.push(m);
        }
        f = nf;
    }
    let v = v
        .iter()
        .map(|p| {
            [
                center[0] + r * p[0],
                center[1] + r * p[1],
                center[2] + r * p[2],
            ]
        })
        .collect();
    (v, f)
}

/// Closed cylinder along z through the origin, `n` segments, vertices on the circle.
fn cylinder(r: f64, len: f64, n: usize) -> (Vec<V3>, Vec<[u32; 3]>) {
    let mut v = vec![[0.0, 0.0, -0.5 * len], [0.0, 0.0, 0.5 * len]];
    for i in 0..n {
        let a = 2.0 * std::f64::consts::PI * i as f64 / n as f64;
        v.push([r * a.cos(), r * a.sin(), -0.5 * len]);
        v.push([r * a.cos(), r * a.sin(), 0.5 * len]);
    }
    let mut f = Vec::new();
    for i in 0..n as u32 {
        let j = (i + 1) % n as u32;
        let (b0, t0, b1, t1) = (2 + 2 * i, 3 + 2 * i, 2 + 2 * j, 3 + 2 * j);
        f.push([b0, b1, t1]);
        f.push([b0, t1, t0]);
        f.push([0, b1, b0]);
        f.push([1, t0, t1]);
    }
    (v, f)
}

/// Largest distance between the circumscribing surface (vertices on it) and a face plane.
fn sagitta(m: &Mesh, dist_to_axis_or_center: impl Fn(V3) -> f64, r: f64) -> f64 {
    let mut s: f64 = 0.0;
    for t in m.triangles() {
        let [a, b, c] = t.map(|i| m.vertices()[i as usize]);
        let cen = [
            (a[0] + b[0] + c[0]) / 3.0,
            (a[1] + b[1] + c[1]) / 3.0,
            (a[2] + b[2] + c[2]) / 3.0,
        ];
        // The face centre is the face point closest to the analytic surface's centre or axis.
        s = s.max(r - dist_to_axis_or_center(cen));
    }
    s
}

/// Every link from a fluid cell to a solid cell of `mask` (cell coordinates, direction -c_q).
fn links(mask: &[bool], dims: [usize; 3]) -> Vec<(V3, V3)> {
    let [nx, ny, nz] = dims;
    let mut out = vec![];
    for z in 1..nz - 1 {
        for y in 1..ny - 1 {
            for x in 1..nx - 1 {
                if mask[(z * ny + y) * nx + x] {
                    continue;
                }
                for c in &CF[1..] {
                    let q = [x as f64 - c[0], y as f64 - c[1], z as f64 - c[2]];
                    let i = (q[2] as usize * ny + q[1] as usize) * nx + q[0] as usize;
                    if mask[i] {
                        out.push(([x as f64, y as f64, z as f64], [-c[0], -c[1], -c[2]]));
                    }
                }
            }
        }
    }
    out
}

fn compare_masks(
    a: &[bool],
    b: &[bool],
    dims: [usize; 3],
    near_surface: impl Fn(V3) -> bool,
) -> (usize, usize) {
    let [nx, ny, _] = dims;
    let (mut differ, mut bad) = (0, 0);
    for (i, (x, y)) in a.iter().zip(b).enumerate() {
        if x != y {
            differ += 1;
            let p = [
                (i % nx) as f64 + 0.5,
                ((i / nx) % ny) as f64 + 0.5,
                (i / (nx * ny)) as f64 + 0.5,
            ];
            if !near_surface(p) {
                bad += 1;
            }
        }
    }
    (differ, bad)
}

#[test]
fn stl_binary_and_ascii_parse_and_weld() {
    let (v, f) = icosphere([0.0; 3], 1.0, 2);
    let m = Mesh::from_indexed(v.clone(), f.clone()).unwrap();
    assert_eq!(m.triangles().len(), 320);
    assert_eq!(m.vertices().len(), 162);
    assert!(m.edge_report().watertight());
    // Binary round trip: the soup of 960 corners welds back to 162 vertices.
    let bin = mesh::to_binary_stl(&m);
    assert_eq!(bin.len(), 84 + 50 * 320);
    let b = Mesh::from_stl_bytes(&bin).unwrap();
    assert_eq!(b.triangles().len(), 320);
    assert_eq!(b.vertices().len(), 162);
    assert!(b.edge_report().watertight());
    assert!((b.signed_volume() - m.signed_volume()).abs() < 1e-5);
    // A binary file whose header starts with "solid" is still binary (exact size).
    let mut tricky = bin.clone();
    tricky[..5].copy_from_slice(b"solid");
    assert_eq!(
        Mesh::from_stl_bytes(&tricky).unwrap().triangles().len(),
        320
    );
    // ASCII.
    let mut s = String::from("solid ball\n");
    for t in m.triangles() {
        s += "  facet normal 0 0 0\n    outer loop\n";
        for i in t {
            let p = m.vertices()[*i as usize];
            s += &format!("      vertex {:e} {:e} {:e}\n", p[0], p[1], p[2]);
        }
        s += "    endloop\n  endfacet\n";
    }
    s += "endsolid ball\n";
    let a = Mesh::from_stl_bytes(s.as_bytes()).unwrap();
    assert_eq!(a.vertices().len(), 162);
    assert!(a.edge_report().watertight());
    assert!((a.signed_volume() - m.signed_volume()).abs() < 1e-12);
    // Inward normals are flipped at load.
    let inv: Vec<[u32; 3]> = f.iter().map(|t| [t[0], t[2], t[1]]).collect();
    let fl = Mesh::from_indexed(v, inv).unwrap();
    assert!(fl.was_flipped());
    assert!(fl.signed_volume() > 0.0);
    // Errors.
    assert!(Mesh::from_stl_bytes(b"solid x\n vertex 1 2\n").is_err());
    assert!(Mesh::from_indexed(vec![[0.0; 3]], vec![[0, 1, 2]]).is_err());
}

#[test]
fn winding_number_inside_outside_and_with_a_hole() {
    let (v, f) = icosphere([0.0; 3], 1.0, 4); // 5120 triangles: BVH far field
    let m = Mesh::from_indexed(v.clone(), f.clone()).unwrap();
    for (p, want) in [
        ([0.0, 0.0, 0.0], 1.0),
        ([0.5, -0.3, 0.2], 1.0),
        ([0.0, 0.0, 0.98], 1.0),
        ([1.5, 0.0, 0.0], 0.0),
        ([3.0, 2.0, -7.0], 0.0),
        ([0.0, 1.02, 0.0], 0.0),
    ] {
        let w = m.winding_number(p);
        let we = m.winding_number_exact(p);
        assert!((we - want).abs() < 1e-9, "exact winding {we} at {p:?}");
        // First-order far field: about 1 % off deep inside, exact near the surface.
        assert!((w - want).abs() < 2e-2, "approximate winding {w} at {p:?}");
    }
    // Ten triangles removed: the mesh leaks, the inside test does not.
    let holed: Vec<[u32; 3]> = f.iter().copied().skip(10).collect();
    let h = Mesh::from_indexed(v, holed).unwrap();
    let rep = h.edge_report();
    assert!(!rep.watertight() && rep.boundary > 0, "{rep:?}");
    for p in [[0.0, 0.0, 0.0], [0.3, 0.3, 0.3], [0.0, 0.0, -0.9]] {
        assert!(h.contains(p), "{p:?} should be inside the holed sphere");
    }
    assert!(!h.contains([1.3, 0.0, 0.0]));
    // The row voxeliser falls back to the winding number on the rows through the hole.
    let dims = [40, 40, 40];
    let (hh, o) = (0.06, [-1.2; 3]);
    let closed = m.voxelize_transformed(&Transform::IDENTITY, dims, hh, o);
    let leaky = h.voxelize_transformed(&Transform::IDENTITY, dims, hh, o);
    let diff = closed.iter().zip(&leaky).filter(|(a, b)| a != b).count();
    let solid = closed.iter().filter(|s| **s).count();
    println!("holed sphere: {diff} of {solid} solid cells differ from the closed sphere");
    assert!(diff * 1000 < solid, "{diff} cells differ");
}

#[test]
fn dense_sphere_voxelizes_fast() {
    // 81,920 triangles filling a 200^3 grid: every row crosses the surface.
    let (v, f) = icosphere([100.0, 100.0, 100.0], 95.0, 6);
    let m = Mesh::from_indexed(v, f).unwrap();
    let dims = [200, 200, 200];
    let tf = Transform::from_axis_angle([1.0, 2.0, 3.0], 0.4);
    let tf = Transform {
        translation: sub([100.0; 3], tf.apply([100.0; 3])),
        ..tf
    };
    let mut best = f64::INFINITY;
    let mut mask = vec![];
    for _ in 0..3 {
        let t = Instant::now();
        mask = m.voxelize_transformed(&tf, dims, 1.0, [0.0; 3]);
        best = best.min(t.elapsed().as_secs_f64());
    }
    let vox = mask.iter().filter(|s| **s).count() as f64;
    let vol = m.signed_volume();
    println!(
        "dense sphere: {} triangles on 200^3, {vox} cells vs volume {vol:.0} ({:+.3} %), best of 3 {best:.3} s",
        m.triangles().len(),
        100.0 * (vox / vol - 1.0)
    );
    assert!((vox / vol - 1.0).abs() < 2e-3);
}

#[test]
fn sphere_mesh_matches_the_primitive() {
    let dims = [36, 34, 35];
    let (c, r) = ([17.2, 16.7, 17.4], 11.3);
    let (v, f) = icosphere(c, r, 5); // 20,480 triangles
    let m = Mesh::from_indexed(v, f).unwrap();
    assert!(m.edge_report().watertight());
    let sag = sagitta(&m, |p| norm(sub(p, c)), r);
    let prim = [Shape::Sphere {
        center: c,
        radius: r,
    }];
    let shape = [Shape::Mesh {
        mesh: MeshRef::new(m.clone()),
        transform: Transform::IDENTITY,
    }];
    let a = geometry::voxelize(&prim, dims, 1.0, [0.0; 3]);
    let b = geometry::voxelize(&shape, dims, 1.0, [0.0; 3]);
    let solid = a.iter().filter(|s| **s).count();
    let (differ, bad) = compare_masks(&a, &b, dims, |p| {
        let d = norm(sub(p, c));
        d >= r - sag - 1e-9 && d <= r + 1e-9
    });
    println!(
        "sphere: sagitta {sag:.5}, solid {solid}, cells differing {differ} (all within the sagitta band: {})",
        bad == 0
    );
    assert_eq!(bad, 0, "{bad} cells differ away from the surface");
    // Per-cell winding test agrees with the row voxeliser.
    let mut idx = 0;
    for z in 0..dims[2] {
        for y in 0..dims[1] {
            for x in 0..dims[0] {
                let p = [x as f64 + 0.5, y as f64 + 0.5, z as f64 + 0.5];
                assert_eq!(shape[0].contains(p), b[idx], "cell {x} {y} {z}");
                idx += 1;
            }
        }
    }
    // Wall distances on the primitive's links: the mesh hit lies between the sphere and the
    // sphere shrunk by the sagitta, on the same ray.
    let wp = geometry::wall_distance(&prim, 1.0, [0.0; 3]);
    let wm = geometry::wall_distance(&shape, 1.0, [0.0; 3]);
    let (mut n, mut worst, mut sum, mut missed) = (0, 0.0f64, 0.0, 0);
    for (p, d) in links(&a, dims) {
        let Some(tp) = wp(p, d) else { continue };
        let o = [p[0] + 0.5, p[1] + 0.5, p[2] + 0.5];
        let w = sub(o, c);
        let dl = norm(d);
        let u = d.map(|x| x / dl);
        let b2 = dot(w, w) - dot(w, u).powi(2);
        let rs = r - sag;
        if rs * rs <= b2 + 1e-6 {
            continue; // grazing ray, may miss the inscribed polyhedron
        }
        let Some(tm) = wm(p, d) else {
            missed += 1;
            continue;
        };
        let bound = ((r * r - b2).sqrt() - (rs * rs - b2).sqrt()) / dl;
        assert!(
            tm >= tp - 1e-9 && tm <= tp + bound + 1e-9,
            "link {p:?} {d:?}: mesh q {tm}, sphere q {tp}, bound {bound}"
        );
        worst = worst.max((tm - tp).abs());
        sum += (tm - tp).abs();
        n += 1;
    }
    println!(
        "sphere q: {n} links, mean |dq| {:.2e}, max {:.2e}, missed {missed}",
        sum / n as f64,
        worst
    );
    assert_eq!(missed, 0);
    assert!(n > 1000);
}

#[test]
fn rotated_cylinder_mesh_matches_the_primitive() {
    let dims = [40, 38, 36];
    let (r, len) = (7.3, 19.7);
    let (v, f) = cylinder(r, len, 192);
    let m = Mesh::from_indexed(v, f).unwrap();
    assert!(m.edge_report().watertight());
    // Chord midpoints sit at r cos(pi / n) from the axis.
    let sag = r * (1.0 - (std::f64::consts::PI / 192.0).cos());
    let axis = [0.3, -0.5, 0.8];
    // The rotation must carry z onto the axis.
    let an = axis.map(|x| x / norm(axis));
    let tf = Transform {
        translation: [20.1, 18.6, 17.9],
        ..Transform::from_axis_angle(cross([0.0, 0.0, 1.0], an), an[2].acos())
    };
    let z = sub(tf.apply([0.0, 0.0, 1.0]), tf.apply([0.0; 3]));
    assert!(norm(sub(z, an)) < 1e-12);
    let prim = [Shape::Cylinder {
        center: tf.translation,
        axis,
        radius: r,
        length: Some(len),
    }];
    let shape = [Shape::Mesh {
        mesh: MeshRef::new(m.clone()),
        transform: tf,
    }];
    let a = geometry::voxelize(&prim, dims, 1.0, [0.0; 3]);
    let b = geometry::voxelize(&shape, dims, 1.0, [0.0; 3]);
    let local = |p: V3| tf.inverse_apply(p);
    let (differ, bad) = compare_masks(&a, &b, dims, |p| {
        let l = local(p);
        let rad = (l[0] * l[0] + l[1] * l[1]).sqrt();
        (rad >= r - sag - 1e-9 && rad <= r + 1e-9 && l[2].abs() <= 0.5 * len + 1e-9)
            || ((l[2].abs() - 0.5 * len).abs() < 1e-9)
    });
    println!(
        "cylinder: sagitta {sag:.5}, solid {}, cells differing {differ}",
        a.iter().filter(|s| **s).count()
    );
    assert_eq!(bad, 0);
    // Mesh hits lie on the mesh surface: within the sagitta of the analytic side or on a cap.
    let wp = geometry::wall_distance(&prim, 1.0, [0.0; 3]);
    let wm = geometry::wall_distance(&shape, 1.0, [0.0; 3]);
    let (mut n, mut worst) = (0, 0.0f64);
    for (p, d) in links(&a, dims) {
        let (Some(tp), Some(tm)) = (wp(p, d), wm(p, d)) else {
            continue;
        };
        let hit = |t: f64| {
            local([
                p[0] + 0.5 + t * d[0],
                p[1] + 0.5 + t * d[1],
                p[2] + 0.5 + t * d[2],
            ])
        };
        let l = hit(tm);
        let rad = (l[0] * l[0] + l[1] * l[1]).sqrt();
        let on_cap = (l[2].abs() - 0.5 * len).abs() < 1e-9 && rad <= r + 1e-9;
        let on_side = rad >= r - sag - 1e-9 && rad <= r + 1e-9 && l[2].abs() <= 0.5 * len + 1e-9;
        assert!(on_cap || on_side, "hit {l:?} off the surface");
        assert!(
            tm >= tp - 1e-9,
            "mesh hit before the circumscribed cylinder"
        );
        worst = worst.max(tm - tp);
        n += 1;
    }
    println!("cylinder q: {n} links, max dq {worst:.2e}");
    assert!(n > 1000);
}

#[test]
fn transform_round_trip_and_json() {
    let tf = Transform {
        translation: [1.5, -2.0, 0.25],
        scale: 2.5,
        ..Transform::from_axis_angle([0.2, 1.0, -0.4], 1.1)
    };
    for p in [[0.0, 0.0, 0.0], [1.0, 2.0, 3.0], [-4.0, 0.5, 9.0]] {
        let back = tf.inverse_apply(tf.apply(p));
        assert!(norm(sub(back, p)) < 1e-12);
        let back2 = tf.inverse().apply(tf.apply(p));
        assert!(norm(sub(back2, p)) < 1e-12);
        let id = tf.inverse().then_after(&tf).apply(p);
        assert!(norm(sub(id, p)) < 1e-12);
    }
    // A transformed mesh voxelises like the mesh built from transformed vertices.
    let (v, f) = cylinder(1.0, 3.0, 48);
    let m = Mesh::from_indexed(v.clone(), f.clone()).unwrap();
    let tf = Transform {
        translation: [12.3, 11.7, 12.9],
        scale: 3.1,
        ..Transform::from_axis_angle([1.0, 0.4, 0.2], 0.7)
    };
    let moved = Mesh::from_indexed(v.iter().map(|p| tf.apply(*p)).collect(), f).unwrap();
    let dims = [26, 25, 27];
    let a = m.voxelize_transformed(&tf, dims, 1.0, [0.0; 3]);
    let b = moved.voxelize_transformed(&Transform::IDENTITY, dims, 1.0, [0.0; 3]);
    let diff = a.iter().zip(&b).filter(|(x, y)| x != y).count();
    assert!(diff <= 2, "{diff} cells differ between the two placements");
    assert!(a.iter().filter(|s| **s).count() > 200);
    // Wall distance through the transform equals the one on the moved mesh.
    let wa = mesh::wall_distance(&m, &tf, 1.0, [0.0; 3]);
    let wb = mesh::wall_distance(&moved, &Transform::IDENTITY, 1.0, [0.0; 3]);
    let mut n = 0;
    for (p, d) in links(&b, dims) {
        match (wa(p, d), wb(p, d)) {
            (Some(x), Some(y)) => {
                assert!((x - y).abs() < 1e-9);
                n += 1
            }
            (None, None) => {}
            other => panic!("{other:?} at {p:?} {d:?}"),
        }
    }
    assert!(n > 100);
    // JSON: axis-angle in, quaternion out, same mask after a round trip.
    let json = serde_json::json!({
        "type": "mesh",
        "mesh": {"vertices": v, "triangles": m.triangles()},
        "transform": {"axis": [1.0, 0.4, 0.2], "angle_deg": 0.7f64.to_degrees(),
                      "translation": [12.3, 11.7, 12.9], "scale": 3.1}
    });
    let s: Shape = serde_json::from_value(json).unwrap();
    let Shape::Mesh { transform, .. } = &s else {
        panic!()
    };
    for (x, y) in transform.rotation.iter().zip(&tf.rotation) {
        assert!((x - y).abs() < 1e-12);
    }
    let text = serde_json::to_string(&s).unwrap();
    let s2: Shape = serde_json::from_str(&text).unwrap();
    assert_eq!(s, s2);
    let c = geometry::voxelize(&[s2], dims, 1.0, [0.0; 3]);
    assert_eq!(c.iter().zip(&a).filter(|(x, y)| x != y).count(), 0);
    // Identity by default, path form for files.
    let s3: Shape = serde_json::from_str(
        r#"{"type":"mesh","mesh":{"stl_ascii":"solid t\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 1 0 0\nvertex 0 1 0\nendloop\nendfacet\nendsolid t\n"}}"#,
    )
    .unwrap();
    let Shape::Mesh { transform, .. } = &s3 else {
        panic!()
    };
    assert_eq!(*transform, Transform::IDENTITY);
    assert!(
        serde_json::from_str::<Shape>(r#"{"type":"mesh","mesh":{"path":"/no/such.stl"}}"#).is_err()
    );
}

#[test]
fn prop5_voxelizes_with_its_volume() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../docs/generative/prop5/prop5.stl"
    );
    let t = Instant::now();
    let m = Mesh::from_stl_path(path).unwrap();
    let load = t.elapsed().as_secs_f64();
    let (lo, hi) = m.bbox();
    let rep = m.edge_report();
    let vol = m.signed_volume();
    println!(
        "prop5: {} triangles, {} vertices, bbox {lo:?} to {hi:?}, edges {rep:?}, signed volume {vol:.1} mm^3, area {:.0} mm^2, load {load:.2} s",
        m.triangles().len(),
        m.vertices().len(),
        m.area()
    );
    assert!(m.triangles().len() > 46_000 && m.triangles().len() <= 46_584);
    assert!((hi[0] - 65.87).abs() < 0.1 && (lo[0] + 65.87).abs() < 0.1);
    // 200^3 cells over the bounding box with a small margin.
    let n = 200;
    let ext = (0..3).map(|a| hi[a] - lo[a]).fold(0.0, f64::max);
    let h = ext * 1.04 / n as f64;
    let origin = [0, 1, 2].map(|a| 0.5 * (lo[a] + hi[a]) - 0.5 * n as f64 * h);
    let dims = [n, n, n];
    let tf = Transform::IDENTITY;
    let mut best = f64::INFINITY;
    let mut mask = vec![];
    for _ in 0..3 {
        let t = Instant::now();
        mask = m.voxelize_transformed(&tf, dims, h, origin);
        best = best.min(t.elapsed().as_secs_f64());
    }
    let cells = mask.iter().filter(|s| **s).count();
    let vox = cells as f64 * h * h * h;
    println!(
        "prop5 on 200^3 (h {h:.4} mm): {cells} solid cells, {vox:.1} mm^3 vs mesh {vol:.1} mm^3 ({:+.2} %), voxelize best of 3 {:.3} s",
        100.0 * (vox / vol - 1.0),
        best
    );
    assert!((vox / vol - 1.0).abs() < 0.03);
    // Finer cells converge on the mesh volume (the blades are under 3 mm thick).
    let hf = 0.2;
    let fd = [0, 1, 2].map(|a| ((hi[a] - lo[a]) / hf).ceil() as usize + 4);
    let fo = [0, 1, 2].map(|a| lo[a] - 2.0 * hf);
    let t = Instant::now();
    let fine = m.voxelize_transformed(&tf, fd, hf, fo);
    let tf_s = t.elapsed().as_secs_f64();
    let fv = fine.iter().filter(|s| **s).count() as f64 * hf * hf * hf;
    println!(
        "prop5 at h {hf} mm ({fd:?} cells): {fv:.1} mm^3 ({:+.2} %), {tf_s:.3} s",
        100.0 * (fv / vol - 1.0)
    );
    assert!((fv / vol - 1.0).abs() < 0.01);
    // Spot check against the per-cell winding number on a stride of cells.
    let (mut checked, mut differ) = (0, 0);
    for idx in (0..mask.len()).step_by(997) {
        let p = [
            origin[0] + ((idx % n) as f64 + 0.5) * h,
            origin[1] + (((idx / n) % n) as f64 + 0.5) * h,
            origin[2] + ((idx / (n * n)) as f64 + 0.5) * h,
        ];
        checked += 1;
        if m.contains(p) != mask[idx] {
            differ += 1;
        }
    }
    println!("prop5 spot check: {differ} of {checked} cells differ from the winding number");
    assert!(differ <= checked / 2000 + 1);
    // Spinning: a rotated copy keeps its volume.
    let spun = Transform::from_axis_angle([0.0, 0.0, 1.0], 0.37);
    let t = Instant::now();
    let rot = m.voxelize_transformed(&spun, dims, h, origin);
    let tr = t.elapsed().as_secs_f64();
    let rc = rot.iter().filter(|s| **s).count() as f64 * h * h * h;
    println!(
        "prop5 rotated 0.37 rad: {rc:.1} mm^3 ({:+.2} %), {tr:.3} s",
        100.0 * (rc / vol - 1.0)
    );
    assert!((rc / vol - 1.0).abs() < 0.03);
}

/// Sphere drag with the sphere from a mesh against the primitive (as in the validation
/// example's sphere, smaller). Slow: `cargo test --release -p viaform-fluid --test mesh -- --ignored`.
#[test]
#[ignore]
fn sphere_drag_mesh_equals_primitive() {
    let d = 10usize;
    let (re, u) = (20.0, 0.05);
    let df = d as f64;
    let dims = [12 * d, 8 * d, 8 * d];
    let nu = u * df / re;
    let c = [4.0 * df, 4.0 * df, 4.0 * df];
    let run = |shape: Shape| {
        let mut s = Solver::new(Config {
            dims,
            tau: 3.0 * nu + 0.5,
            collision: Collision::Regularized,
            smagorinsky: None,
            body_force: [0.0; 3],
            faces: [
                Face::Velocity {
                    velocity: [u, 0.0, 0.0],
                    profile: Profile::Uniform,
                },
                Face::Pressure { density: 1.0 },
                Face::Slip,
                Face::Slip,
                Face::Slip,
                Face::Slip,
            ],
        })
        .unwrap();
        let shapes = [shape];
        let mask = geometry::voxelize(&shapes, dims, 1.0, [0.0; 3]);
        s.set_solid_mask(&mask).unwrap();
        s.set_wall_distance(geometry::wall_distance(&shapes, 1.0, [0.0; 3]));
        s.set_sponge(d, 0.1);
        s.init(|_, _, _| (1.0, [u, 0.0, 0.0]));
        s.run(6000);
        let mut f = 0.0;
        for _ in 0..200 {
            s.step();
            f += s.force()[0] / 200.0;
        }
        (
            f / (0.5 * u * u * std::f64::consts::PI * df * df / 4.0),
            mask,
        )
    };
    let (v, f) = icosphere(c, 0.5 * df, 5);
    let t = Instant::now();
    let (cp, mp) = run(Shape::Sphere {
        center: c,
        radius: 0.5 * df,
    });
    let (cm, mm) = run(Shape::Mesh {
        mesh: MeshRef::new(Mesh::from_indexed(v, f).unwrap()),
        transform: Transform::IDENTITY,
    });
    let differ = mp.iter().zip(&mm).filter(|(a, b)| a != b).count();
    println!(
        "sphere drag D = {d}, Re {re}: primitive cD {cp:.4}, mesh cD {cm:.4} ({:+.3} %), mask cells differing {differ}, {:.0} s",
        100.0 * (cm / cp - 1.0),
        t.elapsed().as_secs_f64()
    );
    assert!((cm / cp - 1.0).abs() < 0.01);
}

#[test]
fn reload_keeps_the_triangle_order() {
    // Triangles in a scrambled order with inward normals: loading flips them but keeps their
    // order, and a JSON or STL round trip gives the same mesh back.
    let (v, f) = icosphere([0.3, -0.2, 0.1], 1.5, 3);
    let mut tris: Vec<[u32; 3]> = f.iter().map(|t| [t[0], t[2], t[1]]).collect();
    let n = tris.len();
    for i in 0..n {
        tris.swap(i, (i * 7919 + 13) % n);
    }
    let m = Mesh::from_indexed(v.clone(), tris.clone()).unwrap();
    assert!(m.was_flipped());
    let expect: Vec<[u32; 3]> = tris.iter().map(|t| [t[0], t[2], t[1]]).collect();
    assert_eq!(m.triangles(), &expect[..], "load order");
    let r = MeshRef::new(m.clone());
    let text = serde_json::to_string(&r).unwrap();
    let back: MeshRef = serde_json::from_str(&text).unwrap();
    assert_eq!(back.mesh.vertices(), m.vertices());
    assert_eq!(back.mesh.triangles(), m.triangles());
    assert_eq!(serde_json::to_string(&back).unwrap(), text, "JSON reload");
    // STL: soup order is file order, and a second round trip is the identity.
    let a = Mesh::from_stl_bytes(&mesh::to_binary_stl(&m)).unwrap();
    let b = Mesh::from_stl_bytes(&mesh::to_binary_stl(&a)).unwrap();
    assert_eq!(a.triangles().len(), n);
    assert_eq!(a.vertices(), b.vertices());
    assert_eq!(a.triangles(), b.triangles());
    // Same answers as before the reload.
    for p in [[0.3, -0.2, 0.1], [1.0, 0.9, 0.0], [2.0, 0.0, 0.0]] {
        assert_eq!(m.contains(p), back.mesh.contains(p));
        assert_eq!(m.winding_number(p).to_bits(), back.mesh.winding_number(p).to_bits());
    }
}
