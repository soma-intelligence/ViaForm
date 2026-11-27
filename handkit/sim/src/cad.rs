//! The CAD hand as the simulator uses it: joints (origins, axes, limits, couplings), link
//! masses, centres of mass and inertias from `docs/handkit/cad/assembly.json` (written by the
//! `handkit-cad` crate from the printed solids), and the collision hulls of every printed part
//! from `docs/handkit/sim/cad_model/collision.json` (written by `handkit/sim/tools/cad_sync.py`
//! from the part STLs: our own approximate convex decomposition, see its manifest). The visual
//! meshes of the renders are the same STLs, decimated, in `cad_model/visual/`.
//!
//! Frames: every link frame is the CAD link frame (the joint frame of the joint that makes it);
//! the forearm frame is the SPEC hand frame (origin at the wrist flexion pin, +Z distal, +Y
//! dorsal, +X radial).
//!
//! One command regenerates everything after a CAD change: `handkit/sim/tools/sync_cad.sh`
//! (cad_sync.py, then `handkit-sim validate`, export and the compare renders). The simulator
//! checks the sha256 of assembly.json recorded in the manifest and refuses a stale geometry.

use std::path::Path;

use serde::Serialize;
use serde_json::Value;
use viaform_kin::math::{Iso3, UnitQuat, Vec3};
use viaform_kin::nalgebra::{Matrix3, Rotation3, Translation3};

/// One CAD joint.
#[derive(Clone, Debug, Serialize)]
pub struct CadJoint {
    pub name: String,
    pub parent: String,
    pub child: String,
    /// Joint frame in the parent link frame.
    #[serde(skip)]
    pub origin: Iso3,
    /// Axis in the joint (child link) frame.
    pub axis: [f64; 3],
    /// Limits, rad.
    pub limits: (f64, f64),
    /// DIP style coupling: (driving joint, ratio).
    pub coupled_to: Option<(String, f64)>,
    pub servo_id: Option<u8>,
}

/// One collision hull.
#[derive(Clone, Debug, Serialize)]
pub struct Hull {
    pub part: String,
    /// TPU 95A pad (soft, high friction) or PETG structure.
    pub pad: bool,
    pub points: Vec<[f64; 3]>,
}

/// One CAD link.
#[derive(Clone, Debug, Serialize)]
pub struct CadLink {
    pub name: String,
    pub mass: f64,
    pub com: [f64; 3],
    /// About the COM, link axes: `[ixx, iyy, izz, ixy, ixz, iyz]`.
    pub inertia: [f64; 6],
    pub parts: Vec<String>,
    pub hulls: Vec<Hull>,
    /// Link frame in the hand frame at the home pose.
    #[serde(skip)]
    pub home: Iso3,
}

/// The CAD hand.
#[derive(Clone, Debug, Serialize)]
pub struct CadHand {
    pub links: Vec<CadLink>,
    pub joints: Vec<CadJoint>,
    pub assembly_sha256: String,
    pub collision_method: String,
    /// Poses of the CAD export (deg per joint name).
    pub poses_deg: Vec<(String, Vec<(String, f64)>)>,
}

fn v3(v: &Value) -> [f64; 3] {
    let a = v.as_array().expect("3-vector");
    [a[0].as_f64().unwrap(), a[1].as_f64().unwrap(), a[2].as_f64().unwrap()]
}

fn rot(v: &Value) -> Rotation3<f64> {
    let r: Vec<[f64; 3]> = v.as_array().expect("3x3").iter().map(v3).collect();
    let m = Matrix3::new(r[0][0], r[0][1], r[0][2], r[1][0], r[1][1], r[1][2], r[2][0], r[2][1], r[2][2]);
    Rotation3::from_matrix_unchecked(m)
}

fn iso(r: Rotation3<f64>, t: [f64; 3]) -> Iso3 {
    Iso3::from_parts(Translation3::new(t[0], t[1], t[2]), UnitQuat::from_rotation_matrix(&r))
}

