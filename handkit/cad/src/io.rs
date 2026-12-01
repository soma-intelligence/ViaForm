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
    // Written beside the target and renamed over it: a reader sees the old file or the new
    // one, never a half-written one.
    let tmp = path.with_file_name(format!(".{}.tmp-{}", path.file_name().unwrap().to_string_lossy(), std::process::id()));
    std::fs::write(&tmp, bytes).unwrap_or_else(|e| panic!("{}: {e}", tmp.display()));
    std::fs::rename(&tmp, path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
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

/// SHA-256 of `data`, lower-case hex (FIPS 180-4, written here to keep the crate's
/// dependencies as they are).
pub fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
        0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
        0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
        0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3, 0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
    ];
    let mut h: [u32; 8] = [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19];
    let mut msg = data.to_vec();
    let bits = (data.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bits.to_be_bytes());
    for chunk in msg.chunks(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([chunk[4 * i], chunk[4 * i + 1], chunk[4 * i + 2], chunk[4 * i + 3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let mut v = h;
        for i in 0..64 {
            let s1 = v[4].rotate_right(6) ^ v[4].rotate_right(11) ^ v[4].rotate_right(25);
            let ch = (v[4] & v[5]) ^ (!v[4] & v[6]);
            let t1 = v[7].wrapping_add(s1).wrapping_add(ch).wrapping_add(K[i]).wrapping_add(w[i]);
            let s0 = v[0].rotate_right(2) ^ v[0].rotate_right(13) ^ v[0].rotate_right(22);
            let maj = (v[0] & v[1]) ^ (v[0] & v[2]) ^ (v[1] & v[2]);
            let t2 = s0.wrapping_add(maj);
            v = [t1.wrapping_add(t2), v[0], v[1], v[2], v[3].wrapping_add(t1), v[4], v[5], v[6]];
        }
        for i in 0..8 {
            h[i] = h[i].wrapping_add(v[i]);
        }
    }
    h.iter().map(|x| format!("{x:08x}")).collect()
}
