//! The project model the report works on: parts (meshes placed at home), links and joints
//! (optional kinematics), named poses, and the generic loaders that build it from a ViaForm
//! assembly description, a GLB scene, STL files or a folder of them.
//!
//! Units: millimetres and degrees. Every input in metres (glTF, SI joint origins) is scaled.

use crate::math::{v3, Aabb, M4, V3};
use crate::mesh::{read_glb, read_stl, Mesh};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// What a part is, from its material and name (generic engineering vocabulary only).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PartClass {
    Printed,
    Soft,
    Fastener,
    Hardware,
    Actuator,
    Electronic,
    Other,
}

impl PartClass {
    pub fn classify(name: &str, material: &str) -> PartClass {
        let n = name.to_lowercase();
        let m = material.to_lowercase();
        let has = |s: &str, ws: &[&str]| ws.iter().any(|w| s.contains(w));
        if has(&n, &["screw", "bolt", "nut", "washer", "insert", "rivet", "dowel", "pin_", "_pin", "circlip"]) || n.starts_with("pin") {
            PartClass::Fastener
        } else if has(&n, &["servo", "motor", "actuator", "gearbox"]) || has(&m, &["servo", "motor"]) {
            PartClass::Actuator
        } else if has(&n, &["board", "pcb", "sensor", "fsr", "encoder", "fan"]) || has(&m, &["board", "pcb"]) {
            PartClass::Electronic
        } else if has(&m, &["tpu", "rubber", "silicone", "foam", "pad", "soft"]) || has(&n, &["pad", "skin", "bellows", "boot"]) {
            PartClass::Soft
        } else if has(&m, &["steel", "alu", "brass", "bronze", "metal", "magnet"]) || has(&n, &["magnet", "bearing", "spring"]) {
            PartClass::Hardware
        } else if has(&m, &["petg", "pla", "abs", "asa", "nylon", "pa12", "print", "shell", "core", "mech"]) {
            PartClass::Printed
        } else {
            PartClass::Other
        }
    }
    pub fn label(&self) -> &'static str {
        match self {
            PartClass::Printed => "printed",
            PartClass::Soft => "printed soft",
            PartClass::Fastener => "fastener",
            PartClass::Hardware => "hardware",
            PartClass::Actuator => "actuator",
            PartClass::Electronic => "electronics",
            PartClass::Other => "other",
        }
    }
    pub fn is_bought(&self) -> bool {
        !matches!(self, PartClass::Printed | PartClass::Soft | PartClass::Other)
    }
}

/// Density in g/cm3 from a material name (FDM infill not applied).
pub fn density_g_cm3(material: &str) -> f64 {
    let m = material.to_lowercase();
    let table = [
        ("petg", 1.27), ("pla", 1.24), ("abs", 1.04), ("asa", 1.07), ("tpu", 1.21), ("nylon", 1.14), ("pa12", 1.01),
        ("steel", 7.85), ("stainless", 7.9), ("alu", 2.70), ("brass", 8.5), ("bronze", 8.8), ("magnet", 7.5), ("ndfeb", 7.5),
        ("board", 1.85), ("pcb", 1.85), ("fr4", 1.85),
    ];
    table.iter().find(|(k, _)| m.contains(k)).map(|(_, d)| *d).unwrap_or(1.2)
}

#[derive(Clone, Debug)]
pub struct Part {
    pub name: String,
    /// Index into Project::meshes (several parts may share a mesh).
    pub mesh: usize,
    /// Mesh frame to the project frame at the home pose (mm).
    pub home: M4,
    pub link: String,
    pub material: String,
    pub class: PartClass,
    pub color: [f64; 4],
    pub part_no: Option<String>,
    /// Declared mass (g) when the source gives one (catalogue or slicer mass).
    pub mass_g: Option<f64>,
    /// Print orientation: mesh frame to bed frame (bed +Z up), when the source gives it.
    pub print_pose: Option<M4>,
    pub file: Option<PathBuf>,
}

#[derive(Clone, Debug)]
pub struct Joint {
    pub name: String,
    pub parent: String,
    pub child: String,
    /// Joint frame in the parent link frame (mm).
    pub origin: M4,
    pub axis: V3,
    pub limits: (f64, f64),
    pub kind: String,
    /// (driving joint, ratio): q = ratio * q_driver.
    pub coupled: Option<(String, f64)>,
}

#[derive(Clone, Debug, Default)]
pub struct Project {
    pub name: String,
    pub source: PathBuf,
    pub meshes: Vec<Mesh>,
    pub parts: Vec<Part>,
    pub joints: Vec<Joint>,
    /// Link names, root first.
    pub links: Vec<String>,
    pub poses: BTreeMap<String, BTreeMap<String, f64>>,
    /// Routed elements (cables, tendons, hoses): name, points fixed to links (mm, link frame at home).
    pub paths: Vec<RoutedPath>,
    /// Raw source document (for optional keys a caller wants).
    pub raw: Value,
}