/// Plain sha256 (FIPS 180-4) of a byte string, hex: the manifest's staleness check without a
/// new dependency.
pub fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
        0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3, 0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
    ];
    let mut h: [u32; 8] = [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19];
    let mut msg = data.to_vec();
    let bits = (data.len() as u64) * 8;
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
        let mut a = h;
        for i in 0..64 {
            let s1 = a[4].rotate_right(6) ^ a[4].rotate_right(11) ^ a[4].rotate_right(25);
            let ch = (a[4] & a[5]) ^ (!a[4] & a[6]);
            let t1 = a[7].wrapping_add(s1).wrapping_add(ch).wrapping_add(K[i]).wrapping_add(w[i]);
            let s0 = a[0].rotate_right(2) ^ a[0].rotate_right(13) ^ a[0].rotate_right(22);
            let maj = (a[0] & a[1]) ^ (a[0] & a[2]) ^ (a[1] & a[2]);
            let t2 = s0.wrapping_add(maj);
            a = [t1.wrapping_add(t2), a[0], a[1], a[2], a[3].wrapping_add(t1), a[4], a[5], a[6]];
        }
        for i in 0..8 {
            h[i] = h[i].wrapping_add(a[i]);
        }
    }
    h.iter().map(|x| format!("{x:08x}")).collect()
}

impl CadHand {
    /// Loads the CAD hand from the repository. Panics with the fix when the collision geometry
    /// is missing or stale (run `handkit/sim/tools/sync_cad.sh`).
    pub fn load(repo: &Path) -> CadHand {
        let asm_path = repo.join("docs/handkit/cad/assembly.json");
        let bytes = std::fs::read(&asm_path).unwrap_or_else(|e| panic!("{}: {e}", asm_path.display()));
        let sha = sha256_hex(&bytes);
        let asm: Value = serde_json::from_slice(&bytes).expect("assembly.json");
        let col_path = repo.join("docs/handkit/sim/cad_model/collision.json");
        let man_path = repo.join("docs/handkit/sim/cad_model/manifest.json");
        let col: Value = serde_json::from_slice(&std::fs::read(&col_path).unwrap_or_else(|e| panic!("{}: {e} (run handkit/sim/tools/sync_cad.sh)", col_path.display()))).expect("collision.json");
        let man: Value = serde_json::from_slice(&std::fs::read(&man_path).expect("cad_model/manifest.json")).expect("manifest.json");
        let man_sha = man["assembly_sha256"].as_str().unwrap_or("");
        if man_sha != sha && std::env::var("HK_ALLOW_STALE_CAD").is_err() {
            panic!("docs/handkit/sim/cad_model is stale (assembly.json sha {sha}, manifest {man_sha}): run handkit/sim/tools/sync_cad.sh (or set HK_ALLOW_STALE_CAD=1)");
        }
        let method = col["method"].as_str().map(str::to_string).unwrap_or_else(|| col["method"].to_string());
        let mut links = vec![];
        for l in asm["links"].as_array().expect("links") {
            let name = l["name"].as_str().unwrap().to_string();
            let i = &l["inertia_about_com_kg_m2"];
            let g = |k: &str| i[k].as_f64().filter(|x| x.is_finite());
            let f = &l["frame_at_home_hand_m"];
            let mut hulls = vec![];
            if let Some(entries) = col["links"][&name].as_array() {
                for e in entries {
                    let part = e["part"].as_str().unwrap().to_string();
                    let pad = e["material"].as_str().unwrap_or("").starts_with("TPU");
                    for h in e["hulls"].as_array().unwrap() {
                        hulls.push(Hull { part: part.clone(), pad, points: h.as_array().unwrap().iter().map(v3).collect() });
                    }
                }
            }
            let mass = l["mass_kg"].as_f64().unwrap();
            let com = v3(&l["com_m"]);
            let inertia = match (g("ixx"), g("iyy"), g("izz")) {
                (Some(a), Some(b), Some(c)) => [a, b, c, g("ixy").unwrap_or(0.0), g("ixz").unwrap_or(0.0), g("iyz").unwrap_or(0.0)],
                _ => panic!("assembly.json link {name}: inertia missing (null); the CAD export must write the full inertia"),
            };
            links.push(CadLink {
                name,
                mass,
                com,
                inertia,
                parts: l["parts"].as_array().unwrap().iter().map(|p| p.as_str().unwrap().to_string()).collect(),
                hulls,
                home: iso(rot(&f["rotation"]), v3(&f["origin"])),
            });
        }
        let mut joints = vec![];
        for j in asm["joints"].as_array().expect("joints") {
            let lim = j["limits_deg"].as_array().unwrap();
            joints.push(CadJoint {
                name: j["name"].as_str().unwrap().into(),
                parent: j["parent"].as_str().unwrap().into(),
                child: j["child"].as_str().unwrap().into(),
                origin: iso(rot(&j["rotation_in_parent"]), v3(&j["origin_in_parent_m"])),
                axis: v3(&j["axis_in_joint_frame"]),
                limits: (lim[0].as_f64().unwrap().to_radians(), lim[1].as_f64().unwrap().to_radians()),
                coupled_to: j["coupled_to"].as_object().map(|c| (c["joint"].as_str().unwrap().to_string(), c["ratio"].as_f64().unwrap())),
                servo_id: j["servo_id"].as_u64().map(|x| x as u8),
            });
        }
        let poses_deg = asm["poses_deg"]
            .as_object()
            .map(|m| m.iter().map(|(k, v)| (k.clone(), v.as_object().map(|o| o.iter().map(|(a, b)| (a.clone(), b.as_f64().unwrap_or(0.0))).collect()).unwrap_or_default())).collect())
            .unwrap_or_default();
        let hand = CadHand { links, joints, assembly_sha256: sha, collision_method: method, poses_deg };
        hand.check();
        hand
    }

