//! Mesh files: PLY (ASCII and binary, read and write), OBJ (read) and GLB (binary glTF 2.0,
//! read). Coordinates come back in the file's own unit; [`crate::package`] converts to mm.

use std::fs;
use std::path::Path;

use serde_json::Value;

use crate::geom::V3;
use crate::mesh::Mesh;

/// Mesh file formats the core reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MeshFormat {
    Ply,
    Obj,
    Glb,
}

impl MeshFormat {
    pub fn from_path(p: &Path) -> Option<MeshFormat> {
        match p.extension()?.to_str()?.to_ascii_lowercase().as_str() {
            "ply" => Some(MeshFormat::Ply),
            "obj" => Some(MeshFormat::Obj),
            "glb" => Some(MeshFormat::Glb),
            _ => None,
        }
    }
    pub fn media_type(self) -> &'static str {
        match self {
            MeshFormat::Ply => "model/ply",
            MeshFormat::Obj => "model/obj",
            MeshFormat::Glb => "model/gltf-binary",
        }
    }
    pub fn extension(self) -> &'static str {
        match self {
            MeshFormat::Ply => "ply",
            MeshFormat::Obj => "obj",
            MeshFormat::Glb => "glb",
        }
    }
}

/// Read a mesh file by extension.
pub fn read_mesh(path: &Path) -> Result<Mesh, String> {
    let fmt = MeshFormat::from_path(path).ok_or_else(|| {
        format!("`{}`: unsupported mesh format (expected .ply, .obj or .glb)", path.display())
    })?;
    let bytes = fs::read(path).map_err(|e| format!("cannot read `{}`: {e}", path.display()))?;
    let mesh = parse_mesh(&bytes, fmt).map_err(|e| format!("`{}`: {e}", path.display()))?;
    mesh.check().map_err(|e| format!("`{}`: {e}", path.display()))?;
    Ok(mesh)
}

pub fn parse_mesh(bytes: &[u8], fmt: MeshFormat) -> Result<Mesh, String> {
    match fmt {
        MeshFormat::Ply => read_ply(bytes),
        MeshFormat::Obj => read_obj(std::str::from_utf8(bytes).map_err(|_| "OBJ is not UTF-8 text")?),
        MeshFormat::Glb => read_glb(bytes),
    }
}

// ---------------------------------------------------------------- PLY

#[derive(Debug, Clone, Copy, PartialEq)]
enum PlyEncoding {
    Ascii,
    Le,
    Be,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum PlyType {
    I8,
    U8,
    I16,
    U16,
    I32,
    U32,
    F32,
    F64,
}

impl PlyType {
    fn parse(s: &str) -> Result<PlyType, String> {
        Ok(match s {
            "char" | "int8" => PlyType::I8,
            "uchar" | "uint8" => PlyType::U8,
            "short" | "int16" => PlyType::I16,
            "ushort" | "uint16" => PlyType::U16,
            "int" | "int32" => PlyType::I32,
            "uint" | "uint32" => PlyType::U32,
            "float" | "float32" => PlyType::F32,
            "double" | "float64" => PlyType::F64,
            _ => return Err(format!("unknown PLY type `{s}`")),
        })
    }
    fn size(self) -> usize {
        match self {
            PlyType::I8 | PlyType::U8 => 1,
            PlyType::I16 | PlyType::U16 => 2,
            PlyType::I32 | PlyType::U32 | PlyType::F32 => 4,
            PlyType::F64 => 8,
        }
    }
}

#[derive(Debug, Clone)]
enum PlyProp {
    Scalar(String, PlyType),
    List(String, PlyType, PlyType),
}

#[derive(Debug, Clone)]
struct PlyElement {
    name: String,
    count: usize,
    props: Vec<PlyProp>,
}

struct Cursor<'a> {
    b: &'a [u8],
    at: usize,
    enc: PlyEncoding,
    words: Vec<&'a str>,
    word: usize,
}

