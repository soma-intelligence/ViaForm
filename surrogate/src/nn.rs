//! A small convolutional network written out by hand: 3×3(×3) convolutions, leaky ReLU,
//! average pooling, nearest upsampling, skip connections (a two-level U-Net), Adam.
//!
//! No framework: the whole network is a few tens of thousands of weights, trained on the CPU in
//! seconds to minutes, so plain loops beat the build cost and system dependencies of `burn` or
//! `candle`. The layout is the generative grid's: index `x + nx * (y + ny * z)` per channel.

use serde::{Deserialize, Serialize};

use crate::rng::Rng;

/// Channels × a 3D grid (`dims` = `[nx, ny, nz]`, `nz` = 1 for a plate).
#[derive(Clone, Debug, PartialEq)]
pub struct Tensor {
    pub c: usize,
    pub dims: [usize; 3],
    pub data: Vec<f32>,
}

impl Tensor {
    pub fn zeros(c: usize, dims: [usize; 3]) -> Self {
        Self { c, dims, data: vec![0.0; c * dims[0] * dims[1] * dims[2]] }
    }

    /// Cells per channel.
    pub fn plane(&self) -> usize {
        self.dims[0] * self.dims[1] * self.dims[2]
    }

    pub fn channel(&self, c: usize) -> &[f32] {
        let p = self.plane();
        &self.data[c * p..(c + 1) * p]
    }

    pub fn channel_mut(&mut self, c: usize) -> &mut [f32] {
        let p = self.plane();
        &mut self.data[c * p..(c + 1) * p]
    }
}

/// Calls `f(out_start, in_start, len)` for each contiguous row where the input shifted by `off`
/// lands inside the grid (zero padding everywhere else).
fn segments(dims: [usize; 3], off: [isize; 3], mut f: impl FnMut(usize, usize, usize)) {
    let n = dims.map(|d| d as isize);
    let lo = |a: usize| 0.max(-off[a]);
    let hi = |a: usize| n[a].min(n[a] - off[a]);
    let (x0, x1) = (lo(0), hi(0));
    if x1 <= x0 {
        return;
    }
    let len = (x1 - x0) as usize;
    for z in lo(2)..hi(2) {
        for y in lo(1)..hi(1) {
            let o = x0 + n[0] * (y + n[1] * z);
            let i = (x0 + off[0]) + n[0] * ((y + off[1]) + n[1] * (z + off[2]));
            f(o as usize, i as usize, len);
        }
    }
}

/// Same-size convolution, kernel 1 or 3 along each axis, zero padding.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Conv {
    pub cin: usize,
    pub cout: usize,
    /// Kernel size per axis `[kx, ky, kz]`, each 1 or 3.
    pub k: [usize; 3],
    /// `[cout][cin][tap]`, taps with x fastest.
    pub w: Vec<f32>,
    pub b: Vec<f32>,
}

impl Conv {
    pub fn new(cin: usize, cout: usize, k: [usize; 3], rng: &mut Rng, gain: f64) -> Self {
        let taps: usize = k.iter().product();
        let std = gain * (2.0 / (cin * taps) as f64).sqrt();
        let w = (0..cout * cin * taps).map(|_| (rng.normal() * std) as f32).collect();
        Self { cin, cout, k, w, b: vec![0.0; cout] }
    }

    fn taps(&self) -> Vec<[isize; 3]> {
        let r = self.k.map(|k| (k / 2) as isize);
        let mut v = Vec::new();
        for dz in -r[2]..=r[2] {
            for dy in -r[1]..=r[1] {
                for dx in -r[0]..=r[0] {
                    v.push([dx, dy, dz]);
                }
            }
        }
        v
    }

    pub fn forward(&self, x: &Tensor) -> Tensor {
        debug_assert_eq!(x.c, self.cin);
        let p = x.plane();
        let mut y = Tensor::zeros(self.cout, x.dims);
        for co in 0..self.cout {
            y.channel_mut(co).fill(self.b[co]);
        }
        let taps = self.taps();
        let nt = taps.len();
        for (t, off) in taps.iter().enumerate() {
            segments(x.dims, *off, |o, i, len| {
                for co in 0..self.cout {
                    let yrow = &mut y.data[co * p + o..co * p + o + len];
                    for ci in 0..self.cin {
                        let wv = self.w[(co * self.cin + ci) * nt + t];
                        let xrow = &x.data[ci * p + i..ci * p + i + len];
                        for (a, b) in yrow.iter_mut().zip(xrow) {
                            *a += wv * b;
                        }
                    }
                }
            });
        }
        y
    }