    /// Joint names must be the firmware's (SPEC order) and every joint frame must reproduce the
    /// CAD's link frames at home.
    fn check(&self) {
        let names: Vec<&str> = self.joints.iter().map(|j| j.name.as_str()).collect();
        assert_eq!(names, handkit_fw_core::JOINT_NAMES.to_vec(), "assembly.json joint order differs from fw-core JOINT_NAMES");
        for j in &self.joints {
            let p = self.link(&j.parent).home;
            let c = self.link(&j.child).home;
            let e = (p * j.origin).translation.vector - c.translation.vector;
            assert!(e.norm() < 1e-6, "joint {} origin does not reproduce link {} at home ({:.2e} m)", j.name, j.child, e.norm());
        }
    }

    pub fn link(&self, name: &str) -> &CadLink {
        self.links.iter().find(|l| l.name == name).unwrap_or_else(|| panic!("CAD link {name}"))
    }

    pub fn link_index(&self, name: &str) -> usize {
        self.links.iter().position(|l| l.name == name).unwrap_or_else(|| panic!("CAD link {name}"))
    }

    /// CAD pose (joint angles, rad, SPEC order) by name (`home`, `power_grasp`).
    pub fn pose(&self, name: &str) -> Option<[f64; 22]> {
        let p = self.poses_deg.iter().find(|p| p.0 == name)?;
        let mut q = [0.0; 22];
        for (j, jn) in handkit_fw_core::JOINT_NAMES.iter().enumerate() {
            q[j] = p.1.iter().find(|x| x.0 == *jn).map_or(0.0, |x| x.1.to_radians());
        }
        Some(q)
    }

    /// Hull vertices of one link's pads (TPU), link frame.
    pub fn pad_points(&self, link: &str) -> Vec<Vec3> {
        self.link(link).hulls.iter().filter(|h| h.pad).flat_map(|h| h.points.iter().map(|p| Vec3::new(p[0], p[1], p[2]))).collect()
    }
}
