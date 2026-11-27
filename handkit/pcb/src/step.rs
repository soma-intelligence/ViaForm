//! 3D export of the populated board as boxes: an AP214 STEP file (one manifold solid per box,
//! planar faces) and a binary STL. Frame: x right, y toward the board's top edge (board y
//! negated), z up out of the top copper face; the board spans z = -1.6 .. 0.

use crate::design;
use std::fmt::Write;

pub const THICKNESS: f64 = 1.6;

#[derive(Clone, Debug)]
pub struct Box3 {
    pub name: String,
    pub min: [f64; 3],
    pub max: [f64; 3],
    pub color: String,
}

fn b(name: &str, x0: f64, y0: f64, x1: f64, y1: f64, z0: f64, z1: f64, color: &str) -> Box3 {
    // Board (x, y down) to STEP (x, y up).
    Box3 { name: name.into(), min: [x0.min(x1), -y0.max(y1), z0], max: [x0.max(x1), -y0.min(y1), z1], color: color.into() }
}

/// Board plate plus one or more boxes per part (the Pico is two sockets and its board).
pub fn boxes() -> Vec<Box3> {
    let mut v = vec![b("BOARD", 0.0, 0.0, design::BOARD_W, design::BOARD_H, -THICKNESS, 0.0, "#1d5a32")];
    for x in design::bodies() {
        let (x0, y0, x1, y1) = (x.cx - x.w / 2.0, x.cy - x.h / 2.0, x.cx + x.w / 2.0, x.cy + x.h / 2.0);
        if x.reference == "U1" {
            for dy in [-8.89, 8.89] {
                v.push(b("U1_SOCKET", x0 + 0.3, x.cy + dy - 1.25, x1 - 0.3, x.cy + dy + 1.25, 0.0, 8.5, "#222222"));
            }
            v.push(b("U1_PICO2", x0, y0, x1, y1, 8.5, 9.5, "#1f6f3f"));
            v.push(b("U1_USB", x0 - 1.3, x.cy - 4.0, x0 + 4.0, x.cy + 4.0, 9.5, 12.3, "#c0c0c0"));
            v.push(b("U1_RP2350", x.cx - 3.5 + 4.0, x.cy - 3.5, x.cx + 3.5 + 4.0, x.cy + 3.5, 9.5, 10.4, "#111111"));
            continue;
        }
        let (z0, z1) = if x.bottom { (-THICKNESS - x.part.height, -THICKNESS) } else { (0.0, x.part.height) };
        v.push(b(&x.reference, x0, y0, x1, y1, z0, z1, x.part.color));
    }
    let (x0, y0, x1, _) = design::BUCK_AREA;
    v.push(b("U5_MODULE", x0, y0 + 2.5, x1, y0 + 19.5, 0.0, 4.0, "#1a2a6b"));
    v
}

struct W {
    o: String,
    n: usize,
}

impl W {
    fn e(&mut self, s: String) -> usize {
        self.n += 1;
        let _ = writeln!(self.o, "#{}={};", self.n, s);
        self.n
    }
}

fn f(v: f64) -> String {
    let s = format!("{v:.4}");
    let s = s.trim_end_matches('0').to_string();
    if s.ends_with('.') { s } else if s.contains('.') { s } else { format!("{s}.") }
}

