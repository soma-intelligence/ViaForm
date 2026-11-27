//! Writers: binary STL, 3MF (one or many objects, deflated), glTF binary (GLB) with materials,
//! OBJ with MTL, PNG and small helpers.

use std::fmt::Write as _;
use std::io::Write as _;
use std::path::Path;

use serde_json::{Value, json};

use crate::geom::*;
use crate::mesh::TriMesh;

pub fn write(path: &Path, bytes: &[u8]) {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d).unwrap();
    }
    std::fs::write(path, bytes).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
}

pub fn stl(m: &TriMesh, name: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(84 + 50 * m.f.len());
    let mut head = [b' '; 80];
    let label = format!("HandKit {name}");
    for (i, b) in label.bytes().take(80).enumerate() {
        head[i] = b;
    }
    out.extend_from_slice(&head);
    out.extend_from_slice(&(m.f.len() as u32).to_le_bytes());
    for t in &m.f {
        let (a, b, c) = (m.v[t[0] as usize], m.v[t[1] as usize], m.v[t[2] as usize]);
        let n = unit(cross(sub(b, a), sub(c, a)));
        for v in [n, a, b, c] {
            for x in v {
                out.extend_from_slice(&(x as f32).to_le_bytes());
            }
        }
        out.extend_from_slice(&[0, 0]);
    }
    out
}

/// Reads a binary STL (for round trips).
pub fn read_stl(bytes: &[u8]) -> TriMesh {
    let n = u32::from_le_bytes(bytes[80..84].try_into().unwrap()) as usize;
    let mut m = TriMesh::default();
    let mut map: crate::mesh::FxMap<[u32; 3], u32> = Default::default();
    for i in 0..n {
        let o = 84 + 50 * i + 12;
        let mut t = [0u32; 3];
        for (k, tk) in t.iter_mut().enumerate() {
            let p: [f32; 3] = [0, 1, 2].map(|j| f32::from_le_bytes(bytes[o + 12 * k + 4 * j..o + 12 * k + 4 * j + 4].try_into().unwrap()));
            let key = p.map(f32::to_bits);
            *tk = *map.entry(key).or_insert_with(|| {
                m.v.push(p.map(|x| x as f64));
                (m.v.len() - 1) as u32
            });
        }
        m.f.push(t);
    }
    m
}

/// One object of a 3MF: a mesh, its name, its colour (sRGB hex) and where it sits.
pub struct Object3mf<'a> {
    pub name: String,
    pub mesh: &'a TriMesh,
    pub color: Option<String>,
    pub transform: Option<Pose>,
}

pub fn three_mf(objects: &[Object3mf], title: &str) -> Vec<u8> {
    let mut x = String::new();
    x.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    x.push_str("<model unit=\"millimeter\" xml:lang=\"en-US\" xmlns=\"http://schemas.microsoft.com/3dmanufacturing/core/2015/02\">\n");
    let _ = writeln!(x, " <metadata name=\"Title\">{}</metadata>", esc(title));
    x.push_str(" <metadata name=\"Application\">ViaForm HandKit</metadata>\n <resources>\n");
    let colored: Vec<&Object3mf> = objects.iter().filter(|o| o.color.is_some()).collect();
    if !colored.is_empty() {
        x.push_str("  <basematerials id=\"1\">\n");
        for o in objects {
            let _ = writeln!(x, "   <base name=\"{}\" displaycolor=\"{}FF\"/>", esc(&o.name), o.color.clone().unwrap_or("#808080".into()));
        }
        x.push_str("  </basematerials>\n");
    }
    for (i, o) in objects.iter().enumerate() {
        let id = i + 2;
        if colored.is_empty() {
            let _ = writeln!(x, "  <object id=\"{id}\" type=\"model\" name=\"{}\">\n   <mesh>\n    <vertices>", esc(&o.name));
        } else {
            let _ = writeln!(x, "  <object id=\"{id}\" type=\"model\" name=\"{}\" pid=\"1\" pindex=\"{i}\">\n   <mesh>\n    <vertices>", esc(&o.name));
        }
        for p in &o.mesh.v {
            let _ = writeln!(x, "     <vertex x=\"{:.4}\" y=\"{:.4}\" z=\"{:.4}\"/>", p[0], p[1], p[2]);
        }
        x.push_str("    </vertices>\n    <triangles>\n");
        for t in &o.mesh.f {
            let _ = writeln!(x, "     <triangle v1=\"{}\" v2=\"{}\" v3=\"{}\"/>", t[0], t[1], t[2]);
        }
        x.push_str("    </triangles>\n   </mesh>\n  </object>\n");
    }
    x.push_str(" </resources>\n <build>\n");
    for (i, o) in objects.iter().enumerate() {
        match &o.transform {
            Some(p) => {
                let r = &p.r;
                let _ = writeln!(
                    x,
                    "  <item objectid=\"{}\" transform=\"{} {} {} {} {} {} {} {} {} {} {} {}\"/>",
                    i + 2,
                    r[0][0], r[1][0], r[2][0], r[0][1], r[1][1], r[2][1], r[0][2], r[1][2], r[2][2], p.t[0], p.t[1], p.t[2]
                );
            }
            None => {
                let _ = writeln!(x, "  <item objectid=\"{}\"/>", i + 2);
            }
        }
    }
    x.push_str(" </build>\n</model>\n");
    let ct = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\n <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\n <Default Extension=\"model\" ContentType=\"application/vnd.ms-package.3dmanufacturing-3dmodel+xml\"/>\n</Types>\n";
    let rels = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\n <Relationship Target=\"/3D/3dmodel.model\" Id=\"rel0\" Type=\"http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel\"/>\n</Relationships>\n";
    zip(&[("[Content_Types].xml", ct.as_bytes()), ("_rels/.rels", rels.as_bytes()), ("3D/3dmodel.model", x.as_bytes())])
}

