//! A deterministic zip of a folder: sorted entries, fixed times and modes.

use std::fs;
use std::io::Write;
use std::path::Path;

use crate::manifest::hash_tree;

/// Zips every file under `dir` into `out`, in `hash_tree` order, with `zip::DateTime::default()`,
/// Deflated and unix mode 0o644. Written to `<out>.part`, then renamed.
pub fn zip_folder(dir: &Path, out: &Path) -> Result<(), String> {
    let files = hash_tree(dir, &[])?;
    let mut part = out.as_os_str().to_owned();
    part.push(".part");
    let part = std::path::PathBuf::from(part);
    let result = (|| -> Result<(), String> {
        let file = fs::File::create(&part).map_err(|e| format!("Could not create {}: {e}", part.display()))?;
        let mut zip = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated)
            .last_modified_time(zip::DateTime::default())
            .unix_permissions(0o644);
        for f in &files {
            let bytes = fs::read(dir.join(&f.path)).map_err(|e| format!("Could not read {}: {e}", f.path))?;
            zip.start_file(f.path.as_str(), opts).map_err(|e| e.to_string())?;
            zip.write_all(&bytes).map_err(|e| e.to_string())?;
        }
        zip.finish().map_err(|e| e.to_string())?;
        Ok(())
    })();
    if let Err(e) = result {
        let _ = fs::remove_file(&part);
        return Err(e);
    }
    fs::rename(&part, out).map_err(|e| format!("Could not move the zip into place: {e}"))
}
