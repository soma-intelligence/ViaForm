//! `check`, `build` and `verify`: the checks run first and only an error blocks; the bundle is
//! written into `<out>.part` and renamed into place; `verify` rebuilds a bundle from the project
//! copy inside it and compares every file.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::Serialize;
use serde_json::json;

use crate::board;
use crate::bomout::{self, Coverage};
use crate::check::{Area, Check, Severity, sort_checks};
use crate::drawings;
use crate::guide;
use crate::manifest::{self, FileEntry, MANIFEST, Manifest, SourceRev, hash_tree};
use crate::names::Names;
use crate::parts::{self, Part};
use crate::print;
use crate::revisions::check_revisions;
use crate::settings::Settings;
use crate::source::{Source, entry_hashes};
use crate::zipout::zip_folder;

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Report {
    pub checks: Vec<Check>,
    pub errors: usize,
    pub warnings: usize,
    pub coverage: Option<Coverage>,
    pub parts: Vec<Part>,
    pub files: Vec<FileEntry>,
    pub dir: Option<String>,
    pub zip: Option<String>,
    pub manifest_sha256: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Request {
    pub project: PathBuf,
    pub renders: Option<PathBuf>,
    pub out: Option<PathBuf>,
    /// `YYYY-MM-DD`.
    pub built_on: String,
    /// Overrides the project's `make.json` for this build.
    pub settings: Option<Settings>,
}

/// (done, total, label); answering false cancels with `Err("cancelled")`.
pub type Progress<'a> = &'a mut dyn FnMut(u64, u64, &str) -> bool;

pub const CANCELLED: &str = "cancelled";

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Verify {
    pub same: bool,
    pub differing: Vec<String>,
    pub missing: Vec<String>,
    pub extra: Vec<String>,
    pub entries_match: bool,
    /// Differences that do not count, such as a bundle built by another ViaForm version.
    pub info: Vec<String>,
}

/// The manifest of `dir` as JSON without its `app` version, and that version.
fn manifest_without_app(dir: &Path) -> Option<(serde_json::Value, String)> {
    let mut v: serde_json::Value = serde_json::from_slice(&std::fs::read(dir.join(MANIFEST)).ok()?).ok()?;
    let app = v.as_object_mut()?.remove("app")?.as_str().unwrap_or_default().to_string();
    Some((v, app))
}

/// The source opened and checked, ready to write.
struct Prepared {
    /// The project file as read before it was opened: the bundle copies these bytes, so the
    /// copy is the project the checks ran on even when the file is saved again meanwhile.
    bytes: Vec<u8>,
    src: Source,
    parts: Vec<Part>,
    checks: Vec<Check>,
    sources: Vec<SourceRev>,
    coverage: Option<Coverage>,
}

fn valid_date(d: &str) -> bool {
    d.len() == 10 && viaform_bom::rollup::days(d).is_some()
}

fn prepare(req: &Request, tick: Progress) -> Result<Prepared, String> {
    if !valid_date(&req.built_on) {
        return Err(format!("The build date \"{}\" is not a date (YYYY-MM-DD)", req.built_on));
    }
    if !tick(0, 2, "Opening the project") {
        return Err(CANCELLED.into());
    }
    let bytes = std::fs::read(&req.project).map_err(|e| format!("{}: {e}", req.project.display()))?;
    let mut src = Source::open(&req.project, req.renders.as_deref())?;
    if let Some(s) = &req.settings {
        src.settings = s.clone();
    }
    src.settings.validate()?;
    if !tick(1, 2, "Running the checks") {
        return Err(CANCELLED.into());
    }
    let outputs = src.settings.outputs.clone();
    let (sources, mut checks) = check_revisions(&src);
    let (mut list, part_checks) = parts::list(&src);
    checks.extend(part_checks);
    for part in &mut list {
        // A component naming a body the design lost is a check with a Fix, never a failed job.
        // Printed parts get their geometry checked by the mesh below, the others by their STEP.
        let printed = part.process.printed();
        if (printed || outputs.step)
            && let Some(c) = parts::geometry_check(&src, part, !printed)
        {
            checks.push(c);
            continue;
        }
        if !printed {
            continue;
        }
        let (pos, tris, _, warning) = match parts::laid_mesh_or_check(&src, part) {
            Ok(l) => l,
            Err(c) => {
                checks.push(c);
                continue;
            }
        };
        checks.extend(warning);
        let laid = (pos, tris);
        checks.extend(print::check_part(part, &laid, &src.settings));
        part.turn_on_bed = print::turn_on_bed(&laid, &src.settings);
    }
    if outputs.board {
        if board::has_board(&src) {
            checks.extend(board::check_board(&mut src));
        } else {
            checks.push(board::skipped());
        }
    }
    let mut coverage = None;
    if outputs.bom {
        let (c, cov) = bomout::check_bom(&src, &req.built_on);
        checks.extend(c);
        coverage = src.bom.is_some().then_some(cov);
    }
    if outputs.drawings {
        checks.extend(drawings::check_drawings(&mut src)?);
    }
    if outputs.guide {
        checks.extend(guide::check_guide(&src)?);
    }
    sort_checks(&mut checks);
    Ok(Prepared { bytes, src, parts: list, checks, sources, coverage })
}

fn count(checks: &[Check], s: Severity) -> usize {
    checks.iter().filter(|c| c.severity == s).count()
}

fn report(p: &Prepared) -> Report {
    Report {
        checks: p.checks.clone(),
        errors: count(&p.checks, Severity::Error),
        warnings: count(&p.checks, Severity::Warning),
        coverage: p.coverage.clone(),
        parts: p.parts.clone(),
        files: Vec::new(),
        dir: None,
        zip: None,
        manifest_sha256: None,
    }
}

/// Opens the project and runs every check; writes nothing.
pub fn check(req: &Request, tick: Progress) -> Result<Report, String> {
    let p = prepare(req, tick)?;
    Ok(report(&p))
}

fn with_suffix(p: &Path, suffix: &str) -> PathBuf {
    let mut s = p.as_os_str().to_owned();
    s.push(suffix);
    PathBuf::from(s)
}

/// The default output folder: `<project folder>/<stem> make`.
pub fn default_out(project: &Path) -> PathBuf {
    let stem = project.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "project".into());
    project.parent().unwrap_or(Path::new(".")).join(format!("{stem} make"))
}