impl<'a> Cursor<'a> {
    fn read(&mut self, t: PlyType) -> Result<f64, String> {
        if self.enc == PlyEncoding::Ascii {
            let w = self.words.get(self.word).ok_or("PLY body ends early")?;
            self.word += 1;
            return w.parse::<f64>().map_err(|_| format!("bad PLY number `{w}`"));
        }
        let n = t.size();
        let s = self.b.get(self.at..self.at + n).ok_or("PLY body ends early")?;
        self.at += n;
        let mut a = [0u8; 8];
        a[..n].copy_from_slice(s);
        if self.enc == PlyEncoding::Be {
            a[..n].reverse();
        }
        Ok(match t {
            PlyType::I8 => a[0] as i8 as f64,
            PlyType::U8 => a[0] as f64,
            PlyType::I16 => i16::from_le_bytes([a[0], a[1]]) as f64,
            PlyType::U16 => u16::from_le_bytes([a[0], a[1]]) as f64,
            PlyType::I32 => i32::from_le_bytes([a[0], a[1], a[2], a[3]]) as f64,
            PlyType::U32 => u32::from_le_bytes([a[0], a[1], a[2], a[3]]) as f64,
            PlyType::F32 => f32::from_le_bytes([a[0], a[1], a[2], a[3]]) as f64,
            PlyType::F64 => f64::from_le_bytes(a),
        })
    }
}

fn read_ply(bytes: &[u8]) -> Result<Mesh, String> {
    let end = find(bytes, b"end_header").ok_or("not a PLY file (no end_header)")?;
    let header = std::str::from_utf8(&bytes[..end]).map_err(|_| "PLY header is not text")?;
    let mut body = end + "end_header".len();
    if bytes.get(body) == Some(&b'\r') {
        body += 1;
    }
    if bytes.get(body) == Some(&b'\n') {
        body += 1;
    }
    let mut lines = header.lines();
    if lines.next().map(str::trim) != Some("ply") {
        return Err("not a PLY file".into());
    }
    let mut enc = None;
    let mut elements: Vec<PlyElement> = Vec::new();
    for line in lines {
        let w: Vec<&str> = line.split_whitespace().collect();
        match w.as_slice() {
            ["format", f, ..] => {
                enc = Some(match *f {
                    "ascii" => PlyEncoding::Ascii,
                    "binary_little_endian" => PlyEncoding::Le,
                    "binary_big_endian" => PlyEncoding::Be,
                    other => return Err(format!("unknown PLY format `{other}`")),
                })
            }
            ["element", name, count] => elements.push(PlyElement {
                name: name.to_string(),
                count: count.parse().map_err(|_| format!("bad element count `{count}`"))?,
                props: Vec::new(),
            }),
            ["property", "list", ct, it, name] => elements
                .last_mut()
                .ok_or("PLY property before any element")?
                .props
                .push(PlyProp::List(name.to_string(), PlyType::parse(ct)?, PlyType::parse(it)?)),
            ["property", t, name] => elements
                .last_mut()
                .ok_or("PLY property before any element")?
                .props
                .push(PlyProp::Scalar(name.to_string(), PlyType::parse(t)?)),
            _ => {}
        }
    }
    let enc = enc.ok_or("PLY header has no format line")?;
    let words = if enc == PlyEncoding::Ascii {
        std::str::from_utf8(&bytes[body..])
            .map_err(|_| "PLY ASCII body is not text")?
            .split_whitespace()
            .collect()
    } else {
        Vec::new()
    };
    let mut cur = Cursor { b: bytes, at: body, enc, words, word: 0 };
    let mut positions = Vec::new();
    let mut normals = Vec::new();
    let mut triangles = Vec::new();
    for el in &elements {
        let idx = |n: &str| {
            el.props.iter().position(|p| matches!(p, PlyProp::Scalar(m, _) if m == n))
        };
        let (ix, iy, iz) = (idx("x"), idx("y"), idx("z"));
        let (inx, iny, inz) = (idx("nx"), idx("ny"), idx("nz"));
        let mut vals = vec![0.0; el.props.len()];
        for _ in 0..el.count {
            let mut face: Option<Vec<u32>> = None;
            for (k, prop) in el.props.iter().enumerate() {
                match prop {
                    PlyProp::Scalar(_, t) => vals[k] = cur.read(*t)?,
                    PlyProp::List(name, ct, it) => {
                        let n = cur.read(*ct)? as usize;
                        let mut list = Vec::with_capacity(n);
                        for _ in 0..n {
                            list.push(cur.read(*it)? as u32);
                        }
                        if name == "vertex_indices" || name == "vertex_index" {
                            face = Some(list);
                        }
                    }
                }
            }
            if el.name == "vertex" {
                let (Some(x), Some(y), Some(z)) = (ix, iy, iz) else {
                    return Err("PLY vertex element has no x, y, z".into());
                };
                positions.push(V3::new(vals[x], vals[y], vals[z]));
                if let (Some(a), Some(b), Some(c)) = (inx, iny, inz) {
                    normals.push(V3::new(vals[a], vals[b], vals[c]).normalized());
                }
            } else if el.name == "face"
                && let Some(f) = face
            {
                for k in 1..f.len().saturating_sub(1) {
                    triangles.push([f[0], f[k], f[k + 1]]);
                }
            }
        }
    }
    let mut mesh = Mesh::new(positions, triangles);
    if !normals.is_empty() && normals.len() == mesh.positions.len() {
        mesh.normals = Some(normals);
    }
    Ok(mesh)
}

