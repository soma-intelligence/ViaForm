//! Drawings saved inside a ViaForm project file (a zip): one entry `drawings/<id>.json` per
//! drawing. Every other entry is copied raw, so the design and other lots' entries stay byte for
//! byte. A write goes to a `.viaform-drw-part` file first, then replaces the project.

use std::io::{Read, Write};
use std::path::Path;

use crate::error::{DrawError, Result};
use crate::model::Drawing;

const DIR: &str = "drawings/";

fn entry(id: &str) -> String {
    format!("{DIR}{id}.json")
}

fn open(path: &Path) -> Result<zip::ZipArchive<std::fs::File>> {
    let file = std::fs::File::open(path).map_err(|e| DrawError::io(format!("{}: {e}", path.display())))?;
    let zip = zip::ZipArchive::new(file).map_err(|e| DrawError::format(format!("not a ViaForm project: {e}")))?;
    if zip.index_for_name("viaform.json").is_none() {
        return Err(DrawError::format("not a ViaForm project (no viaform.json)"));
    }
    Ok(zip)
}

/// Rewrites the project at `path` with `put` as an entry (when given) and without `drop`.
fn rewrite(path: &Path, drop: &str, put: Option<&[u8]>) -> Result<()> {
    let mut zip = open(path)?;
    let part = path.with_extension("viaform-drw-part");
    let io = |e: &dyn std::fmt::Display| DrawError::io(e.to_string());
    let written = (|| -> Result<()> {
        let out = std::fs::File::create(&part).map_err(|e| io(&e))?;
        let mut w = zip::ZipWriter::new(out);
        for i in 0..zip.len() {
            let e = zip.by_index_raw(i).map_err(|e| io(&e))?;
            if e.name().is_ok_and(|n| n == drop) {
                continue;
            }
            w.raw_copy_file(e).map_err(|e| io(&e))?;
        }
        if let Some(bytes) = put {
            let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
            w.start_file(drop, opts).map_err(|e| io(&e))?;
            w.write_all(bytes).map_err(|e| io(&e))?;
        }
        w.finish().map_err(|e| io(&e))?;
        Ok(())
    })();
    if let Err(e) = written {
        let _ = std::fs::remove_file(&part);
        return Err(e);
    }
    std::fs::rename(&part, path).map_err(|e| {
        let _ = std::fs::remove_file(&part);
        DrawError::io(format!("{}: {e}", path.display()))
    })
}

/// Writes `d` into the project at `path`, replacing an earlier copy of the same drawing.
pub fn write_into(path: &Path, d: &Drawing) -> Result<()> {
    d.validate()?;
    let bytes = serde_json::to_vec_pretty(&d.to_json()).map_err(|e| DrawError::format(e.to_string()))?;
    rewrite(path, &entry(&d.id), Some(&bytes))
}

/// Every drawing saved in the project, by entry name.
pub fn read_all(path: &Path) -> Result<Vec<Drawing>> {
    let mut zip = open(path)?;
    let mut names: Vec<String> = Vec::new();
    for i in 0..zip.len() {
        if let Ok(e) = zip.by_index_raw(i)
            && let Ok(n) = e.name()
            && n.starts_with(DIR)
            && n.ends_with(".json")
        {
            names.push(n.to_string());
        }
    }
    names.sort();
    let mut out = Vec::new();
    for n in names {
        let mut e = zip.by_name(&n).map_err(|e| DrawError::io(e.to_string()))?;
        let mut v = Vec::new();
        e.read_to_end(&mut v).map_err(|e| DrawError::io(e.to_string()))?;
        let doc: serde_json::Value = serde_json::from_slice(&v).map_err(|e| DrawError::format(format!("{n}: {e}")))?;
        out.push(Drawing::from_json(&doc).map_err(|e| DrawError::format(format!("{n}: {}", e.message)))?);
    }
    Ok(out)
}

/// Removes drawing `id` from the project; not_found when it is not there.
pub fn remove_from(path: &Path, id: &str) -> Result<()> {
    let zip = open(path)?;
    if zip.index_for_name(&entry(id)).is_none() {
        return Err(DrawError::not_found(format!("no drawing \"{id}\" in {}", path.display())));
    }
    drop(zip);
    rewrite(path, &entry(id), None)
}