    /// Accumulates the weight and bias gradients for output gradient `gy`; returns the input
    /// gradient when asked.
    pub fn backward(&self, x: &Tensor, gy: &Tensor, gw: &mut [f32], gb: &mut [f32], need_gx: bool) -> Option<Tensor> {
        let p = x.plane();
        for co in 0..self.cout {
            gb[co] += gy.channel(co).iter().sum::<f32>();
        }
        let mut gx = if need_gx { Some(Tensor::zeros(self.cin, x.dims)) } else { None };
        let taps = self.taps();
        let nt = taps.len();
        for (t, off) in taps.iter().enumerate() {
            segments(x.dims, *off, |o, i, len| {
                for co in 0..self.cout {
                    let grow = &gy.data[co * p + o..co * p + o + len];
                    for ci in 0..self.cin {
                        let idx = (co * self.cin + ci) * nt + t;
                        let xrow = &x.data[ci * p + i..ci * p + i + len];
                        let mut s = 0.0f32;
                        for (a, b) in grow.iter().zip(xrow) {
                            s += a * b;
                        }
                        gw[idx] += s;
                        if let Some(gx) = gx.as_mut() {
                            let wv = self.w[idx];
                            let gxrow = &mut gx.data[ci * p + i..ci * p + i + len];
                            for (a, b) in gxrow.iter_mut().zip(grow) {
                                *a += wv * b;
                            }
                        }
                    }
                }
            });
        }
        gx
    }
}

const SLOPE: f32 = 0.01;

fn lrelu(a: &Tensor) -> Tensor {
    Tensor { c: a.c, dims: a.dims, data: a.data.iter().map(|&v| if v > 0.0 { v } else { SLOPE * v }).collect() }
}

fn lrelu_back(a: &Tensor, g: &mut Tensor) {
    for (gv, &av) in g.data.iter_mut().zip(&a.data) {
        if av <= 0.0 {
            *gv *= SLOPE;
        }
    }
}

fn pool(x: &Tensor, f: [usize; 3]) -> Tensor {
    let d = [x.dims[0] / f[0], x.dims[1] / f[1], x.dims[2] / f[2]];
    let mut y = Tensor::zeros(x.c, d);
    let inv = 1.0 / (f[0] * f[1] * f[2]) as f32;
    let (p, q) = (x.plane(), y.plane());
    for c in 0..x.c {
        for z in 0..x.dims[2] {
            for yy in 0..x.dims[1] {
                for xx in 0..x.dims[0] {
                    let o = xx / f[0] + d[0] * (yy / f[1] + d[1] * (z / f[2]));
                    y.data[c * q + o] += inv * x.data[c * p + xx + x.dims[0] * (yy + x.dims[1] * z)];
                }
            }
        }
    }
    y
}

fn pool_back(g: &Tensor, dims: [usize; 3], f: [usize; 3]) -> Tensor {
    let mut gx = Tensor::zeros(g.c, dims);
    let inv = 1.0 / (f[0] * f[1] * f[2]) as f32;
    let (p, q) = (gx.plane(), g.plane());
    let d = g.dims;
    for c in 0..g.c {
        for z in 0..dims[2] {
            for yy in 0..dims[1] {
                for xx in 0..dims[0] {
                    let o = xx / f[0] + d[0] * (yy / f[1] + d[1] * (z / f[2]));
                    gx.data[c * p + xx + dims[0] * (yy + dims[1] * z)] = inv * g.data[c * q + o];
                }
            }
        }
    }
    gx
}

fn up(x: &Tensor, f: [usize; 3]) -> Tensor {
    let d = [x.dims[0] * f[0], x.dims[1] * f[1], x.dims[2] * f[2]];
    let mut y = Tensor::zeros(x.c, d);
    let (p, q) = (y.plane(), x.plane());
    for c in 0..x.c {
        for z in 0..d[2] {
            for yy in 0..d[1] {
                for xx in 0..d[0] {
                    let i = xx / f[0] + x.dims[0] * (yy / f[1] + x.dims[1] * (z / f[2]));
                    y.data[c * p + xx + d[0] * (yy + d[1] * z)] = x.data[c * q + i];
                }
            }
        }
    }
    y
}

