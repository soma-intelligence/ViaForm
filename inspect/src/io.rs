//! Scan and mesh files: PLY (ASCII and binary), OBJ, STL (ASCII and binary) and XYZ point lists.
//! A file without faces is a point cloud. Units and the up axis are converted once, here, into
//! millimetres with Z up (ScanKit writes metres with Y up).

use std::collections::BTreeMap;
use std::fmt;

use crate::geom::V3;
use crate::mesh::Mesh;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Ply,
    Obj,
    Stl,
    Xyz,
}

impl Format {
    pub fn parse(s: &str) -> Option<Format> {
        match s.to_ascii_lowercase().as_str() {
            "ply" => Some(Format::Ply),
            "obj" => Some(Format::Obj),
            "stl" => Some(Format::Stl),
            "xyz" | "txt" | "pts" => Some(Format::Xyz),
            _ => None,
        }
    }

    pub fn from_path(path: &str) -> Option<Format> {
        Format::parse(path.rsplit('.').next()?)
    }
}

/// Length unit of the file's coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileUnit {
    M,
    Cm,
    Mm,
    In,
}

impl FileUnit {
    pub fn parse(s: &str) -> Option<FileUnit> {
        match s {
            "m" => Some(FileUnit::M),
            "cm" => Some(FileUnit::Cm),
            "mm" => Some(FileUnit::Mm),
            "in" => Some(FileUnit::In),
            _ => None,
        }
    }
    pub fn to_mm(self) -> f64 {
        match self {
            FileUnit::M => 1000.0,
            FileUnit::Cm => 10.0,
            FileUnit::Mm => 1.0,
            FileUnit::In => 25.4,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpAxis {
    Z,
    Y,
}

/// What a file held, before unit conversion.
#[derive(Debug, Clone, Default)]
pub struct Imported {
    /// Faces may be empty (point cloud). OBJ groups become regions.
    pub mesh: Mesh,
    pub normals: Option<Vec<V3>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ImportError(pub String);

impl fmt::Display for ImportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ImportError {}

fn err<T>(msg: impl Into<String>) -> Result<T, ImportError> {
    Err(ImportError(msg.into()))
}

/// Parse bytes in a format.
pub fn parse(bytes: &[u8], format: Format) -> Result<Imported, ImportError> {
    let out = match format {
        Format::Ply => parse_ply(bytes)?,
        Format::Obj => parse_obj(&String::from_utf8_lossy(bytes))?,
        Format::Stl => parse_stl(bytes)?,
        Format::Xyz => parse_xyz(&String::from_utf8_lossy(bytes))?,
    };
    if out.mesh.vertices.is_empty() {
        return err("the file holds no vertices");
    }
    if out.mesh.vertices.iter().any(|p| p.iter().any(|x| !x.is_finite())) {
        return err("the file holds a vertex that is not a finite number");
    }
    let n = out.mesh.vertices.len() as u32;
    if let Some(t) = out.mesh.triangles.iter().find(|t| t.iter().any(|&v| v >= n)) {
        return err(format!("a face points at vertex {:?}, past the {n} vertices", t));
    }
    Ok(out)
}

/// Convert to millimetres and Z up.
pub fn to_design_frame(mut imp: Imported, unit: FileUnit, up: UpAxis) -> Imported {
    let s = unit.to_mm();
    let map = |p: V3| -> V3 {
        match up {
            UpAxis::Z => [p[0] * s, p[1] * s, p[2] * s],
            UpAxis::Y => [p[0] * s, -p[2] * s, p[1] * s],
        }
    };
    for p in imp.mesh.vertices.iter_mut() {
        *p = map(*p);
    }
    if let Some(ns) = imp.normals.as_mut() {
        for n in ns.iter_mut() {
            *n = match up {
                UpAxis::Z => *n,
                UpAxis::Y => [n[0], -n[2], n[1]],
            };
        }
    }
    imp
}

// ---------------------------------------------------------------- PLY

#[derive(Debug, Clone, Copy, PartialEq)]
enum Scalar {
    I8,
    U8,
    I16,
    U16,
    I32,
    U32,
    F32,
    F64,
}

impl Scalar {
    fn parse(s: &str) -> Option<Scalar> {
        Some(match s {
            "char" | "int8" => Scalar::I8,
            "uchar" | "uint8" => Scalar::U8,
            "short" | "int16" => Scalar::I16,
            "ushort" | "uint16" => Scalar::U16,
            "int" | "int32" => Scalar::I32,
            "uint" | "uint32" => Scalar::U32,
            "float" | "float32" => Scalar::F32,
            "double" | "float64" => Scalar::F64,
            _ => return None,
        })
    }
    fn size(self) -> usize {
        match self {
            Scalar::I8 | Scalar::U8 => 1,
            Scalar::I16 | Scalar::U16 => 2,
            Scalar::I32 | Scalar::U32 | Scalar::F32 => 4,
            Scalar::F64 => 8,
        }
    }
    fn read(self, b: &[u8], big: bool) -> f64 {
        macro_rules! rd {
            ($t:ty, $n:expr) => {{
                let mut a = [0u8; $n];
                a.copy_from_slice(&b[..$n]);
                (if big { <$t>::from_be_bytes(a) } else { <$t>::from_le_bytes(a) }) as f64
            }};
        }
        match self {
            Scalar::I8 => b[0] as i8 as f64,
            Scalar::U8 => b[0] as f64,
            Scalar::I16 => rd!(i16, 2),
            Scalar::U16 => rd!(u16, 2),
            Scalar::I32 => rd!(i32, 4),
            Scalar::U32 => rd!(u32, 4),
            Scalar::F32 => rd!(f32, 4),
            Scalar::F64 => rd!(f64, 8),
        }
    }
}

#[derive(Debug, Clone)]
enum Prop {
    Scalar(String, Scalar),
    List(String, Scalar, Scalar),
}

#[derive(Debug, Clone)]
struct Element {
    name: String,
    count: usize,
    props: Vec<Prop>,
}

fn parse_ply(bytes: &[u8]) -> Result<Imported, ImportError> {
    let Some(end) = find(bytes, b"end_header") else {
        return err("PLY: no `end_header` line");
    };
    let mut body = end + b"end_header".len();
    while body < bytes.len() && bytes[body] != b'\n' {
        body += 1;
    }
    body += 1;
    let header = String::from_utf8_lossy(&bytes[..end]);
    let mut lines = header.lines();
    if lines.next().map(str::trim) != Some("ply") {
        return err("PLY: the file does not start with `ply`");
    }
    let mut format = None;
    let mut elements: Vec<Element> = Vec::new();
    for line in lines {
        let w: Vec<&str> = line.split_whitespace().collect();
        match w.as_slice() {
            ["format", f, ..] => format = Some(f.to_string()),
            ["element", name, count] => elements.push(Element {
                name: name.to_string(),
                count: count
                    .parse()
                    .map_err(|_| ImportError(format!("PLY: bad element count `{count}`")))?,
                props: Vec::new(),
            }),
            ["property", "list", c, i, name] => {
                let (Some(c), Some(i)) = (Scalar::parse(c), Scalar::parse(i)) else {
                    return err(format!("PLY: unknown list types in `{line}`"));
                };
                match elements.last_mut() {
                    Some(e) => e.props.push(Prop::List(name.to_string(), c, i)),
                    None => return err("PLY: property before any element"),
                }
            }
            ["property", t, name] => {
                let Some(t) = Scalar::parse(t) else {
                    return err(format!("PLY: unknown property type in `{line}`"));
                };
                match elements.last_mut() {
                    Some(e) => e.props.push(Prop::Scalar(name.to_string(), t)),
                    None => return err("PLY: property before any element"),
                }
            }
            _ => {}
        }
    }
    let format = format.ok_or_else(|| ImportError("PLY: no `format` line".into()))?;
    let mut out = Imported::default();
    let mut normals: Vec<V3> = Vec::new();
    let mut has_normals = false;
    match format.as_str() {
        "ascii" => {
            let text = String::from_utf8_lossy(&bytes[body.min(bytes.len())..]);
            let mut tok = text.split_ascii_whitespace();
            let mut next = || -> Result<f64, ImportError> {
                tok.next()
                    .ok_or_else(|| ImportError("PLY: the data ends early".into()))?
                    .parse::<f64>()
                    .map_err(|_| ImportError("PLY: a value is not a number".into()))
            };
            for e in &elements {
                for _ in 0..e.count {
                    let mut rec = Record::default();
                    for p in &e.props {
                        match p {
                            Prop::Scalar(name, _) => rec.set(name, next()?),
                            Prop::List(name, _, _) => {
                                let n = next()? as usize;
                                let mut l = Vec::with_capacity(n);
                                for _ in 0..n {
                                    l.push(next()? as u32);
                                }
                                if name == "vertex_indices" || name == "vertex_index" {
                                    rec.list = l;
                                }
                            }
                        }
                    }
                    rec.store(&e.name, &mut out.mesh, &mut normals, &mut has_normals);
                }
            }
        }
        "binary_little_endian" | "binary_big_endian" => {
            let big = format == "binary_big_endian";
            let mut at = body;
            for e in &elements {
                for _ in 0..e.count {
                    let mut rec = Record::default();
                    for p in &e.props {
                        match p {
                            Prop::Scalar(name, t) => {
                                let s = t.size();
                                if at + s > bytes.len() {
                                    return err("PLY: the data ends early");
                                }
                                rec.set(name, t.read(&bytes[at..], big));
                                at += s;
                            }
                            Prop::List(name, c, i) => {
                                if at + c.size() > bytes.len() {
                                    return err("PLY: the data ends early");
                                }
                                let n = c.read(&bytes[at..], big) as usize;
                                at += c.size();
                                if at + n * i.size() > bytes.len() {
                                    return err("PLY: the data ends early");
                                }
                                let mut l = Vec::with_capacity(n);
                                for _ in 0..n {
                                    l.push(i.read(&bytes[at..], big) as u32);
                                    at += i.size();
                                }
                                if name == "vertex_indices" || name == "vertex_index" {
                                    rec.list = l;
                                }
                            }
                        }
                    }
                    rec.store(&e.name, &mut out.mesh, &mut normals, &mut has_normals);
                }
            }
        }
        f => return err(format!("PLY: unknown format `{f}`")),
    }
    if has_normals && normals.len() == out.mesh.vertices.len() {
        out.normals = Some(normals);
    }
    Ok(out)
}

#[derive(Default)]
struct Record {
    xyz: [f64; 3],
    n: [f64; 3],
    has_n: bool,
    list: Vec<u32>,
}

impl Record {
    fn set(&mut self, name: &str, v: f64) {
        match name {
            "x" => self.xyz[0] = v,
            "y" => self.xyz[1] = v,
            "z" => self.xyz[2] = v,
            "nx" => {
                self.n[0] = v;
                self.has_n = true
            }
            "ny" => self.n[1] = v,
            "nz" => self.n[2] = v,
            _ => {}
        }
    }
    fn store(self, element: &str, mesh: &mut Mesh, normals: &mut Vec<V3>, has: &mut bool) {
        match element {
            "vertex" => {
                mesh.vertices.push(self.xyz);
                normals.push(self.n);
                *has |= self.has_n;
            }
            "face" => fan(&self.list, &mut mesh.triangles),
            _ => {}
        }
    }
}

fn fan(poly: &[u32], out: &mut Vec<[u32; 3]>) {
    for k in 1..poly.len().saturating_sub(1) {
        out.push([poly[0], poly[k], poly[k + 1]]);
    }
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

// ---------------------------------------------------------------- OBJ

fn parse_obj(text: &str) -> Result<Imported, ImportError> {
    let mut out = Imported::default();
    let mut vn: Vec<V3> = Vec::new();
    let mut group: Option<String> = None;
    let mut regions: BTreeMap<String, Vec<u32>> = BTreeMap::new();
    for (ln, line) in text.lines().enumerate() {
        let line = line.split('#').next().unwrap_or("");
        let mut w = line.split_whitespace();
        match w.next() {
            Some("v") => {
                let v: Vec<f64> = w.take(3).filter_map(|x| x.parse().ok()).collect();
                if v.len() != 3 {
                    return err(format!("OBJ line {}: a vertex needs x y z", ln + 1));
                }
                out.mesh.vertices.push([v[0], v[1], v[2]]);
            }
            Some("vn") => {
                let v: Vec<f64> = w.take(3).filter_map(|x| x.parse().ok()).collect();
                if v.len() == 3 {
                    vn.push([v[0], v[1], v[2]]);
                }
            }
            Some("g") | Some("o") => {
                let name = w.collect::<Vec<_>>().join(" ");
                group = (!name.is_empty()).then_some(name);
            }
            Some("f") => {
                let n = out.mesh.vertices.len() as i64;
                let mut poly = Vec::new();
                for t in w {
                    let idx: i64 = t
                        .split('/')
                        .next()
                        .and_then(|s| s.parse().ok())
                        .ok_or_else(|| ImportError(format!("OBJ line {}: bad face index `{t}`", ln + 1)))?;
                    let i = if idx < 0 { n + idx } else { idx - 1 };
                    if i < 0 || i >= n {
                        return err(format!("OBJ line {}: face index {idx} out of range", ln + 1));
                    }
                    poly.push(i as u32);
                }
                let first = out.mesh.triangles.len() as u32;
                fan(&poly, &mut out.mesh.triangles);
                if let Some(g) = &group {
                    let last = out.mesh.triangles.len() as u32;
                    regions.entry(g.clone()).or_default().extend(first..last);
                }
            }
            _ => {}
        }
    }
    if out.mesh.triangles.is_empty() && vn.len() == out.mesh.vertices.len() && !vn.is_empty() {
        out.normals = Some(vn);
    }
    out.mesh.regions = regions;
    Ok(out)
}

// ---------------------------------------------------------------- STL

fn parse_stl(bytes: &[u8]) -> Result<Imported, ImportError> {
    let binary = bytes.len() >= 84 && {
        let n = u32::from_le_bytes([bytes[80], bytes[81], bytes[82], bytes[83]]) as usize;
        bytes.len() == 84 + n * 50
    };
    let mut mesh = Mesh::default();
    if binary {
        let n = u32::from_le_bytes([bytes[80], bytes[81], bytes[82], bytes[83]]) as usize;
        for i in 0..n {
            let rec = &bytes[84 + i * 50..84 + (i + 1) * 50];
            let f = |k: usize| f32::from_le_bytes([rec[k], rec[k + 1], rec[k + 2], rec[k + 3]]) as f64;
            let base = mesh.vertices.len() as u32;
            for v in 0..3 {
                let o = 12 + v * 12;
                mesh.vertices.push([f(o), f(o + 4), f(o + 8)]);
            }
            mesh.triangles.push([base, base + 1, base + 2]);
        }
    } else {
        let text = String::from_utf8_lossy(bytes);
        if !text.trim_start().starts_with("solid") {
            return err("STL: neither binary (size mismatch) nor ASCII (`solid`)");
        }
        let mut pending = Vec::new();
        for line in text.lines() {
            let mut w = line.split_whitespace();
            if w.next() == Some("vertex") {
                let v: Vec<f64> = w.take(3).filter_map(|x| x.parse().ok()).collect();
                if v.len() != 3 {
                    return err("STL: a vertex needs x y z");
                }
                pending.push([v[0], v[1], v[2]]);
                if pending.len() == 3 {
                    let base = mesh.vertices.len() as u32;
                    mesh.vertices.append(&mut pending);
                    mesh.triangles.push([base, base + 1, base + 2]);
                }
            }
        }
    }
    // An STL is a triangle soup: weld shared corners so normals and closedness make sense.
    let diag = mesh.bbox().diagonal();
    mesh.weld((diag * 1e-9).max(1e-9));
    Ok(Imported {
        mesh,
        normals: None,
    })
}

// ---------------------------------------------------------------- XYZ

fn parse_xyz(text: &str) -> Result<Imported, ImportError> {
    let mut out = Imported::default();
    let mut normals = Vec::new();
    let mut all_n = true;
    for (ln, line) in text.lines().enumerate() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let v: Vec<f64> = line
            .split(|c: char| c.is_whitespace() || c == ',' || c == ';')
            .filter(|s| !s.is_empty())
            .map(|s| s.parse::<f64>())
            .collect::<Result<_, _>>()
            .map_err(|_| ImportError(format!("XYZ line {}: not a list of numbers", ln + 1)))?;
        if v.len() < 3 {
            return err(format!("XYZ line {}: a point needs x y z", ln + 1));
        }
        out.mesh.vertices.push([v[0], v[1], v[2]]);
        if v.len() >= 6 {
            normals.push([v[3], v[4], v[5]]);
        } else {
            all_n = false;
        }
    }
    if all_n && !normals.is_empty() {
        out.normals = Some(normals);
    }
    Ok(out)
}

// ---------------------------------------------------------------- writers

/// Binary STL.
pub fn write_stl(mesh: &Mesh) -> Vec<u8> {
    let mut out = vec![0u8; 80];
    out[..21].copy_from_slice(b"viaform-inspect mesh\0");
    out.extend_from_slice(&(mesh.triangles.len() as u32).to_le_bytes());
    for t in 0..mesh.triangles.len() {
        let n = mesh.face_normal(t);
        for x in n {
            out.extend_from_slice(&(x as f32).to_le_bytes());
        }
        for p in mesh.tri(t) {
            for x in p {
                out.extend_from_slice(&(x as f32).to_le_bytes());
            }
        }
        out.extend_from_slice(&[0, 0]);
    }
    out
}

/// ASCII PLY of points (with normals when given) and optional faces.
pub fn write_ply(points: &[V3], normals: Option<&[V3]>, triangles: &[[u32; 3]]) -> String {
    let mut s = String::new();
    s.push_str("ply\nformat ascii 1.0\ncomment viaform-inspect\n");
    s.push_str(&format!("element vertex {}\n", points.len()));
    s.push_str("property double x\nproperty double y\nproperty double z\n");
    if normals.is_some() {
        s.push_str("property float nx\nproperty float ny\nproperty float nz\n");
    }
    if !triangles.is_empty() {
        s.push_str(&format!(
            "element face {}\nproperty list uchar int vertex_indices\n",
            triangles.len()
        ));
    }
    s.push_str("end_header\n");
    for (i, p) in points.iter().enumerate() {
        s.push_str(&format!("{} {} {}", p[0], p[1], p[2]));
        if let Some(n) = normals {
            s.push_str(&format!(" {} {} {}", n[i][0], n[i][1], n[i][2]));
        }
        s.push('\n');
    }
    for t in triangles {
        s.push_str(&format!("3 {} {} {}\n", t[0], t[1], t[2]));
    }
    s
}

/// OBJ with one group per region (unnamed triangles first).
pub fn write_obj(mesh: &Mesh) -> String {
    let mut s = String::from("# viaform-inspect\n");
    for p in &mesh.vertices {
        s.push_str(&format!("v {} {} {}\n", p[0], p[1], p[2]));
    }
    let (names, of) = mesh.triangle_regions();
    let face = |s: &mut String, t: &[u32; 3]| {
        s.push_str(&format!("f {} {} {}\n", t[0] + 1, t[1] + 1, t[2] + 1));
    };
    for (t, tri) in mesh.triangles.iter().enumerate() {
        if of[t].is_none() {
            face(&mut s, tri);
        }
    }
    for (i, name) in names.iter().enumerate() {
        s.push_str(&format!("g {name}\n"));
        for (t, tri) in mesh.triangles.iter().enumerate() {
            if of[t] == Some(i as u32) {
                face(&mut s, tri);
            }
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::box_mesh;

    #[test]
    fn stl_roundtrip_welds() {
        let b = box_mesh([0.0, 0.0, 0.0], [1.0, 2.0, 3.0]);
        let imp = parse(&write_stl(&b), Format::Stl).unwrap();
        assert_eq!(imp.mesh.vertices.len(), 8);
        assert!(imp.mesh.is_closed());
        assert!((imp.mesh.volume() - 6.0).abs() < 1e-5);
    }

    #[test]
    fn obj_regions_and_ply_formats() {
        let b = box_mesh([0.0, 0.0, 0.0], [1.0, 2.0, 3.0]);
        let imp = parse(write_obj(&b).as_bytes(), Format::Obj).unwrap();
        assert_eq!(imp.mesh.regions.len(), 6);
        assert!((imp.mesh.volume() - 6.0).abs() < 1e-12);
        let ply = write_ply(&b.vertices, None, &b.triangles);
        let imp = parse(ply.as_bytes(), Format::Ply).unwrap();
        assert_eq!(imp.mesh.triangles.len(), 12);
        // Binary little endian, float coordinates, a quad face.
        let mut bin = b"ply\nformat binary_little_endian 1.0\nelement vertex 4\nproperty float x\nproperty float y\nproperty float z\nelement face 1\nproperty list uchar int vertex_indices\nend_header\n".to_vec();
        for p in [[0f32, 0., 0.], [1., 0., 0.], [1., 1., 0.], [0., 1., 0.]] {
            for x in p {
                bin.extend_from_slice(&x.to_le_bytes());
            }
        }
        bin.push(4);
        for i in 0i32..4 {
            bin.extend_from_slice(&i.to_le_bytes());
        }
        let imp = parse(&bin, Format::Ply).unwrap();
        assert_eq!(imp.mesh.triangles, vec![[0, 1, 2], [0, 2, 3]]);
    }

    #[test]
    fn metres_y_up_become_mm_z_up() {
        let imp = parse(b"0 1 0\n0.001 0 0\n", Format::Xyz).unwrap();
        let d = to_design_frame(imp, FileUnit::M, UpAxis::Y);
        assert_eq!(d.mesh.vertices[0], [0.0, 0.0, 1000.0]);
        assert_eq!(d.mesh.vertices[1], [1.0, 0.0, 0.0]);
    }
}