fn find(h: &[u8], n: &[u8]) -> Option<usize> {
    h.windows(n.len()).position(|w| w == n)
}

/// Binary little endian PLY with float coordinates (and normals when present).
pub fn write_ply(mesh: &Mesh) -> Vec<u8> {
    let mut h = String::from("ply\nformat binary_little_endian 1.0\ncomment viaform-scancad\n");
    h += &format!("element vertex {}\nproperty float x\nproperty float y\nproperty float z\n", mesh.positions.len());
    if mesh.normals.is_some() {
        h += "property float nx\nproperty float ny\nproperty float nz\n";
    }
    h += &format!("element face {}\nproperty list uchar uint vertex_indices\nend_header\n", mesh.triangles.len());
    let mut out = h.into_bytes();
    for (i, p) in mesh.positions.iter().enumerate() {
        for c in [p.x, p.y, p.z] {
            out.extend_from_slice(&(c as f32).to_le_bytes());
        }
        if let Some(ns) = &mesh.normals {
            let n = ns[i];
            for c in [n.x, n.y, n.z] {
                out.extend_from_slice(&(c as f32).to_le_bytes());
            }
        }
    }
    for t in &mesh.triangles {
        out.push(3);
        for &i in t {
            out.extend_from_slice(&i.to_le_bytes());
        }
    }
    out
}

// ---------------------------------------------------------------- OBJ

fn read_obj(text: &str) -> Result<Mesh, String> {
    let mut positions = Vec::new();
    let mut triangles = Vec::new();
    for (ln, line) in text.lines().enumerate() {
        let mut w = line.split_whitespace();
        match w.next() {
            Some("v") => {
                let c: Vec<f64> = w.take(3).map(|s| s.parse::<f64>()).collect::<Result<_, _>>()
                    .map_err(|_| format!("OBJ line {}: bad vertex", ln + 1))?;
                if c.len() < 3 {
                    return Err(format!("OBJ line {}: vertex needs three coordinates", ln + 1));
                }
                positions.push(V3::new(c[0], c[1], c[2]));
            }
            Some("f") => {
                let mut f = Vec::new();
                for tok in w {
                    let first = tok.split('/').next().unwrap_or("");
                    let i: i64 = first.parse().map_err(|_| format!("OBJ line {}: bad face index `{tok}`", ln + 1))?;
                    let idx = if i < 0 { positions.len() as i64 + i } else { i - 1 };
                    if idx < 0 {
                        return Err(format!("OBJ line {}: face index out of range", ln + 1));
                    }
                    f.push(idx as u32);
                }
                for k in 1..f.len().saturating_sub(1) {
                    triangles.push([f[0], f[k], f[k + 1]]);
                }
            }
            _ => {}
        }
    }
    Ok(Mesh::new(positions, triangles))
}