pub fn zip(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut z = zip::ZipWriter::new(&mut buf);
        let opt = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated).large_file(false);
        for (name, data) in files {
            z.start_file(*name, opt).unwrap();
            z.write_all(data).unwrap();
        }
        z.finish().unwrap();
    }
    buf.into_inner()
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// A material for glTF and OBJ: name, base colour (linear 0..1), metallic, roughness.
#[derive(Clone, Debug)]
pub struct Mat {
    pub name: String,
    pub rgb: [f64; 3],
    pub metallic: f64,
    pub roughness: f64,
}

/// One placed mesh in a scene.
pub struct Node<'a> {
    pub name: String,
    pub mesh: &'a TriMesh,
    pub mat: usize,
    pub pose: Pose,
}

/// glTF binary in metres; a root node turns the hand frame (Z distal) so the hand stands up
/// in glTF's Y-up convention.
pub fn glb(nodes: &[Node], mats: &[Mat]) -> Vec<u8> {
    let mut bin: Vec<u8> = Vec::new();
    let mut accessors = Vec::new();
    let mut views = Vec::new();
    let mut meshes = Vec::new();
    let mut gl_nodes = Vec::new();
    // Meshes shared by identity of the pointer.
    let mut seen: Vec<(*const TriMesh, usize, usize)> = Vec::new();
    for n in nodes.iter().filter(|n| !n.mesh.f.is_empty()) {
        let key = n.mesh as *const TriMesh;
        let mesh_index = match seen.iter().find(|s| s.0 == key && s.2 == n.mat) {
            Some(s) => s.1,
            None => {
                let m = n.mesh;
                let nrm = m.normals();
                let mut bmin = [f32::INFINITY; 3];
                let mut bmax = [f32::NEG_INFINITY; 3];
                let pos_off = bin.len();
                for p in &m.v {
                    for i in 0..3 {
                        let v = (p[i] * 0.001) as f32;
                        bmin[i] = bmin[i].min(v);
                        bmax[i] = bmax[i].max(v);
                        bin.extend_from_slice(&v.to_le_bytes());
                    }
                }
                let nrm_off = bin.len();
                for p in &nrm {
                    for v in p {
                        bin.extend_from_slice(&(*v as f32).to_le_bytes());
                    }
                }
                let idx_off = bin.len();
                for t in &m.f {
                    for i in t {
                        bin.extend_from_slice(&i.to_le_bytes());
                    }
                }
                views.push(json!({"buffer": 0, "byteOffset": pos_off, "byteLength": nrm_off - pos_off, "target": 34962}));
                views.push(json!({"buffer": 0, "byteOffset": nrm_off, "byteLength": idx_off - nrm_off, "target": 34962}));
                views.push(json!({"buffer": 0, "byteOffset": idx_off, "byteLength": bin.len() - idx_off, "target": 34963}));
                let vb = views.len() - 3;
                accessors.push(json!({"bufferView": vb, "componentType": 5126, "count": m.v.len(), "type": "VEC3", "min": bmin, "max": bmax}));
                accessors.push(json!({"bufferView": vb + 1, "componentType": 5126, "count": m.v.len(), "type": "VEC3"}));
                accessors.push(json!({"bufferView": vb + 2, "componentType": 5125, "count": m.f.len() * 3, "type": "SCALAR"}));
                let a = accessors.len() - 3;
                meshes.push(json!({"name": n.name, "primitives": [{"attributes": {"POSITION": a, "NORMAL": a + 1}, "indices": a + 2, "material": n.mat}]}));
                let mi = meshes.len() - 1;
                seen.push((key, mi, n.mat));
                mi
            }
        };
        let mut t = n.pose;
        t.t = scale(t.t, 0.001);
        gl_nodes.push(json!({"name": n.name, "mesh": mesh_index, "matrix": t.gl()}));
    }
    let children: Vec<usize> = (0..gl_nodes.len()).collect();
    // Root: Z up to Y up (x stays, z becomes y, y becomes -z).
    gl_nodes.push(json!({"name": "HandKit", "children": children, "matrix": [1.0, 0.0, 0.0, 0.0, 0.0, 0.0, -1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0]}));
    let root = gl_nodes.len() - 1;
    let materials: Vec<Value> = mats
        .iter()
        .map(|m| json!({"name": m.name, "pbrMetallicRoughness": {"baseColorFactor": [m.rgb[0], m.rgb[1], m.rgb[2], 1.0], "metallicFactor": m.metallic, "roughnessFactor": m.roughness}}))
        .collect();
    while bin.len() % 4 != 0 {
        bin.push(0);
    }
    let doc = json!({
        "asset": {"version": "2.0", "generator": "ViaForm HandKit CAD"},
        "scene": 0, "scenes": [{"nodes": [root]}],
        "nodes": gl_nodes, "meshes": meshes, "materials": materials,
        "accessors": accessors, "bufferViews": views, "buffers": [{"byteLength": bin.len()}],
    });
    let mut js = serde_json::to_vec(&doc).unwrap();
    while js.len() % 4 != 0 {
        js.push(b' ');
    }
    let mut out = Vec::with_capacity(28 + js.len() + bin.len());
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&((12 + 8 + js.len() + 8 + bin.len()) as u32).to_le_bytes());
    out.extend_from_slice(&(js.len() as u32).to_le_bytes());
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(&js);
    out.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    out.extend_from_slice(b"BIN\0");
    out.extend_from_slice(&bin);
    out
}