#[derive(Clone, Debug)]
pub struct RoutedPath {
    pub name: String,
    pub group: String,
    pub points: Vec<(String, V3)>,
}

impl Project {
    pub fn root_link(&self) -> String {
        self.links.first().cloned().unwrap_or_else(|| "root".into())
    }
    pub fn joint(&self, name: &str) -> Option<&Joint> {
        self.joints.iter().find(|j| j.name == name)
    }
    /// Link frames (mm) for joint angles q (deg). Links without a joint sit at identity.
    pub fn fk(&self, q: &BTreeMap<String, f64>) -> BTreeMap<String, M4> {
        let mut out: BTreeMap<String, M4> = BTreeMap::new();
        fn get(p: &Project, name: &str, q: &BTreeMap<String, f64>, out: &mut BTreeMap<String, M4>, depth: usize) -> M4 {
            if let Some(m) = out.get(name) {
                return *m;
            }
            let m = match p.joints.iter().find(|j| j.child == name) {
                Some(j) if depth < 64 => {
                    let parent = get(p, &j.parent.clone(), q, out, depth + 1);
                    let ang = match &j.coupled {
                        Some((d, r)) => q.get(d).copied().unwrap_or(0.0) * r,
                        None => q.get(&j.name).copied().unwrap_or(0.0),
                    };
                    let mv = if j.kind == "prismatic" { M4::translation(j.axis.norm() * ang) } else { M4::rotation(j.axis, ang.to_radians()) };
                    parent.mul(&j.origin).mul(&mv)
                }
                _ => M4::IDENTITY,
            };
            out.insert(name.to_string(), m);
            m
        }
        for l in self.links.clone() {
            get(self, &l, q, &mut out, 0);
        }
        out
    }
    /// World matrix of every part for pose q, with `world` placing the root link.
    pub fn part_matrices(&self, q: &BTreeMap<String, f64>, world: &M4) -> Vec<M4> {
        let t = self.fk(q);
        let t0 = self.fk(&BTreeMap::new());
        self.parts
            .iter()
            .map(|p| {
                let a = t.get(&p.link).copied().unwrap_or(M4::IDENTITY);
                let b = t0.get(&p.link).copied().unwrap_or(M4::IDENTITY);
                world.mul(&a).mul(&b.inverse()).mul(&p.home)
            })
            .collect()
    }
    /// World matrix of every part for an episode state: links with a recorded world pose are
    /// placed by it, the others by forward kinematics from q and `world`.
    pub fn frame_matrices(&self, q: &BTreeMap<String, f64>, world: &M4, links: &BTreeMap<String, M4>) -> Vec<M4> {
        if links.is_empty() {
            return self.part_matrices(q, world);
        }
        let t = self.fk(q);
        let t0 = self.fk(&BTreeMap::new());
        self.parts
            .iter()
            .map(|p| {
                let b = t0.get(&p.link).copied().unwrap_or(M4::IDENTITY);
                let a = match links.get(&p.link) {
                    Some(m) => *m,
                    None => world.mul(&t.get(&p.link).copied().unwrap_or(M4::IDENTITY)),
                };
                a.mul(&b.inverse()).mul(&p.home)
            })
            .collect()
    }
    /// Joint angles (degrees) that the recorded link poses imply, revolute joints only.
    pub fn q_from_links(&self, links: &BTreeMap<String, M4>) -> BTreeMap<String, f64> {
        let mut q = BTreeMap::new();
        for j in &self.joints {
            if j.kind == "prismatic" || j.coupled.is_some() {
                continue;
            }
            let (Some(pa), Some(ch)) = (links.get(&j.parent), links.get(&j.child)) else { continue };
            let r = j.origin.inverse().mul(&pa.inverse()).mul(ch);
            let [w, x, y, z] = quat_wxyz(&r);
            let a = j.axis.norm();
            let ang = 2.0 * (x * a.x + y * a.y + z * a.z).atan2(w);
            let mut d = ang.to_degrees();
            if d > 180.0 {
                d -= 360.0;
            } else if d < -180.0 {
                d += 360.0;
            }
            q.insert(j.name.clone(), d);
        }
        q
    }
    /// The project placement most recorded link poses agree on, and the links that agree with
    /// it (within 2 mm and 2 degrees). See [`load_episode_mapped`].
    pub fn fit_world(&self, q: &BTreeMap<String, f64>, links: &BTreeMap<String, M4>) -> (M4, Vec<String>) {
        let t = self.fk(q);
        let cand: Vec<(String, M4)> = links.iter().filter_map(|(k, m)| t.get(k).map(|f| (k.clone(), m.mul(&f.inverse())))).collect();
        let close = |a: &M4, b: &M4| {
            let r = a.inverse().mul(b);
            let [w, ..] = quat_wxyz(&r);
            (a.trans() - b.trans()).len() <= 2.0 && 2.0 * w.abs().min(1.0).acos().to_degrees() <= 2.0
        };
        // Ties go to the link furthest from the root, nearest the end where contact happens.
        let depth = |l: &str| {
            let (mut d, mut cur) = (0usize, l.to_string());
            while let Some(j) = self.joints.iter().find(|j| j.child == cur) {
                d += 1;
                cur = j.parent.clone();
                if d > self.joints.len() {
                    break;
                }
            }
            d
        };
        let best = cand.iter().max_by_key(|(k, a)| (cand.iter().filter(|(_, b)| close(a, b)).count(), depth(k)));
        match best {
            Some((_, w)) => (*w, cand.iter().filter(|(_, b)| close(w, b)).map(|x| x.0.clone()).collect()),
            None => (M4::IDENTITY, vec![]),
        }
    }
    pub fn pose(&self, name: &str) -> BTreeMap<String, f64> {
        self.poses.get(name).cloned().unwrap_or_default()
    }
    pub fn bounds(&self, mats: &[M4], visible: &[bool]) -> Aabb {
        let mut b = Aabb::EMPTY;
        for (i, p) in self.parts.iter().enumerate() {
            if visible.get(i).copied().unwrap_or(true) {
                b = b.union(&self.meshes[p.mesh].aabb().transformed(&mats[i]));
            }
        }
        b
    }
    /// Links that are descendants of `link` (including it).
    pub fn subtree(&self, link: &str) -> Vec<String> {
        let mut out = vec![link.to_string()];
        let mut i = 0;
        while i < out.len() {
            for j in &self.joints {
                if j.parent == out[i] && !out.contains(&j.child) {
                    out.push(j.child.clone());
                }
            }
            i += 1;
        }
        out
    }
    pub fn triangle_count(&self) -> usize {
        self.parts.iter().map(|p| self.meshes[p.mesh].triangles.len()).sum()
    }
}

