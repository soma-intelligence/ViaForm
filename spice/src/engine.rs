//! Modified nodal analysis: unknowns are the node voltages (ground excluded) followed by the
//! branch currents of voltage sources, inductors and voltage-output controlled sources.
//!
//! Nonlinear devices are linearised at the current Newton iterate into conductances,
//! controlled sources, equivalent currents and charges. Charges become companion models in
//! the transient analysis (`dq/dt = a0 q + hist`) and `j omega C` admittances in AC.

use crate::circuit::{Circuit, Element, TranSpan};
use crate::models::{BOLTZMANN, CHARGE, bjt, diode, mosfet, pnjlim, vcrit};
use crate::sparse::{C64, Lu, Matrix, Scalar};

/// Conductance used to hold `.ic` nodes during the operating point.
const G_CLAMP: f64 = 1e4;

pub fn ni(node: usize) -> Option<usize> {
    node.checked_sub(1)
}

/// Matrix and right-hand side being assembled.
pub struct Stamper<T> {
    pub mat: Matrix<T>,
    pub rhs: Vec<T>,
}

impl<T: Scalar> Stamper<T> {
    pub fn new(n: usize) -> Self {
        Stamper { mat: Matrix::new(n), rhs: vec![T::default(); n] }
    }
    pub fn clear(&mut self) {
        self.mat.clear();
        self.rhs.iter_mut().for_each(|v| *v = T::default());
    }
    pub fn add(&mut self, r: Option<usize>, c: Option<usize>, v: T) {
        if let (Some(r), Some(c)) = (r, c) {
            self.mat.add(r, c, v);
        }
    }
    /// Admittance between nodes a and b.
    pub fn y(&mut self, a: usize, b: usize, g: T) {
        let (ia, ib) = (ni(a), ni(b));
        self.add(ia, ia, g);
        self.add(ib, ib, g);
        self.add(ia, ib, -g);
        self.add(ib, ia, -g);
    }
    /// Current `i` flowing from a to b through the element.
    pub fn isrc(&mut self, a: usize, b: usize, i: T) {
        if let Some(ia) = ni(a) {
            self.rhs[ia] -= i;
        }
        if let Some(ib) = ni(b) {
            self.rhs[ib] += i;
        }
    }
    /// Current `g (v_cp - v_cn)` flowing from a to b through the element.
    pub fn vccs(&mut self, a: usize, b: usize, cp: usize, cn: usize, g: T) {
        let (ia, ib, icp, icn) = (ni(a), ni(b), ni(cp), ni(cn));
        self.add(ia, icp, g);
        self.add(ia, icn, -g);
        self.add(ib, icp, -g);
        self.add(ib, icn, g);
    }
    /// Branch current unknown `br` flows from a to b: KCL entries.
    pub fn kcl(&mut self, a: usize, b: usize, br: usize) {
        self.add(ni(a), Some(br), T::real(1.0));
        self.add(ni(b), Some(br), T::real(-1.0));
    }
    /// Branch row `v_a - v_b ...`.
    pub fn branch_v(&mut self, br: usize, a: usize, b: usize) {
        self.add(Some(br), ni(a), T::real(1.0));
        self.add(Some(br), ni(b), T::real(-1.0));
    }
}

/// Per-device memory: limited junction voltages of the last iteration and the Meyer
/// capacitance state at the last accepted time point.
#[derive(Debug, Clone, Copy, Default)]
pub struct DevState {
    pub lim: [f64; 3],
    pub now: [f64; 6],
    pub prev: [f64; 6],
    pub has_prev: bool,
}

/// Integration coefficients of the current time step: `dq/dt = a0 q + hist[slot]`.
pub struct Integ {
    pub a0: f64,
    pub hist: Vec<f64>,
}