// ---------------------------------------------------------------- GLB

fn read_glb(b: &[u8]) -> Result<Mesh, String> {
    let u32_at = |i: usize| -> Result<u32, String> {
        b.get(i..i + 4)
            .map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
            .ok_or_else(|| "GLB truncated".to_string())
    };
    if b.get(0..4) != Some(b"glTF") {
        return Err("not a GLB file".into());
    }
    if u32_at(4)? != 2 {
        return Err("only glTF 2.0 GLB is supported".into());
    }
    let mut at = 12;
    let mut json: Option<Value> = None;
    let mut bin: &[u8] = &[];
    while at + 8 <= b.len() {
        let len = u32_at(at)? as usize;
        let kind = u32_at(at + 4)?;
        let data = b.get(at + 8..at + 8 + len).ok_or("GLB chunk truncated")?;
        match kind {
            0x4E4F_534A => json = Some(serde_json::from_slice(data).map_err(|e| format!("GLB JSON: {e}"))?),
            0x004E_4942 => bin = data,
            _ => {}
        }
        at += 8 + len;
    }
    let j = json.ok_or("GLB has no JSON chunk")?;
    let accessor = |i: usize| -> Result<(Vec<f64>, usize), String> {
        let a = &j["accessors"][i];
        let count = a["count"].as_u64().ok_or("accessor without count")? as usize;
        let comps = match a["type"].as_str() {
            Some("SCALAR") => 1,
            Some("VEC2") => 2,
            Some("VEC3") => 3,
            Some("VEC4") => 4,
            _ => return Err("unsupported accessor type".into()),
        };
        let ct = a["componentType"].as_u64().ok_or("accessor without componentType")?;
        let (size, t) = match ct {
            5120 => (1, PlyType::I8),
            5121 => (1, PlyType::U8),
            5122 => (2, PlyType::I16),
            5123 => (2, PlyType::U16),
            5125 => (4, PlyType::U32),
            5126 => (4, PlyType::F32),
            _ => return Err(format!("unsupported componentType {ct}")),
        };
        let bv = &j["bufferViews"][a["bufferView"].as_u64().ok_or("sparse or empty accessors are not supported")? as usize];
        if bv["buffer"].as_u64().unwrap_or(0) != 0 {
            return Err("GLB with external buffers is not supported".into());
        }
        let off = bv["byteOffset"].as_u64().unwrap_or(0) as usize + a["byteOffset"].as_u64().unwrap_or(0) as usize;
        let stride = bv["byteStride"].as_u64().map(|s| s as usize).unwrap_or(size * comps);
        let mut out = Vec::with_capacity(count * comps);
        for e in 0..count {
            for c in 0..comps {
                let p = off + e * stride + c * size;
                let mut cur = Cursor { b: bin, at: p, enc: PlyEncoding::Le, words: Vec::new(), word: 0 };
                out.push(cur.read(t)?);
            }
        }
        Ok((out, comps))
    };
    let mut mesh = Mesh::default();
    let mut add_mesh = |mi: usize, xf: &[f64; 16]| -> Result<(), String> {
        let prims = j["meshes"][mi]["primitives"].as_array().cloned().unwrap_or_default();
        for p in prims {
            if p["mode"].as_u64().unwrap_or(4) != 4 {
                continue;
            }
            let pos_i = p["attributes"]["POSITION"].as_u64().ok_or("primitive without POSITION")? as usize;
            let (pos, _) = accessor(pos_i)?;
            let base = mesh.positions.len() as u32;
            for c in pos.chunks(3) {
                let v = V3::new(c[0], c[1], c[2]);
                mesh.positions.push(col_major_point(xf, v));
            }
            let n = (pos.len() / 3) as u32;
            match p["indices"].as_u64() {
                Some(ii) => {
                    let (idx, _) = accessor(ii as usize)?;
                    for t in idx.chunks(3).filter(|t| t.len() == 3) {
                        mesh.triangles.push([base + t[0] as u32, base + t[1] as u32, base + t[2] as u32]);
                    }
                }
                None => {
                    for k in (0..n.saturating_sub(2)).step_by(3) {
                        mesh.triangles.push([base + k, base + k + 1, base + k + 2]);
                    }
                }
            }
        }
        Ok(())
    };
    let ident = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0];
    let scene_nodes: Vec<usize> = j["scenes"][j["scene"].as_u64().unwrap_or(0) as usize]["nodes"]
        .as_array()
        .map(|a| a.iter().filter_map(Value::as_u64).map(|v| v as usize).collect())
        .unwrap_or_default();
    if scene_nodes.is_empty() {
        for mi in 0..j["meshes"].as_array().map_or(0, Vec::len) {
            add_mesh(mi, &ident)?;
        }
    } else {
        let mut stack: Vec<(usize, [f64; 16], usize)> = scene_nodes.into_iter().map(|n| (n, ident, 0)).collect();
        while let Some((ni, parent, depth)) = stack.pop() {
            if depth > 64 {
                return Err("GLB node hierarchy too deep".into());
            }
            let node = &j["nodes"][ni];
            let xf = mul_col(&parent, &node_matrix(node));
            if let Some(mi) = node["mesh"].as_u64() {
                add_mesh(mi as usize, &xf)?;
            }
            for c in node["children"].as_array().into_iter().flatten().filter_map(Value::as_u64) {
                stack.push((c as usize, xf, depth + 1));
            }
        }
    }
    Ok(mesh)
}

