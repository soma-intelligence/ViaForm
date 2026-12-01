#![allow(dead_code)]

use std::path::PathBuf;

use viaform_scancad::io;
use viaform_scancad::mesh::Mesh;
use viaform_scancad::scan::{self, InsertOptions, Scan};

/// A fresh, empty directory for one test.
pub fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("viaform-scancad-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Write a mesh (mm) as PLY and insert it.
pub fn scan_of(mesh: &Mesh, name: &str) -> Scan {
    let d = tmp(name);
    let p = d.join("part.ply");
    std::fs::write(&p, io::write_ply(mesh)).unwrap();
    scan::insert(&p, "scan1", &InsertOptions::default()).unwrap()
}

pub fn angle_deg(a: viaform_scancad::V3, b: viaform_scancad::V3) -> f64 {
    a.line_angle_deg(b)
}