/// What a load is for.
#[derive(Clone, Copy)]
pub struct LoadCtx<'a> {
    /// Scale of independent sources (source stepping).
    pub scale: f64,
    /// Conductance from every node to ground (gmin stepping, singular fallback).
    pub gdiag: f64,
    /// Transient time; `None` for DC.
    pub time: Option<f64>,
    pub integ: Option<&'a Integ>,
    /// First iteration of an operating point: junctions start at their critical voltage.
    pub init_jct: bool,
    /// Nodes held by `.ic` during the operating point.
    pub clamp: &'a [(usize, f64)],
}

impl Default for LoadCtx<'_> {
    fn default() -> Self {
        LoadCtx { scale: 1.0, gdiag: 0.0, time: None, integ: None, init_jct: false, clamp: &[] }
    }
}

/// Linearised device at one bias point.
#[derive(Debug, Default)]
pub struct DevLin {
    /// (out_p, out_n, ctrl_p, ctrl_n, g): current g (v_cp - v_cn) from out_p to out_n.
    pub vccs: Vec<(usize, usize, usize, usize, f64)>,
    /// Equivalent current from p to n (DC Newton only).
    pub isrc: Vec<(usize, usize, f64)>,
    /// (slot, p, n, q, c, v at linearisation).
    pub charges: Vec<(usize, usize, usize, f64, f64, f64)>,
    /// Noise current sources (p, n, spectral density A^2/Hz).
    pub noise: Vec<(usize, usize, f64)>,
    pub limited: bool,
}

impl DevLin {
    fn g(&mut self, a: usize, b: usize, g: f64) {
        self.vccs.push((a, b, a, b, g));
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum NrFail {
    /// Not converged; unknown with the largest relative change.
    NoConv { worst: usize },
    /// Singular matrix at this unknown.
    Singular(usize),
}

pub struct Engine<'c> {
    pub ckt: &'c Circuit,
    /// Unknowns.
    pub n: usize,
    /// Node unknowns.
    pub nn: usize,
    pub vt: f64,
    /// Mutual inductances per element index: (branch unknown of the other inductor, M).
    pub mutual: Vec<Vec<(usize, f64)>>,
    pub dev: Vec<DevState>,
    /// Charges (fluxes) at the latest load.
    pub q: Vec<f64>,
    /// Charges at the last accepted time point.
    pub q_acc: Vec<f64>,
    pub st: Stamper<f64>,
    pub span: TranSpan,
    /// DC sweep: element index and value replacing its DC value.
    pub src_override: Option<(usize, f64)>,
    /// Extra conductance to ground on every node (added when the matrix is singular).
    pub gshunt: f64,
}

impl<'c> Engine<'c> {
    pub fn new(ckt: &'c Circuit) -> Self {
        let nn = ckt.node_count();
        let n = ckt.unknowns();
        let mut mutual = vec![Vec::new(); ckt.elements.len()];
        for e in &ckt.elements {
            if let Element::K { l1, l2, k, .. } = e {
                let (Element::L { l: la, branch: ba, .. }, Element::L { l: lb, branch: bb, .. }) =
                    (&ckt.elements[*l1], &ckt.elements[*l2])
                else {
                    continue;
                };
                let m = k * (la * lb).sqrt();
                mutual[*l1].push((nn + bb, m));
                mutual[*l2].push((nn + ba, m));
            }
        }
        Engine {
            ckt,
            n,
            nn,
            vt: ckt.options.vt(),
            mutual,
            dev: vec![DevState::default(); ckt.elements.len()],
            q: vec![0.0; ckt.slots],
            q_acc: vec![0.0; ckt.slots],
            st: Stamper::new(n),
            span: TranSpan::default(),
            src_override: None,
            gshunt: 0.0,
        }
    }

    /// Name of an unknown, for messages.
    pub fn unknown_name(&self, i: usize) -> String {
        if i < self.nn {
            format!("node `{}`", self.ckt.nodes[i + 1])
        } else {
            let b = i - self.nn;
            self.ckt
                .elements
                .iter()
                .find(|e| e.branch() == Some(b))
                .map_or_else(|| format!("branch {b}"), |e| format!("current of `{}`", e.name()))
        }
    }

