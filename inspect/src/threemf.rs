//! 3MF writing with print settings (`compensate.apply`). A 3MF is a zip; this one is stored
//! (uncompressed), written here without a dependency, like `generative/src/solid/export.rs`.
//!
//! Two targets:
//! * `slicer_params`: the design mesh unchanged, the build item scaled per axis (the 3MF item
//!   transform), and the contour and hole compensation in the slicer configs
//!   (`Metadata/project_settings.config` for Bambu Studio and OrcaSlicer,
//!   `Metadata/Slic3r_PE.config` for PrusaSlicer, which has no hole setting);
//! * `mesh`: a pre-compensated mesh, identity transform.
//!
//! Both cite the profile and its version in the model metadata, so the Make manifest can trace
//! why the 3MF differs from the CAD.

use std::fmt::Write as _;

use serde_json::{Value, json};

use crate::mesh::Mesh;
use crate::profile::{Compensation, Profile};

/// CRC-32 (IEEE 802.3), as zip uses.
pub fn crc32(data: &[u8]) -> u32 {
    let mut table = [0u32; 256];
    for (i, slot) in table.iter_mut().enumerate() {
        let mut c = i as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
        }
        *slot = c;
    }
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc = table[((crc ^ b as u32) & 0xFF) as usize] ^ (crc >> 8);
    }
    crc ^ 0xFFFF_FFFF
}

/// A stored zip of `(name, data)` parts. `None` past the classic format limits (no zip64).
pub fn zip_stored(parts: &[(String, Vec<u8>)]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, data) in parts {
        let offset = u32::try_from(out.len()).ok()?;
        let size = u32::try_from(data.len()).ok()?;
        let crc = crc32(data);
        let n = name.as_bytes();
        let nl = u16::try_from(n.len()).ok()?;
        // Local file header.
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes()); // version needed
        out.extend_from_slice(&0u16.to_le_bytes()); // flags
        out.extend_from_slice(&0u16.to_le_bytes()); // stored
        out.extend_from_slice(&0u16.to_le_bytes()); // time
        out.extend_from_slice(&0x21u16.to_le_bytes()); // date 1980-01-01
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&nl.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(n);
        out.extend_from_slice(data);
        // Central directory entry.
        central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0x21u16.to_le_bytes());
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&nl.to_le_bytes());
        central.extend_from_slice(&[0u8; 8]); // extra, comment, disk, internal attrs
        central.extend_from_slice(&0u32.to_le_bytes()); // external attrs
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(n);
    }
    let cd_offset = u32::try_from(out.len()).ok()?;
    let cd_size = u32::try_from(central.len()).ok()?;
    let count = u16::try_from(parts.len()).ok()?;
    out.extend_from_slice(&central);
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&[0u8; 4]);
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    Some(out)
}

/// Read the parts of a stored zip (as written by [`zip_stored`]); checks every CRC.
pub fn unzip_stored(bytes: &[u8]) -> Option<Vec<(String, Vec<u8>)>> {
    let mut out = Vec::new();
    let mut at = 0usize;
    let u16_at = |i: usize| -> Option<u16> { Some(u16::from_le_bytes(bytes.get(i..i + 2)?.try_into().ok()?)) };
    let u32_at = |i: usize| -> Option<u32> { Some(u32::from_le_bytes(bytes.get(i..i + 4)?.try_into().ok()?)) };
    while u32_at(at)? == 0x0403_4b50 {
        if u16_at(at + 8)? != 0 {
            return None; // compressed: not ours
        }
        let crc = u32_at(at + 14)?;
        let size = u32_at(at + 18)? as usize;
        let nl = u16_at(at + 26)? as usize;
        let el = u16_at(at + 28)? as usize;
        let name = String::from_utf8(bytes.get(at + 30..at + 30 + nl)?.to_vec()).ok()?;
        let start = at + 30 + nl + el;
        let data = bytes.get(start..start + size)?.to_vec();
        if crc32(&data) != crc {
            return None;
        }
        out.push((name, data));
        at = start + size;
    }
    Some(out)
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    SlicerParams,
    Mesh,
}

