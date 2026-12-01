use viaform_ecadpro::impedance::{Geometry, LineKind, geometry_on_layer};
use viaform_ecadpro::stackup::*;

#[test]
fn templates_are_valid_and_near_1_6_mm() {
    let t = templates();
    assert_eq!(
        t.iter().map(Stackup::copper_count).collect::<Vec<_>>(),
        vec![2, 4, 6, 4]
    );
    for s in &t {
        let errs: Vec<_> = s
            .validate()
            .into_iter()
            .filter(|i| i.severity == "error")
            .collect();
        assert!(errs.is_empty(), "{}: {errs:?}", s.name);
        assert!(
            (s.total_thickness() - 1.6).abs() < 0.1,
            "{}: {}",
            s.name,
            s.total_thickness()
        );
        assert!(!s.source.is_empty());
    }
}

#[test]
fn validation_catches_errors() {
    let mut s = template("jlcpcb_4l_jlc04161h_7628").unwrap();
    s.layers.swap(1, 2); // two copper layers in a row
    let codes: Vec<_> = s.validate().iter().map(|i| i.code).collect();
    assert!(codes.contains(&"not_alternating"), "{codes:?}");
    let mut s = template("jlcpcb_2l_1.6").unwrap();
    if let Layer::Dielectric {
        thickness_mm, dk, ..
    } = &mut s.layers[1]
    {
        *thickness_mm = -1.0;
        *dk = 0.5;
    }
    assert!(!s.is_valid());
    let mut s = template("jlcpcb_2l_1.6").unwrap();
    if let Layer::Copper { name, .. } = &mut s.layers[2] {
        *name = "F.Cu".into();
    }
    assert!(s.validate().iter().any(|i| i.code == "duplicate_name"));
}

#[test]
fn asymmetric_build_warns() {
    let mut s = template("jlcpcb_4l_jlc04161h_7628").unwrap();
    if let Layer::Dielectric { thickness_mm, .. } = &mut s.layers[1] {
        *thickness_mm = 0.1;
    }
    let i = s.validate();
    assert!(
        i.iter()
            .any(|i| i.code == "asymmetric" && i.severity == "warning")
    );
    assert!(s.is_valid());
}

#[test]
fn layer_geometry_from_stackup() {
    let s = template("jlcpcb_4l_jlc04161h_7628").unwrap();
    let (g, w) = geometry_on_layer(&s, "F.Cu", 0.2, LineKind::Single, 1e9).unwrap();
    match g {
        Geometry::Microstrip {
            h,
            thickness,
            er,
            mask,
            ..
        } => {
            assert_eq!((h, thickness, er), (0.2104, 0.035, 4.4));
            assert!(mask.is_some());
        }
        _ => panic!("outer layer gives a microstrip"),
    }
    assert!(w.is_empty(), "In1.Cu is a plane");
    let s6 = template("jlcpcb_6l_3313_2116").unwrap();
    let (g, w) = geometry_on_layer(&s6, "In2.Cu", 0.1, LineKind::Diff(0.1), 1e9).unwrap();
    match g {
        Geometry::DiffStripline {
            h_above,
            h_below,
            er,
            er_below,
            ..
        } => {
            assert_eq!((h_above, h_below, er), (0.55, 0.1164, 4.6));
            assert_eq!(er_below, Some(4.16));
        }
        _ => panic!("inner layer gives a stripline"),
    }
    assert!(w.iter().any(|m| m.contains("In3.Cu")), "{w:?}");
    assert!(geometry_on_layer(&s, "In9.Cu", 0.2, LineKind::Single, 1e9).is_err());
}

#[test]
fn span_between_layers() {
    let s = template("jlcpcb_4l_jlc04161h_7628").unwrap();
    let (t, dk) = s.span("F.Cu", "B.Cu", 1e9).unwrap();
    assert!((t - 1.5162).abs() < 1e-9, "{t}");
    assert!(dk > 4.4 && dk < 4.6);
}