fn up_back(g: &Tensor, f: [usize; 3]) -> Tensor {
    let d = [g.dims[0] / f[0], g.dims[1] / f[1], g.dims[2] / f[2]];
    let mut gx = Tensor::zeros(g.c, d);
    let (p, q) = (g.plane(), gx.plane());
    for c in 0..g.c {
        for z in 0..g.dims[2] {
            for yy in 0..g.dims[1] {
                for xx in 0..g.dims[0] {
                    let o = xx / f[0] + d[0] * (yy / f[1] + d[1] * (z / f[2]));
                    gx.data[c * q + o] += g.data[c * p + xx + g.dims[0] * (yy + g.dims[1] * z)];
                }
            }
        }
    }
    gx
}

fn cat(a: &Tensor, b: &Tensor) -> Tensor {
    let mut data = a.data.clone();
    data.extend_from_slice(&b.data);
    Tensor { c: a.c + b.c, dims: a.dims, data }
}

fn split(g: &Tensor, ca: usize) -> (Tensor, Tensor) {
    let cut = ca * g.plane();
    (Tensor { c: ca, dims: g.dims, data: g.data[..cut].to_vec() }, Tensor { c: g.c - ca, dims: g.dims, data: g.data[cut..].to_vec() })
}

/// Two-level U-Net: `base`, `2 base`, `4 base` channels, skips at both levels, a 1×1 head.
/// Grid sides must be multiples of 4 (of 4 along z too for a 3D net, 1 for a plate).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UNet {
    pub cin: usize,
    pub cout: usize,
    pub base: usize,
    /// 3D kernels and pooling along z.
    pub three_d: bool,
    pub convs: Vec<Conv>,
}

/// Activations kept for the backward pass.
pub struct Cache {
    x: Tensor,
    /// Pre-activations of the ten hidden convolutions.
    a: Vec<Tensor>,
    /// Their activations.
    h: Vec<Tensor>,
    p1: Tensor,
    p2: Tensor,
    c1: Tensor,
    c0: Tensor,
}

/// Gradients, one `(w, b)` pair per convolution.
#[derive(Clone, Debug)]
pub struct Grads(pub Vec<(Vec<f32>, Vec<f32>)>);

impl Grads {
    pub fn zeros(net: &UNet) -> Self {
        Self(net.convs.iter().map(|c| (vec![0.0; c.w.len()], vec![0.0; c.b.len()])).collect())
    }

    pub fn add(&mut self, o: &Grads) {
        for ((w, b), (ow, ob)) in self.0.iter_mut().zip(&o.0) {
            w.iter_mut().zip(ow).for_each(|(a, b)| *a += b);
            b.iter_mut().zip(ob).for_each(|(a, b)| *a += b);
        }
    }

    pub fn scale(&mut self, s: f32) {
        for (w, b) in &mut self.0 {
            w.iter_mut().for_each(|v| *v *= s);
            b.iter_mut().for_each(|v| *v *= s);
        }
    }
}

impl UNet {
    pub fn new(cin: usize, cout: usize, base: usize, three_d: bool, rng: &mut Rng) -> Self {
        let k = if three_d { [3, 3, 3] } else { [3, 3, 1] };
        let c = base;
        let plan = [(cin, c), (c, c), (c, 2 * c), (2 * c, 2 * c), (2 * c, 4 * c), (4 * c, 4 * c), (6 * c, 2 * c), (2 * c, 2 * c), (3 * c, c), (c, c)];
        let mut convs: Vec<Conv> = plan.iter().map(|&(i, o)| Conv::new(i, o, k, rng, 1.0)).collect();
        convs.push(Conv::new(c, cout, [1, 1, 1], rng, 0.1));
        Self { cin, cout, base, three_d, convs }
    }

    fn factor(&self) -> [usize; 3] {
        [2, 2, if self.three_d { 2 } else { 1 }]
    }

    /// Whether the net can run on a grid of these sides.
    pub fn fits(&self, dims: [usize; 3]) -> bool {
        let ok = |n: usize| n > 0 && n.is_multiple_of(4);
        ok(dims[0]) && ok(dims[1]) && if self.three_d { ok(dims[2]) } else { dims[2] == 1 }
    }