/// OBJ with an MTL next to it (`mtl_name`), world coordinates in mm.
pub fn obj(nodes: &[Node], mats: &[Mat], mtl_name: &str) -> (String, String) {
    let mut o = String::new();
    let _ = writeln!(o, "# ViaForm HandKit assembly, mm\nmtllib {mtl_name}");
    let mut base = 1usize;
    for n in nodes {
        let _ = writeln!(o, "o {}\nusemtl {}", n.name, mats[n.mat].name);
        for p in &n.mesh.v {
            let q = n.pose.point(*p);
            let _ = writeln!(o, "v {:.4} {:.4} {:.4}", q[0], q[1], q[2]);
        }
        for t in &n.mesh.f {
            let _ = writeln!(o, "f {} {} {}", t[0] as usize + base, t[1] as usize + base, t[2] as usize + base);
        }
        base += n.mesh.v.len();
    }
    let mut m = String::new();
    for mat in mats {
        let _ = writeln!(m, "newmtl {}\nKd {:.4} {:.4} {:.4}\nKs 0.1 0.1 0.1\nNs {:.0}\nd 1\nillum 2\n", mat.name, mat.rgb[0], mat.rgb[1], mat.rgb[2], (1.0 - mat.roughness) * 200.0);
    }
    (o, m)
}

/// 8-bit greyscale or RGB PNG.
pub fn png(path: &Path, w: u32, h: u32, channels: u8, data: &[u8]) {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d).unwrap();
    }
    let file = std::fs::File::create(path).unwrap();
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), w, h);
    enc.set_color(if channels == 1 { png::ColorType::Grayscale } else { png::ColorType::Rgb });
    enc.set_depth(png::BitDepth::Eight);
    let mut wr = enc.write_header().unwrap();
    wr.write_image_data(data).unwrap();
}

pub fn json_pretty(path: &Path, v: &Value) {
    write(path, serde_json::to_string_pretty(v).unwrap().as_bytes());
}
