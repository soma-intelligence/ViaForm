//! The 3D scene flattened to `f32` buffers a GPU takes as they are (Metal in the Swift apps,
//! WebGL in the Electron app).

use solidcraft_engine::Session;
use solidcraft_engine::render::{Camera, Rgb, Scene, SceneLine};
use solidcraft_engine::view;

/// One body's triangles and B-rep edges.
pub struct FlatMesh {
    /// The body this mesh draws.
    pub body: String,
    pub positions: Vec<f32>,
    pub normals: Vec<f32>,
    pub indices: Vec<u32>,
    /// B-rep face index per triangle.
    pub tri_face: Vec<u32>,
    /// B-rep edges (seams left out) as one point list, `edge_offsets[i]..edge_offsets[i + 1]`.
    pub edge_points: Vec<f32>,
    pub edge_offsets: Vec<u32>,
    pub color: [f32; 4],
}

/// One polyline (an edge, a sketch curve, an axis or a grid line).
pub struct FlatLine {
    pub points: Vec<f32>,
    pub color: [f32; 4],
    pub width: f32,
    pub on_top: bool,
}

pub struct FlatScene {
    pub meshes: Vec<FlatMesh>,
    pub lines: Vec<FlatLine>,
    pub grid: Vec<FlatLine>,
    pub radius: f32,
    /// Background gradient: top RGBA then bottom RGBA (all zero when the scene has none).
    pub background: [f32; 8],
}

/// A polyline's identity: its points' bits, to match the engine's copy of a mesh edge.
macro_rules! line_key {
    ($points:expr) => {
        $points.iter().flat_map(|p| [p.x.to_bits(), p.y.to_bits(), p.z.to_bits()]).collect::<Vec<u64>>()
    };
}

fn rgba(c: Rgb, a: f32) -> [f32; 4] {
    let [r, g, b] = c.f();
    [r as f32, g as f32, b as f32, a]
}

fn edges(m: &solidcraft_engine::geom::Mesh) -> (Vec<f32>, Vec<u32>) {
    let mut points = Vec::new();
    let mut offsets = vec![0u32];
    // An imported triangle mesh outlines every crease of its facets: a printed part from
    // marching cubes drew as a spray of short black strokes. Keep its sharp creases (70 deg
    // or more between the two triangles) and open borders only, as Fusion shows a mesh body.
    // Creases on a scanned or grown surface come in short broken runs; a run shorter than 3 %
    // of the body's size (at least 2 mm) is facet noise, not a feature line.
    let sharp = if m.display_only_edges { Some(crease_filter(m)) } else { None };
    let min_run = if m.display_only_edges { min_run_length(m) } else { 0.0 };
    let mut push = |run: &[[f32; 3]], points: &mut Vec<f32>, offsets: &mut Vec<u32>| {
        let length: f32 = run.windows(2).map(|w| ((w[1][0] - w[0][0]).powi(2) + (w[1][1] - w[0][1]).powi(2) + (w[1][2] - w[0][2]).powi(2)).sqrt()).sum();
        if run.len() >= 2 && length >= min_run {
            points.extend(run.iter().flatten());
            offsets.push((points.len() / 3) as u32);
        }
    };
    for (i, e) in m.edges.iter().enumerate() {
        if m.seams.get(i).copied().unwrap_or(false) {
            continue;
        }
        let pts: Vec<[f32; 3]> = e.iter().map(|p| [p.x as f32, p.y as f32, p.z as f32]).collect();
        match &sharp {
            None => push(&pts, &mut points, &mut offsets),
            Some(keep) => {
                let mut run: Vec<[f32; 3]> = Vec::new();
                for w in e.windows(2) {
                    if keep([w[0].x, w[0].y, w[0].z], [w[1].x, w[1].y, w[1].z]) {
                        if run.is_empty() {
                            run.push([w[0].x as f32, w[0].y as f32, w[0].z as f32]);
                        }
                        run.push([w[1].x as f32, w[1].y as f32, w[1].z as f32]);
                    } else {
                        push(&run, &mut points, &mut offsets);
                        run.clear();
                    }
                }
                push(&run, &mut points, &mut offsets);
            }
        }
    }
    (points, offsets)
}