/// Why `out` cannot take the bundle, if it cannot.
fn output_problem(project: &Path, out: &Path) -> Option<Check> {
    let data = with_suffix(project, "-data");
    let abs = |p: &Path| std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf());
    if abs(out).starts_with(abs(&data)) {
        return Some(Check::error(
            "output.inside_project",
            Area::Output,
            "The output folder is inside the project's data folder",
            &format!("{} is inside {}", out.display(), data.display()),
            "Choose a folder outside the project's data folder",
        ));
    }
    if !out.exists() {
        return None;
    }
    let empty = out.is_dir() && std::fs::read_dir(out).map(|mut d| d.next().is_none()).unwrap_or(false);
    if empty || (out.is_dir() && manifest::read_manifest(out).is_ok()) {
        return None;
    }
    Some(Check::error(
        "output.foreign",
        Area::Output,
        "The output folder is not a bundle",
        &format!("{} holds other files; it is left as it is", out.display()),
        "Choose an empty folder or an earlier bundle",
    ))
}

/// How many files a build will write.
fn planned_files(p: &Prepared) -> u64 {
    let o = &p.src.settings.outputs;
    let mut n = 1; // the project copy
    for part in &p.parts {
        n += u64::from(o.step) + u64::from(o.three_mf && part.process.printed());
    }
    n += u64::from(o.three_mf && p.parts.iter().any(|x| x.process.printed()));
    if o.board && board::has_board(&p.src) {
        let pr = &p.src.ws.pcb.project;
        n += (viaform_pcb::fab::gerbers(pr).len() + viaform_pcb::fab::fab_notes(pr).len() + viaform_pcb::fab::drills(pr).len() + 2) as u64;
    }
    n += u64::from(o.bom && p.src.bom.is_some());
    if o.drawings {
        n += p.src.drawings.iter().map(|d| 1 + d.sheets.len() as u64).sum::<u64>();
    }
    n += u64::from(o.guide && p.src.assembly.is_some());
    n + 2 // checks.json and manifest.json
}