/// AP214 STEP text of the boxes.
pub fn step(boxes: &[Box3]) -> String {
    let mut w = W { o: String::new(), n: 0 };
    let appctx = w.e("APPLICATION_CONTEXT('automotive_design')".into());
    w.e(format!("APPLICATION_PROTOCOL_DEFINITION('international standard','automotive_design',2000,#{appctx})"));
    let pctx = w.e(format!("PRODUCT_CONTEXT('',#{appctx},'mechanical')"));
    let prod = w.e(format!("PRODUCT('handkit-carrier','HandKit carrier board, populated (boxes)','',(#{pctx}))"));
    let pdf = w.e(format!("PRODUCT_DEFINITION_FORMATION('','',#{prod})"));
    let pdctx = w.e(format!("PRODUCT_DEFINITION_CONTEXT('part definition',#{appctx},'design')"));
    let pd = w.e(format!("PRODUCT_DEFINITION('design','',#{pdf},#{pdctx})"));
    let pds = w.e(format!("PRODUCT_DEFINITION_SHAPE('','',#{pd})"));
    let lu = w.e("(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.))".into());
    let au = w.e("(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.))".into());
    let su = w.e("(NAMED_UNIT(*)SI_UNIT($,.STERADIAN.)SOLID_ANGLE_UNIT())".into());
    let unc = w.e(format!("UNCERTAINTY_MEASURE_WITH_UNIT(LENGTH_MEASURE(1.E-07),#{lu},'distance_accuracy_value','confusion accuracy')"));
    let ctx = w.e(format!(
        "(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT((#{unc}))GLOBAL_UNIT_ASSIGNED_CONTEXT((#{lu},#{au},#{su}))REPRESENTATION_CONTEXT('Context #1','3D Context with UNIT and UNCERTAINTY'))"
    ));
    let mut dirs = std::collections::BTreeMap::new();
    let mut dir = |w: &mut W, d: [i32; 3]| -> usize { *dirs.entry(d).or_insert_with(|| w.e(format!("DIRECTION('',({}.,{}.,{}.))", d[0], d[1], d[2]))) };
    let o = w.e("CARTESIAN_POINT('',(0.,0.,0.))".into());
    let z = dir(&mut w, [0, 0, 1]);
    let x = dir(&mut w, [1, 0, 0]);
    let origin = w.e(format!("AXIS2_PLACEMENT_3D('',#{o},#{z},#{x})"));
    let mut solids = vec![];
    // Faces as vertex index loops, counterclockwise seen from outside; outward normal; a
    // reference direction in the face.
    let faces: [([usize; 4], [i32; 3], [i32; 3]); 6] = [
        ([4, 5, 7, 6], [0, 0, 1], [1, 0, 0]),
        ([0, 2, 3, 1], [0, 0, -1], [1, 0, 0]),
        ([0, 1, 5, 4], [0, -1, 0], [1, 0, 0]),
        ([2, 6, 7, 3], [0, 1, 0], [1, 0, 0]),
        ([0, 4, 6, 2], [-1, 0, 0], [0, 1, 0]),
        ([1, 3, 7, 5], [1, 0, 0], [0, 1, 0]),
    ];
    for bx in boxes {
        let corner = |i: usize| -> [f64; 3] {
            [if i & 1 != 0 { bx.max[0] } else { bx.min[0] }, if i & 2 != 0 { bx.max[1] } else { bx.min[1] }, if i & 4 != 0 { bx.max[2] } else { bx.min[2] }]
        };
        let mut vp = [0usize; 8];
        let mut cp = [0usize; 8];
        for i in 0..8 {
            let c = corner(i);
            cp[i] = w.e(format!("CARTESIAN_POINT('',({},{},{}))", f(c[0]), f(c[1]), f(c[2])));
            vp[i] = w.e(format!("VERTEX_POINT('',#{})", cp[i]));
        }
        let mut edges: std::collections::BTreeMap<(usize, usize), usize> = std::collections::BTreeMap::new();
        let mut face_ids = vec![];
        for (loop_, n, r) in faces {
            let mut oes = vec![];
            for k in 0..4 {
                let (a, c) = (loop_[k], loop_[(k + 1) % 4]);
                let key = (a.min(c), a.max(c));
                let id = match edges.get(&key) {
                    Some(id) => *id,
                    None => {
                        let (p0, p1) = (corner(key.0), corner(key.1));
                        let d = [(p1[0] - p0[0]).signum() as i32, (p1[1] - p0[1]).signum() as i32, (p1[2] - p0[2]).signum() as i32];
                        let len = ((p1[0] - p0[0]).powi(2) + (p1[1] - p0[1]).powi(2) + (p1[2] - p0[2]).powi(2)).sqrt();
                        let dd = dir(&mut w, d);
                        let vec = w.e(format!("VECTOR('',#{dd},{})", f(len)));
                        let line = w.e(format!("LINE('',#{},#{vec})", cp[key.0]));
                        let ec = w.e(format!("EDGE_CURVE('',#{},#{},#{line},.T.)", vp[key.0], vp[key.1]));
                        edges.insert(key, ec);
                        ec
                    }
                };
                let sense = if a < c { ".T." } else { ".F." };
                oes.push(w.e(format!("ORIENTED_EDGE('',*,*,#{id},{sense})")));
            }
            let el = w.e(format!("EDGE_LOOP('',({}))", oes.iter().map(|i| format!("#{i}")).collect::<Vec<_>>().join(",")));
            let fb = w.e(format!("FACE_OUTER_BOUND('',#{el},.T.)"));
            let nd = dir(&mut w, n);
            let rd = dir(&mut w, r);
            let ax = w.e(format!("AXIS2_PLACEMENT_3D('',#{},#{nd},#{rd})", cp[loop_[0]]));
            let pl = w.e(format!("PLANE('',#{ax})"));
            face_ids.push(w.e(format!("ADVANCED_FACE('',(#{fb}),#{pl},.T.)")));
        }
        let shell = w.e(format!("CLOSED_SHELL('',({}))", face_ids.iter().map(|i| format!("#{i}")).collect::<Vec<_>>().join(",")));
        solids.push(w.e(format!("MANIFOLD_SOLID_BREP('{}',#{shell})", bx.name.replace('\'', ""))));
    }
    let rep = w.e(format!("ADVANCED_BREP_SHAPE_REPRESENTATION('handkit-carrier',(#{origin},{}),#{ctx})", solids.iter().map(|i| format!("#{i}")).collect::<Vec<_>>().join(",")));
    w.e(format!("SHAPE_DEFINITION_REPRESENTATION(#{pds},#{rep})"));
    let mut out = String::new();
    out.push_str("ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION(('HandKit carrier board, populated, parts as boxes'),'2;1');\n");
    out.push_str("FILE_NAME('handkit-carrier.step','2026-11-26T00:00:00',(''),(''),'ViaForm handkit-pcb','ViaForm','');\n");
    out.push_str("FILE_SCHEMA(('AUTOMOTIVE_DESIGN { 1 0 10303 214 1 1 1 1 }'));\nENDSEC;\nDATA;\n");
    out.push_str(&w.o);
    out.push_str("ENDSEC;\nEND-ISO-10303-21;\n");
    out
}

