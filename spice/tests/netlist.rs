//! Netlist reading (errors with positions, includes, subcircuits), outputs and the examples.

use std::path::Path;

use viaform_spice::{ErrorKind, FsResolver, NoInclude, parse_netlist, run_file, run_text};

fn err(net: &str) -> viaform_spice::SpiceError {
    match parse_netlist(net, Some("t.cir"), &NoInclude) {
        Ok(_) => panic!("expected an error for:\n{net}"),
        Err(e) => e,
    }
}

#[test]
fn errors_carry_line_and_column() {
    let e = err("t\nR1 a b 1k\nR2 b 0 1x2\n");
    assert_eq!((e.line, e.column, e.kind), (Some(3), Some(8), ErrorKind::Parse));
    assert!(e.to_string().starts_with("t.cir:3:8: "), "{e}");

    let e = err("t\nZ1 a b 1\n");
    assert_eq!((e.line, e.column), (Some(2), Some(1)));
    assert!(e.message.contains("unknown element"));

    let e = err("t\nR1 a b {k*2}\n");
    assert_eq!(e.kind, ErrorKind::Elaborate);
    assert!(e.message.contains("`k`"));

    let e = err("t\nF1 a 0 VX 2\nR1 a 0 1\n");
    assert!(e.message.contains("vx"), "{e}");

    let e = err("t\nV1 a 0 1\nR1 a 0 1\nR1 a 0 2\n");
    assert!(e.message.contains("duplicate"));
    assert_eq!(e.line, Some(4));

    let e = err("t\n.tran 1n\n");
    assert_eq!(e.line, Some(2));

    let e = err("t\nX1 a b nosuch\n");
    assert_eq!((e.line, e.column), (Some(2), Some(8)));

    let e = err("t\n.model q1 npn(bf=100\n+ is=)\n");
    assert_eq!(e.line, Some(3));
}

#[test]
fn includes_resolve_relative_to_the_file() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("spice_include");
    std::fs::create_dir_all(dir.join("lib")).unwrap();
    std::fs::write(dir.join("lib/models.inc"), "* models\n.model DX D(IS=1e-14)\n.param rload=2k\n").unwrap();
    std::fs::write(
        dir.join("top.cir"),
        "include test\n.include lib/models.inc\nV1 a 0 5\nR1 a b {rload}\nD1 b 0 DX\n.op\n",
    )
    .unwrap();
    let r = run_file(&dir.join("top.cir")).unwrap();
    let vb = r.op.unwrap().nodes["v(b)"];
    assert!(vb > 0.5 && vb < 0.7, "{vb}");
    // A broken include points at the include line.
    std::fs::write(dir.join("bad.cir"), "t\nV1 a 0 1\n.include missing.inc\n").unwrap();
    let text = std::fs::read_to_string(dir.join("bad.cir")).unwrap();
    let e = parse_netlist(&text, Some("bad.cir"), &FsResolver { base: Some(dir.clone()) }).unwrap_err();
    assert_eq!((e.kind, e.line), (ErrorKind::Io, Some(3)));
    // Errors inside an included file name that file.
    std::fs::write(dir.join("lib/broken.inc"), ".model DY D(IS=1e-14)\nR9 x y\n").unwrap();
    std::fs::write(dir.join("top2.cir"), "t\n.include lib/broken.inc\n").unwrap();
    let e = run_file(&dir.join("top2.cir")).unwrap_err();
    assert!(e.file.as_deref().unwrap().ends_with("broken.inc") && e.line == Some(2), "{e}");
}

#[test]
fn nested_subcircuits_and_local_models() {
    let r = run_text(
        "nest\n.subckt half a y\nR1 a y 1k\nR2 y 0 1k\n.ends\n\
         .subckt quarter a y\nX1 a m half\nX2 m y half\n.ends\n\
         V1 in 0 8\nX1 in out quarter\n.op\n",
    )
    .unwrap();
    let n = r.op.unwrap().nodes;
    // Second divider loads the first: v(m) = 8 * (1k || 2k) / (1k + 1k || 2k) = 3.2, v(out) = 1.6.
    assert!((n["v(out)"] - 1.6).abs() < 1e-12);
    assert!((n["v(x1.m)"] - 3.2).abs() < 1e-12);
}

#[test]
fn measures_and_outputs() {
    let r = run_text(
        "meas\nV1 in 0 SIN(0 1 1k)\nR1 in 0 1k\n.tran 1u 2m\n\
         .meas tran vmax MAX v(in)\n.meas tran vrms RMS v(in) FROM=0 TO=2m\n.meas tran vavg AVG v(in)\n\
         .meas tran t1 WHEN v(in)=0.5 RISE=2\n.meas tran nothing WHEN v(in)=5\n",
    )
    .unwrap();
    assert!((r.measure("vmax").unwrap() - 1.0).abs() < 1e-3);
    assert!((r.measure("vrms").unwrap() - 0.5f64.sqrt()).abs() < 2e-3);
    assert!(r.measure("vavg").unwrap().abs() < 2e-3);
    // Second rising crossing of 0.5: 1 ms + asin(0.5)/(2 pi 1k).
    let t1 = 1e-3 + (0.5f64).asin() / (2.0 * std::f64::consts::PI * 1e3);
    assert!((r.measure("t1").unwrap() - t1).abs() < 1e-6);
    let bad = r.measures.iter().find(|m| m.name == "nothing").unwrap();
    assert!(bad.value.is_none() && bad.error.as_deref().unwrap().contains("never crosses"));
    let d = r.dataset("tran").unwrap();
    let csv = d.to_csv();
    assert!(csv.starts_with("time,v(in),i(v1)\n"));
    assert_eq!(csv.lines().count(), d.x.len() + 1);
    let json = serde_json::to_value(&r).unwrap();
    assert_eq!(json["datasets"][0]["traces"][0]["name"], "v(in)");
    let back: f64 = serde_json::from_value(json["datasets"][0]["x"][5].clone()).unwrap();
    assert_eq!(back, d.x[5]);
}

#[test]
fn floating_node_gets_a_warning_not_a_crash() {
    let r = run_text("float\nV1 a 0 1\nR1 a b 1k\nC1 b c 1n\n.op\n").unwrap();
    assert!(r.warnings.iter().any(|w| w.contains("singular")));
    let e = run_text("loop\nV1 a 0 1\nV2 a 0 2\n.op\n").unwrap_err();
    assert_eq!(e.kind, ErrorKind::Singular);
}

#[test]
fn every_example_runs() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples");
    let mut n = 0;
    for entry in std::fs::read_dir(&dir).unwrap() {
        let p = entry.unwrap().path();
        if p.extension().is_some_and(|e| e == "cir") {
            let r = run_file(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
            for m in &r.measures {
                assert!(m.value.is_some(), "{}: measure {} failed: {:?}", p.display(), m.name, m.error);
            }
            n += 1;
        }
    }
    assert!(n >= 7);
}