/// Progress over the files being written.
struct Ticker<'a, 'b> {
    done: u64,
    total: u64,
    tick: &'a mut Progress<'b>,
}

impl Ticker<'_, '_> {
    /// Reports `label` as the file being written; `then` more files are written with it.
    fn file(&mut self, label: &str, also: u64) -> Result<(), String> {
        let ok = (self.tick)(self.done, self.total, &format!("Writing {label}"));
        self.done += 1 + also;
        if ok { Ok(()) } else { Err(CANCELLED.into()) }
    }
}

/// Writes the bundle. With an error check nothing is written and the report has no `dir`.
pub fn build(req: &Request, tick: Progress) -> Result<Report, String> {
    let mut p = prepare(req, tick)?;
    let out = req.out.clone().unwrap_or_else(|| default_out(&req.project));
    if let Some(c) = output_problem(&req.project, &out) {
        p.checks.push(c);
        sort_checks(&mut p.checks);
    }
    let mut r = report(&p);
    if r.errors > 0 {
        return Ok(r);
    }
    let part = with_suffix(&out, ".part");
    if part.exists() {
        std::fs::remove_dir_all(&part).map_err(|e| format!("Could not remove the leftover {}: {e}", part.display()))?;
    }
    std::fs::create_dir_all(&part).map_err(|e| format!("Could not create {}: {e}", part.display()))?;
    let mut tick = tick;
    let written = write_all(&mut p, req, &part, &mut tick);
    if let Err(e) = written {
        let _ = std::fs::remove_dir_all(&part);
        return Err(e);
    }
    swap_into_place(&part, &out)?;
    r.files = hash_tree(&out, &[]).map_err(|e| format!("The bundle was written to {} but could not be read back: {e}", out.display()))?;
    r.manifest_sha256 = r.files.iter().find(|f| f.path == MANIFEST).map(|f| f.sha256.clone());
    r.dir = Some(out.to_string_lossy().into_owned());
    if p.src.settings.outputs.zip {
        let zip = with_suffix(&out, ".zip");
        zip_folder(&out, &zip)?;
        r.zip = Some(zip.to_string_lossy().into_owned());
    }
    Ok(r)
}

/// Moves the finished `part` folder to `out`. An earlier bundle at `out` is set aside first and
/// removed only once the new one is in place; if the move fails it is put back, so a failure
/// never leaves neither.
fn swap_into_place(part: &Path, out: &Path) -> Result<(), String> {
    let drop_part = || {
        let _ = std::fs::remove_dir_all(part);
    };
    if !out.exists() {
        return std::fs::rename(part, out).map_err(|e| {
            drop_part();
            format!("Could not move the bundle into place: {e}")
        });
    }
    let aside = with_suffix(out, ".old");
    if aside.exists() {
        // Left by an earlier build that stopped halfway; only a bundle or an empty folder goes.
        let empty = aside.is_dir() && std::fs::read_dir(&aside).map(|mut d| d.next().is_none()).unwrap_or(false);
        if !(empty || manifest::read_manifest(&aside).is_ok()) {
            drop_part();
            return Err(format!("{} is in the way and is not a bundle; move it, then build again", aside.display()));
        }
        std::fs::remove_dir_all(&aside).map_err(|e| {
            drop_part();
            format!("Could not remove the leftover {}: {e}", aside.display())
        })?;
    }
    std::fs::rename(out, &aside).map_err(|e| {
        drop_part();
        format!("Could not replace the earlier bundle {}: {e}", out.display())
    })?;
    if let Err(e) = std::fs::rename(part, out) {
        drop_part();
        return Err(match std::fs::rename(&aside, out) {
            Ok(()) => format!("Could not move the bundle into place: {e}; the earlier bundle is kept"),
            Err(back) => format!("Could not move the bundle into place: {e}; the earlier bundle is in {} ({back})", aside.display()),
        });
    }
    let _ = std::fs::remove_dir_all(&aside);
    Ok(())
}

