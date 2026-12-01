//! The board of the bundle: Gerber, Excellon drill, pick and place and the KiCad board from
//! viaform-pcb, and the board's ERC, DRC and unrouted connections as checks with a fix hint.
//! No ODB++ and no IPC-2581 (decision A-D4).

use std::collections::BTreeMap;
use std::path::Path;

use viaform_pcb::checks::{Finding, drc, erc, ratsnest};
use viaform_pcb::fab;

use crate::check::{Area, Check};
use crate::source::Source;

/// The board is part of the bundle when the project has at least one component.
pub fn has_board(src: &Source) -> bool {
    !src.ws.pcb.project.components.is_empty()
}

/// The info a build lists when the project has no board.
pub fn skipped() -> Check {
    Check::info(
        "board.none",
        Area::Board,
        "No board",
        "The project has no board, so the bundle has no board files",
        "Lay out a board in Electronics to include it",
    )
    .at("electronics", None)
}

fn write_all(out: &Path, folder: &str, files: &BTreeMap<String, String>, written: &mut Vec<String>) -> Result<(), String> {
    let dir = out.join(folder);
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for (name, text) in files {
        std::fs::write(dir.join(name), text).map_err(|e| format!("{folder}/{name}: {e}"))?;
        written.push(format!("{folder}/{name}"));
    }
    Ok(())
}

/// Writes the board files under `out/board` and returns their paths relative to `out`, sorted.
pub fn write_board(src: &Source, out: &Path) -> Result<Vec<String>, String> {
    let p = &src.ws.pcb.project;
    let mut written = Vec::new();
    let mut gerber = fab::gerbers(p);
    gerber.extend(fab::fab_notes(p));
    write_all(out, "board/gerber", &gerber, &mut written)?;
    write_all(out, "board/drill", &fab::drills(p), &mut written)?;
    let base = fab::file_base(p);
    let mut top = BTreeMap::new();
    top.insert(format!("{base}-pos.csv"), fab::pnp_csv(p));
    top.insert(format!("{base}.kicad_pcb"), viaform_pcb::kicad::export_pcb(p));
    write_all(out, "board", &top, &mut written)?;
    written.sort();
    Ok(written)
}

/// The fix hint for an ERC or DRC finding code.
pub fn hint_for(code: &str) -> &'static str {
    match code {
        "clearance" | "antipad" => "Move the track or pad apart, or lower the clearance in Design Rules",
        "short" => "Separate the copper of the two nets, then run Check",
        "unrouted" => "Route them in Electronics (Autoroute or Route)",
        "track_width" => "Widen the track to the rule, or change the net class",
        "annular_ring" | "drill_size" => "Use a larger pad or a smaller drill in Design Rules",
        "hole_to_hole" => "Move one of the holes",
        "edge_clearance" | "outside_board" => "Move the part inside the outline, away from the edge",
        "duplicate_reference" => "Rename one of the parts",
        "pin_unconnected" => "Wire the pin, or mark it not connected",
        "footprint_missing" | "footprint_not_on_board" => "Run Update Board in Electronics",
        c if c.starts_with("plane_") => "Check the zone's net and refill zones",
        _ => "Open the board in Electronics and fix it, then run Check",
    }
}

fn finding_check(kind: &str, f: &Finding) -> Check {
    let id = format!("board.{kind}.{}", f.code);
    let title = format!("{} {}", kind.to_uppercase(), f.code.replace('_', " "));
    let c = if f.severity == "error" {
        Check::error(&id, Area::Board, &title, &f.message, hint_for(&f.code))
    } else {
        Check::warning(&id, Area::Board, &title, &f.message, hint_for(&f.code))
    };
    let object = f.objects.first().map(|o| o.to_string());
    c.at("electronics", object.as_deref())
}

/// ERC and DRC findings, unrouted connections and a 3D board older than the board.
pub fn check_board(src: &mut Source) -> Vec<Check> {
    let mut out = Vec::new();
    {
        let p = &src.ws.pcb.project;
        for f in erc(p) {
            out.push(finding_check("erc", &f));
        }
        // DRC lists each unrouted net as a warning; `board.unrouted` below counts them as one error.
        for f in drc(p).into_iter().filter(|f| f.code != "unrouted") {
            out.push(finding_check("drc", &f));
        }
        let open = ratsnest(p);
        if !open.is_empty() {
            let n = open.len();
            let what = if n == 1 { "1 connection is not routed".to_string() } else { format!("{n} connections are not routed") };
            out.push(
                Check::error("board.unrouted", Area::Board, "Unrouted connections", &what, "Route them in Electronics (Autoroute or Route)")
                    .at("electronics", None),
            );
        }
    }
    if src.ws.link_state()["out_of_date"].as_bool() == Some(true) {
        out.push(
            Check::warning(
                "board.link_stale",
                Area::Board,
                "The 3D board is older than the board",
                "The board changed after it was last sent to 3D",
                "Send the board to 3D again in Electronics",
            )
            .at("electronics", None),
        );
    }
    out
}