// ---------------------------------------------------------------- loading

fn f(v: &Value) -> f64 {
    v.as_f64().unwrap_or(0.0)
}
fn arr(v: &Value, k: &str) -> Vec<Value> {
    v.get(k).and_then(|x| x.as_array()).cloned().unwrap_or_default()
}
fn s<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(|x| x.as_str()).unwrap_or("")
}
fn vec3(v: &Value) -> V3 {
    let a = v.as_array().cloned().unwrap_or_default();
    if a.len() >= 3 { v3(f(&a[0]), f(&a[1]), f(&a[2])) } else { V3::ZERO }
}
fn nums(v: &Value) -> Vec<f64> {
    v.as_array().map(|a| a.iter().map(f).collect()).unwrap_or_default()
}

/// Options that steer loading.
#[derive(Clone, Debug, Default)]
pub struct LoadOptions {
    /// Mesh file to use with a JSON assembly (GLB or STL); else found next to it.
    pub meshes: Option<PathBuf>,
    /// Name substrings of objects to leave out (fixtures, coupons).
    pub exclude: Vec<String>,
}

/// glTF is Y-up; ViaForm projects are Z-up (as Blender imports glTF): (x, y, z) -> (x, -z, y).
pub fn gltf_to_project() -> M4 {
    M4::from_rt([[1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0]], V3::ZERO)
}

/// Loads any supported input: an assembly JSON (links, joints, occurrences), a GLB, an STL, or a
/// folder holding one of them (assembly JSON first, else GLB, else every STL).
pub fn load(path: &Path, opt: &LoadOptions) -> Result<Project, String> {
    let path = path.to_path_buf();
    if path.is_dir() {
        let mut entries: Vec<PathBuf> = std::fs::read_dir(&path).map_err(|e| e.to_string())?.filter_map(|e| e.ok().map(|e| e.path())).collect();
        entries.sort();
        let is_asm = |p: &PathBuf| {
            p.extension().map(|e| e == "json").unwrap_or(false)
                && std::fs::read_to_string(p).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()).map(|v| v.get("joints").is_some() || v.get("occurrences").is_some()).unwrap_or(false)
        };
        if let Some(a) = entries.iter().find(|p| p.file_name().map(|n| n == "assembly.json").unwrap_or(false)).or_else(|| entries.iter().find(|p| is_asm(p))) {
            return load_assembly_json(a, opt);
        }
        if let Some(g) = entries.iter().find(|p| p.extension().map(|e| e == "glb").unwrap_or(false)) {
            return load_glb(g, opt);
        }
        let stls: Vec<PathBuf> = entries.into_iter().filter(|p| p.extension().map(|e| e.eq_ignore_ascii_case("stl")).unwrap_or(false)).collect();
        if stls.is_empty() {
            return Err(format!("{}: no assembly JSON, GLB or STL inside", path.display()));
        }
        return load_stls(&path, &stls, opt);
    }
    match path.extension().and_then(|e| e.to_str()).map(|e| e.to_lowercase()).as_deref() {
        Some("json") => load_assembly_json(&path, opt),
        Some("glb") => load_glb(&path, opt),
        Some("stl") => load_stls(path.parent().unwrap_or(Path::new(".")), &[path.clone()], opt),
        Some("step") | Some("stp") => Err(format!("{}: STEP input needs SolidCraft tessellation; export GLB or STL from ViaForm first", path.display())),
        _ => Err(format!("{}: unsupported input (assembly JSON, GLB, STL or a folder)", path.display())),
    }
}

