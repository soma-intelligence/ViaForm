//! Board interfaces of the HK-MD logic board, extracted for the compatibility graph.

use std::collections::BTreeMap;
use viaform_compat::compare::{compare, Sides, Verdict};
use viaform_compat::model::Contract;
use viaform_pcb::compat::board_interfaces;
use viaform_pcb::{from_vfpcb, Project};

const FIXTURE: &str = include_str!("fixtures/compat/handkit-md-logic.vfpcb");

fn board() -> Project {
    from_vfpcb(FIXTURE).unwrap()
}

fn get(list: &[(String, Contract)], name: &str) -> Contract {
    list.iter().find(|(n, _)| n == name).unwrap_or_else(|| panic!("no {name}")).1.clone()
}

#[test]
fn hk_md_logic_provides_outline_holes_connectors_and_mcu_pinout() {
    let list = board_interfaces(&board());
    let names: Vec<_> = list.iter().map(|(n, _)| n.clone()).collect();
    for n in ["outline", "holes", "connector.J8", "connector.J9", "pinout.U1"] {
        assert!(names.contains(&n.to_string()), "{names:?}");
    }
    let mut sorted = names.clone();
    sorted.sort();
    assert_eq!(names, sorted);

    match get(&list, "holes") {
        Contract::HolePattern { holes, .. } => {
            let mut at: Vec<(i64, i64)> = holes.iter().map(|h| (h.at[0].round() as i64, h.at[1].round() as i64)).collect();
            at.sort();
            assert_eq!(at, vec![(7, 7), (7, 23), (23, 7), (23, 23)]);
            assert!(holes.iter().all(|h| (h.d_mm - 3.2).abs() < 1e-9));
        }
        c => panic!("{c:?}"),
    }
    match get(&list, "outline") {
        Contract::BoardOutline { thickness_mm, polygon, .. } => {
            assert!((thickness_mm - 1.6).abs() < 1e-9);
            assert!(polygon.len() >= 3);
        }
        c => panic!("{c:?}"),
    }
    match get(&list, "connector.J8") {
        Contract::Connector { reference, pins, .. } => {
            assert_eq!(reference, "J8");
            let want: BTreeMap<String, String> = [
                ("1", "GND"), ("2", "INHA"), ("3", "INLA"), ("4", "INHB"), ("5", "INLB"), ("6", "INHC"), ("7", "INLC"),
                ("8", "3V3"), ("9", "IA"), ("10", "IB"), ("11", "VSENSE"), ("12", "TEMP"), ("13", "GND"),
            ]
            .iter()
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .collect();
            assert_eq!(pins, want);
        }
        c => panic!("{c:?}"),
    }
    match get(&list, "pinout.U1") {
        Contract::Pinout { pins, .. } => {
            // Unique names key by name; repeated names (IOVDD on pin 1) key by number.
            assert_eq!(pins.get("GPIO6").map(String::as_str), Some("ENC_DO"));
            assert_eq!(pins.get("GPIO4").map(String::as_str), Some("ENC_CS"));
            assert_eq!(pins.get("1").map(String::as_str), Some("3V3"));
            assert!(!pins.contains_key("IOVDD"));
        }
        c => panic!("{c:?}"),
    }
}

#[test]
fn same_board_gives_the_same_fingerprints() {
    let a = board_interfaces(&board());
    let b = board_interfaces(&board());
    let sa: Vec<_> = a.iter().map(|(n, c)| (n.clone(), c.sha())).collect();
    let sb: Vec<_> = b.iter().map(|(n, c)| (n.clone(), c.sha())).collect();
    assert_eq!(sa, sb);
}

#[test]
fn a_hole_moved_02_mm_changes_only_the_holes_fingerprint() {
    let before = board_interfaces(&board());
    let mut p = board();
    p.board.cutouts[0].center.x += 200_000;
    let after = board_interfaces(&p);
    let names: Vec<_> = before.iter().map(|(n, _)| n.clone()).collect();
    assert_eq!(names, after.iter().map(|(n, _)| n.clone()).collect::<Vec<_>>());
    for ((n, a), (_, b)) in before.iter().zip(after.iter()) {
        if n == "holes" {
            assert_ne!(a.sha(), b.sha());
        } else {
            assert_eq!(a.sha(), b.sha(), "{n}");
        }
    }
}

#[test]
fn the_comparator_accepts_a_005_mm_hole_move() {
    let required = get(&board_interfaces(&board()), "holes");
    let mut p = board();
    p.board.cutouts[0].center.x += 50_000;
    let provided = get(&board_interfaces(&p), "holes");
    let s = Sides { iface: "holes", provider: "board", requirer: "part" };
    assert_eq!(compare(&s, &provided, &required), Verdict::Compatible);
}
