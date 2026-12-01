//! Simulator results against closed-form solutions and hand calculations.

use viaform_spice::{SimResult, run_text};

fn run(net: &str) -> SimResult {
    match run_text(net) {
        Ok(r) => r,
        Err(e) => panic!("{e}"),
    }
}

fn trace<'a>(r: &'a SimResult, analysis: &str, name: &str) -> (&'a [f64], &'a [f64]) {
    let d = r.dataset(analysis).unwrap_or_else(|| panic!("no {analysis} dataset"));
    let t = d.trace(name).unwrap_or_else(|| panic!("no trace {name}"));
    (&d.x, &t.values)
}

fn close(a: f64, b: f64, rel: f64, what: &str) {
    assert!((a - b).abs() <= rel * b.abs().max(1e-30), "{what}: got {a}, expected {b} (rel {rel})");
}

const VT27: f64 = 1.380_649e-23 * 300.15 / 1.602_176_634e-19;

#[test]
fn divider_dc_exact() {
    let r = run("div\nV1 in 0 12\nR1 in out 10k\nR2 out 0 4.7k\n.op\n");
    let op = r.op.unwrap();
    close(op.nodes["v(out)"], 12.0 * 4.7 / 14.7, 1e-12, "v(out)");
    close(op.currents["i(v1)"], -12.0 / 14.7e3, 1e-12, "i(v1)");
}

#[test]
fn controlled_sources_dc() {
    // E doubles, G converts 1 mA/V into 1k, F mirrors the V2 current x3, H gives 100 ohm x I(V3).
    let r = run(
        "ctl\nV1 a 0 1\nE1 b 0 a 0 2\nRb b 0 1k\nG1 0 c a 0 1m\nRc c 0 1k\n\
         V2 d 0 1\nR2 d 0 100\nF1 0 f V2 3\nRf f 0 10\nV3 g 0 2\nR3 g 0 1k\nH1 h 0 V3 100\nRh h 0 1k\n.op\n",
    );
    let n = r.op.unwrap().nodes;
    close(n["v(b)"], 2.0, 1e-12, "vcvs");
    close(n["v(c)"], 1.0, 1e-12, "vccs");
    // I(V2) = -10 mA (current into + terminal), F injects 3 x that from 0 to f... sign convention:
    // F n+ n- V gain: current gain*I(V) flows from n+ through F to n-: here from 0 to f.
    close(n["v(f)"], 3.0 * -0.01 * 10.0, 1e-12, "cccs");
    close(n["v(h)"], 100.0 * -2e-3, 1e-12, "ccvs");
}

fn rc_tran_check(method: &str) {
    let net = format!(
        "rc\n.options method={method}\nV1 in 0 PULSE(0 1 0 1n 1n 1 2)\nR1 in out 1k\nC1 out 0 1u\n.tran 20u 5m\n"
    );
    let r = run(&net);
    let (t, v) = trace(&r, "tran", "v(out)");
    let tau = 1e-3;
    let mut worst = 0.0f64;
    for (ti, vi) in t.iter().zip(v) {
        if *ti < 5e-6 {
            continue;
        }
        let exact = 1.0 - (-(ti - 0.5e-9) / tau).exp();
        worst = worst.max((vi - exact).abs());
    }
    assert!(worst < 2e-3, "{method}: worst error {worst}");
    // Time constant: v(tau) = 1 - 1/e.
    let at = interp(t, v, tau);
    close(at, 1.0 - (-1.0f64).exp(), 2e-3, "v(tau)");
}

fn interp(x: &[f64], y: &[f64], at: f64) -> f64 {
    let i = x.iter().position(|&v| v >= at).unwrap();
    if i == 0 {
        return y[0];
    }
    y[i - 1] + (y[i] - y[i - 1]) * (at - x[i - 1]) / (x[i] - x[i - 1])
}

#[test]
fn rc_transient_trap() {
    rc_tran_check("trap");
}

#[test]
fn rc_transient_gear() {
    rc_tran_check("gear");
}

