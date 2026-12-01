#[test]
fn file_names_are_unique_case_insensitive_and_stable() {
    let mut n = viaform_make::Names::new();
    let got: Vec<String> = ["Arm/Left", "Arm Left", "arm left", "Böse Klammer", "", "a..b", "Ω"].iter().map(|s| n.claim(s)).collect();
    assert_eq!(got, ["Arm-Left", "Arm-Left-2", "arm-left-3", "Bose-Klammer", "part", "a..b", "_"]);
    let mut again = viaform_make::Names::new();
    let twice: Vec<String> = ["Arm/Left", "Arm Left", "arm left", "Böse Klammer", "", "a..b", "Ω"].iter().map(|s| again.claim(s)).collect();
    assert_eq!(got, twice);
}

#[test]
fn safe_name_drops_diacritics_and_collapses_dashes() {
    assert_eq!(viaform_make::safe_name("  Pièce  /  été "), "Piece-ete");
    assert_eq!(viaform_make::safe_name("..x.."), "x");
    assert_eq!(viaform_make::safe_name("---"), "part");
    assert_eq!(viaform_make::safe_name("a:b"), "a_b");
}