fn excluded(name: &str, opt: &LoadOptions) -> bool {
    opt.exclude.iter().any(|x| !x.is_empty() && name.contains(x.as_str()))
}

fn load_stls(dir: &Path, files: &[PathBuf], opt: &LoadOptions) -> Result<Project, String> {
    let mut p = Project { name: dir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(), source: dir.to_path_buf(), links: vec!["root".into()], ..Default::default() };
    for fpath in files {
        let name = fpath.file_stem().unwrap().to_string_lossy().to_string();
        if excluded(&name, opt) {
            continue;
        }
        let mesh = read_stl(fpath)?;
        p.meshes.push(mesh);
        let class = PartClass::classify(&name, "");
        p.parts.push(Part {
            name,
            mesh: p.meshes.len() - 1,
            home: M4::IDENTITY,
            link: "root".into(),
            material: String::new(),
            class,
            color: [0.6, 0.6, 0.62, 1.0],
            part_no: None,
            mass_g: None,
            print_pose: None,
            file: Some(fpath.clone()),
        });
    }
    Ok(p)
}

fn load_glb(path: &Path, opt: &LoadOptions) -> Result<Project, String> {
    let objs = read_glb(path)?;
    let mut p = Project { name: path.file_stem().unwrap().to_string_lossy().to_string(), source: path.to_path_buf(), links: vec!["root".into()], ..Default::default() };
    let to_mm = M4::scale(1000.0).mul(&gltf_to_project());
    for o in objs {
        if excluded(&o.name, opt) || o.mesh.triangles.is_empty() {
            continue;
        }
        p.meshes.push(o.mesh);
        p.parts.push(Part {
            class: PartClass::classify(&o.name, &o.material),
            name: o.name,
            mesh: p.meshes.len() - 1,
            home: to_mm.mul(&o.world),
            link: "root".into(),
            material: o.material,
            color: o.base_color,
            part_no: None,
            mass_g: None,
            print_pose: None,
            file: Some(path.to_path_buf()),
        });
    }
    Ok(p)
}