    pub fn weights(&self) -> usize {
        self.convs.iter().map(|c| c.w.len() + c.b.len()).sum()
    }

    /// Inference.
    pub fn forward(&self, x: &Tensor) -> Tensor {
        self.run(x, false).0
    }

    /// Forward pass keeping what the backward pass needs.
    pub fn forward_train(&self, x: &Tensor) -> (Tensor, Cache) {
        let (y, c) = self.run(x, true);
        (y, c.expect("cache requested"))
    }

    fn run(&self, x: &Tensor, keep: bool) -> (Tensor, Option<Cache>) {
        let f = self.factor();
        let cv = &self.convs;
        let mut a = Vec::with_capacity(10);
        let mut h = Vec::with_capacity(10);
        let step = |input: &Tensor, i: usize, a: &mut Vec<Tensor>, h: &mut Vec<Tensor>| {
            let ai = cv[i].forward(input);
            let hi = lrelu(&ai);
            a.push(ai);
            h.push(hi);
        };
        step(x, 0, &mut a, &mut h);
        let t = h[0].clone();
        step(&t, 1, &mut a, &mut h);
        let p1 = pool(&h[1], f);
        step(&p1, 2, &mut a, &mut h);
        let t = h[2].clone();
        step(&t, 3, &mut a, &mut h);
        let p2 = pool(&h[3], f);
        step(&p2, 4, &mut a, &mut h);
        let t = h[4].clone();
        step(&t, 5, &mut a, &mut h);
        let c1 = cat(&up(&h[5], f), &h[3]);
        step(&c1, 6, &mut a, &mut h);
        let t = h[6].clone();
        step(&t, 7, &mut a, &mut h);
        let c0 = cat(&up(&h[7], f), &h[1]);
        step(&c0, 8, &mut a, &mut h);
        let t = h[8].clone();
        step(&t, 9, &mut a, &mut h);
        let y = cv[10].forward(&h[9]);
        let cache = keep.then(|| Cache { x: x.clone(), a, h, p1, p2, c1, c0 });
        (y, cache)
    }

    /// Gradients of the loss whose gradient on the output is `gy`.
    pub fn backward(&self, cache: &Cache, gy: &Tensor) -> Grads {
        let f = self.factor();
        let cv = &self.convs;
        let mut g = Grads::zeros(self);
        let Cache { x, a, h, p1, p2, c1, c0 } = cache;
        let back = |i: usize, input: &Tensor, gout: &Tensor, g: &mut Grads, need: bool| {
            let (gw, gb) = &mut g.0[i];
            cv[i].backward(input, gout, gw, gb, need)
        };
        let mut gh = back(10, &h[9], gy, &mut g, true).unwrap();
        lrelu_back(&a[9], &mut gh);
        let mut gh = back(9, &h[8], &gh, &mut g, true).unwrap();
        lrelu_back(&a[8], &mut gh);
        let gc0 = back(8, c0, &gh, &mut g, true).unwrap();
        let (gu0, gskip0) = split(&gc0, 2 * self.base);
        let mut gh = up_back(&gu0, f);
        lrelu_back(&a[7], &mut gh);
        let mut gh = back(7, &h[6], &gh, &mut g, true).unwrap();
        lrelu_back(&a[6], &mut gh);
        let gc1 = back(6, c1, &gh, &mut g, true).unwrap();
        let (gu1, gskip1) = split(&gc1, 4 * self.base);
        let mut gh = up_back(&gu1, f);
        lrelu_back(&a[5], &mut gh);
        let mut gh = back(5, &h[4], &gh, &mut g, true).unwrap();
        lrelu_back(&a[4], &mut gh);
        let gp2 = back(4, p2, &gh, &mut g, true).unwrap();
        let mut gh = pool_back(&gp2, h[3].dims, f);
        gh.data.iter_mut().zip(&gskip1.data).for_each(|(a, b)| *a += b);
        lrelu_back(&a[3], &mut gh);
        let mut gh = back(3, &h[2], &gh, &mut g, true).unwrap();
        lrelu_back(&a[2], &mut gh);
        let gp1 = back(2, p1, &gh, &mut g, true).unwrap();
        let mut gh = pool_back(&gp1, h[1].dims, f);
        gh.data.iter_mut().zip(&gskip0.data).for_each(|(a, b)| *a += b);
        lrelu_back(&a[1], &mut gh);
        let mut gh = back(1, &h[0], &gh, &mut g, true).unwrap();
        lrelu_back(&a[0], &mut gh);
        back(0, x, &gh, &mut g, false);
        g
    }
}