/// glTF matrices are column major.
fn col_major_point(m: &[f64; 16], p: V3) -> V3 {
    V3::new(
        m[0] * p.x + m[4] * p.y + m[8] * p.z + m[12],
        m[1] * p.x + m[5] * p.y + m[9] * p.z + m[13],
        m[2] * p.x + m[6] * p.y + m[10] * p.z + m[14],
    )
}

fn mul_col(a: &[f64; 16], b: &[f64; 16]) -> [f64; 16] {
    let mut m = [0.0; 16];
    for c in 0..4 {
        for r in 0..4 {
            m[c * 4 + r] = (0..4).map(|k| a[k * 4 + r] * b[c * 4 + k]).sum();
        }
    }
    m
}

fn node_matrix(node: &Value) -> [f64; 16] {
    let nums = |k: &str| -> Option<Vec<f64>> {
        node[k].as_array().map(|a| a.iter().filter_map(Value::as_f64).collect())
    };
    if let Some(m) = nums("matrix").filter(|m| m.len() == 16) {
        let mut out = [0.0; 16];
        out.copy_from_slice(&m);
        return out;
    }
    let t = nums("translation").filter(|v| v.len() == 3).unwrap_or(vec![0.0; 3]);
    let q = nums("rotation").filter(|v| v.len() == 4).unwrap_or(vec![0.0, 0.0, 0.0, 1.0]);
    let s = nums("scale").filter(|v| v.len() == 3).unwrap_or(vec![1.0; 3]);
    let (x, y, z, w) = (q[0], q[1], q[2], q[3]);
    let r = [
        [1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y - z * w), 2.0 * (x * z + y * w)],
        [2.0 * (x * y + z * w), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z - x * w)],
        [2.0 * (x * z - y * w), 2.0 * (y * z + x * w), 1.0 - 2.0 * (x * x + y * y)],
    ];
    let mut m = [0.0; 16];
    for c in 0..3 {
        for row in 0..3 {
            m[c * 4 + row] = r[row][c] * s[c];
        }
    }
    m[12] = t[0];
    m[13] = t[1];
    m[14] = t[2];
    m[15] = 1.0;
    m
}

