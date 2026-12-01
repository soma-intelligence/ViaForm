//! Triangle meshes: storage, bounds, mass properties, STL and glTF binary (GLB) reading.

use crate::math::{v3, Aabb, M4, V3};
use std::collections::HashMap;
use std::io::Read;
use std::path::Path;

/// An indexed triangle mesh, in the units it was loaded in (the project scales it to mm).
#[derive(Clone, Debug, Default)]
pub struct Mesh {
    pub positions: Vec<[f32; 3]>,
    pub triangles: Vec<[u32; 3]>,
}

/// Volume, centre of mass and inertia of a closed mesh of uniform density 1.
#[derive(Clone, Copy, Debug, Default)]
pub struct MassProps {
    /// mm3 (for a mesh in mm). Negative means inside-out.
    pub volume: f64,
    pub centroid: V3,
    /// Inertia tensor about the centroid for density 1 (mm5): xx, yy, zz, xy, yz, xz.
    pub inertia: [f64; 6],
    pub area: f64,
}

impl Mesh {
    pub fn tri(&self, i: usize) -> [V3; 3] {
        let t = self.triangles[i];
        [V3::from_f32(self.positions[t[0] as usize]), V3::from_f32(self.positions[t[1] as usize]), V3::from_f32(self.positions[t[2] as usize])]
    }
    pub fn aabb(&self) -> Aabb {
        let mut b = Aabb::EMPTY;
        for p in &self.positions {
            b.add(V3::from_f32(*p));
        }
        b
    }
    pub fn transformed(&self, m: &M4) -> Mesh {
        Mesh { positions: self.positions.iter().map(|p| m.pt(V3::from_f32(*p)).to_f32()).collect(), triangles: self.triangles.clone() }
    }
    pub fn append(&mut self, o: &Mesh, m: &M4) {
        let off = self.positions.len() as u32;
        self.positions.extend(o.positions.iter().map(|p| m.pt(V3::from_f32(*p)).to_f32()));
        self.triangles.extend(o.triangles.iter().map(|t| [t[0] + off, t[1] + off, t[2] + off]));
    }
    /// Face normal (unit) and area of triangle i.
    pub fn face(&self, i: usize) -> (V3, f64) {
        let [a, b, c] = self.tri(i);
        let n = (b - a).cross(c - a);
        let l = n.len();
        (if l > 0.0 { n / l } else { V3::ZERO }, l * 0.5)
    }
    pub fn mass_props(&self) -> MassProps {
        // Signed tetrahedra from the origin (Tonon 2004 style second moments).
        let mut vol = 0.0;
        let mut c = V3::ZERO;
        let (mut xx, mut yy, mut zz, mut xy, mut yz, mut xz) = (0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
        let mut area = 0.0;
        // Reference point near the mesh to keep the sums well conditioned.
        let r = self.aabb().centre();
        for i in 0..self.triangles.len() {
            let [a, b, d] = self.tri(i);
            let (a, b, d) = (a - r, b - r, d - r);
            area += (b - a).cross(d - a).len() * 0.5;
            let v = a.dot(b.cross(d)) / 6.0;
            vol += v;
            c += (a + b + d) * (v / 4.0);
            let f = |p: fn(V3) -> f64, q: fn(V3) -> f64| {
                // integral of p*q over tetra (0,a,b,d) = v/20 * (sum_i p_i q_i + (sum p)(sum q))
                let s = p(a) * q(a) + p(b) * q(b) + p(d) * q(d) + (p(a) + p(b) + p(d)) * (q(a) + q(b) + q(d));
                v / 20.0 * s
            };
            let x = |p: V3| p.x;
            let y = |p: V3| p.y;
            let z = |p: V3| p.z;
            xx += f(x, x);
            yy += f(y, y);
            zz += f(z, z);
            xy += f(x, y);
            yz += f(y, z);
            xz += f(x, z);
        }
        if vol.abs() < 1e-300 {
            return MassProps { area, ..Default::default() };
        }
        let cm = c / vol;
        // Second moments about the reference point to inertia about the centroid.
        let (sxx, syy, szz) = (xx - vol * cm.x * cm.x, yy - vol * cm.y * cm.y, zz - vol * cm.z * cm.z);
        let (sxy, syz, sxz) = (xy - vol * cm.x * cm.y, yz - vol * cm.y * cm.z, xz - vol * cm.x * cm.z);
        MassProps {
            volume: vol,
            centroid: cm + r,
            inertia: [syy + szz, sxx + szz, sxx + syy, -sxy, -syz, -sxz],
            area,
        }
    }
    /// Counts edges used by other than two triangles (0 means closed and manifold).
    pub fn open_edges(&self) -> usize {
        let mut m: HashMap<(u32, u32), i32> = HashMap::new();
        for t in &self.triangles {
            for k in 0..3 {
                let (a, b) = (t[k], t[(k + 1) % 3]);
                *m.entry((a.min(b), a.max(b))).or_insert(0) += 1;
            }
        }
        m.values().filter(|&&n| n != 2).count()
    }
    /// Merges vertices closer than eps (needed for STL, which repeats every corner).
    pub fn weld(&mut self, eps: f32) {
        let mut map: HashMap<(i64, i64, i64), u32> = HashMap::new();
        let inv = 1.0 / eps as f64;
        let mut np = Vec::new();
        let mut remap = Vec::with_capacity(self.positions.len());
        for p in &self.positions {
            let k = ((p[0] as f64 * inv).round() as i64, (p[1] as f64 * inv).round() as i64, (p[2] as f64 * inv).round() as i64);
            let id = *map.entry(k).or_insert_with(|| {
                np.push(*p);
                (np.len() - 1) as u32
            });
            remap.push(id);
        }
        self.positions = np;
        self.triangles = self
            .triangles
            .iter()
            .map(|t| [remap[t[0] as usize], remap[t[1] as usize], remap[t[2] as usize]])
            .filter(|t| t[0] != t[1] && t[1] != t[2] && t[0] != t[2])
            .collect();
    }
    /// A primitive box (for tests and generated fixtures).
    pub fn cuboid(lo: V3, hi: V3) -> Mesh {
        let p = |x: f64, y: f64, z: f64| [x as f32, y as f32, z as f32];
        let positions = vec![
            p(lo.x, lo.y, lo.z),
            p(hi.x, lo.y, lo.z),
            p(hi.x, hi.y, lo.z),
            p(lo.x, hi.y, lo.z),
            p(lo.x, lo.y, hi.z),
            p(hi.x, lo.y, hi.z),
            p(hi.x, hi.y, hi.z),
            p(lo.x, hi.y, hi.z),
        ];
        let triangles = vec![
            [0, 2, 1], [0, 3, 2], [4, 5, 6], [4, 6, 7], [0, 1, 5], [0, 5, 4],
            [1, 2, 6], [1, 6, 5], [2, 3, 7], [2, 7, 6], [3, 0, 4], [3, 4, 7],
        ];
        Mesh { positions, triangles }
    }
    /// A closed cylinder along +Z from z0 to z1 (outward normals).
    pub fn cylinder(c: V3, r: f64, z0: f64, z1: f64, seg: usize) -> Mesh {
        let mut m = Mesh::default();
        for k in 0..seg {
            let a = std::f64::consts::TAU * k as f64 / seg as f64;
            m.positions.push([(c.x + r * a.cos()) as f32, (c.y + r * a.sin()) as f32, z0 as f32]);
            m.positions.push([(c.x + r * a.cos()) as f32, (c.y + r * a.sin()) as f32, z1 as f32]);
        }
        let b = m.positions.len() as u32;
        m.positions.push([c.x as f32, c.y as f32, z0 as f32]);
        m.positions.push([c.x as f32, c.y as f32, z1 as f32]);
        for k in 0..seg as u32 {
            let n = (k + 1) % seg as u32;
            let (a0, a1, b0, b1) = (2 * k, 2 * k + 1, 2 * n, 2 * n + 1);
            m.triangles.push([a0, b0, b1]);
            m.triangles.push([a0, b1, a1]);
            m.triangles.push([b, b0, a0]);
            m.triangles.push([b + 1, a1, b1]);
        }
        m
    }
    pub fn sphere(c: V3, r: f64, seg: usize) -> Mesh {
        let mut m = Mesh::default();
        let rings = seg / 2;
        for i in 0..=rings {
            let th = std::f64::consts::PI * i as f64 / rings as f64;
            for k in 0..seg {
                let ph = std::f64::consts::TAU * k as f64 / seg as f64;
                m.positions.push((c + v3(th.sin() * ph.cos(), th.sin() * ph.sin(), th.cos()) * r).to_f32());
            }
        }
        for i in 0..rings as u32 {
            for k in 0..seg as u32 {
                let n = (k + 1) % seg as u32;
                let (a, b, cc, d) = (i * seg as u32 + k, i * seg as u32 + n, (i + 1) * seg as u32 + k, (i + 1) * seg as u32 + n);
                m.triangles.push([a, cc, d]);
                m.triangles.push([a, d, b]);
            }
        }
        m.weld(1e-6 * r.max(1.0) as f32);
        m
    }
}

// ---------------------------------------------------------------- STL

pub fn read_stl(path: &Path) -> Result<Mesh, String> {
    let mut buf = Vec::new();
    std::fs::File::open(path).and_then(|mut f| f.read_to_end(&mut buf)).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut m = Mesh::default();
    let binary = buf.len() >= 84 && {
        let n = u32::from_le_bytes([buf[80], buf[81], buf[82], buf[83]]) as usize;
        84 + n * 50 == buf.len()
    };
    if binary {
        let n = u32::from_le_bytes([buf[80], buf[81], buf[82], buf[83]]) as usize;
        for i in 0..n {
            let o = 84 + i * 50 + 12;
            let f = |k: usize| f32::from_le_bytes([buf[o + k * 4], buf[o + k * 4 + 1], buf[o + k * 4 + 2], buf[o + k * 4 + 3]]);
            let b = m.positions.len() as u32;
            for v in 0..3 {
                m.positions.push([f(v * 3), f(v * 3 + 1), f(v * 3 + 2)]);
            }
            m.triangles.push([b, b + 1, b + 2]);
        }
    } else {
        let s = String::from_utf8_lossy(&buf);
        let mut cur = Vec::new();
        for line in s.lines() {
            let mut it = line.split_whitespace();
            if it.next() == Some("vertex") {
                let v: Vec<f32> = it.filter_map(|x| x.parse().ok()).collect();
                if v.len() == 3 {
                    cur.push([v[0], v[1], v[2]]);
                }
                if cur.len() == 3 {
                    let b = m.positions.len() as u32;
                    m.positions.extend(cur.drain(..));
                    m.triangles.push([b, b + 1, b + 2]);
                }
            }
        }
    }
    let scale = m.aabb().size().max_elem().max(1e-9);
    m.weld((scale * 1e-7) as f32);
    Ok(m)
}

pub fn write_stl(path: &Path, m: &Mesh) -> std::io::Result<()> {
    let mut out = vec![0u8; 80];
    out.extend((m.triangles.len() as u32).to_le_bytes());
    for i in 0..m.triangles.len() {
        let (n, _) = m.face(i);
        for x in n.to_f32() {
            out.extend(x.to_le_bytes());
        }
        for v in m.triangles[i] {
            for x in m.positions[v as usize] {
                out.extend(x.to_le_bytes());
            }
        }
        out.extend([0u8, 0u8]);
    }
    std::fs::write(path, out)
}

// ---------------------------------------------------------------- GLB

/// One mesh node of a glTF scene, flattened: its world matrix and its material name.
#[derive(Clone, Debug)]
pub struct GlbObject {
    pub name: String,
    pub world: M4,
    pub mesh: Mesh,
    pub material: String,
    pub base_color: [f64; 4],
    pub metallic: f64,
    pub roughness: f64,
}

pub fn read_glb(path: &Path) -> Result<Vec<GlbObject>, String> {
    let buf = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if buf.len() < 20 || &buf[0..4] != b"glTF" {
        return Err(format!("{}: not a GLB file", path.display()));
    }
    let u32at = |o: usize| u32::from_le_bytes([buf[o], buf[o + 1], buf[o + 2], buf[o + 3]]) as usize;
    let jlen = u32at(12);
    let json: serde_json::Value = serde_json::from_slice(&buf[20..20 + jlen]).map_err(|e| e.to_string())?;
    let mut bin: &[u8] = &[];
    let bo = 20 + jlen;
    if bo + 8 <= buf.len() {
        let blen = u32at(bo);
        bin = &buf[bo + 8..bo + 8 + blen];
    }
    let arr = |k: &str| json.get(k).and_then(|v| v.as_array()).cloned().unwrap_or_default();
    let nodes = arr("nodes");
    let meshes = arr("meshes");
    let accessors = arr("accessors");
    let views = arr("bufferViews");
    let materials = arr("materials");
    let num = |v: &serde_json::Value, k: &str| v.get(k).and_then(|x| x.as_u64()).unwrap_or(0) as usize;

    let read_acc = |ai: usize| -> Result<(Vec<f64>, usize), String> {
        let a = &accessors[ai];
        let count = num(a, "count");
        let ncomp = match a.get("type").and_then(|t| t.as_str()).unwrap_or("SCALAR") {
            "VEC3" => 3,
            "VEC2" => 2,
            "VEC4" => 4,
            _ => 1,
        };
        let ct = num(a, "componentType");
        let csize = match ct {
            5126 | 5125 => 4,
            5123 | 5122 => 2,
            _ => 1,
        };
        let v = &views[num(a, "bufferView")];
        let off = num(v, "byteOffset") + num(a, "byteOffset");
        let stride = v.get("byteStride").and_then(|x| x.as_u64()).map(|x| x as usize).unwrap_or(ncomp * csize);
        let mut out = Vec::with_capacity(count * ncomp);
        for i in 0..count {
            for c in 0..ncomp {
                let o = off + i * stride + c * csize;
                let x = match ct {
                    5126 => f32::from_le_bytes([bin[o], bin[o + 1], bin[o + 2], bin[o + 3]]) as f64,
                    5125 => u32::from_le_bytes([bin[o], bin[o + 1], bin[o + 2], bin[o + 3]]) as f64,
                    5123 => u16::from_le_bytes([bin[o], bin[o + 1]]) as f64,
                    5122 => i16::from_le_bytes([bin[o], bin[o + 1]]) as f64,
                    _ => bin[o] as f64,
                };
                out.push(x);
            }
        }
        Ok((out, ncomp))
    };

    // World matrices through the node tree.
    let mut world = vec![None::<M4>; nodes.len()];
    let local = |n: &serde_json::Value| -> M4 {
        if let Some(m) = n.get("matrix").and_then(|m| m.as_array()) {
            let a: Vec<f64> = m.iter().map(|x| x.as_f64().unwrap_or(0.0)).collect();
            return M4::from_col_major(&a);
        }
        let g = |k: &str, d: Vec<f64>| n.get(k).and_then(|x| x.as_array()).map(|a| a.iter().map(|x| x.as_f64().unwrap_or(0.0)).collect()).unwrap_or(d);
        let t = g("translation", vec![0.0; 3]);
        let r = g("rotation", vec![0.0, 0.0, 0.0, 1.0]);
        let s = g("scale", vec![1.0; 3]);
        let mut m = M4::from_quat(r[3], r[0], r[1], r[2], v3(t[0], t[1], t[2]));
        for i in 0..3 {
            for c in 0..3 {
                m.0[i][c] *= s[c];
            }
        }
        m
    };
    let roots: Vec<usize> = json
        .get("scenes")
        .and_then(|s| s.as_array())
        .and_then(|s| s.get(json.get("scene").and_then(|x| x.as_u64()).unwrap_or(0) as usize))
        .and_then(|s| s.get("nodes"))
        .and_then(|n| n.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_u64()).map(|x| x as usize).collect())
        .unwrap_or_else(|| (0..nodes.len()).collect());
    let mut stack: Vec<(usize, M4)> = roots.iter().map(|&r| (r, M4::IDENTITY)).collect();
    while let Some((i, parent)) = stack.pop() {
        let w = parent.mul(&local(&nodes[i]));
        world[i] = Some(w);
        if let Some(ch) = nodes[i].get("children").and_then(|c| c.as_array()) {
            for c in ch.iter().filter_map(|x| x.as_u64()) {
                stack.push((c as usize, w));
            }
        }
    }