    fn src_value(&self, ei: usize, src: &crate::circuit::Source, ctx: &LoadCtx) -> f64 {
        let v = match (self.src_override, ctx.time) {
            (Some((i, v)), None) if i == ei => v,
            (_, Some(t)) => src.tran_value(t, self.span),
            _ => src.dc_value(self.span),
        };
        v * ctx.scale
    }

    /// Resets device memories (new analysis).
    pub fn reset_devices(&mut self) {
        for d in &mut self.dev {
            *d = DevState::default();
        }
    }

    /// Accepts the current state as a time point.
    pub fn accept(&mut self) {
        self.q_acc.copy_from_slice(&self.q);
        for d in &mut self.dev {
            d.prev = d.now;
            d.has_prev = true;
        }
    }

    /// Assembles the Newton system at `x`. Returns true if a junction voltage was limited.
    pub fn load(&mut self, x: &[f64], ctx: &LoadCtx) -> bool {
        self.st.clear();
        let ckt = self.ckt;
        let nn = self.nn;
        let v = |node: usize| if node == 0 { 0.0 } else { x[node - 1] };
        let mut limited = false;
        for (ei, e) in ckt.elements.iter().enumerate() {
            match e {
                Element::R { a, b, r, .. } => self.st.y(*a, *b, 1.0 / r),
                Element::C { a, b, c, slot, .. } => {
                    let vc = v(*a) - v(*b);
                    self.charge(ctx, *slot, *a, *b, c * vc, *c, vc);
                }
                Element::L { a, b, l, branch, slot, .. } => {
                    let br = nn + branch;
                    self.st.kcl(*a, *b, br);
                    self.st.branch_v(br, *a, *b);
                    let mut phi = l * x[br];
                    for &(ob, m) in &self.mutual[ei] {
                        phi += m * x[ob];
                    }
                    self.q[*slot] = phi;
                    if let Some(ig) = ctx.integ {
                        self.st.add(Some(br), Some(br), -ig.a0 * l);
                        for &(ob, m) in &self.mutual[ei] {
                            self.st.add(Some(br), Some(ob), -ig.a0 * m);
                        }
                        self.st.rhs[br] += ig.hist[*slot];
                    }
                }
                Element::K { .. } => {}
                Element::V { a, b, src, branch, .. } => {
                    let br = nn + branch;
                    self.st.kcl(*a, *b, br);
                    self.st.branch_v(br, *a, *b);
                    self.st.rhs[br] += self.src_value(ei, src, ctx);
                }
                Element::I { a, b, src, .. } => {
                    let val = self.src_value(ei, src, ctx);
                    self.st.isrc(*a, *b, val);
                }
                Element::E { a, b, cp, cn, gain, branch, .. } => {
                    let br = nn + branch;
                    self.st.kcl(*a, *b, br);
                    self.st.branch_v(br, *a, *b);
                    self.st.add(Some(br), ni(*cp), -gain);
                    self.st.add(Some(br), ni(*cn), *gain);
                }
                Element::G { a, b, cp, cn, gm, .. } => self.st.vccs(*a, *b, *cp, *cn, *gm),
                Element::F { a, b, ctrl, gain, .. } => {
                    let cb = nn + ctrl;
                    self.st.add(ni(*a), Some(cb), *gain);
                    self.st.add(ni(*b), Some(cb), -gain);
                }
                Element::H { a, b, ctrl, r, branch, .. } => {
                    let br = nn + branch;
                    self.st.kcl(*a, *b, br);
                    self.st.branch_v(br, *a, *b);
                    self.st.add(Some(br), Some(nn + ctrl), -r);
                }
                Element::D { .. } | Element::Q { .. } | Element::M { .. } => {
                    let lin = self.device(ei, x, ctx.init_jct, false);
                    limited |= lin.limited;
                    for &(a, b, cp, cn, g) in &lin.vccs {
                        self.st.vccs(a, b, cp, cn, g);
                    }
                    for &(a, b, i) in &lin.isrc {
                        self.st.isrc(a, b, i);
                    }
                    for &(slot, p, n, q, c, vl) in &lin.charges {
                        self.charge(ctx, slot, p, n, q, c, vl);
                    }
                }
            }
        }
        let gd = ctx.gdiag + self.gshunt;
        if gd > 0.0 {
            for i in 0..nn {
                self.st.mat.add(i, i, gd);
            }
        }
        for &(node, val) in ctx.clamp {
            if let Some(i) = ni(node) {
                self.st.mat.add(i, i, G_CLAMP);
                self.st.rhs[i] += G_CLAMP * val;
            }
        }
        limited
    }