/// Minimal GLB writer (one mesh, float positions, uint indices), used by tests and the demo.
pub fn write_glb(mesh: &Mesh) -> Vec<u8> {
    let mut bin = Vec::new();
    for p in &mesh.positions {
        for c in [p.x, p.y, p.z] {
            bin.extend_from_slice(&(c as f32).to_le_bytes());
        }
    }
    let pos_len = bin.len();
    for t in &mesh.triangles {
        for &i in t {
            bin.extend_from_slice(&i.to_le_bytes());
        }
    }
    let idx_len = bin.len() - pos_len;
    while bin.len() % 4 != 0 {
        bin.push(0);
    }
    let b = mesh.bounds();
    let json = serde_json::json!({
        "asset": {"version": "2.0", "generator": "viaform-scancad"},
        "scene": 0, "scenes": [{"nodes": [0]}], "nodes": [{"mesh": 0}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0}, "indices": 1}]}],
        "buffers": [{"byteLength": bin.len()}],
        "bufferViews": [
            {"buffer": 0, "byteOffset": 0, "byteLength": pos_len},
            {"buffer": 0, "byteOffset": pos_len, "byteLength": idx_len}
        ],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": mesh.positions.len(), "type": "VEC3",
             "min": [b.min.x, b.min.y, b.min.z], "max": [b.max.x, b.max.y, b.max.z]},
            {"bufferView": 1, "componentType": 5125, "count": mesh.triangles.len() * 3, "type": "SCALAR"}
        ]
    });
    let mut js = serde_json::to_vec(&json).unwrap_or_default();
    while !js.len().is_multiple_of(4) {
        js.push(b' ');
    }
    let total = 12 + 8 + js.len() + 8 + bin.len();
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(js.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x4E4F_534Au32.to_le_bytes());
    out.extend_from_slice(&js);
    out.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x004E_4942u32.to_le_bytes());
    out.extend_from_slice(&bin);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tri() -> Mesh {
        Mesh::new(vec![V3::new(0.0, 0.0, 0.0), V3::new(1.0, 0.0, 0.0), V3::new(0.0, 2.0, 0.5)], vec![[0, 1, 2]])
    }

    #[test]
    fn ply_round_trip() {
        let m = read_ply(&write_ply(&tri())).unwrap();
        assert_eq!(m.triangles, vec![[0, 1, 2]]);
        assert!((m.positions[2].z - 0.5).abs() < 1e-6);
    }

    #[test]
    fn ascii_ply_and_obj() {
        let ply = "ply\nformat ascii 1.0\nelement vertex 4\nproperty float x\nproperty float y\nproperty float z\n\
                   element face 1\nproperty list uchar int vertex_indices\nend_header\n0 0 0\n1 0 0\n1 1 0\n0 1 0\n4 0 1 2 3\n";
        assert_eq!(read_ply(ply.as_bytes()).unwrap().triangles.len(), 2);
        let obj = "v 0 0 0\nv 1 0 0\nv 1 1 0\nf 1/1/1 2/2/2 3/3/3\nf -3 -2 -1\n";
        assert_eq!(read_obj(obj).unwrap().triangles.len(), 2);
    }

    #[test]
    fn glb_round_trip() {
        let m = read_glb(&write_glb(&tri())).unwrap();
        assert_eq!(m.triangles.len(), 1);
        assert!((m.positions[2].y - 2.0).abs() < 1e-6);
    }
}
