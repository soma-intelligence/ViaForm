//! Writing a mesh: binary STL and a plain 3MF (a stored zip written here, no dependency).

use std::fmt::Write as _;
use std::path::Path;

use crate::SmoothError;
use crate::mesh::{Mesh, cross, normalize, sub};

/// Binary STL: 80-byte header naming the part, triangle count, then normal, three corners and
/// a zero attribute per triangle, little endian `f32`.
pub fn stl(mesh: &Mesh, name: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(84 + 50 * mesh.triangles.len());
    let mut header = [b' '; 80];
    let label = format!("ViaForm smooth: {name}");
    for (h, b) in header.iter_mut().zip(label.bytes().filter(u8::is_ascii)) {
        *h = b;
    }
    // A header starting with "solid" makes some readers take the file for ASCII.
    if header.starts_with(b"solid") {
        header[0] = b'S';
    }
    out.extend_from_slice(&header);
    out.extend_from_slice(&(mesh.triangles.len() as u32).to_le_bytes());
    for t in 0..mesh.triangles.len() {
        let [a, b, c] = mesh.tri(t);
        let n = normalize(cross(sub(b, a), sub(c, a)));
        for v in [n, a, b, c] {
            for x in v {
                out.extend_from_slice(&(x as f32).to_le_bytes());
            }
        }
        out.extend_from_slice(&[0, 0]);
    }
    out
}

/// 3MF: the content types, the package relationships and `3D/3dmodel.model` with one mesh
/// object, in millimetres, as a zip of stored parts. Errors past 4 GiB (no zip64).
pub fn three_mf(mesh: &Mesh, name: &str) -> Result<Vec<u8>, SmoothError> {
    let model = model_xml(mesh, name);
    zip_stored(&[("[Content_Types].xml", CONTENT_TYPES.as_bytes()), ("_rels/.rels", RELS.as_bytes()), ("3D/3dmodel.model", model.as_bytes())])
}

const CONTENT_TYPES: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\n \
<Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\n \
<Default Extension=\"model\" ContentType=\"application/vnd.ms-package.3dmanufacturing-3dmodel+xml\"/>\n\
</Types>\n";

const RELS: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\n \
<Relationship Target=\"/3D/3dmodel.model\" Id=\"rel0\" Type=\"http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel\"/>\n\
</Relationships>\n";

fn model_xml(mesh: &Mesh, name: &str) -> String {
    let mut x = String::with_capacity(256 + 64 * mesh.positions.len() + 64 * mesh.triangles.len());
    x.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    x.push_str("<model unit=\"millimeter\" xml:lang=\"en-US\" xmlns=\"http://schemas.microsoft.com/3dmanufacturing/core/2015/02\">\n");
    x.push_str(" <metadata name=\"Application\">ViaForm</metadata>\n");
    let _ = writeln!(x, " <metadata name=\"Title\">{}</metadata>", esc(name));
    x.push_str(" <resources>\n");
    let _ = writeln!(x, "  <object id=\"1\" type=\"model\" name=\"{}\">", esc(name));
    x.push_str("   <mesh>\n    <vertices>\n");
    for p in &mesh.positions {
        let _ = writeln!(x, "     <vertex x=\"{}\" y=\"{}\" z=\"{}\"/>", p[0] as f32, p[1] as f32, p[2] as f32);
    }
    x.push_str("    </vertices>\n    <triangles>\n");
    for t in &mesh.triangles {
        let _ = writeln!(x, "     <triangle v1=\"{}\" v2=\"{}\" v3=\"{}\"/>", t[0], t[1], t[2]);
    }
    x.push_str("    </triangles>\n   </mesh>\n  </object>\n </resources>\n");
    x.push_str(" <build>\n  <item objectid=\"1\"/>\n </build>\n</model>\n");
    x
}

/// `s` as XML text: markup escaped, characters XML 1.0 forbids dropped.
fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            '\t' | '\n' | '\r' => out.push(c),
            c if c < ' ' || c == '\u{FFFE}' || c == '\u{FFFF}' => {}
            c => out.push(c),
        }
    }
    out
}