    let mut out = Vec::new();
    for (i, n) in nodes.iter().enumerate() {
        let Some(mi) = n.get("mesh").and_then(|m| m.as_u64()) else { continue };
        let Some(w) = world[i] else { continue };
        let mesh_json = &meshes[mi as usize];
        let name = n
            .get("name")
            .and_then(|x| x.as_str())
            .or_else(|| mesh_json.get("name").and_then(|x| x.as_str()))
            .map(|s| s.to_string())
            .unwrap_or_else(|| format!("node_{i}"));
        let mut mesh = Mesh::default();
        let mut mat_i = None;
        for prim in mesh_json.get("primitives").and_then(|p| p.as_array()).cloned().unwrap_or_default() {
            if prim.get("mode").and_then(|m| m.as_u64()).unwrap_or(4) != 4 {
                continue;
            }
            let Some(pa) = prim.get("attributes").and_then(|a| a.get("POSITION")).and_then(|x| x.as_u64()) else { continue };
            let (pos, _) = read_acc(pa as usize)?;
            let base = mesh.positions.len() as u32;
            for c in pos.chunks(3) {
                mesh.positions.push([c[0] as f32, c[1] as f32, c[2] as f32]);
            }
            let nv = (pos.len() / 3) as u32;
            if let Some(ii) = prim.get("indices").and_then(|x| x.as_u64()) {
                let (idx, _) = read_acc(ii as usize)?;
                for c in idx.chunks(3) {
                    mesh.triangles.push([base + c[0] as u32, base + c[1] as u32, base + c[2] as u32]);
                }
            } else {
                for k in (0..nv).step_by(3) {
                    mesh.triangles.push([base + k, base + k + 1, base + k + 2]);
                }
            }
            if mat_i.is_none() {
                mat_i = prim.get("material").and_then(|x| x.as_u64()).map(|x| x as usize);
            }
        }
        let (mut material, mut base_color, mut metallic, mut roughness) = (String::new(), [0.5, 0.5, 0.5, 1.0], 0.0, 0.5);
        if let Some(m) = mat_i.and_then(|k| materials.get(k)) {
            material = m.get("name").and_then(|x| x.as_str()).unwrap_or("").to_string();
            if let Some(p) = m.get("pbrMetallicRoughness") {
                if let Some(c) = p.get("baseColorFactor").and_then(|c| c.as_array()) {
                    for k in 0..4 {
                        base_color[k] = c.get(k).and_then(|x| x.as_f64()).unwrap_or(1.0);
                    }
                }
                metallic = p.get("metallicFactor").and_then(|x| x.as_f64()).unwrap_or(1.0);
                roughness = p.get("roughnessFactor").and_then(|x| x.as_f64()).unwrap_or(1.0);
            }
        }
        out.push(GlbObject { name, world: w, mesh, material, base_color, metallic, roughness });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cuboid_mass() {
        let m = Mesh::cuboid(v3(0.0, 0.0, 0.0), v3(2.0, 3.0, 4.0));
        let p = m.mass_props();
        assert!((p.volume - 24.0).abs() < 1e-9);
        assert!((p.centroid - v3(1.0, 1.5, 2.0)).len() < 1e-9);
        // Ixx = V (b^2 + c^2) / 12 = 24 * 25 / 12 = 50
        assert!((p.inertia[0] - 50.0).abs() < 1e-6, "{:?}", p.inertia);
        assert_eq!(m.open_edges(), 0);
    }
    #[test]
    fn cylinder_closed() {
        let m = Mesh::cylinder(V3::ZERO, 2.0, 0.0, 5.0, 64);
        assert_eq!(m.open_edges(), 0);
        let p = m.mass_props();
        let exact = std::f64::consts::PI * 4.0 * 5.0;
        assert!((p.volume - exact).abs() / exact < 0.01);
    }
}