/// The ViaForm assembly description: `links`, `joints` (origin_in_parent_m,
/// rotation_in_parent, axis_in_joint_frame, limits_deg, coupled_to), `occurrences` (name, link,
/// part, link_to_hand or a world matrix), `parts` (name, material, mass_g, files, part_no),
/// `bought` (name, link, mass_g), `poses_deg`, optional `paths` or `tendons`. Meshes come from
/// a GLB next to it (or LoadOptions::meshes), else from each part's STL placed by its occurrence.
pub fn load_assembly_json(path: &Path, opt: &LoadOptions) -> Result<Project, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let a: Value = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    let dir = path.parent().unwrap_or(Path::new("."));
    let mut p = Project { name: s(&a, "name").to_string(), source: path.to_path_buf(), ..Default::default() };
    if p.name.is_empty() {
        p.name = dir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    }
    // Links in order, root first.
    for l in arr(&a, "links") {
        let n = s(&l, "name");
        if !n.is_empty() {
            p.links.push(n.to_string());
        }
    }
    for j in arr(&a, "joints") {
        let o = j.get("origin_in_parent_m").map(vec3).unwrap_or(V3::ZERO) * 1000.0;
        let r = j.get("rotation_in_parent").and_then(|r| r.as_array()).map(|rows| {
            let mut m = [[0.0; 3]; 3];
            for (i, row) in rows.iter().enumerate().take(3) {
                let v = nums(row);
                for k in 0..3 {
                    m[i][k] = v.get(k).copied().unwrap_or(if i == k { 1.0 } else { 0.0 });
                }
            }
            m
        });
        let r = r.unwrap_or([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]);
        let lim = nums(j.get("limits_deg").unwrap_or(&Value::Null));
        let coupled = j.get("coupled_to").filter(|c| !c.is_null()).map(|c| (s(c, "joint").to_string(), c.get("ratio").map(f).unwrap_or(1.0)));
        p.joints.push(Joint {
            name: s(&j, "name").to_string(),
            parent: s(&j, "parent").to_string(),
            child: s(&j, "child").to_string(),
            origin: M4::from_rt(r, o),
            axis: j.get("axis_in_joint_frame").map(vec3).unwrap_or(V3::Z),
            limits: (lim.first().copied().unwrap_or(0.0), lim.get(1).copied().unwrap_or(0.0)),
            kind: j.get("type").and_then(|t| t.as_str()).unwrap_or("revolute").to_string(),
            coupled,
        });
    }
    for j in &p.joints {
        for l in [&j.parent, &j.child] {
            if !p.links.contains(l) {
                p.links.push(l.clone());
            }
        }
    }
    // Root first: a link that is no joint's child.
    if let Some(ri) = p.links.iter().position(|l| !p.joints.iter().any(|j| &j.child == l)) {
        let r = p.links.remove(ri);
        p.links.insert(0, r);
    }
    if p.links.is_empty() {
        p.links.push("root".into());
    }
    if let Some(ps) = a.get("poses_deg").and_then(|x| x.as_object()) {
        for (k, v) in ps {
            let mut m = BTreeMap::new();
            if let Some(o) = v.as_object() {
                for (j, x) in o {
                    m.insert(j.clone(), f(x));
                }
            }
            p.poses.insert(k.clone(), m);
        }
    }

    // Part metadata.
    let mut meta: BTreeMap<String, Value> = BTreeMap::new();
    for x in arr(&a, "parts").into_iter().chain(arr(&a, "bought")) {
        meta.insert(s(&x, "name").to_string(), x);
    }
    let mut occ_link: BTreeMap<String, (String, String)> = BTreeMap::new();
    let mut occ_bed: BTreeMap<String, M4> = BTreeMap::new();
    for o in arr(&a, "occurrences") {
        let pose = s(&o, "pose");
        if !pose.is_empty() && pose != "home" {
            continue;
        }
        occ_link.insert(s(&o, "name").to_string(), (s(&o, "link").to_string(), s(&o, "part").to_string()));
        if let Some(b) = o.get("bed_file_to_hand") {
            let v = nums(b);
            if v.len() >= 12 {
                occ_bed.insert(s(&o, "name").to_string(), M4::from_3x4(&v));
            }
        }
    }
    let link_for = |name: &str, p: &Project| -> String {
        if let Some((l, _)) = occ_link.get(name) {
            if !l.is_empty() {
                return l.clone();
            }
        }
        if let Some(l) = meta.get(name).map(|m| s(m, "link")).filter(|l| !l.is_empty()) {
            return l.to_string();
        }
        // A name that carries a joint name rides on the joint's child; else the longest link
        // name it contains; else the root.
        if let Some(j) = p.joints.iter().filter(|j| name.contains(j.name.as_str())).max_by_key(|j| j.name.len()) {
            return j.child.clone();
        }
        if let Some(l) = p.links.iter().filter(|l| name.contains(l.as_str())).max_by_key(|l| l.len()) {
            return l.clone();
        }
        p.root_link()
    };

    let glb = opt.meshes.clone().or_else(|| {
        let mut c: Vec<PathBuf> = std::fs::read_dir(dir).ok()?.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.extension().map(|e| e == "glb").unwrap_or(false)).collect();
        c.sort();
        // Prefer the home pose and the full (not light) export.
        c.sort_by_key(|p| {
            let n = p.file_name().unwrap().to_string_lossy().to_lowercase();
            (!n.contains("home") as u8, n.contains("light") as u8, n.len())
        });
        c.into_iter().next()
    });
    if let Some(g) = glb.filter(|g| g.extension().map(|e| e == "glb").unwrap_or(false)) {
        let to_mm = M4::scale(1000.0).mul(&gltf_to_project());
        for o in read_glb(&g)? {
            if excluded(&o.name, opt) || o.mesh.triangles.is_empty() {
                continue;
            }
            let m = meta.get(&o.name).or_else(|| occ_link.get(&o.name).and_then(|(_, part)| meta.get(part)));
            let material = m.map(|m| s(m, "material").to_string()).filter(|x| !x.is_empty()).unwrap_or_else(|| o.material.clone());
            let class = PartClass::classify(&o.name, &format!("{material} {}", o.material));
            let link = link_for(&o.name, &p);
            let home = to_mm.mul(&o.world);
            let print_pose = occ_bed.get(&o.name).map(|b| b.inverse().mul(&home));
            p.meshes.push(o.mesh);
            p.parts.push(Part {
                part_no: m.and_then(|m| m.get("part_no")).and_then(|x| x.as_str()).map(|x| x.to_string()),
                mass_g: m.and_then(|m| m.get("mass_g")).and_then(|x| x.as_f64()),
                name: o.name,
                mesh: p.meshes.len() - 1,
                home,
                link,
                material: if material.is_empty() { o.material } else { material },
                class,
                color: o.base_color,
                print_pose,
                file: Some(g.clone()),
            });
        }
    } else {
        // Per-part STL placed by its occurrence (link_to_hand in mm, row-major 3 x 4).
        for o in arr(&a, "occurrences") {
            let pose = s(&o, "pose");
            if !pose.is_empty() && pose != "home" {
                continue;
            }
            let name = s(&o, "name").to_string();
            if excluded(&name, opt) {
                continue;
            }
            let part = s(&o, "part");
            let Some(m) = meta.get(part) else { continue };
            let Some(stl) = m.get("files").and_then(|f| f.get("stl")).and_then(|x| x.as_str()) else { continue };
            let file = dir.join(stl);
            let mesh = read_stl(&file)?;
            let bed = o.get("bed_file_to_hand").map(nums).filter(|v| v.len() >= 12).map(|v| M4::from_3x4(&v)).unwrap_or(M4::IDENTITY);
            let material = s(m, "material").to_string();
            p.meshes.push(mesh);
            p.parts.push(Part {
                class: PartClass::classify(&name, &material),
                link: link_for(&name, &p),
                name,
                mesh: p.meshes.len() - 1,
                home: bed,
                material,
                color: [0.3, 0.3, 0.32, 1.0],
                part_no: m.get("part_no").and_then(|x| x.as_str()).map(|x| x.to_string()),
                mass_g: m.get("mass_g").and_then(|x| x.as_f64()),
                print_pose: Some(M4::IDENTITY),
                file: Some(file),
            });
        }
    }
    // Routed elements: `paths` or `tendons`, points {link, p_mm}.
    for t in arr(&a, "paths").into_iter().chain(arr(&a, "tendons")) {
        let pts: Vec<(String, V3)> = arr(&t, "points")
            .iter()
            .map(|q| (s(q, "link").to_string(), q.get("p_mm").map(vec3).unwrap_or_else(|| q.get("p_m").map(vec3).unwrap_or(V3::ZERO) * 1000.0)))
            .collect();
        if pts.len() >= 2 {
            let g = [s(&t, "unit"), s(&t, "group")].into_iter().find(|x| !x.is_empty()).unwrap_or("").to_string();
            p.paths.push(RoutedPath { name: s(&t, "name").to_string(), group: g, points: pts });
        }
    }
    p.raw = a;
    Ok(p)
}