#[test]
fn rc_rise_time_measure() {
    let r = run(
        "rc\nV1 in 0 PULSE(0 1 0 1n 1n 1 2)\nR1 in out 1k\nC1 out 0 1u\n.tran 10u 6m\n\
         .meas tran tr TRIG v(out) VAL=0.1 RISE=1 TARG v(out) VAL=0.9 RISE=1\n",
    );
    close(r.measure("tr").unwrap(), 1e-3 * 9f64.ln(), 2e-3, "rise time");
}

#[test]
fn rc_ac_corner() {
    let fc = 1.0 / (2.0 * std::f64::consts::PI * 1e-3);
    let r = run(&format!(
        "rc\nV1 in 0 AC 1\nR1 in out 1k\nC1 out 0 1u\n.ac dec 10 1 100k\n\
         .meas ac g FIND vdb(out) AT={fc}\n.meas ac p FIND vp(out) AT={fc}\n\
         .meas ac f3 WHEN vdb(out)=-3.0103 CROSS=1\n"
    ));
    close(r.measure("g").unwrap(), -10.0 * 2f64.log10(), 2e-3, "gain at fc");
    close(r.measure("p").unwrap(), -45.0, 1e-2, "phase at fc");
    close(r.measure("f3").unwrap(), fc, 1e-2, "-3 dB frequency");
}

#[test]
fn rlc_ac_resonance_and_q() {
    // Output across R: band-pass with unit peak at f0, Q = sqrt(L/C)/R.
    let (rv, l, c): (f64, f64, f64) = (10.0, 1e-3, 1e-6);
    let f0 = 1.0 / (2.0 * std::f64::consts::PI * (l * c).sqrt());
    let q = (l / c).sqrt() / rv;
    let r = run(&format!(
        "rlc\nV1 in 0 AC 1\nL1 in a {l}\nC1 a out {c}\nR1 out 0 {rv}\n.ac dec 2000 1k 30k\n\
         .meas ac pk MAX vm(out)\n.meas ac fr WHEN vp(out)=0 CROSS=1\n\
         .meas ac f1 WHEN vm(out)=0.70710678 RISE=1\n.meas ac f2 WHEN vm(out)=0.70710678 FALL=1\n"
    ));
    close(r.measure("pk").unwrap(), 1.0, 1e-4, "peak");
    close(r.measure("fr").unwrap(), f0, 1e-4, "resonance");
    let bw = r.measure("f2").unwrap() - r.measure("f1").unwrap();
    close(f0 / bw, q, 2e-3, "Q factor");
}

#[test]
fn rlc_step_response() {
    // Underdamped series RLC, capacitor voltage after a step.
    let (rv, l, c): (f64, f64, f64) = (20.0, 1e-3, 1e-6);
    let alpha = rv / (2.0 * l);
    let w0 = 1.0 / (l * c).sqrt();
    let wd = (w0 * w0 - alpha * alpha).sqrt();
    let r = run(&format!(
        "rlc\nV1 in 0 PULSE(0 1 0 1p 1p 1 2)\nR1 in a {rv}\nL1 a b {l}\nC1 b 0 {c}\n.tran 1u 1m\n"
    ));
    let (t, v) = trace(&r, "tran", "v(b)");
    let mut worst = 0.0f64;
    for (ti, vi) in t.iter().zip(v) {
        let exact = 1.0 - (-alpha * ti).exp() * ((wd * ti).cos() + alpha / wd * (wd * ti).sin());
        worst = worst.max((vi - exact).abs());
    }
    assert!(worst < 5e-3, "worst error {worst}");
    // First overshoot: 1 + exp(-alpha pi / wd).
    let peak = v.iter().copied().fold(0.0, f64::max);
    close(peak, 1.0 + (-alpha * std::f64::consts::PI / wd).exp(), 2e-3, "overshoot");
}

