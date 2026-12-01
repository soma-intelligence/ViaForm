//! The `.viaform` file: one project holding the 3D design and the electronics, so they open,
//! save and travel together. It is a zip with `viaform.json` (format and version),
//! `design.solidcraft` (the SolidCraft design file) and `board.vfpcb` (the viaform-pcb project).
//! Format 1 carried `board.pcbcraft` (a PCBCraft project) instead. PCBCraft and its one-way
//! migration left ViaForm on 2026-11-27, so such a project is refused with [`LEGACY_FORMAT`],
//! never opened without its board.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::Workspace;

pub const FORMAT_VERSION: u64 = 2;
const MANIFEST: &str = "viaform.json";
const DESIGN: &str = "design.solidcraft";
const BOARD: &str = "board.vfpcb";
/// Format 1 board entry (PCBCraft). A project holding it is refused on open and the entry is
/// never carried by a save.
const LEGACY_BOARD: &str = "board.pcbcraft";
/// The error for a project in the old PCBCraft board format (format 1, or a later file that still
/// holds a `board.pcbcraft` an earlier migration could not read).
pub const LEGACY_FORMAT: &str = "This project uses the old PCBCraft board format; open it in an older ViaForm to convert";

/// A scratch folder for the engines' own file commands, removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Result<Self, String> {
        // The clock alone collides when two saves start in the same tick (parallel tests, two
        // windows): a counter keeps each folder apart.
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!("viaform-{}-{nanos}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        Ok(Self(dir))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Writes the workspace to `path` (written to a sibling file first, then moved into place).
pub fn save(ws: &mut Workspace, path: &Path) -> Result<Value, String> {
    let tmp = Scratch::new()?;
    let design = tmp.0.join(DESIGN);
    ws.cad_execute("file.save_as", &json!({"path": design}))
        .or_else(|_| ws.cad_execute("file.save", &json!({"path": design})))?;
    let board = viaform_pcb::to_vfpcb(&ws.pcb.project).into_bytes();
    // The PCB revision travels with the file: the 3D board is tagged with it, so a reopened
    // project would otherwise read as out of date with a fresh session counter.
    let manifest = json!({"format": "viaform", "version": FORMAT_VERSION, "app": env!("CARGO_PKG_VERSION"), "pcb_revision": ws.pcb_revision()});

    let part = path.with_extension("viaform-part");
    let written = (|| -> Result<(), String> {
        let file = std::fs::File::create(&part).map_err(|e| e.to_string())?;
        let mut zip = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for (name, bytes) in [
            (MANIFEST, serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?),
            (DESIGN, std::fs::read(&design).map_err(|e| e.to_string())?),
            (BOARD, board),
        ] {
            zip.start_file(name, opts).map_err(|e| e.to_string())?;
            zip.write_all(&bytes).map_err(|e| e.to_string())?;
        }
        zip.finish().map_err(|e| e.to_string())?;
        Ok(())
    })();
    if let Err(e) = written {
        let _ = std::fs::remove_file(&part);
        return Err(e);
    }
    std::fs::rename(&part, path).map_err(|e| {
        let _ = std::fs::remove_file(&part);
        e.to_string()
    })?;
    Ok(json!({"saved": path}))
}

/// The last step of a whole-project save. The front end writes the project into `staging` (a
/// sibling of `dest`: the core's entries, then each sidecar the window holds) and this moves it
/// into place with one rename, so `dest` is either the file it was or the new one. Every entry
/// of `source` (the project the window came from, `dest` itself for a plain Save) that the
/// save did not write comes along as it was: entries a newer ViaForm added, and sidecars the
/// window has no model for or could not read. `drop` names entries (a trailing `/` names a
/// folder) the window owns in full, so one it removed is not brought back; an old
/// `board.pcbcraft` never comes along. `staging` is gone
/// afterwards, written or not. Answers `{"saved": dest, "carried": [names]}`.
pub fn finish_save(staging: &Path, source: Option<&Path>, dest: &Path, drop: &[&str]) -> Result<Value, String> {
    let r = finish_save_inner(staging, source, dest, drop);
    let _ = std::fs::remove_file(staging);
    r
}

fn finish_save_inner(staging: &Path, source: Option<&Path>, dest: &Path, drop: &[&str]) -> Result<Value, String> {
    let open = |p: &Path| -> Result<zip::ZipArchive<std::fs::File>, String> {
        let file = std::fs::File::open(p).map_err(|e| format!("{}: {e}", p.display()))?;
        zip::ZipArchive::new(file).map_err(|e| format!("not a ViaForm project: {e}"))
    };
    let mut written = open(staging)?;
    if written.by_name(MANIFEST).is_err() {
        return Err(format!("not a ViaForm project (no {MANIFEST})"));
    }
    let dropped = |name: &str| name == LEGACY_BOARD || drop.iter().any(|d| if d.ends_with('/') { name.starts_with(d) } else { name == *d });
    let mut carry: Vec<String> = Vec::new();
    let mut from = None;
    if let Some(source) = source.filter(|s| s.exists()) {
        let src = open(source)?;
        let have: std::collections::HashSet<String> = written.file_names().filter_map(|n| n.ok().map(|n| n.into_owned())).collect();
        carry = src.file_names().filter_map(|n| n.ok().map(|n| n.into_owned())).filter(|n| !have.contains(n) && !dropped(n)).collect();
        carry.sort();
        from = Some(src);
    }
    let Some(mut src) = from.filter(|_| !carry.is_empty()) else {
        std::mem::drop(written);
        std::fs::rename(staging, dest).map_err(|e| e.to_string())?;
        return Ok(json!({"saved": dest, "carried": carry}));
    };
    let part = staging.with_extension("viaform-carry-part");
    let built = (|| -> Result<(), String> {
        let out = std::fs::File::create(&part).map_err(|e| e.to_string())?;
        let mut w = zip::ZipWriter::new(out);
        for i in 0..written.len() {
            w.raw_copy_file(written.by_index_raw(i).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        }
        for name in &carry {
            let i = src.index_for_name(name).ok_or_else(|| format!("{name} is missing from the project"))?;
            w.raw_copy_file(src.by_index_raw(i).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        }
        w.finish().map_err(|e| e.to_string())?;
        Ok(())
    })();
    let moved = built.and_then(|()| std::fs::rename(&part, dest).map_err(|e| e.to_string()));
    if moved.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    moved?;
    Ok(json!({"saved": dest, "carried": carry}))
}

/// Replaces the workspace with the project at `path`. A file from a newer ViaForm is refused
/// rather than half read, and a file in the old PCBCraft board format is refused with
/// [`LEGACY_FORMAT`] (the workspace stays as it was). Answers `{"opened": path, "version": n}`.
pub fn open(ws: &mut Workspace, path: &Path) -> Result<Value, String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| format!("not a ViaForm project: {e}"))?;
    let mut read = |name: &str| -> Result<Vec<u8>, String> {
        let mut f = zip.by_name(name).map_err(|_| format!("{name} is missing from the project"))?;
        let mut v = Vec::new();
        f.read_to_end(&mut v).map_err(|e| e.to_string())?;
        Ok(v)
    };
    let manifest: Value = serde_json::from_slice(&read(MANIFEST)?).map_err(|e| e.to_string())?;
    if manifest.get("format").and_then(Value::as_str) != Some("viaform") {
        return Err("not a ViaForm project".into());
    }
    let version = manifest.get("version").and_then(Value::as_u64).unwrap_or(0);
    if version > FORMAT_VERSION {
        return Err(format!("this project was saved by a newer ViaForm (format {version}); update ViaForm to open it"));
    }
    if version < 2 || read(LEGACY_BOARD).is_ok() {
        return Err(LEGACY_FORMAT.into());
    }
    let tmp = Scratch::new()?;
    let design = tmp.0.join(DESIGN);
    std::fs::write(&design, read(DESIGN)?).map_err(|e| e.to_string())?;
    let board = String::from_utf8(read(BOARD)?).map_err(|e| format!("{BOARD}: {e}"))?;
    let project = viaform_pcb::from_vfpcb(&board).map_err(|e| format!("{BOARD}: {}", e.message))?;

    let mut fresh = Workspace::default();
    fresh.cad_execute("doc.open", &json!({"path": design}))?;
    fresh.pcb.project = project;
    if let Some(revision) = manifest.get("pcb_revision").and_then(Value::as_u64) {
        fresh.pcb.revision = revision;
    }
    *ws = fresh;
    Ok(json!({"opened": path, "version": version}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_project_round_trips() {
        let mut ws = Workspace::new(true);
        ws.cad_execute("solid.box", &json!({"length": 10, "width": 10, "height": 10, "body_name": "Cube"})).unwrap();
        crate::link::push(&mut ws.cad, &ws.pcb).unwrap();
        let dir = Scratch::new().unwrap();
        let path = dir.0.join("demo.viaform");
        save(&mut ws, &path).unwrap();

        let mut back = Workspace::default();
        open(&mut back, &path).unwrap();
        let names: Vec<String> = back.cad.world_state().unwrap().bodies.iter().map(|b| b.name.clone()).collect();
        assert!(names.iter().any(|n| n == "Cube"), "{names:?}");
        assert!(names.iter().any(|n| n == "PCB Board"), "{names:?}");
        assert_eq!(back.pcb.project, ws.pcb.project);
        assert!(crate::link::linked_revision(&mut back.cad, &back.pcb).is_some());
        assert_eq!(back.link_state()["out_of_date"], json!(false), "a reopened board is still in sync");
        let zip = zip::ZipArchive::new(std::fs::File::open(&path).unwrap()).unwrap();
        let names: Vec<String> = zip.file_names().filter_map(|n| n.ok().map(|n| n.into_owned())).collect();
        assert!(names.iter().any(|n| n == "board.vfpcb") && !names.iter().any(|n| n == "board.pcbcraft"), "{names:?}");
    }

    /// A format 1 project: manifest, an empty design and `board` as `board.pcbcraft`.
    fn version_one(dir: &Path, board: &[u8]) -> PathBuf {
        let design = dir.join(DESIGN);
        let mut ws = Workspace::default();
        ws.cad_execute("solid.box", &json!({"length": 5, "width": 5, "height": 5, "body_name": "Kept"})).unwrap();
        ws.cad_execute("file.save_as", &json!({"path": design})).or_else(|_| ws.cad_execute("file.save", &json!({"path": design}))).unwrap();
        let path = dir.join("old.viaform");
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
        let o = zip::write::SimpleFileOptions::default();
        zip.start_file(MANIFEST, o).unwrap();
        zip.write_all(br#"{"format":"viaform","version":1}"#).unwrap();
        zip.start_file(DESIGN, o).unwrap();
        zip.write_all(&std::fs::read(&design).unwrap()).unwrap();
        zip.start_file(LEGACY_BOARD, o).unwrap();
        zip.write_all(board).unwrap();
        zip.finish().unwrap();
        path
    }

    fn entry(path: &Path, name: &str) -> Option<Vec<u8>> {
        let mut zip = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
        let mut f = zip.by_name(name).ok()?;
        let mut v = vec![];
        f.read_to_end(&mut v).unwrap();
        Some(v)
    }

    #[test]
    fn a_version_one_project_is_refused_with_a_clear_error() {
        let dir = Scratch::new().unwrap();
        let path = version_one(&dir.0, b"an old PCBCraft board");
        let before = std::fs::read(&path).unwrap();
        let mut ws = Workspace::new(true);
        ws.cad_execute("solid.box", &json!({"length": 3, "width": 3, "height": 3, "body_name": "Open"})).unwrap();
        let board = ws.pcb.project.clone();
        let err = open(&mut ws, &path).unwrap_err();
        assert_eq!(err, LEGACY_FORMAT);
        assert!(err.contains("old PCBCraft board format") && err.contains("older ViaForm"), "{err}");
        // Nothing is lost: the open project stays as it was and the file is untouched.
        assert!(ws.cad.world_state().unwrap().bodies.iter().any(|b| b.name == "Open"));
        assert!(!ws.cad.world_state().unwrap().bodies.iter().any(|b| b.name == "Kept"));
        assert_eq!(ws.pcb.project, board);
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }

    #[test]
    fn a_later_project_still_holding_an_old_board_is_refused() {
        // Format 2 with the bytes an earlier build kept after a failed migration.
        let dir = Scratch::new().unwrap();
        let mut ws = Workspace::default();
        let path = dir.0.join("kept.viaform");
        save(&mut ws, &path).unwrap();
        let mut entries: Vec<(String, Vec<u8>)> = names(&path).into_iter().map(|n| { let b = entry(&path, &n).unwrap(); (n, b) }).collect();
        entries.push((LEGACY_BOARD.into(), b"old bytes".to_vec()));
        let refs: Vec<(&str, &[u8])> = entries.iter().map(|(n, b)| (n.as_str(), b.as_slice())).collect();
        zip_with(&path, &refs);
        assert_eq!(open(&mut Workspace::default(), &path).unwrap_err(), LEGACY_FORMAT);
    }

    #[test]
    fn a_failed_save_leaves_no_part_file() {
        // The destination is a folder holding a file: the move into place fails.
        let dir = Scratch::new().unwrap();
        let path = dir.0.join("busy.viaform");
        std::fs::create_dir_all(path.join("inside")).unwrap();
        let mut ws = Workspace::default();
        assert!(save(&mut ws, &path).is_err());
        assert!(!path.with_extension("viaform-part").exists(), "the .viaform-part is removed");
    }

    fn zip_with(path: &Path, entries: &[(&str, &[u8])]) {
        let mut zip = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
        for (n, b) in entries {
            zip.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(b).unwrap();
        }
        zip.finish().unwrap();
    }

    fn names(path: &Path) -> Vec<String> {
        let zip = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
        let mut v: Vec<String> = zip.file_names().filter_map(|n| n.ok().map(|n| n.into_owned())).collect();
        v.sort();
        v
    }

    #[test]
    fn finishing_a_save_carries_what_was_not_written_and_moves_it_into_place() {
        let dir = Scratch::new().unwrap();
        let source = dir.0.join("a.viaform");
        zip_with(&source, &[
            (MANIFEST, br#"{"format":"viaform","version":2}"#),
            (DESIGN, b"old design"),
            (BOARD, b"old board"),
            (LEGACY_BOARD, b"old legacy"),
            ("flow.json", b"old flow"),
            ("make.json", b"old make"),
            ("drawings/d1.json", b"old drawing"),
            ("future/thing.bin", b"unknown"),
        ]);
        let staging = dir.0.join("b.viaform.123.saving");
        zip_with(&staging, &[(MANIFEST, br#"{"format":"viaform","version":2}"#), (DESIGN, b"new design"), (BOARD, b"new board"), ("flow.json", b"new flow")]);
        let dest = dir.0.join("b.viaform");
        std::fs::write(&dest, b"the file before").unwrap();
        let r = finish_save(&staging, Some(&source), &dest, &["drawings/"]).unwrap();
        assert_eq!(r["carried"], json!(["future/thing.bin", "make.json"]), "{r}");
        assert!(!staging.exists(), "the staging file is moved, not copied");
        assert_eq!(names(&dest), vec![BOARD, DESIGN, "flow.json", "future/thing.bin", "make.json", MANIFEST]);
        assert_eq!(entry(&dest, DESIGN).unwrap(), b"new design");
        assert_eq!(entry(&dest, "flow.json").unwrap(), b"new flow", "what the save wrote wins");
        assert_eq!(entry(&dest, "make.json").unwrap(), b"old make", "what it did not write comes along");
        assert!(entry(&dest, LEGACY_BOARD).is_none(), "the old board is the core's to keep or drop");
        // No source (an untitled design): the staging file moves into place as it is.
        let staging = dir.0.join("c.viaform.1.saving");
        zip_with(&staging, &[(MANIFEST, b"{}"), (DESIGN, b"d"), (BOARD, b"b")]);
        let fresh = dir.0.join("c.viaform");
        finish_save(&staging, None, &fresh, &[]).unwrap();
        assert_eq!(names(&fresh), vec![BOARD, DESIGN, MANIFEST]);
    }

    #[test]
    fn a_failed_finish_leaves_the_project_as_it_was() {
        let dir = Scratch::new().unwrap();
        let dest = dir.0.join("p.viaform");
        std::fs::write(&dest, b"the file before").unwrap();
        let staging = dir.0.join("p.viaform.9.saving");
        std::fs::write(&staging, b"not a zip").unwrap();
        assert!(finish_save(&staging, None, &dest, &[]).is_err());
        assert_eq!(std::fs::read(&dest).unwrap(), b"the file before");
        assert!(!staging.exists(), "the staging file is removed");
        // A source that cannot be read fails too, before anything moves.
        let staging = dir.0.join("p.viaform.10.saving");
        zip_with(&staging, &[(MANIFEST, b"{}"), (DESIGN, b"d"), (BOARD, b"b")]);
        let bad = dir.0.join("bad.viaform");
        std::fs::write(&bad, b"garbage").unwrap();
        assert!(finish_save(&staging, Some(&bad), &dest, &[]).is_err());
        assert_eq!(std::fs::read(&dest).unwrap(), b"the file before");
        assert!(!staging.exists() && !staging.with_extension("viaform-carry-part").exists());
    }

    #[test]
    fn a_newer_format_is_refused() {
        let dir = Scratch::new().unwrap();
        let path = dir.0.join("future.viaform");
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
        zip.start_file(MANIFEST, zip::write::SimpleFileOptions::default()).unwrap();
        zip.write_all(br#"{"format":"viaform","version":99}"#).unwrap();
        zip.finish().unwrap();
        let err = open(&mut Workspace::default(), &path).unwrap_err();
        assert!(err.contains("newer ViaForm"), "{err}");
    }
}
