use viaform_ecadpro::consts::C_MM_PER_PS;
use viaform_ecadpro::geom::P;
use viaform_ecadpro::impedance::Method;
use viaform_ecadpro::length::*;
use viaform_ecadpro::stackup::template;

fn net(name: &str, layer: &str, len: f64) -> Net {
    Net {
        name: name.into(),
        tracks: vec![Track {
            layer: layer.into(),
            width: 0.15,
            points: vec![P::new(0.0, 0.0), P::new(len, 0.0)],
        }],
        vias: vec![],
        extra_length: 0.0,
        extra_delay: 0.0,
    }
}

#[test]
fn inner_layers_are_slower() {
    let st = template("jlcpcb_6l_3313_2116").unwrap();
    let mut dm = DelayModel::new(Some(&st), 1e9, Method::Formula);
    let outer = dm.per_mm("F.Cu", 0.15).unwrap();
    let inner = dm.per_mm("In2.Cu", 0.15).unwrap();
    assert!(inner > outer, "{inner} {outer}");
    // A homogeneous stripline travels at c / sqrt(Dk): between the two dielectrics' speeds.
    let lo = 4.16f64.sqrt() / C_MM_PER_PS;
    let hi = 4.6f64.sqrt() / C_MM_PER_PS;
    assert!(
        inner > lo * 0.999 && inner < hi * 1.001,
        "{inner} in {lo}..{hi}"
    );
}

#[test]
fn group_report_by_length_and_delay() {
    let st = template("jlcpcb_4l_jlc04161h_7628").unwrap();
    let nets = vec![
        net("A", "F.Cu", 50.0),
        net("B", "F.Cu", 49.95),
        net("C", "F.Cu", 45.0),
    ];
    let g = Group {
        name: "g".into(),
        nets: vec!["A".into(), "B".into(), "C".into()],
        target: Target::Longest,
        tolerance: Tolerance::Mm(0.1),
    };
    let mut dm = DelayModel::new(None, 1e9, Method::Formula);
    let r = report(&g, &nets, &mut dm).unwrap();
    assert_eq!(r.unit, "mm");
    let st_of: Vec<_> = r.members.iter().map(|m| m.status).collect();
    assert_eq!(st_of, vec!["ok", "ok", "short"]);
    assert!((r.members[2].needed_length - 5.0).abs() < 1e-9);
    assert!(!r.ok && (r.spread - 5.0).abs() < 1e-9);
    // By delay: same nets, 1 ps tolerance; needed length converts back through the layer speed.
    let g2 = Group {
        tolerance: Tolerance::Ps(1.0),
        ..g
    };
    let mut dm = DelayModel::new(Some(&st), 1e9, Method::Formula);
    let r = report(&g2, &nets, &mut dm).unwrap();
    assert_eq!(r.unit, "ps");
    assert!(
        (r.members[2].needed_length - 5.0).abs() < 1e-6,
        "{}",
        r.members[2].needed_length
    );
    // Delay mode without a stackup is refused.
    assert!(report(&g2, &nets, &mut DelayModel::new(None, 1e9, Method::Formula)).is_err());
}

#[test]
fn vias_and_extra_delay_count() {
    let st = template("jlcpcb_4l_jlc04161h_7628").unwrap();
    let mut n = net("A", "F.Cu", 10.0);
    let mut dm = DelayModel::new(Some(&st), 1e9, Method::Formula);
    let base = measure(&n, &mut dm).unwrap();
    n.vias.push(Via {
        from: "F.Cu".into(),
        to: "B.Cu".into(),
    });
    n.extra_delay = 5.0;
    let m = measure(&n, &mut dm).unwrap();
    assert!((m.length - base.length - 1.5162).abs() < 1e-9);
    let dv = m.delay.unwrap() - base.delay.unwrap() - 5.0;
    assert!(dv > 7.0 && dv < 12.0, "via delay {dv} ps");
}