/// The shortest crease run worth drawing on a triangle mesh body, mm.
fn min_run_length(m: &solidcraft_engine::geom::Mesh) -> f32 {
    let (mut lo, mut hi) = ([f64::MAX; 3], [f64::MIN; 3]);
    for p in &m.positions {
        for (i, v) in [p.x, p.y, p.z].into_iter().enumerate() {
            lo[i] = lo[i].min(v);
            hi[i] = hi[i].max(v);
        }
    }
    let diag = (0..3).map(|i| (hi[i] - lo[i]).max(0.0).powi(2)).sum::<f64>().sqrt();
    (diag * 0.03).max(2.0) as f32
}

/// For a triangle mesh: whether the segment `a`-`b` is a border or a crease of at least
/// 70 degrees. Segments not found among the triangle edges are kept.
fn crease_filter(m: &solidcraft_engine::geom::Mesh) -> impl Fn([f64; 3], [f64; 3]) -> bool {
    use std::collections::HashMap;
    let scale = 1.0e4;
    let key = move |p: [f64; 3]| ((p[0] * scale).round() as i64, (p[1] * scale).round() as i64, (p[2] * scale).round() as i64);
    let mut faces: HashMap<((i64, i64, i64), (i64, i64, i64)), Vec<[f64; 3]>> = HashMap::new();
    for t in &m.triangles {
        let v = |i: u32| {
            let p = m.positions[i as usize];
            [p.x, p.y, p.z]
        };
        let [a, b, c] = [v(t[0]), v(t[1]), v(t[2])];
        let (u, w) = ([b[0] - a[0], b[1] - a[1], b[2] - a[2]], [c[0] - a[0], c[1] - a[1], c[2] - a[2]]);
        let n = [u[1] * w[2] - u[2] * w[1], u[2] * w[0] - u[0] * w[2], u[0] * w[1] - u[1] * w[0]];
        let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        if len <= 0.0 {
            continue;
        }
        let n = [n[0] / len, n[1] / len, n[2] / len];
        for (p, q) in [(a, b), (b, c), (c, a)] {
            let (kp, kq) = (key(p), key(q));
            let k = if kp < kq { (kp, kq) } else { (kq, kp) };
            faces.entry(k).or_default().push(n);
        }
    }
    let cos_limit = 70f64.to_radians().cos();
    move |p, q| {
        let (kp, kq) = (key(p), key(q));
        let k = if kp < kq { (kp, kq) } else { (kq, kp) };
        match faces.get(&k) {
            None => true,
            Some(ns) if ns.len() < 2 => true,
            Some(ns) => ns[0][0] * ns[1][0] + ns[0][1] * ns[1][1] + ns[0][2] * ns[1][2] <= cos_limit,
        }
    }
}

fn line(l: &SceneLine) -> FlatLine {
    FlatLine {
        points: l.points.iter().flat_map(|p| [p.x as f32, p.y as f32, p.z as f32]).collect(),
        color: rgba(l.color, l.alpha),
        width: l.width as f32,
        on_top: l.on_top,
    }
}

/// The edges of a mesh, kept while the engine keeps the mesh: an imported print plate has
/// millions of triangles, and the crease filter ran again on every camera move.
fn cached_edges(mesh: &std::sync::Arc<solidcraft_engine::geom::Mesh>) -> std::sync::Arc<(Vec<f32>, Vec<u32>)> {
    use std::sync::{Arc, Mutex, Weak};
    type Entry = (Weak<solidcraft_engine::geom::Mesh>, Arc<(Vec<f32>, Vec<u32>)>);
    static CACHE: Mutex<Vec<Entry>> = Mutex::new(Vec::new());
    // Small meshes are cheap; only the big ones are worth holding.
    if mesh.triangles.len() < 20_000 {
        return Arc::new(edges(mesh));
    }
    if let Ok(mut cache) = CACHE.lock() {
        cache.retain(|(w, _)| w.strong_count() > 0);
        if let Some((_, e)) = cache.iter().find(|(w, _)| std::ptr::eq(w.as_ptr(), Arc::as_ptr(mesh))) {
            return Arc::clone(e);
        }
        let e = Arc::new(edges(mesh));
        cache.push((Arc::downgrade(mesh), Arc::clone(&e)));
        return e;
    }
    Arc::new(edges(mesh))
}

