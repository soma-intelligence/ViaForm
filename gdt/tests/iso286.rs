//! ISO 286-1 tables against published values (ISO 286-2 tables, Machinery's Handbook).

use viaform_gdt::iso286::{FitType, fit, it_um, limits};

fn check(nominal: f64, class: &str, upper_um: f64, lower_um: f64) {
    let l = limits(nominal, class).unwrap_or_else(|e| panic!("{nominal} {class}: {e}"));
    assert!(
        (l.upper_um - upper_um).abs() < 1e-9 && (l.lower_um - lower_um).abs() < 1e-9,
        "{nominal} {class}: got {:+}/{:+} um, expected {upper_um:+}/{lower_um:+}",
        l.upper_um,
        l.lower_um
    );
}

#[test]
fn it_grades() {
    assert_eq!(it_um(25.0, 7).unwrap(), 21.0);
    assert_eq!(it_um(30.0, 7).unwrap(), 21.0); // 30 belongs to 18-30
    assert_eq!(it_um(30.01, 7).unwrap(), 25.0);
    assert_eq!(it_um(3.0, 6).unwrap(), 6.0);
    assert_eq!(it_um(100.0, 8).unwrap(), 54.0);
    assert_eq!(it_um(500.0, 11).unwrap(), 400.0);
    assert_eq!(it_um(10.0, 1).unwrap(), 1.0);
    assert_eq!(it_um(200.0, 18).unwrap(), 7200.0);
    assert!(it_um(600.0, 7).is_err());
    assert!(it_um(0.0, 7).is_err());
    assert!(it_um(10.0, 19).is_err());
}

#[test]
fn holes() {
    check(25.0, "H7", 21.0, 0.0);
    check(10.0, "H7", 15.0, 0.0);
    check(200.0, "H8", 72.0, 0.0);
    check(25.0, "F8", 53.0, 20.0);
    check(25.0, "G7", 28.0, 7.0);
    check(40.0, "D9", 142.0, 80.0);
    check(20.0, "JS7", 10.5, -10.5);
    check(25.0, "J7", 12.0, -9.0);
    check(25.0, "K7", 6.0, -15.0);
    check(25.0, "K6", 2.0, -11.0);
    check(25.0, "K8", 10.0, -23.0);
    check(2.0, "K7", 0.0, -10.0);
    check(25.0, "M7", 0.0, -21.0);
    check(25.0, "M6", -4.0, -17.0);
    check(60.0, "M6", -5.0, -24.0);
    check(25.0, "N7", -7.0, -28.0);
    check(25.0, "N9", 0.0, -52.0);
    check(2.0, "N9", -4.0, -29.0);
    check(40.0, "P7", -17.0, -42.0);
    check(25.0, "P6", -18.0, -31.0);
    check(25.0, "P8", -22.0, -55.0);
    check(25.0, "S7", -27.0, -48.0);
    check(25.0, "U7", -40.0, -61.0);
}

#[test]
fn shafts() {
    check(25.0, "g6", -7.0, -20.0);
    check(25.0, "f7", -20.0, -41.0);
    check(100.0, "f7", -36.0, -71.0);
    check(10.0, "h6", 0.0, -9.0);
    check(40.0, "d9", -80.0, -142.0);
    check(8.0, "c11", -80.0, -170.0);
    check(150.0, "c11", -210.0, -460.0);
    check(25.0, "e8", -40.0, -73.0);
    check(50.0, "k6", 18.0, 2.0);
    check(25.0, "k6", 15.0, 2.0);
    check(25.0, "k8", 33.0, 0.0);
    check(25.0, "m6", 21.0, 8.0);
    check(25.0, "n6", 28.0, 15.0);
    check(25.0, "p6", 35.0, 22.0);
    check(25.0, "r6", 41.0, 28.0);
    check(60.0, "s6", 72.0, 53.0);
    check(70.0, "s6", 78.0, 59.0);
    check(120.0, "u6", 166.0, 144.0);
    check(25.0, "t6", 54.0, 41.0);
    check(25.0, "j6", 9.0, -4.0);
    check(25.0, "js6", 6.5, -6.5);
    check(300.0, "a11", -1050.0, -1370.0);
    assert!(limits(20.0, "t6").is_err(), "t is not defined at or below 24 mm");
    assert!(limits(25.0, "j9").is_err());
}

#[test]
fn fits() {
    let f = fit(25.0, "H7/g6").unwrap();
    assert_eq!(f.fit_type, FitType::Clearance);
    assert!((f.max_clearance_mm - 0.041).abs() < 1e-12);
    assert!((f.min_clearance_mm - 0.007).abs() < 1e-12);
    assert_eq!(f.system, "hole_basis");

    let f = fit(25.0, "H7/p6").unwrap();
    assert_eq!(f.fit_type, FitType::Interference);
    assert!((f.max_clearance_mm - (-0.001)).abs() < 1e-12);
    assert!((f.min_clearance_mm - (-0.035)).abs() < 1e-12);

    let f = fit(50.0, "H7/k6").unwrap();
    assert_eq!(f.fit_type, FitType::Transition);
    assert!((f.max_clearance_mm - 0.023).abs() < 1e-12);
    assert!((f.min_clearance_mm - (-0.018)).abs() < 1e-12);

    let f = fit(25.0, "G7/h6").unwrap();
    assert_eq!(f.system, "shaft_basis");
    assert!(fit(25.0, "g6/H7").is_err());
    assert!(fit(25.0, "H7").is_err());
}

#[test]
fn bad_classes() {
    for c in ["7H", "Hh7", "H", "h0", "x7", "Q7"] {
        assert!(limits(25.0, c).is_err(), "{c} should be refused");
    }
    let e = limits(25.0, "Hg7").unwrap_err();
    assert!(e.0.contains("upper case"), "{e}");
}