/// Write a 3MF of `mesh` named `name`, compensated for `profile` (which must hold a fitted
/// compensation).
pub fn write(mesh: &Mesh, name: &str, profile: &Profile, comp: &Compensation, target: Target) -> Option<Vec<u8>> {
    let settings = comp.slicer_settings();
    let (body, transform) = match target {
        Target::SlicerParams => {
            let b = mesh.bbox();
            let c = b.center();
            let s = settings.scale;
            // Scale about the bed point under the part (centre XY, bottom Z).
            let t = [c[0] * (1.0 - s[0]), c[1] * (1.0 - s[1]), b.min[2] * (1.0 - s[2])];
            (
                mesh.clone(),
                format!(
                    "{} 0 0 0 {} 0 0 0 {} {} {} {}",
                    s[0], s[1], s[2], t[0], t[1], t[2]
                ),
            )
        }
        Target::Mesh => (crate::profile::compensate_mesh(mesh, comp), "1 0 0 0 1 0 0 0 1 0 0 0".to_string()),
    };
    let target_name = match target {
        Target::SlicerParams => "slicer_params",
        Target::Mesh => "mesh",
    };
    let model_name = match comp.model {
        crate::profile::CompModel::Scale => "scale",
        crate::profile::CompModel::ScaleHoles => "scale_holes",
    };
    let mut x = String::new();
    x.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    x.push_str("<model unit=\"millimeter\" xml:lang=\"en-US\" xmlns=\"http://schemas.microsoft.com/3dmanufacturing/core/2015/02\">\n");
    let meta = [
        ("Application", "ViaForm (viaform-inspect)".to_string()),
        ("Title", name.to_string()),
        ("viaform:profile_id", profile.id.clone()),
        ("viaform:profile_version", profile.version.to_string()),
        ("viaform:compensation_model", model_name.to_string()),
        ("viaform:compensation_target", target_name.to_string()),
    ];
    for (k, v) in meta {
        let _ = writeln!(x, " <metadata name=\"{}\">{}</metadata>", xml_escape(k), xml_escape(&v));
    }
    x.push_str(" <resources>\n");
    let _ = writeln!(x, "  <object id=\"1\" type=\"model\" name=\"{}\">", xml_escape(name));
    x.push_str("   <mesh>\n    <vertices>\n");
    for p in &body.vertices {
        let _ = writeln!(x, "     <vertex x=\"{:.6}\" y=\"{:.6}\" z=\"{:.6}\"/>", p[0], p[1], p[2]);
    }
    x.push_str("    </vertices>\n    <triangles>\n");
    for t in &body.triangles {
        let _ = writeln!(x, "     <triangle v1=\"{}\" v2=\"{}\" v3=\"{}\"/>", t[0], t[1], t[2]);
    }
    x.push_str("    </triangles>\n   </mesh>\n  </object>\n </resources>\n");
    let _ = writeln!(x, " <build>\n  <item objectid=\"1\" transform=\"{transform}\"/>\n </build>");
    x.push_str("</model>\n");

    let (contour, hole) = match target {
        Target::SlicerParams => (settings.xy_contour_compensation_mm, settings.xy_hole_compensation_mm),
        Target::Mesh => (0.0, 0.0),
    };
    let mut project: Value = json!({
        "from": "ViaForm",
        "printer_model": format!("{} {}", profile.machine.vendor, profile.machine.model),
        "filament_type": [profile.material.family],
        "xy_contour_compensation": format!("{contour:.4}"),
        "xy_hole_compensation": format!("{hole:.4}"),
        "viaform_profile_id": profile.id,
        "viaform_profile_version": profile.version.to_string(),
    });
    if let (Some(n), Some(obj)) = (profile.machine.nozzle_mm, project.as_object_mut()) {
        obj.insert("nozzle_diameter".into(), json!([format!("{n}")]));
    }
    if let (Some(l), Some(obj)) = (profile.settings.get("layer_mm"), project.as_object_mut()) {
        obj.insert("layer_height".into(), json!(l.to_string()));
    }
    let prusa = format!(
        "; generated by ViaForm (viaform-inspect) for profile {} v{}\n; xy_size_compensation = {contour:.4}\n",
        profile.id, profile.version
    );
    let record = json!({
        "profile_id": profile.id,
        "profile_version": profile.version,
        "target": target_name,
        "compensation": comp,
        "slicer": settings,
    });
    let content_types = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\n <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\n <Default Extension=\"model\" ContentType=\"application/vnd.ms-package.3dmanufacturing-3dmodel+xml\"/>\n <Default Extension=\"config\" ContentType=\"text/plain\"/>\n <Default Extension=\"json\" ContentType=\"application/json\"/>\n</Types>\n";
    let rels = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\n <Relationship Target=\"/3D/3dmodel.model\" Id=\"rel0\" Type=\"http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel\"/>\n</Relationships>\n";
    let parts = vec![
        ("[Content_Types].xml".to_string(), content_types.as_bytes().to_vec()),
        ("_rels/.rels".to_string(), rels.as_bytes().to_vec()),
        ("3D/3dmodel.model".to_string(), x.into_bytes()),
        (
            "Metadata/project_settings.config".to_string(),
            serde_json::to_vec_pretty(&project).ok()?,
        ),
        ("Metadata/Slic3r_PE.config".to_string(), prusa.into_bytes()),
        (
            "Metadata/viaform_compensation.json".to_string(),
            serde_json::to_vec_pretty(&record).ok()?,
        ),
    ];
    zip_stored(&parts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc_reference_value() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn zip_roundtrip() {
        let parts = vec![("a.txt".to_string(), b"hello".to_vec()), ("b/c.bin".to_string(), vec![0, 1, 2])];
        let z = zip_stored(&parts).unwrap();
        assert_eq!(unzip_stored(&z).unwrap(), parts);
    }
}