fn flatten(scene: &Scene, names: Vec<String>, with_meshes: bool) -> FlatScene {
    let meshes: Vec<FlatMesh> = scene
        .meshes
        .iter()
        .enumerate()
        .map(|(i, m)| {
            let e = cached_edges(&m.mesh);
            let (edge_points, edge_offsets) = (e.0.clone(), e.1.clone());
            if !with_meshes {
                return FlatMesh {
                    body: names.get(i).cloned().unwrap_or_default(),
                    positions: vec![],
                    normals: vec![],
                    indices: vec![],
                    tri_face: vec![],
                    edge_points,
                    edge_offsets,
                    color: rgba(m.color, m.alpha() as f32),
                };
            }
            FlatMesh {
                body: names.get(i).cloned().unwrap_or_default(),
                positions: m.mesh.positions.iter().flat_map(|p| [p.x as f32, p.y as f32, p.z as f32]).collect(),
                normals: m.mesh.normals.iter().flat_map(|n| [n.x as f32, n.y as f32, n.z as f32]).collect(),
                indices: m.mesh.triangles.iter().flatten().copied().collect(),
                tri_face: m.mesh.tri_face.clone(),
                edge_points,
                edge_offsets,
                color: rgba(m.color, m.alpha() as f32),
            }
        })
        .collect();
    let mut background = [0.0; 8];
    if let Some((top, bottom)) = scene.background {
        background[..4].copy_from_slice(&rgba(top, 1.0));
        background[4..].copy_from_slice(&rgba(bottom, 1.0));
    }
    // The engine also draws every mesh edge as a scene line. For an imported triangle mesh,
    // swap those for the filtered runs above, so the view and the pick list show the same lines.
    let raw: std::collections::HashSet<Vec<u64>> = scene
        .meshes
        .iter()
        .filter(|m| m.mesh.display_only_edges)
        .flat_map(|m| m.mesh.edges.iter().map(|e| line_key!(e)))
        .collect();
    let mut lines: Vec<FlatLine> = Vec::with_capacity(scene.lines.len());
    let mut edge_style: Option<(Rgb, f32, f64)> = None;
    for l in &scene.lines {
        if !raw.is_empty() && raw.contains(&line_key!(l.points)) {
            edge_style.get_or_insert((l.color, l.alpha, l.width));
            continue;
        }
        lines.push(line(l));
    }
    if let Some((color, alpha, width)) = edge_style {
        for m in meshes.iter().zip(scene.meshes.iter()).filter(|(_, sm)| sm.mesh.display_only_edges).map(|(m, _)| m) {
            for w in m.edge_offsets.windows(2) {
                let (a, b) = (w[0] as usize * 3, w[1] as usize * 3);
                lines.push(FlatLine { points: m.edge_points[a..b].to_vec(), color: rgba(color, alpha), width: width as f32, on_top: false });
            }
        }
    }
    FlatScene {
        meshes,
        lines,
        grid: scene.grid.iter().map(line).collect(),
        radius: scene.radius as f32,
        background,
    }
}

/// The scene seen from `camera` (the home view when `None`). The scene lists visible bodies in
/// model order, so each mesh carries the name of the body it draws. A model the engine cannot
/// evaluate gives an empty scene, so the views stay up while the error shows elsewhere.
pub fn build(s: &Session, camera: Option<Camera>) -> FlatScene {
    build_with(s, camera, true)
}

/// The camera-dependent part only (grid, axes, edge lines, radius): the meshes come back
/// without their vertex buffers, which a camera move does not change.
pub fn build_guides(s: &Session, camera: Option<Camera>) -> FlatScene {
    build_with(s, camera, false)
}

fn build_with(s: &Session, camera: Option<Camera>, with_meshes: bool) -> FlatScene {
    let built = (|| {
        let cam = match camera {
            Some(c) => c,
            None => view::home_camera(s)?,
        };
        let scene = view::scene(s, &cam)?;
        let state = s.world_state()?;
        let names = state.bodies.iter().filter(|b| s.body_visible(&b.name)).map(|b| b.name.clone()).collect();
        Ok::<_, solidcraft_engine::EngineError>(flatten(&scene, names, with_meshes))
    })();
    built.unwrap_or_else(|_| FlatScene { meshes: vec![], lines: vec![], grid: vec![], radius: 1.0, background: [0.0; 8] })
}
