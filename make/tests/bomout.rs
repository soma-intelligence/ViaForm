mod fixture;

use fixture::{Fixture, tmp};
use viaform_make::{Severity, Source, bomout};

#[test]
fn bom_csv_is_the_table_for_the_build_date() {
    let p = fixture::project(&tmp("bom-csv"), Fixture { bom: true, ..Fixture::default() });
    let src = Source::open(&p, None).unwrap();
    let bom = src.bom.clone().unwrap();
    let want = viaform_bom::export::table(&bom, &viaform_bom::rollup(&bom, "2026-11-27"));
    let a = tmp("bom-csv-a");
    let b = tmp("bom-csv-b");
    bomout::write_bom(&src, "2026-11-27", &a).unwrap();
    bomout::write_bom(&src, "2026-11-27", &b).unwrap();
    let got = std::fs::read(a.join("bom.csv")).unwrap();
    assert_eq!(got, want.as_bytes());
    assert_eq!(got, std::fs::read(b.join("bom.csv")).unwrap());
}

#[test]
fn unpriced_lines_are_one_warning_with_their_ids() {
    let p = fixture::project(&tmp("bom-unpriced"), Fixture { bom: true, ..Fixture::default() });
    let mut src = Source::open(&p, None).unwrap();
    src.bom.as_mut().unwrap().lines.push(viaform_bom::Line {
        id: "manual:Spring".into(),
        origin: "manual".into(),
        reference: "Spring".into(),
        qty: 2,
        ..Default::default()
    });
    let (checks, cov) = bomout::check_bom(&src, "2026-11-27");
    let w: Vec<_> = checks.iter().filter(|c| c.id == "bom.unpriced").collect();
    assert_eq!(w.len(), 1, "{checks:#?}");
    assert_eq!(w[0].severity, Severity::Warning);
    assert!(w[0].detail.contains("manual:Spring"), "{}", w[0].detail);
    assert!(!w[0].hint.is_empty());
    assert_eq!(w[0].target.as_ref().unwrap().stage, "bom");
    assert!(checks.iter().any(|c| c.id == "bom.unsourced" && c.severity == Severity::Warning && !c.hint.is_empty()));
    assert_eq!((cov.bought_lines, cov.priced), (2, 1));
    assert!((cov.share - 0.5).abs() < 1e-12);
}

#[test]
fn no_bom_is_an_info_and_writes_nothing() {
    let p = fixture::project(&tmp("bom-none"), Fixture::default());
    let src = Source::open(&p, None).unwrap();
    let out = tmp("bom-none-out");
    let c = bomout::write_bom(&src, "2026-11-27", &out).unwrap();
    assert!(!out.join("bom.csv").exists());
    let c = c.expect("an info when there is no BOM");
    assert_eq!((c.id.as_str(), c.severity), ("bom.none", Severity::Info));
    assert_eq!(c.hint, "Open the Bill of Materials to gather the parts");
}