    #[allow(clippy::too_many_arguments)]
    fn charge(&mut self, ctx: &LoadCtx, slot: usize, p: usize, n: usize, q: f64, c: f64, vl: f64) {
        self.q[slot] = q;
        if let Some(ig) = ctx.integ {
            let geq = ig.a0 * c;
            let ieq = ig.a0 * q + ig.hist[slot] - geq * vl;
            self.st.y(p, n, geq);
            self.st.isrc(p, n, ieq);
        }
    }

    /// Linearises a diode, bipolar transistor or MOSFET at `x`. `frozen`: small-signal use,
    /// no limiting and no state update.
    pub fn device(&mut self, ei: usize, x: &[f64], init_jct: bool, frozen: bool) -> DevLin {
        let ckt = self.ckt;
        let vt = self.vt;
        let gmin = ckt.options.gmin;
        let kt4 = 4.0 * BOLTZMANN * (ckt.options.temp + 273.15);
        let v = |node: usize| if node == 0 { 0.0 } else { x[node - 1] };
        let mut lin = DevLin::default();
        let st = self.dev[ei];
        let mut new_st = st;
        match &ckt.elements[ei] {
            Element::D { a, k, ai, model, area, slot, .. } => {
                let m = &ckt.diode_models[*model];
                if m.rs > 0.0 {
                    let g = area / m.rs;
                    lin.g(*a, *ai, g);
                    lin.noise.push((*a, *ai, kt4 * g));
                }
                let vnew = v(*ai) - v(*k);
                let nvt = m.n * vt;
                let vc = vcrit(m.is * area, nvt);
                let vd = if frozen {
                    vnew
                } else if init_jct {
                    lin.limited = true;
                    vc
                } else {
                    let (mut vd, mut l) = pnjlim(vnew, st.lim[0], nvt, vc);
                    if m.bv.is_finite() && vnew < 0.0 {
                        let (vr, l2) = pnjlim(-(vnew + m.bv), -(st.lim[0] + m.bv), nvt, vc);
                        if l2 {
                            vd = -(vr + m.bv);
                            l = true;
                        }
                    }
                    lin.limited = l;
                    vd
                };
                new_st.lim[0] = vd;
                let op = diode::eval(m, *area, vd, vt, gmin);
                lin.g(*ai, *k, op.gd);
                lin.isrc.push((*ai, *k, op.id - op.gd * vd));
                lin.charges.push((*slot, *ai, *k, op.q, op.c, vd));
                lin.noise.push((*ai, *k, 2.0 * CHARGE * op.id.abs()));
            }
            Element::Q { c, b, e, ci, bi, ei: eint, model, area, slot, .. } => {
                let m = &ckt.bjt_models[*model];
                let p = m.polarity;
                for (x1, x2, r) in [(*c, *ci, m.rc), (*b, *bi, m.rb), (*e, *eint, m.re)] {
                    if r > 0.0 {
                        let g = area / r;
                        lin.g(x1, x2, g);
                        lin.noise.push((x1, x2, kt4 * g));
                    }
                }
                let or = |x: usize, y: usize| if p > 0.0 { (x, y) } else { (y, x) };
                let vbe_new = p * (v(*bi) - v(*eint));
                let vbc_new = p * (v(*bi) - v(*ci));
                let vcf = vcrit(m.is * area, m.nf * vt);
                let vcr = vcrit(m.is * area, m.nr * vt);
                let (vbe, vbc) = if frozen {
                    (vbe_new, vbc_new)
                } else if init_jct {
                    lin.limited = true;
                    (vcf, 0.0)
                } else {
                    let (a1, l1) = pnjlim(vbe_new, st.lim[0], m.nf * vt, vcf);
                    let (a2, l2) = pnjlim(vbc_new, st.lim[1], m.nr * vt, vcr);
                    lin.limited = l1 || l2;
                    (a1, a2)
                };
                new_st.lim[0] = vbe;
                new_st.lim[1] = vbc;
                let op = bjt::eval(m, *area, vbe, vbc, vt, gmin);
                let (c1, e1) = or(*ci, *eint);
                let (b1, e2) = or(*bi, *eint);
                let (b2, c2) = or(*bi, *ci);
                lin.vccs.push((c1, e1, b1, e2, op.dic_dvbe));
                lin.vccs.push((c1, e1, b2, c2, op.dic_dvbc));
                lin.isrc.push((c1, e1, op.ic - op.dic_dvbe * vbe - op.dic_dvbc * vbc));
                lin.vccs.push((b1, e2, b1, e2, op.dib_dvbe));
                lin.vccs.push((b1, e2, b2, c2, op.dib_dvbc));
                lin.isrc.push((b1, e2, op.ib - op.dib_dvbe * vbe - op.dib_dvbc * vbc));
                lin.charges.push((*slot, b1, e2, op.qbe, op.cbe, vbe));
                lin.charges.push((*slot + 1, b2, c2, op.qbc, op.cbc, vbc));
                lin.noise.push((c1, e1, 2.0 * CHARGE * op.ic.abs()));
                lin.noise.push((b1, e2, 2.0 * CHARGE * op.ib.abs()));
            }
            Element::M { d, g, s, b, di, si, model, w, l, slot, .. } => {
                let m = &ckt.mos_models[*model];
                let p = m.polarity;
                for (x1, x2, r) in [(*d, *di, m.rd), (*s, *si, m.rs)] {
                    if r > 0.0 {
                        lin.g(x1, x2, 1.0 / r);
                        lin.noise.push((x1, x2, kt4 / r));
                    }
                }
                let or = |x: usize, y: usize| if p > 0.0 { (x, y) } else { (y, x) };
                let vgs_new = p * (v(*g) - v(*si));
                let vds_new = p * (v(*di) - v(*si));
                let vbs_new = p * (v(*b) - v(*si));
                let (vgs, vds, vbs) = if frozen || init_jct {
                    (vgs_new, vds_new, vbs_new)
                } else {
                    let vto = m.vto * p;
                    let a = fetlim(vgs_new, st.lim[0], vto);
                    let bd = dslim(vds_new, st.lim[1]);
                    let (c3, l3) = pnjlim(vbs_new, st.lim[2], vt, vcrit(m.is, vt));
                    lin.limited = a != vgs_new || bd != vds_new || l3;
                    (a, bd, c3)
                };
                new_st.lim = [vgs, vds, vbs];
                let vgd = vgs - vds;
                let vbd = vbs - vds;
                let (dn, sn, vgs_m, vds_m, vbs_m) =
                    if vds >= 0.0 { (*di, *si, vgs, vds, vbs) } else { (*si, *di, vgd, -vds, vbd) };
                let ch = mosfet::channel(m, *w, *l, vgs_m, vds_m, vbs_m);
                let (o1, o2) = or(dn, sn);
                let (g1, g2) = or(*g, sn);
                let (bb1, bb2) = or(*b, sn);
                lin.vccs.push((o1, o2, g1, g2, ch.gm));
                lin.vccs.push((o1, o2, o1, o2, ch.gds));
                lin.vccs.push((o1, o2, bb1, bb2, ch.gmbs));
                lin.isrc.push((o1, o2, ch.ids - ch.gm * vgs_m - ch.gds * vds_m - ch.gmbs * vbs_m));
                lin.g(*di, *si, gmin);
                lin.noise.push((o1, o2, kt4 * 2.0 / 3.0 * ch.gm));
                // Bulk junctions.
                for (vj, node, cj, sl) in [(vbd, *di, m.cbd, *slot + 3), (vbs, *si, m.cbs, *slot + 4)] {
                    let (i, gj, q, cq) = mosfet::bulk_diode(m, vj, cj, vt, gmin);
                    let (x1, x2) = or(*b, node);
                    lin.g(x1, x2, gj);
                    lin.isrc.push((x1, x2, i - gj * vj));
                    lin.charges.push((sl, x1, x2, q, cq, vj));
                }
                // Meyer gate capacitances, then overlaps.
                let (mut cgs, mut cgd, mut cgb) = mosfet::meyer(m, *w, *l, vgs_m, vds_m, ch.vth);
                if vds < 0.0 {
                    std::mem::swap(&mut cgs, &mut cgd);
                }
                cgs += m.cgso * w;
                cgd += m.cgdo * w;
                cgb += m.cgbo * (l - 2.0 * m.ld).max(1e-12);
                let vgb = vgs - vbs;
                let volts = [vgs, vgd, vgb];
                let caps = [cgs, cgd, cgb];
                let nodes = [or(*g, *si), or(*g, *di), or(*g, *b)];
                for k in 0..3 {
                    let (q, ceff) = if st.has_prev && !frozen {
                        let c_avg = 0.5 * (caps[k] + st.prev[3 + k]);
                        (self.q_acc[*slot + k] + c_avg * (volts[k] - st.prev[k]), c_avg)
                    } else {
                        (caps[k] * volts[k], caps[k])
                    };
                    lin.charges.push((*slot + k, nodes[k].0, nodes[k].1, q, ceff, volts[k]));
                }
                new_st.now = [vgs, vgd, vgb, cgs, cgd, cgb];
            }
            _ => {}
        }
        if !frozen {
            self.dev[ei] = new_st;
        }
        lin
    }