#[test]
fn half_wave_rectifier_peak() {
    let (is, n, rl, vp): (f64, f64, f64, f64) = (1e-14, 1.0, 1e3, 10.0);
    let r = run(&format!(
        "rect\n.model DX D(IS={is} N={n})\nV1 in 0 SIN(0 {vp} 1k)\nD1 in out DX\nRL out 0 {rl}\n.tran 2u 2m\n\
         .meas tran pk MAX v(out)\n.meas tran mn MIN v(out)\n"
    ));
    // Peak: vp = vd + is (exp(vd/nvt) - 1) rl, solved by bisection.
    let f = |vd: f64| vd + is * ((vd / (n * VT27)).exp() - 1.0) * rl - vp;
    let (mut a, mut b) = (0.0, vp);
    for _ in 0..200 {
        let m = 0.5 * (a + b);
        if f(m) > 0.0 { b = m } else { a = m }
    }
    let vout = vp - a;
    close(r.measure("pk").unwrap(), vout, 2e-3, "rectified peak");
    // Reverse half: saturation current and gmin (1e-12 S) only.
    assert!(r.measure("mn").unwrap().abs() < 2e-8);
}

#[test]
fn bjt_bias_point_hand_calculation() {
    let (is, bf, vcc, r1, r2, rc, re): (f64, f64, f64, f64, f64, f64, f64) = (1e-15, 150.0, 12.0, 47e3, 10e3, 4.7e3, 1e3);
    let net = format!(
        "ce\n.model QN NPN(IS={is} BF={bf})\nVCC vcc 0 {vcc}\nR1 vcc b {r1}\nR2 b 0 {r2}\nRC vcc c {rc}\nRE e 0 {re}\nQ1 c b e QN\n.op\n"
    );
    let r = run(&net);
    // Thevenin base drive and the Ebers-Moll forward-active law, iterated by hand.
    let vbb = vcc * r2 / (r1 + r2);
    let rbb = r1 * r2 / (r1 + r2);
    let mut ic = 1e-3;
    for _ in 0..200 {
        let vbe = VT27 * (ic / is + 1.0).ln();
        let ib = (vbb - vbe) / (rbb + (bf + 1.0) * re);
        ic = bf * ib;
    }
    // Default tolerances (reltol 1e-3), then tight ones.
    for (net, tol) in [(r, 1e-3), (run(&net.replace(".op", ".options reltol=1e-7\n.op")), 1e-6)] {
        let op = net.op.unwrap();
        let q = op.devices.iter().find(|d| d.name == "q1").unwrap();
        close(q.values["ic"], ic, tol, "collector current");
        close(op.nodes["v(c)"], vcc - rc * ic, tol, "collector voltage");
        assert_eq!(q.region.as_deref(), Some("forward_active"));
    }
}

#[test]
fn cmos_inverter_switching_threshold() {
    let (vdd, vtn, vtp, kpn, kpp, wn, wp): (f64, f64, f64, f64, f64, f64, f64) = (3.3, 0.7, -0.8, 120e-6, 40e-6, 2e-6, 3e-6);
    let r = run(&format!(
        "inv\n.model NM NMOS(VTO={vtn} KP={kpn})\n.model PM PMOS(VTO={vtp} KP={kpp})\n\
         VDD vdd 0 {vdd}\nVIN in 0 0\nMP out in vdd vdd PM W={wp} L=1u\nMN out in 0 0 NM W={wn} L=1u\n\
         .dc VIN 0 3.3 0.005\n"
    ));
    // Square law, no channel-length modulation: VM where both currents match.
    let ratio = ((kpn * wn) / (kpp * wp)).sqrt();
    let vm = (vdd + vtp + vtn * ratio) / (1.0 + ratio);
    let (x, out) = trace(&r, "dc", "v(out)");
    // At VM the output falls through the middle of its swing with an infinite slope; find where
    // the curve crosses vout = vin.
    let mut found = None;
    for i in 1..x.len() {
        let (a, b) = (out[i - 1] - x[i - 1], out[i] - x[i]);
        if a > 0.0 && b <= 0.0 {
            found = Some(x[i - 1] + a / (a - b) * (x[i] - x[i - 1]));
        }
    }
    let got = found.unwrap();
    assert!((got - vm).abs() < 5e-3, "VM {got} vs {vm}");
    assert!(out[0] > vdd - 1e-6 && out[out.len() - 1] < 1e-6);
}

