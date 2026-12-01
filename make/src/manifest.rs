//! `manifest.json`: what the bundle was built from and the SHA-256 of every file in it.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const MANIFEST: &str = "manifest.json";
pub const FORMAT: &str = "viaform-make";
pub const VERSION: u64 = 1;

/// Lower-case hex SHA-256 of `bytes`.
pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut s = String::with_capacity(64);
    for b in digest {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct FileEntry {
    pub path: String,
    pub sha256: String,
    pub bytes: u64,
}

/// One source artifact's revision as the pipeline recorded it when the bundle was built.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct SourceRev {
    pub artifact: String,
    pub revision: u64,
    pub revision_name: Option<String>,
    pub status: String,
    pub fingerprint: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Manifest {
    /// Always `viaform-make`.
    pub format: String,
    /// Always 1 for now.
    pub version: u64,
    pub project: String,
    /// `YYYY-MM-DD`, an input of the build (prices age against it).
    pub built_on: String,
    pub app: String,
    /// Always "Nothing is ordered automatically".
    pub notice: String,
    pub sources: Vec<SourceRev>,
    /// Every zip entry of the project file and the SHA-256 of its uncompressed bytes.
    pub entries: BTreeMap<String, String>,
    pub settings: serde_json::Value,
    pub files: Vec<FileEntry>,
    pub errors: usize,
    pub warnings: usize,
}

/// Writes `<dir>/manifest.json`: pretty JSON, `files` sorted by path, a trailing newline.
pub fn write_manifest(dir: &Path, m: &Manifest) -> Result<(), String> {
    let mut m = m.clone();
    m.files.sort_by(|a, b| a.path.cmp(&b.path));
    let mut text = serde_json::to_string_pretty(&m).map_err(|e| e.to_string())?;
    text.push('\n');
    fs::write(dir.join(MANIFEST), text).map_err(|e| format!("Could not write the manifest: {e}"))
}

/// Reads `<dir>/manifest.json`, refusing another format and a newer version.
pub fn read_manifest(dir: &Path) -> Result<Manifest, String> {
    let bytes = fs::read(dir.join(MANIFEST)).map_err(|e| format!("This folder has no bundle manifest: {e}"))?;
    let v: serde_json::Value = serde_json::from_slice(&bytes).map_err(|e| format!("The bundle manifest is not valid JSON: {e}"))?;
    let format = v.get("format").and_then(|f| f.as_str()).unwrap_or("");
    if format != FORMAT {
        return Err(format!("This folder is not a ViaForm Make bundle (format \"{format}\")"));
    }
    let version = v.get("version").and_then(|f| f.as_u64()).unwrap_or(0);
    if version > VERSION {
        return Err(format!("This bundle was made by a newer ViaForm (manifest version {version})"));
    }
    serde_json::from_value(v).map_err(|e| format!("The bundle manifest is damaged: {e}"))
}

/// Every file under `dir`, paths relative with `/`, sorted; `skip` holds relative paths left out.
pub fn hash_tree(dir: &Path, skip: &[&str]) -> Result<Vec<FileEntry>, String> {
    let mut out = Vec::new();
    walk(dir, "", skip, &mut out)?;
    out.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(out)
}

fn walk(dir: &Path, prefix: &str, skip: &[&str], out: &mut Vec<FileEntry>) -> Result<(), String> {
    let read = fs::read_dir(dir).map_err(|e| format!("Could not list {}: {e}", dir.display()))?;
    for entry in read {
        let entry = entry.map_err(|e| e.to_string())?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let rel = if prefix.is_empty() { name } else { format!("{prefix}/{name}") };
        let kind = entry.file_type().map_err(|e| e.to_string())?;
        if kind.is_dir() {
            walk(&entry.path(), &rel, skip, out)?;
        } else if kind.is_file() {
            if skip.contains(&rel.as_str()) {
                continue;
            }
            let bytes = fs::read(entry.path()).map_err(|e| format!("Could not read {rel}: {e}"))?;
            out.push(FileEntry { sha256: sha256_hex(&bytes), bytes: bytes.len() as u64, path: rel });
        }
    }
    Ok(())
}