/// A recorded episode: per frame, the pose of the project (root placement and joints) and of
/// free props (spheres). Generic form of the sim episodes; see docs/report/README.md.
#[derive(Clone, Debug, Default)]
pub struct Episode {
    pub label: String,
    pub dt: f64,
    pub frames: Vec<EpFrame>,
    pub prop_radius_mm: f64,
    pub prop_kind: String,
    pub t_contact: Option<f64>,
    pub raw: Value,
    /// The CAD the episode was recorded on, as it declares it (a sha256 or a prefix of one).
    pub cad_sha: Option<String>,
    /// Outcome when the episode states it: success, and the cause of a failure.
    pub success: Option<bool>,
    pub cause: Option<String>,
    /// Free status text of the episode (for example INTERIM).
    pub status: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct EpFrame {
    pub t: f64,
    pub world: M4,
    pub q: BTreeMap<String, f64>,
    pub prop: Option<M4>,
    pub contact: bool,
    pub contacts: Vec<EpContact>,
    pub series: BTreeMap<String, f64>,
    /// World pose of each listed link (project units, mm), when the episode records body
    /// poses instead of joint angles; these win over `q` and `world` for their link's parts.
    pub links: BTreeMap<String, M4>,
}

#[derive(Clone, Debug, Default)]
pub struct EpContact {
    pub link: String,
    pub p: V3,
    pub n: V3,
    pub force: f64,
    pub depth_mm: f64,
}

/// Rotation part of a rigid matrix as a unit quaternion [w, x, y, z].
pub fn quat_wxyz(m: &M4) -> [f64; 4] {
    let a = &m.0;
    let tr = a[0][0] + a[1][1] + a[2][2];
    if tr > 0.0 {
        let s = (tr + 1.0).sqrt() * 2.0;
        [0.25 * s, (a[2][1] - a[1][2]) / s, (a[0][2] - a[2][0]) / s, (a[1][0] - a[0][1]) / s]
    } else if a[0][0] > a[1][1] && a[0][0] > a[2][2] {
        let s = (1.0 + a[0][0] - a[1][1] - a[2][2]).sqrt() * 2.0;
        [(a[2][1] - a[1][2]) / s, 0.25 * s, (a[0][1] + a[1][0]) / s, (a[0][2] + a[2][0]) / s]
    } else if a[1][1] > a[2][2] {
        let s = (1.0 + a[1][1] - a[0][0] - a[2][2]).sqrt() * 2.0;
        [(a[0][2] - a[2][0]) / s, (a[0][1] + a[1][0]) / s, 0.25 * s, (a[1][2] + a[2][1]) / s]
    } else {
        let s = (1.0 + a[2][2] - a[0][0] - a[1][1]).sqrt() * 2.0;
        [(a[1][0] - a[0][1]) / s, (a[0][2] + a[2][0]) / s, (a[1][2] + a[2][1]) / s, 0.25 * s]
    }
}

/// A pose as `[x, y, z, qw, qx, qy, qz]` (metres) or `{pos | p: [x, y, z], quat | q: [w, x, y, z]}`.
fn pose_any(v: &Value) -> Option<M4> {
    if v.is_array() {
        return if nums(v).len() >= 7 { Some(pose7(v)) } else { None };
    }
    let p = v.get("pos").or_else(|| v.get("p")).or_else(|| v.get("xpos"))?;
    let pv = vec3(p) * 1000.0;
    let q = v.get("quat").or_else(|| v.get("q")).or_else(|| v.get("xquat")).map(nums).unwrap_or_default();
    Some(if q.len() >= 4 { M4::from_quat(q[0], q[1], q[2], q[3], pv) } else { M4::translation(pv) })
}

/// The CAD reference an episode declares: a string, or an object with a sha256 field.
fn cad_ref(v: &Value) -> Option<String> {
    let c = v.get("cad_assembly").or_else(|| v.get("cad_sha256")).or_else(|| v.get("assembly_sha256"))?;
    if let Some(s) = c.as_str() {
        return Some(s.to_string());
    }
    ["sha256", "assembly_sha256", "sha256_12", "sha"].iter().find_map(|k| c.get(*k).and_then(|x| x.as_str()).map(|s| s.to_string()))
}

fn pose7(v: &Value) -> M4 {
    let a = nums(v);
    if a.len() < 7 {
        return M4::IDENTITY;
    }
    M4::from_quat(a[3], a[4], a[5], a[6], v3(a[0], a[1], a[2]) * 1000.0)
}

/// Reads an episode file: `frames[]` with `t`, `hand_q_deg` or `q_deg` (list in `joint_order`
/// or the project's joint order, or a map), `links` with `link_names` (world poses
/// [x, y, z, qw, qx, qy, qz] in metres; the root link places the project) or `root`, `ball` or
/// `prop` pose, `contact` flag, optional `contacts`, and any numeric map (`tendon_N`, ...) as
/// named series.
pub fn load_episode(path: &Path, project: &Project) -> Result<Episode, String> {
    load_episode_mapped(path, project, &BTreeMap::new())
}

/// As [`load_episode`], with `link_map` naming the project link of a recorded body whose name
/// differs (body name to link name).
///
/// Recorded body poses come from a simulator whose body origins need not sit where the CAD
/// puts its link frames. Joint angles are read from the body orientations only, then every
/// body gives a candidate placement of the project (its recorded pose times the inverse of its
/// forward-kinematics pose). The placement most bodies agree on (2 mm, 2 degrees) becomes the
/// frame's `world`; bodies that agree keep their recorded pose, the others and every link that
/// was not recorded are placed by `world` and forward kinematics.
pub fn load_episode_mapped(path: &Path, project: &Project, link_map: &BTreeMap<String, String>) -> Result<Episode, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let e: Value = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    let names: Vec<String> = arr(&e, "link_names").iter().filter_map(|x| x.as_str().map(|x| x.to_string())).collect();
    let root = project.root_link();
    let ri = names.iter().position(|n| *n == root);
    let order: Vec<String> = {
        let jo: Vec<String> = arr(&e, "joint_order").iter().filter_map(|x| x.as_str().map(|x| x.to_string())).collect();
        if !jo.is_empty() { jo } else { project.joints.iter().map(|j| j.name.clone()).collect() }
    };
    let home = project.fk(&BTreeMap::new());
    let root_home = home.get(&root).copied().unwrap_or(M4::IDENTITY);
    let mut ep = Episode { label: s(&e, "label").to_string(), raw: e.clone(), ..Default::default() };
    let ball = e.get("ball").or_else(|| e.get("prop"));
    ep.prop_radius_mm = ball.and_then(|b| b.get("radius").map(f).or_else(|| b.get("diameter_m").map(|d| f(d) / 2.0))).unwrap_or(0.0) * 1000.0;
    ep.prop_kind = ball.map(|b| s(b, "kind").to_string()).unwrap_or_default();
    let outcome = e.get("outcome");
    ep.t_contact = outcome.and_then(|o| o.get("t_contact").or_else(|| o.get("first_contact"))).and_then(|x| x.as_f64());
    ep.success = outcome.and_then(|o| o.get("success")).and_then(|x| x.as_bool());
    ep.cause = outcome.and_then(|o| o.get("cause")).and_then(|x| x.as_str()).map(|x| x.to_string());
    ep.status = e.get("status").and_then(|x| x.as_str()).map(|x| x.to_string());
    ep.cad_sha = cad_ref(&e);
    // Body poses per frame: `body_names` plus `xpos` / `xquat` lists (world frame, metres).
    let bodies: Vec<String> = arr(&e, "body_names").iter().filter_map(|x| x.as_str().map(|x| x.to_string())).collect();
    // Named arrays: a frame array `x` is named by a top-level list `<stem>_names` of its length.
    let name_lists: Vec<(String, Vec<String>)> = e
        .as_object()
        .map(|o| o.iter().filter(|(k, _)| k.ends_with("_names") && *k != "body_names" && *k != "link_names").map(|(k, v)| (k.trim_end_matches("_names").to_string(), v.as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(|x| x.to_string())).collect()).unwrap_or_default())).collect())
        .unwrap_or_default();
    for fr in arr(&e, "frames") {
        let mut q = BTreeMap::new();
        let qv = fr.get("hand_q_deg").or_else(|| fr.get("q_deg"));
        if let Some(Value::Array(a)) = qv {
            for (k, x) in a.iter().enumerate() {
                if let Some(n) = order.get(k) {
                    q.insert(n.clone(), f(x));
                }
            }
        } else if let Some(Value::Object(o)) = qv {
            for (k, x) in o {
                q.insert(k.clone(), f(x));
            }
        }
        let world = if let (Some(i), Some(ls)) = (ri, fr.get("links").and_then(|l| l.as_array())) {
            pose7(&ls[i]).mul(&root_home.inverse())
        } else if let Some(r) = fr.get("root") {
            pose7(r)
        } else {
            M4::IDENTITY
        };
        let prop = fr.get("ball").or_else(|| fr.get("prop")).and_then(pose_any);
        let mut links = BTreeMap::new();
        if !bodies.is_empty() {
            let (xp, xq) = (arr(&fr, "xpos"), arr(&fr, "xquat"));
            for (k, n) in bodies.iter().enumerate() {
                let n = link_map.get(n).unwrap_or(n);
                if !project.links.contains(n) {
                    continue;
                }
                let (Some(p), Some(qq)) = (xp.get(k), xq.get(k)) else { continue };
                let qn = nums(qq);
                if qn.len() >= 4 {
                    links.insert(n.clone(), M4::from_quat(qn[0], qn[1], qn[2], qn[3], vec3(p) * 1000.0));
                }
            }
        }
        let mut series = BTreeMap::new();
        if let Some(o) = fr.as_object() {
            for (k, v) in o {
                if let Some(a) = v.as_array().filter(|a| !a.is_empty() && a.iter().all(|x| x.is_number())) {
                    if k == "xpos" || k == "xquat" {
                        continue;
                    }
                    let names = name_lists.iter().filter(|(stem, l)| l.len() == a.len() && k.starts_with(stem.as_str())).map(|x| &x.1).next();
                    for (i, x) in a.iter().enumerate() {
                        let n = names.and_then(|l| l.get(i)).cloned().unwrap_or_else(|| i.to_string());
                        series.insert(format!("{k}.{n}"), f(x));
                    }
                    continue;
                }
                if k == "contact_truth" || k == "ball" || k == "prop" {
                    continue;
                }
                if let Some(m) = v.as_object() {
                    for (kk, x) in m {
                        if let Some(n) = x.as_f64() {
                            series.insert(format!("{k}.{kk}"), n);
                        }
                    }
                } else if let Some(n) = v.as_f64() {
                    if k != "t" {
                        series.insert(k.clone(), n);
                    }
                }
            }
        }
        let contacts = arr(&fr, "contacts")
            .iter()
            .map(|c| EpContact {
                link: if s(c, "link").is_empty() { s(c, "geom").to_string() } else { s(c, "link").to_string() },
                p: c.get("p").or_else(|| c.get("pos")).map(vec3).unwrap_or(V3::ZERO) * 1000.0,
                n: c.get("n").map(vec3).unwrap_or(V3::ZERO),
                force: c.get("f_N").or_else(|| c.get("fn_n")).map(f).unwrap_or(0.0),
                depth_mm: c.get("depth_m").map(|x| f(x) * 1000.0).or_else(|| c.get("dist_mm").map(|x| -f(x).min(0.0))).unwrap_or(0.0),
            })
            .collect::<Vec<_>>();
        // Contacts without a normal: from the contact point toward the prop's centre.
        let mut contacts = contacts;
        if let Some(pm) = prop {
            for ck in contacts.iter_mut().filter(|ck| ck.n.len() < 1e-9) {
                let d = pm.trans() - ck.p;
                if d.len() > 1e-9 {
                    ck.n = d.norm();
                }
            }
        }
        let mut world = world;
        if q.is_empty() && !links.is_empty() {
            q = project.q_from_links(&links);
            if !bodies.is_empty() {
                let (w, inliers) = project.fit_world(&q, &links);
                world = w;
                links.retain(|k, _| inliers.contains(k));
            }
        }
        ep.frames.push(EpFrame {
            t: fr.get("t").map(f).unwrap_or(0.0),
            world,
            q,
            links,
            prop,
            contact: fr.get("contact").and_then(|x| x.as_bool()).unwrap_or(!contacts.is_empty()),
            contacts,
            series,
        });
    }
    if ep.frames.len() >= 2 {
        ep.dt = ep.frames[1].t - ep.frames[0].t;
    }
    Ok(ep)
}