/// Binary STL of the boxes (12 triangles each, outward normals).
pub fn stl(boxes: &[Box3]) -> Vec<u8> {
    let mut tris: Vec<([f32; 3], [[f32; 3]; 3])> = vec![];
    let quads: [([usize; 4], [f32; 3]); 6] = [
        ([4, 5, 7, 6], [0., 0., 1.]),
        ([0, 2, 3, 1], [0., 0., -1.]),
        ([0, 1, 5, 4], [0., -1., 0.]),
        ([2, 6, 7, 3], [0., 1., 0.]),
        ([0, 4, 6, 2], [-1., 0., 0.]),
        ([1, 3, 7, 5], [1., 0., 0.]),
    ];
    for bx in boxes {
        let c = |i: usize| -> [f32; 3] {
            [(if i & 1 != 0 { bx.max[0] } else { bx.min[0] }) as f32, (if i & 2 != 0 { bx.max[1] } else { bx.min[1] }) as f32, (if i & 4 != 0 { bx.max[2] } else { bx.min[2] }) as f32]
        };
        for (q, n) in quads {
            tris.push((n, [c(q[0]), c(q[1]), c(q[2])]));
            tris.push((n, [c(q[0]), c(q[2]), c(q[3])]));
        }
    }
    let mut out = vec![0u8; 80];
    let head = b"HandKit carrier board, populated, boxes, mm (ViaForm handkit-pcb)";
    out[..head.len()].copy_from_slice(head);
    out.extend_from_slice(&(tris.len() as u32).to_le_bytes());
    for (n, t) in tris {
        for v in n.iter().chain(t.iter().flatten()) {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out.extend_from_slice(&[0, 0]);
    }
    out
}