fn write_all(p: &mut Prepared, req: &Request, dir: &Path, tick: &mut Progress) -> Result<(), String> {
    let total = planned_files(p) + 2;
    let mut t = Ticker { done: 2, total, tick };
    let o = p.src.settings.outputs.clone();

    let src_rel = format!("source/{}.viaform", p.src.stem);
    t.file(&src_rel, 0)?;
    std::fs::create_dir_all(dir.join("source")).map_err(|e| e.to_string())?;
    std::fs::write(dir.join(&src_rel), &p.bytes).map_err(|e| format!("Could not copy the project: {e}"))?;
    // The bytes read first must be the file the checks opened.
    if entry_hashes(&dir.join(&src_rel))? != p.src.entries {
        return Err("The project was saved while the build read it; build again".into());
    }

    let parts = p.parts.clone();
    for part in &parts {
        if o.step {
            t.file(&format!("parts/step/{}.step", part.file), 0)?;
            parts::write_step(&mut p.src, part, dir)?;
        }
        if o.three_mf && part.process.printed() {
            t.file(&format!("parts/3mf/{}.3mf", part.file), 0)?;
            parts::write_3mf(&p.src, part, dir)?;
        }
    }
    if o.three_mf && parts.iter().any(|x| x.process.printed()) {
        t.file("parts/print-hints.json", 0)?;
        parts::write_hints(&parts, &p.src.settings, dir)?;
    }
    if o.board && board::has_board(&p.src) {
        let pr = &p.src.ws.pcb.project;
        let n = (viaform_pcb::fab::gerbers(pr).len() + viaform_pcb::fab::fab_notes(pr).len() + viaform_pcb::fab::drills(pr).len() + 2) as u64;
        t.file("the board files", n - 1)?;
        board::write_board(&p.src, dir)?;
    }
    if o.bom && p.src.bom.is_some() {
        t.file("bom.csv", 0)?;
        bomout::write_bom(&p.src, &req.built_on, dir)?;
    }
    if o.drawings && !p.src.drawings.is_empty() {
        let n: u64 = p.src.drawings.iter().map(|d| 1 + d.sheets.len() as u64).sum();
        t.file("the drawings", n - 1)?;
        drawings::write_drawings(&mut p.src, &mut Names::new(), dir)?;
    }
    if o.guide && p.src.assembly.is_some() {
        t.file("guide/assembly-guide.pdf", 0)?;
        guide::write_guide(&mut p.src, dir)?;
    }

    t.file("checks.json", 0)?;
    let mut text = serde_json::to_string_pretty(&json!({"checks": p.checks, "coverage": p.coverage})).map_err(|e| e.to_string())?;
    text.push('\n');
    std::fs::write(dir.join("checks.json"), text).map_err(|e| format!("checks.json: {e}"))?;

    t.file(MANIFEST, 0)?;
    let m = Manifest {
        format: manifest::FORMAT.into(),
        version: manifest::VERSION,
        project: p.src.stem.clone(),
        built_on: req.built_on.clone(),
        app: env!("CARGO_PKG_VERSION").into(),
        notice: guide::NOTICE.into(),
        sources: p.sources.clone(),
        entries: p.src.entries.clone(),
        settings: serde_json::to_value(&p.src.settings).map_err(|e| e.to_string())?,
        files: hash_tree(dir, &[MANIFEST])?,
        errors: count(&p.checks, Severity::Error),
        warnings: count(&p.checks, Severity::Warning),
    };
    manifest::write_manifest(dir, &m)
}

/// A fresh scratch folder for a verify rebuild.
fn scratch() -> PathBuf {
    static N: AtomicU64 = AtomicU64::new(0);
    let n = N.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!("viaform-make-verify-{}-{n}", std::process::id()))
}