/// Adam with bias correction.
pub struct Adam {
    m: Grads,
    v: Grads,
    t: i32,
}

impl Adam {
    pub fn new(net: &UNet) -> Self {
        Self { m: Grads::zeros(net), v: Grads::zeros(net), t: 0 }
    }

    pub fn step(&mut self, net: &mut UNet, g: &Grads, lr: f32) {
        const B1: f32 = 0.9;
        const B2: f32 = 0.999;
        const EPS: f32 = 1e-8;
        self.t += 1;
        let c1 = 1.0 - B1.powi(self.t);
        let c2 = 1.0 - B2.powi(self.t);
        for (li, conv) in net.convs.iter_mut().enumerate() {
            let upd = |p: &mut [f32], g: &[f32], m: &mut [f32], v: &mut [f32]| {
                for i in 0..p.len() {
                    m[i] = B1 * m[i] + (1.0 - B1) * g[i];
                    v[i] = B2 * v[i] + (1.0 - B2) * g[i] * g[i];
                    p[i] -= lr * (m[i] / c1) / ((v[i] / c2).sqrt() + EPS);
                }
            };
            let (gw, gb) = &g.0[li];
            let (mw, mb) = &mut self.m.0[li];
            let (vw, vb) = &mut self.v.0[li];
            upd(&mut conv.w, gw, mw, vw);
            upd(&mut conv.b, gb, mb, vb);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn loss(net: &UNet, x: &Tensor, target: &Tensor) -> f64 {
        let y = net.forward(x);
        y.data.iter().zip(&target.data).map(|(a, b)| 0.5 * ((a - b) as f64).powi(2)).sum()
    }

    fn check_gradient(three_d: bool) {
        let mut rng = Rng::new(3);
        let dims = if three_d { [4, 4, 4] } else { [8, 4, 1] };
        let net = UNet::new(3, 2, 2, three_d, &mut rng);
        let mut x = Tensor::zeros(3, dims);
        x.data.iter_mut().for_each(|v| *v = rng.normal() as f32);
        let mut target = Tensor::zeros(2, dims);
        target.data.iter_mut().for_each(|v| *v = rng.normal() as f32);
        let (y, cache) = net.forward_train(&x);
        let mut gy = y.clone();
        gy.data.iter_mut().zip(&target.data).for_each(|(a, b)| *a -= b);
        let g = net.backward(&cache, &gy);
        // Finite differences on a few weights of several layers (f32: loose tolerance).
        for (li, wi) in [(0usize, 1usize), (3, 5), (5, 2), (6, 7), (8, 0), (10, 1)] {
            let mut p = net.clone();
            let h = 1e-2f32;
            p.convs[li].w[wi] += h;
            let lp = loss(&p, &x, &target);
            p.convs[li].w[wi] -= 2.0 * h;
            let lm = loss(&p, &x, &target);
            let fd = (lp - lm) / (2.0 * h as f64);
            let an = g.0[li].0[wi] as f64;
            assert!((fd - an).abs() <= 2e-2 * (1.0 + fd.abs()), "layer {li} weight {wi}: fd {fd} vs analytic {an}");
        }
    }

    #[test]
    fn gradients_match_finite_differences_2d() {
        check_gradient(false);
    }

    #[test]
    fn gradients_match_finite_differences_3d() {
        check_gradient(true);
    }

    #[test]
    fn convolution_pads_with_zeros() {
        let mut rng = Rng::new(1);
        let mut c = Conv::new(1, 1, [3, 3, 1], &mut rng, 1.0);
        c.w.iter_mut().for_each(|w| *w = 1.0);
        let mut x = Tensor::zeros(1, [3, 3, 1]);
        x.data.iter_mut().for_each(|v| *v = 1.0);
        let y = c.forward(&x);
        assert_eq!(y.data, vec![4.0, 6.0, 4.0, 6.0, 9.0, 6.0, 4.0, 6.0, 4.0]);
    }
}
