//! Whole-zip reads and the rewrite-beside-then-rename write the compat stage uses.

use std::io::{Read, Write};
use std::path::Path;

use viaform_history::Snapshot;

/// Every file entry of the zip at `path`, with its bytes. Folder entries are skipped.
pub fn read_entries(path: &Path) -> Result<Snapshot, String> {
    let file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| format!("not a ViaForm project: {e}"))?;
    let mut out = Snapshot::new();
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|e| e.to_string())?;
        if entry.is_dir() {
            continue;
        }
        let name = entry.name().map_err(|e| e.to_string())?.into_owned();
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes).map_err(|e| format!("{name}: {e}"))?;
        out.insert(name, bytes);
    }
    Ok(out)
}

/// Writes `files` into the zip at `path`: every entry in `files` is added or replaced, every
/// entry under one of `replace_prefixes` that is not in `files` is removed, every other entry
/// is copied as it is. The zip is rebuilt beside itself and moved into place.
pub fn write_entries(path: &Path, files: &Snapshot, replace_prefixes: &[&str]) -> Result<(), String> {
    let file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| format!("not a ViaForm project: {e}"))?;
    let part = path.with_extension("viaform-compat-part");
    let built = (|| -> Result<(), String> {
        let out = std::fs::File::create(&part).map_err(|e| e.to_string())?;
        let mut w = zip::ZipWriter::new(out);
        for i in 0..zip.len() {
            let entry = zip.by_index_raw(i).map_err(|e| e.to_string())?;
            let name = entry.name().map_err(|e| e.to_string())?.into_owned();
            if files.contains_key(&name) || replace_prefixes.iter().any(|p| name.starts_with(p)) {
                continue;
            }
            w.raw_copy_file(entry).map_err(|e| e.to_string())?;
        }
        let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for (name, bytes) in files {
            w.start_file(name.as_str(), opts).map_err(|e| e.to_string())?;
            w.write_all(bytes).map_err(|e| e.to_string())?;
        }
        w.finish().map_err(|e| e.to_string())?;
        Ok(())
    })();
    let done = built.and_then(|()| std::fs::rename(&part, path).map_err(|e| e.to_string()));
    if done.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    done
}
