//! Closed-form models against published reference values.

use viaform_ecadpro::impedance::formulas::*;

fn rel(a: f64, b: f64) -> f64 {
    (a - b).abs() / b.abs()
}

/// Pozar, Microwave Engineering, 4th ed., Example 3.7: 50 ohm microstrip on er = 2.20 has
/// W/d = 3.081 and eeff = 1.87.
#[test]
fn hammerstad_jensen_matches_pozar_example_3_7() {
    let l = microstrip_hj(3.081, 1.0, 0.0, 2.2);
    assert!(rel(l.z0, 50.0) < 0.01, "z0 {}", l.z0);
    assert!(rel(l.eps_eff, 1.87) < 0.01, "eeff {}", l.eps_eff);
}

/// Pozar eq. 3.197 synthesis (about 1 % accurate) against HJ analysis, for common substrates.
#[test]
fn hammerstad_jensen_matches_pozar_synthesis() {
    for er in [2.2, 3.66, 4.4, 9.8] {
        for z in [30.0, 50.0, 75.0, 100.0] {
            let wh = pozar_microstrip_wh(z, er);
            let l = microstrip_hj(wh, 1.0, 0.0, er);
            assert!(
                rel(l.z0, z) < 0.015,
                "er {er} z {z}: HJ gives {} at w/h {wh}",
                l.z0
            );
            assert!(rel(l.eps_eff, pozar_microstrip_eeff(wh, er)) < 0.02);
        }
    }
}

/// Air microstrip, w/h = 1: HJ gives 126.5 ohm; the classic value is 126 ohm (Wheeler 1965).
#[test]
fn air_microstrip() {
    let l = microstrip_hj(1.0, 1.0, 0.0, 1.0);
    assert!(rel(l.z0, 126.0) < 0.01, "{}", l.z0);
    assert!((l.eps_eff - 1.0).abs() < 1e-12);
}

#[test]
fn thickness_lowers_microstrip_impedance() {
    let a = microstrip_hj(0.3, 0.2, 0.0, 4.4).z0;
    let b = microstrip_hj(0.3, 0.2, 0.035, 4.4).z0;
    assert!(b < a && b > 0.9 * a, "{a} {b}");
}

/// IPC-2141A is a rough fit: within 6 % of HJ in its stated range on FR-4.
#[test]
fn ipc_microstrip_close_to_hj_in_range() {
    for w in [0.12, 0.2, 0.3] {
        let hj = microstrip_hj(w, 0.2, 0.035, 4.4).z0;
        let ipc = microstrip_ipc(w, 0.2, 0.035, 4.4);
        assert!(rel(ipc, hj) < 0.06, "w {w}: ipc {ipc} hj {hj}");
    }
}

/// Kirschning-Jansen: no dispersion at DC, rises monotonically towards er.
#[test]
fn kirschning_jansen_dispersion() {
    let er = 9.8;
    let l = microstrip_hj(1.0, 0.635, 0.0, er);
    assert_eq!(
        microstrip_eeff_kj(l.eps_eff, er, 1.0, 0.0, 0.635),
        l.eps_eff
    );
    let mut last = l.eps_eff;
    for f in [1e9, 5e9, 10e9, 20e9, 40e9] {
        let e = microstrip_eeff_kj(l.eps_eff, er, 1.0, f, 0.635);
        assert!(e > last && e < er, "{f}: {e}");
        last = e;
    }
    // Small at 1 GHz on 0.635 mm alumina (under 1 %).
    assert!(
        rel(
            microstrip_eeff_kj(l.eps_eff, er, 1.0, 1e9, 0.635),
            l.eps_eff
        ) < 0.01
    );
}

/// Pozar, 4th ed., Example 3.5: 50 ohm stripline, b = 0.32 cm, er = 2.20, gives W = 0.266 cm
/// (Pozar's fit, about 1 %); the exact conformal map lands within 2 %.
#[test]
fn cohn_stripline_matches_pozar_example_3_5() {
    let z = stripline_cohn(0.266, 0.32, 2.2);
    assert!(rel(z, 50.0) < 0.02, "{z}");
}

/// Wheeler's finite-thickness formula reduces to the exact zero-thickness result (0.5 %).
#[test]
fn wheeler_reduces_to_cohn() {
    for wb in [0.1, 0.3, 0.6, 1.0, 2.0] {
        let c = stripline_cohn(wb, 1.0, 4.0);
        let w = stripline_wheeler(wb, 1.0, 1e-6, 4.0);
        assert!(rel(w, c) < 0.005, "w/b {wb}: wheeler {w} cohn {c}");
    }
}

#[test]
fn offset_stripline_centred_is_symmetric_case() {
    let a = stripline_offset(0.2, 0.2, 0.2, 0.035, 4.2);
    let b = stripline_wheeler(0.2, 0.435, 0.035, 4.2);
    assert!(rel(a, b) < 1e-12);
    // Moving towards one plane lowers Z.
    assert!(stripline_offset(0.2, 0.1, 0.3, 0.035, 4.2) < b);
}

/// Coplanar limits: k = 1/sqrt(2) on a thick substrate gives K(k) = K(k'), so
/// Z = 30 pi / sqrt(eeff) (94.25 ohm in air, Wadell 3.4.1); a grounded CPW on a very thick
/// substrate tends to it.
#[test]
fn coplanar_limits() {
    let s = 1.0 / std::f64::consts::SQRT_2; // k = w/(w+2s) = 1/sqrt2
    let w = 1.0;
    let gap = (w / s - w) / 2.0;
    let thick = cpw_thick(w, gap, 1.0);
    assert!(
        (thick.z0 - 30.0 * std::f64::consts::PI).abs() < 1e-9,
        "{}",
        thick.z0
    );
    let g = cpwg(w, gap, 1000.0, 1.0);
    assert!(rel(g.z0, thick.z0) < 1e-3, "{}", g.z0);
    // Backing pulls impedance down and eeff towards er.
    let near = cpwg(w, gap, 0.2, 4.4);
    let far = cpwg(w, gap, 1000.0, 4.4);
    assert!(near.z0 < far.z0 && near.eps_eff > far.eps_eff);
}

/// Coupled stripline: modes bracket the single line and merge with it when far apart.
#[test]
fn cohn_coupled_stripline() {
    let z = stripline_cohn(0.2, 0.5, 4.0);
    let p = coupled_stripline_cohn(0.2, 0.1, 0.5, 4.0);
    assert!(p.z_odd < z && z < p.z_even);
    let far = coupled_stripline_cohn(0.2, 20.0, 0.5, 4.0);
    assert!(rel(far.z_odd, z) < 1e-6 && rel(far.z_even, z) < 1e-6);
}

/// The IPC coupled formulas go to 2 Z0 when the gap opens.
#[test]
fn ipc_diff_limits() {
    let z0 = microstrip_hj(0.2, 0.2, 0.035, 4.4).z0;
    assert!(rel(diff_microstrip_ipc(0.2, 10.0, 0.2, 0.035, 4.4), 2.0 * z0) < 1e-6);
    let zs = stripline_wheeler(0.2, 0.5, 0.035, 4.4);
    assert!(rel(diff_stripline_ipc(0.2, 10.0, 0.5, 0.035, 4.4), 2.0 * zs) < 1e-6);
}