    /// Newton-Raphson from `x` (updated in place). Returns the iteration count.
    pub fn newton(&mut self, x: &mut Vec<f64>, ctx: &LoadCtx, maxit: usize) -> Result<usize, NrFail> {
        let o = &self.ckt.options;
        let (reltol, vntol, abstol) = (o.reltol, o.vntol, o.abstol);
        let mut worst = 0;
        for it in 0..maxit {
            let c = LoadCtx { init_jct: ctx.init_jct && it == 0, ..*ctx };
            let limited = self.load(x, &c);
            let lu = Lu::factor(&self.st.mat).map_err(NrFail::Singular)?;
            let xn = lu.solve(&self.st.rhs);
            if xn.iter().any(|v| !v.is_finite()) {
                return Err(NrFail::NoConv { worst });
            }
            let mut conv = !limited && it > 0;
            let mut worst_ratio = 0.0;
            for i in 0..self.n {
                let tol = reltol * xn[i].abs().max(x[i].abs()) + if i < self.nn { vntol } else { abstol };
                let r = (xn[i] - x[i]).abs() / tol;
                if r > 1.0 {
                    conv = false;
                }
                if r > worst_ratio {
                    worst_ratio = r;
                    worst = i;
                }
            }
            *x = xn;
            if conv {
                return Ok(it + 1);
            }
        }
        Err(NrFail::NoConv { worst })
    }

