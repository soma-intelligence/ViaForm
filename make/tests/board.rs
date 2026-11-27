mod fixture;

use fixture::{Fixture, tmp};
use serde_json::json;
use viaform_make::{Severity, Source, board};

#[test]
fn a_routed_board_writes_gerber_drill_placement_and_kicad() {
    let p = fixture::project(&tmp("board-files"), Fixture { board: true, ..Fixture::default() });
    let src = Source::open(&p, None).unwrap();
    assert!(board::has_board(&src));
    let out = tmp("board-files-out");
    let files = board::write_board(&src, &out).unwrap();
    let base = viaform_pcb::fab::file_base(&src.ws.pcb.project);
    for key in viaform_pcb::fab::gerbers(&src.ws.pcb.project).keys() {
        assert!(files.contains(&format!("board/gerber/{key}")), "{key} missing from {files:?}");
    }
    assert!(files.iter().any(|f| f.starts_with("board/gerber/") && f.contains("F_Cu")), "{files:?}");
    assert!(files.iter().any(|f| f.starts_with("board/gerber/") && f.contains("Edge_Cuts")), "{files:?}");
    assert!(files.iter().any(|f| f.starts_with("board/drill/") && f.ends_with(".drl")), "{files:?}");
    assert!(files.contains(&format!("board/{base}-pos.csv")), "{files:?}");
    assert!(files.contains(&format!("board/{base}.kicad_pcb")), "{files:?}");
    let mut sorted = files.clone();
    sorted.sort();
    assert_eq!(files, sorted);
    for f in &files {
        assert!(out.join(f).is_file(), "{f}");
        let low = f.to_lowercase();
        assert!(!low.ends_with(".odb") && !low.contains("ipc") && !low.contains("odb"), "{f}");
    }
}

#[test]
fn an_unrouted_board_blocks_with_a_hint() {
    let dir = tmp("board-unrouted");
    let mut ws = viaform_core::Workspace::new(true);
    let path = dir.join("Unrouted.viaform");
    fixture::save(&mut ws, &path, Fixture::default());
    let mut src = Source::open(&path, None).unwrap();
    let c = board::check_board(&mut src);
    let u = c.iter().find(|c| c.id == "board.unrouted").expect("an unrouted board has a board.unrouted check");
    assert_eq!(u.severity, Severity::Error);
    assert!(u.hint.contains("Autoroute"), "{}", u.hint);
    assert_eq!(u.target.as_ref().unwrap().stage, "electronics");
}

#[test]
fn drc_findings_keep_their_severity_and_get_a_hint() {
    let dir = tmp("board-drc");
    let mut ws = fixture::workspace(true);
    // A clearance wider than the routed board's gaps puts tracks and pads too close.
    ws.pcb_execute("rules.set", json!({"clearance": 1.5})).unwrap();
    let path = dir.join("Clash.viaform");
    fixture::save(&mut ws, &path, Fixture::default());
    let mut src = Source::open(&path, None).unwrap();
    let c = board::check_board(&mut src);
    let clash = c.iter().find(|c| c.id == "board.drc.clearance").unwrap_or_else(|| panic!("no clearance finding in {c:#?}"));
    assert_eq!(clash.severity, Severity::Error);
    assert_eq!(clash.hint, "Move the track or pad apart, or lower the clearance in Design Rules");
    assert!(c.iter().all(|c| !c.hint.is_empty()), "{c:#?}");
    assert!(c.iter().all(|c| c.id.starts_with("board.")));
}

#[test]
fn board_files_are_byte_identical_across_builds() {
    let p = fixture::project(&tmp("board-same"), Fixture { board: true, ..Fixture::default() });
    let a = tmp("board-same-a");
    let b = tmp("board-same-b");
    let fa = board::write_board(&Source::open(&p, None).unwrap(), &a).unwrap();
    let fb = board::write_board(&Source::open(&p, None).unwrap(), &b).unwrap();
    assert_eq!(fa, fb);
    for f in &fa {
        assert_eq!(std::fs::read(a.join(f)).unwrap(), std::fs::read(b.join(f)).unwrap(), "{f}");
    }
}

#[test]
fn a_design_without_board_is_skipped_as_info() {
    let p = fixture::project(&tmp("board-none"), Fixture::default());
    let src = Source::open(&p, None).unwrap();
    assert!(!board::has_board(&src));
    let s = board::skipped();
    assert_eq!(s.id, "board.none");
    assert_eq!(s.severity, Severity::Info);
    assert_eq!(s.hint, "Lay out a board in Electronics to include it");
}