#[test]
fn difficult_circuits_converge() {
    // A diode string hit by 1 kV through 1 ohm: limiting keeps Newton on track.
    let r = run("hard\n.model DX D(IS=1e-14)\nV1 a 0 1000\nR1 a b 1\nD1 b c DX\nD2 c d DX\nD3 d 0 DX\n.op\n");
    let op = r.op.unwrap();
    assert!(op.nodes["v(b)"] > 2.0 && op.nodes["v(b)"] < 4.0);
    // Cross-coupled bipolar latch: with Newton cut at 3 iterations, gmin stepping takes over;
    // without gmin stepping, source stepping does.
    let latch = "latch\n.model QN NPN(IS=1e-15 BF=100 VAF=50)\n.options itl1=3\nVCC vcc 0 5\n\
        R1 vcc c1 1k\nR2 vcc c2 1k\nRb1 c1 b2 10k\nRb2 c2 b1 10k\nQ1 c1 b1 0 QN\nQ2 c2 b2 0 QN\n.op\n";
    let reference = run(&latch.replace("itl1=3", "itl1=100")).op.unwrap();
    for (opts, method) in [("itl1=3", "gmin_stepping"), ("itl1=3 nogminstepping", "source_stepping")] {
        let op = run(&latch.replace("itl1=3", opts)).op.unwrap();
        assert_eq!(op.method, method);
        close(op.nodes["v(c1)"], reference.nodes["v(c1)"], 1e-3, method);
    }
    // Three CMOS inverters in a ring: the only DC solution is every node at the switching
    // threshold, reached through the steep high-gain region.
    let ring = "ring\n.model NM NMOS(VTO=0.7 KP=100u)\n.model PM PMOS(VTO=-0.7 KP=100u)\nVDD vdd 0 3.3\n\
        .subckt inv a y vdd\nMP y a vdd vdd PM W=2u L=1u\nMN y a 0 0 NM W=2u L=1u\n.ends\n\
        X1 n1 n2 vdd inv\nX2 n2 n3 vdd inv\nX3 n3 n1 vdd inv\n.op\n";
    let op = run(ring).op.unwrap();
    for n in ["v(n1)", "v(n2)", "v(n3)"] {
        close(op.nodes[n], 1.65, 1e-3, n);
    }
    // Gmin stepping alone reaches the same point as plain Newton.
    let base = "amp\n.model QN NPN(IS=1e-14 BF=200 VAF=100)\nVCC vcc 0 12\nR1 vcc b 47k\nR2 b 0 10k\nRC vcc c 4.7k\nRE e 0 1k\nQ1 c b e QN\n.op\n";
    let plain = run(base).op.unwrap();
    let stepped = run(&base.replace(".op", ".options noplainnewton\n.op")).op.unwrap();
    assert_eq!(stepped.method, "gmin_stepping");
    close(stepped.nodes["v(c)"], plain.nodes["v(c)"], 1e-4, "gmin stepping result");
}

#[test]
fn rc_thermal_noise_is_kt_over_c() {
    let c: f64 = 1e-9;
    let r = run(&format!("kTC\nV1 in 0 DC 0 AC 1\nR1 in out 1k\nC1 out 0 {c}\n.noise v(out) V1 dec 200 1 1e11\n"));
    let d = r.dataset("noise").unwrap();
    let total = d.scalars["onoise_total"];
    let kt = 1.380_649e-23 * 300.15;
    close(total, (kt / c).sqrt(), 1e-2, "integrated noise");
    // Low-frequency density: sqrt(4kTR).
    close(d.trace("onoise").unwrap().values[0], (4.0 * kt * 1e3).sqrt(), 1e-3, "density");
}

#[test]
fn transformer_coupling() {
    // k = 1, L2 = 4 L1: open-circuit voltage ratio 2 at any frequency.
    let r = run("xfmr\nV1 a 0 AC 1\nRs a p 1m\nL1 p 0 1m\nL2 s 0 4m\nK1 L1 L2 1\nRL s 0 1meg\n.ac lin 3 1k 10k\n");
    let d = r.dataset("ac").unwrap();
    let t = d.trace("v(s)").unwrap();
    let mag = t.values[1].hypot(t.imag.as_ref().unwrap()[1]);
    close(mag, 2.0, 1e-3, "turns ratio");
}