    /// Small-signal admittance matrix at the operating point `x` for angular frequency `w`,
    /// with AC source excitations in the right-hand side (unless `no_sources`).
    pub fn load_ac(&mut self, x: &[f64], w: f64, no_sources: bool) -> Stamper<C64> {
        let ckt = self.ckt;
        let nn = self.nn;
        let mut st: Stamper<C64> = Stamper::new(self.n);
        let jw = |c: f64| C64::new(0.0, w * c);
        let re = C64::real;
        for (ei, e) in ckt.elements.iter().enumerate() {
            match e {
                Element::R { a, b, r, .. } => st.y(*a, *b, re(1.0 / r)),
                Element::C { a, b, c, .. } => st.y(*a, *b, jw(*c)),
                Element::L { a, b, l, branch, .. } => {
                    let br = nn + branch;
                    st.kcl(*a, *b, br);
                    st.branch_v(br, *a, *b);
                    st.add(Some(br), Some(br), -jw(*l));
                    for &(ob, m) in &self.mutual[ei] {
                        st.add(Some(br), Some(ob), -jw(m));
                    }
                }
                Element::K { .. } => {}
                Element::V { a, b, src, branch, .. } => {
                    let br = nn + branch;
                    st.kcl(*a, *b, br);
                    st.branch_v(br, *a, *b);
                    if !no_sources {
                        st.rhs[br] += C64::polar(src.ac_mag, src.ac_phase);
                    }
                }
                Element::I { a, b, src, .. } => {
                    if !no_sources {
                        st.isrc(*a, *b, C64::polar(src.ac_mag, src.ac_phase));
                    }
                }
                Element::E { a, b, cp, cn, gain, branch, .. } => {
                    let br = nn + branch;
                    st.kcl(*a, *b, br);
                    st.branch_v(br, *a, *b);
                    st.add(Some(br), ni(*cp), re(-gain));
                    st.add(Some(br), ni(*cn), re(*gain));
                }
                Element::G { a, b, cp, cn, gm, .. } => st.vccs(*a, *b, *cp, *cn, re(*gm)),
                Element::F { a, b, ctrl, gain, .. } => {
                    st.add(ni(*a), Some(nn + ctrl), re(*gain));
                    st.add(ni(*b), Some(nn + ctrl), re(-gain));
                }
                Element::H { a, b, ctrl, r, branch, .. } => {
                    let br = nn + branch;
                    st.kcl(*a, *b, br);
                    st.branch_v(br, *a, *b);
                    st.add(Some(br), Some(nn + ctrl), re(-r));
                }
                Element::D { .. } | Element::Q { .. } | Element::M { .. } => {
                    let lin = self.device(ei, x, false, true);
                    for &(a, b, cp, cn, g) in &lin.vccs {
                        st.vccs(a, b, cp, cn, re(g));
                    }
                    for &(_, p, n, _, c, _) in &lin.charges {
                        st.y(p, n, jw(c));
                    }
                }
            }
        }
        if self.gshunt > 0.0 {
            for i in 0..nn {
                st.mat.add(i, i, re(self.gshunt));
            }
        }
        st
    }