/// A zip of uncompressed entries.
fn zip_stored(parts: &[(&str, &[u8])]) -> Result<Vec<u8>, SmoothError> {
    let too_big = || SmoothError::Io("3MF package passes 4 GiB".into());
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, data) in parts {
        let offset = u32::try_from(out.len()).map_err(|_| too_big())?;
        let size = u32::try_from(data.len()).map_err(|_| too_big())?;
        let crc = crc32(data);
        let n = name.len() as u16;
        // Local header.
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes()); // version needed
        out.extend_from_slice(&0u16.to_le_bytes()); // flags
        out.extend_from_slice(&0u16.to_le_bytes()); // stored
        out.extend_from_slice(&0u16.to_le_bytes()); // time
        out.extend_from_slice(&0x21u16.to_le_bytes()); // date 1980-01-01
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&n.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(data);
        // Central directory entry.
        central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes()); // made by
        central.extend_from_slice(&20u16.to_le_bytes()); // needed
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0x21u16.to_le_bytes());
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&n.to_le_bytes());
        central.extend_from_slice(&[0; 8]); // extra, comment, disk, internal attributes
        central.extend_from_slice(&0u32.to_le_bytes()); // external attributes
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name.as_bytes());
    }
    let cd_offset = u32::try_from(out.len()).map_err(|_| too_big())?;
    let cd_size = central.len() as u32;
    out.extend_from_slice(&central);
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&(parts.len() as u16).to_le_bytes());
    out.extend_from_slice(&(parts.len() as u16).to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    Ok(out)
}

/// CRC-32 (IEEE), as zip uses.
pub(crate) fn crc32(data: &[u8]) -> u32 {
    let mut table = [0u32; 256];
    for (i, e) in table.iter_mut().enumerate() {
        let mut c = i as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
        }
        *e = c;
    }
    let mut c = 0xFFFF_FFFFu32;
    for &b in data {
        c = table[((c ^ b as u32) & 0xFF) as usize] ^ (c >> 8);
    }
    c ^ 0xFFFF_FFFF
}

/// File formats [`write`] takes.
pub const FORMATS: [&str; 2] = ["stl", "3mf"];

/// Writes `mesh` to `path` as `format` (`stl` or `3mf`, any case) through a temporary file in
/// the same folder renamed into place. Answers the bytes written.
pub fn write(mesh: &Mesh, format: &str, name: &str, path: &Path) -> Result<usize, SmoothError> {
    let bytes = match format.to_ascii_lowercase().as_str() {
        "stl" => stl(mesh, name),
        "3mf" => three_mf(mesh, name)?,
        other => return Err(SmoothError::Input(format!("unknown format {other:?}, expected one of {FORMATS:?}"))),
    };
    let file = path.file_name().ok_or_else(|| SmoothError::Io(format!("{} names no file", path.display())))?;
    let tmp = path.with_file_name(format!(".{}.tmp", file.to_string_lossy()));
    std::fs::write(&tmp, &bytes).map_err(|e| SmoothError::Io(format!("{}: {e}", tmp.display())))?;
    if let Err(e) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(SmoothError::Io(format!("{}: {e}", path.display())));
    }
    Ok(bytes.len())
}

/// Format from a path's extension, `stl` when it has none.
pub fn format_of(path: &Path) -> String {
    path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_else(|| "stl".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc32_known_value() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn stl_layout() {
        let m = Mesh::new(vec![[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]], vec![[0, 1, 2]]);
        let b = stl(&m, "solid part");
        assert_eq!(b.len(), 84 + 50);
        assert!(!b.starts_with(b"solid"));
        assert_eq!(u32::from_le_bytes([b[80], b[81], b[82], b[83]]), 1);
        let nz = f32::from_le_bytes([b[92], b[93], b[94], b[95]]);
        assert_eq!(nz, 1.0);
    }

    #[test]
    fn three_mf_is_a_zip_with_the_model() {
        let m = Mesh::new(vec![[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]], vec![[0, 1, 2]]);
        let z = three_mf(&m, "a <b>").unwrap();
        assert!(z.starts_with(&[0x50, 0x4b, 0x03, 0x04]));
        let text = String::from_utf8_lossy(&z);
        assert!(text.contains("3D/3dmodel.model"));
        assert!(text.contains("<triangle v1=\"0\" v2=\"1\" v3=\"2\"/>"));
        assert!(text.contains("a &lt;b&gt;"));
        let end = z.len() - 22;
        assert_eq!(&z[end..end + 4], &0x0605_4b50u32.to_le_bytes());
    }
}