/// Rebuilds `bundle` from its project copy with the recorded date and settings and compares
/// every file (the `source/` copies are compared by their entry hashes instead).
pub fn verify(bundle: &Path, tick: Progress) -> Result<Verify, String> {
    let m = manifest::read_manifest(bundle)?;
    let project = bundle.join("source").join(format!("{}.viaform", m.project));
    if !project.is_file() {
        return Err(format!("The bundle has no project copy (source/{}.viaform)", m.project));
    }
    let entries_match = entry_hashes(&project)? == m.entries;
    let settings: Settings = serde_json::from_value(m.settings.clone()).map_err(|e| format!("The bundle's settings are damaged: {e}"))?;
    let renders = bundle.join("source").join("renders");
    let root = scratch();
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).map_err(|e| format!("Could not create a scratch folder: {e}"))?;
    let out = root.join("bundle");
    let req = Request {
        project: root.join(format!("{}.viaform", m.project)),
        renders: renders.is_dir().then_some(renders),
        out: Some(out.clone()),
        built_on: m.built_on.clone(),
        settings: Some(settings),
    };
    let result = (|| -> Result<Verify, String> {
        std::fs::copy(&project, &req.project).map_err(|e| format!("Could not copy the project: {e}"))?;
        let r = build(&req, tick)?;
        if r.dir.is_none() {
            let first = r.checks.iter().find(|c| c.severity == Severity::Error).map(|c| c.title.clone()).unwrap_or_default();
            return Err(format!("The bundle no longer builds: {first}"));
        }
        let is_source = |p: &str| p.starts_with("source/");
        let have: Vec<FileEntry> = hash_tree(bundle, &[])?.into_iter().filter(|f| !is_source(&f.path)).collect();
        let want: Vec<FileEntry> = hash_tree(&out, &[])?.into_iter().filter(|f| !is_source(&f.path)).collect();
        let mut differing = Vec::new();
        let mut missing = Vec::new();
        let mut info = Vec::new();
        for w in &want {
            match have.iter().find(|h| h.path == w.path) {
                None => missing.push(w.path.clone()),
                Some(h) if h.sha256 != w.sha256 => {
                    // The manifest names the app that built it; a newer app is not a difference.
                    if w.path == MANIFEST
                        && let (Some((a, built)), Some((b, now))) = (manifest_without_app(bundle), manifest_without_app(&out))
                        && a == b
                    {
                        info.push(format!("Built with ViaForm {built}; checked with ViaForm {now}"));
                        continue;
                    }
                    differing.push(w.path.clone());
                }
                Some(_) => {}
            }
        }
        let extra: Vec<String> = have.iter().filter(|h| !want.iter().any(|w| w.path == h.path)).map(|h| h.path.clone()).collect();
        let same = differing.is_empty() && missing.is_empty() && extra.is_empty() && entries_match;
        Ok(Verify { same, differing, missing, extra, entries_match, info })
    })();
    let _ = std::fs::remove_dir_all(&root);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("vf-make-swap-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn a_failed_move_keeps_the_earlier_bundle() {
        let d = dir("fail");
        let out = d.join("bundle");
        std::fs::create_dir_all(&out).unwrap();
        std::fs::write(out.join("bom.csv"), "earlier").unwrap();
        // No `.part` folder: the rename of the new bundle fails.
        let e = swap_into_place(&d.join("bundle.part"), &out).unwrap_err();
        assert!(e.contains("earlier bundle is kept"), "{e}");
        assert_eq!(std::fs::read_to_string(out.join("bom.csv")).unwrap(), "earlier");
        assert!(!d.join("bundle.old").exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_new_bundle_replaces_the_earlier_one() {
        let d = dir("ok");
        let (out, part) = (d.join("bundle"), d.join("bundle.part"));
        std::fs::create_dir_all(&out).unwrap();
        std::fs::write(out.join("bom.csv"), "earlier").unwrap();
        std::fs::create_dir_all(&part).unwrap();
        std::fs::write(part.join("bom.csv"), "new").unwrap();
        swap_into_place(&part, &out).unwrap();
        assert_eq!(std::fs::read_to_string(out.join("bom.csv")).unwrap(), "new");
        assert!(!part.exists() && !d.join("bundle.old").exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_foreign_folder_in_the_way_is_left_alone() {
        let d = dir("foreign");
        let (out, part, aside) = (d.join("bundle"), d.join("bundle.part"), d.join("bundle.old"));
        for f in [&out, &part, &aside] {
            std::fs::create_dir_all(f).unwrap();
        }
        std::fs::write(aside.join("notes.txt"), "mine").unwrap();
        std::fs::write(out.join("bom.csv"), "earlier").unwrap();
        assert!(swap_into_place(&part, &out).is_err());
        assert_eq!(std::fs::read_to_string(aside.join("notes.txt")).unwrap(), "mine");
        assert_eq!(std::fs::read_to_string(out.join("bom.csv")).unwrap(), "earlier");
        let _ = std::fs::remove_dir_all(&d);
    }
}