    /// Noise current sources of every element at `x`: (p, n, A^2/Hz).
    pub fn noise_sources(&mut self, x: &[f64]) -> Vec<(usize, usize, f64, String)> {
        let kt4 = 4.0 * BOLTZMANN * (self.ckt.options.temp + 273.15);
        let mut out = Vec::new();
        for (ei, e) in self.ckt.elements.iter().enumerate() {
            match e {
                Element::R { a, b, r, name } => out.push((*a, *b, kt4 / r, name.clone())),
                Element::D { name, .. } | Element::Q { name, .. } | Element::M { name, .. } => {
                    for (p, n, s) in self.device(ei, x, false, true).noise {
                        out.push((p, n, s, name.clone()));
                    }
                }
                _ => {}
            }
        }
        out
    }
}

/// MOSFET gate-source step limit: half a volt near threshold, larger far from it.
fn fetlim(vnew: f64, vold: f64, vto: f64) -> f64 {
    let maxd = (0.5 + 0.5 * (vold - vto).abs()).min(5.0);
    vnew.clamp(vold - maxd, vold + maxd)
}

/// MOSFET drain-source step limit.
fn dslim(vnew: f64, vold: f64) -> f64 {
    let maxd = 3.0 * vold.abs() + 2.0;
    vnew.clamp(vold - maxd, vold + maxd)
}