#[test]
fn subcircuit_parameters_and_breakpoints() {
    let r = run(
        "sub\n.param gain=4\n.subckt amp in out params: g=2\nE1 out 0 in 0 {g}\n.ends\n\
         V1 x 0 PWL(0 0 1m 1 1.3m 1 2m 0)\nX1 x y amp g={gain/2}\nX2 x z amp\nR1 y 0 1k\nR2 z 0 1k\n.tran 0.1m 2m\n",
    );
    let (t, y) = trace(&r, "tran", "v(y)");
    let (_, z) = trace(&r, "tran", "v(z)");
    // The PWL corner at 1.3 ms is a time point; gains follow the parameters.
    let i = t.iter().position(|&x| (x - 1.3e-3).abs() < 1e-12).expect("breakpoint hit");
    close(y[i], 2.0, 1e-9, "x1 gain");
    close(z[i], 2.0, 1e-9, "x2 default gain");
}

#[test]
fn mosfet_capacitance_transient_is_stable() {
    let r = run(
        "inv tran\n.model NM NMOS(VTO=0.7 KP=110u TOX=10n CGSO=0.2n CGDO=0.2n CBD=5f CBS=5f)\n\
         .model PM PMOS(VTO=-0.7 KP=50u TOX=10n CGSO=0.2n CGDO=0.2n)\nVDD vdd 0 3.3\n\
         VIN in 0 PULSE(0 3.3 1n 0.1n 0.1n 4n 8n)\nMP out in vdd vdd PM W=4u L=1u\nMN out in 0 0 NM W=2u L=1u\n\
         CL out 0 20f\n.tran 5p 16n\n.meas tran lo MIN v(out) FROM=3n TO=5n\n.meas tran hi MAX v(out) FROM=7n TO=9n\n",
    );
    assert!(r.measure("lo").unwrap() < 0.05);
    assert!(r.measure("hi").unwrap() > 3.25);
}

#[test]
fn rlc_step_response_gear() {
    let (rv, l, c): (f64, f64, f64) = (20.0, 1e-3, 1e-6);
    let alpha = rv / (2.0 * l);
    let wd = (1.0 / (l * c) - alpha * alpha).sqrt();
    let r = run(&format!(
        "rlc\n.options method=gear\nV1 in 0 PULSE(0 1 0 1p 1p 1 2)\nR1 in a {rv}\nL1 a b {l}\nC1 b 0 {c}\n.tran 1u 1m\n"
    ));
    let (t, v) = trace(&r, "tran", "v(b)");
    let worst = t
        .iter()
        .zip(v)
        .map(|(ti, vi)| {
            let exact = 1.0 - (-alpha * ti).exp() * ((wd * ti).cos() + alpha / wd * (wd * ti).sin());
            (vi - exact).abs()
        })
        .fold(0.0, f64::max);
    assert!(worst < 1e-2, "worst error {worst}");
}

#[test]
fn long_rc_ladder_uses_the_sparse_solver() {
    // 2000 sections: DC is exact (no current), AC at low frequency matches the Elmore delay
    // phase: phase ~ -omega * sum over sections of (R_upstream * C).
    let n = 2000;
    let mut net = String::from("ladder\nV1 n0 0 DC 1 AC 1\n");
    for i in 0..n {
        net.push_str(&format!("R{i} n{i} n{} 1\nC{i} n{} 0 1p\n", i + 1, i + 1));
    }
    net.push_str(".op\n.ac lin 1 1k 1k\n");
    let r = run(&net);
    let end = format!("v(n{n})");
    assert!((r.op.as_ref().unwrap().nodes[&end] - 1.0).abs() < 1e-9);
    let d = r.dataset("ac").unwrap();
    let t = d.trace(&end).unwrap();
    let phase = t.imag.as_ref().unwrap()[0].atan2(t.values[0]);
    let elmore: f64 = (1..=n).map(|k| k as f64 * 1e-12).sum();
    close(-phase, 2.0 * std::f64::consts::PI * 1e3 * elmore, 1e-3, "Elmore phase");
}
