//! Tolerance chains (stack-ups), 1D and linearised 3D.
//!
//! The closure (gap) is a linear function of the contributors: `gap = sum s_i x_i`. In 1D the
//! sensitivity `s_i` is given (+1, -1, or a lever ratio). In 3D the closure is the displacement
//! of a target point along a measurement direction; a translation contributor moves it along its
//! direction (`s = dir . m`), a rotation contributor (degrees) about an axis through a pivot
//! moves it by `w x (target - pivot)` (`s = (axis x (target - pivot)) . m * pi/180`), the small
//! displacement linearisation.
//!
//! Methods: worst case (arithmetic), RSS (statistical, each tolerance read as `sigmas` standard
//! deviations, uniform as `h / sqrt 3`), Monte Carlo (normal, uniform, shifted normal), with the
//! contribution of every link and the estimated nonconforming rate against the gap limits.

use serde::{Deserialize, Serialize};

use crate::geom::{V3, cross, dot, normalize, sub};
use crate::iso286;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Closure {
    /// One-dimensional chain: every contributor gives its sensitivity.
    Linear,
    /// Displacement of `target` along `direction` (normalised).
    Spatial { target: V3, direction: V3 },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Variable {
    /// Direct sensitivity (1D, or a precomputed 3D sensitivity).
    Linear {
        #[serde(default = "plus_one")]
        sensitivity: f64,
    },
    /// A length along `direction` (3D closure only).
    Translation { direction: V3 },
    /// An angle in degrees about `axis` through `pivot` (3D closure only).
    Rotation { axis: V3, pivot: V3 },
}

fn plus_one() -> f64 {
    1.0
}
fn three() -> f64 {
    3.0
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Distribution {
    /// Normal, centred on the middle of the tolerance; the half tolerance spans `sigmas`
    /// standard deviations (3 for Cp = 1).
    Normal {
        #[serde(default = "three")]
        sigmas: f64,
    },
    /// Uniform over the tolerance.
    Uniform,
    /// Normal whose mean is shifted by `shift` times the half tolerance (signed, Bender style
    /// drift of a process that is not centred).
    ShiftedNormal {
        #[serde(default = "three")]
        sigmas: f64,
        shift: f64,
    },
}

impl Default for Distribution {
    fn default() -> Self {
        Distribution::Normal { sigmas: 3.0 }
    }
}

fn default_var() -> Variable {
    Variable::Linear { sensitivity: 1.0 }
}

/// One link of the chain. Deviations are signed: limits are `nominal + lower` and
/// `nominal + upper` (mm, or degrees for a rotation).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Contributor {
    pub id: String,
    #[serde(default)]
    pub name: String,
    pub nominal: f64,
    #[serde(default)]
    pub upper: f64,
    #[serde(default)]
    pub lower: f64,
    /// ISO 286 class (`H7`, `g6`): replaces `upper` and `lower` when given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub iso_class: Option<String>,
    #[serde(default = "default_var")]
    pub variable: Variable,
    #[serde(default)]
    pub distribution: Distribution,
}

impl Contributor {
    /// Resolve the ISO class into deviations.
    pub fn resolved(&self) -> Result<Contributor, String> {
        let mut c = self.clone();
        if let Some(class) = &self.iso_class {
            let l = iso286::limits(self.nominal, class).map_err(|e| e.0)?;
            c.upper = l.upper_mm;
            c.lower = l.lower_mm;
        }
        if c.upper < c.lower {
            return Err(format!("contributor `{}`: upper deviation {} is below lower {}", c.id, c.upper, c.lower));
        }
        Ok(c)
    }
    fn mid(&self) -> f64 {
        self.nominal + 0.5 * (self.upper + self.lower)
    }
    fn half(&self) -> f64 {
        0.5 * (self.upper - self.lower)
    }
    /// Mean and standard deviation of the contributor's value.
    fn moments(&self) -> (f64, f64) {
        let h = self.half();
        match self.distribution {
            Distribution::Normal { sigmas } => (self.mid(), h / sigmas),
            Distribution::Uniform => (self.mid(), h / 3f64.sqrt()),
            Distribution::ShiftedNormal { sigmas, shift } => (self.mid() + shift * h, h / sigmas),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stackup {
    pub id: String,
    #[serde(default)]
    pub name: String,
    pub closure: Closure,
    /// Lower and upper limits of the gap (mm).
    #[serde(default)]
    pub lsl_mm: Option<f64>,
    #[serde(default)]
    pub usl_mm: Option<f64>,
    #[serde(default)]
    pub contributors: Vec<Contributor>,
}

/// Sensitivity of the closure to one contributor.
pub fn sensitivity(closure: &Closure, v: &Variable) -> Result<f64, String> {
    match (closure, v) {
        (_, Variable::Linear { sensitivity }) => Ok(*sensitivity),
        (Closure::Linear, _) => Err("translation and rotation contributors need a spatial closure (target and direction)".into()),
        (Closure::Spatial { direction, .. }, Variable::Translation { direction: d }) => {
            let m = normalize(*direction).ok_or("the closure direction is zero")?;
            let d = normalize(*d).ok_or("a translation direction is zero")?;
            Ok(dot(d, m))
        }
        (Closure::Spatial { target, direction }, Variable::Rotation { axis, pivot }) => {
            let m = normalize(*direction).ok_or("the closure direction is zero")?;
            let a = normalize(*axis).ok_or("a rotation axis is zero")?;
            Ok(dot(cross(a, sub(*target, *pivot)), m) * std::f64::consts::PI / 180.0)
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnalysisMethod {
    WorstCase,
    Rss,
    MonteCarlo,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnalysisOptions {
    #[serde(default = "all_methods")]
    pub methods: Vec<AnalysisMethod>,
    #[serde(default = "default_samples")]
    pub samples: usize,
    #[serde(default = "default_seed")]
    pub seed: u64,
    /// Number of standard deviations for the RSS range (3 by default).
    #[serde(default = "three")]
    pub z: f64,
}

fn all_methods() -> Vec<AnalysisMethod> {
    vec![AnalysisMethod::WorstCase, AnalysisMethod::Rss, AnalysisMethod::MonteCarlo]
}
fn default_samples() -> usize {
    100_000
}
fn default_seed() -> u64 {
    0x05EE_D6D7
}

impl Default for AnalysisOptions {
    fn default() -> Self {
        AnalysisOptions {
            methods: all_methods(),
            samples: default_samples(),
            seed: default_seed(),
            z: 3.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Range {
    pub min_mm: f64,
    pub max_mm: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorstCase {
    pub mean_mm: f64,
    pub half_range_mm: f64,
    pub min_mm: f64,
    pub max_mm: f64,
    /// Whether the whole worst-case range lies inside the gap limits.
    pub within_limits: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Rss {
    pub mean_mm: f64,
    pub sigma_mm: f64,
    pub z: f64,
    pub min_mm: f64,
    pub max_mm: f64,
    /// Nonconforming fraction from the normal law (parts per million).
    pub nonconforming_ppm: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MonteCarlo {
    pub samples: usize,
    pub seed: u64,
    pub mean_mm: f64,
    pub sigma_mm: f64,
    pub min_mm: f64,
    pub max_mm: f64,
    /// 0.135 % and 99.865 % quantiles (the +-3 sigma span of a normal law).
    pub p00135_mm: f64,
    pub p99865_mm: f64,
    pub nonconforming: Option<usize>,
    pub nonconforming_ppm: Option<f64>,
    /// Wilson 95 % interval of the nonconforming rate (ppm).
    pub nonconforming_ci95_ppm: Option<[f64; 2]>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Contribution {
    pub id: String,
    pub name: String,
    pub sensitivity: f64,
    pub mean: f64,
    pub half_tolerance: f64,
    pub sigma: f64,
    /// Share of the worst-case range, percent.
    pub worst_case_pct: f64,
    /// Share of the RSS variance, percent.
    pub rss_pct: f64,
    /// Share of the Monte Carlo gap variance (sampled), percent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub monte_carlo_pct: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Analysis {
    pub stackup_id: String,
    pub nominal_mm: f64,
    pub lsl_mm: Option<f64>,
    pub usl_mm: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worst_case: Option<WorstCase>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rss: Option<Rss>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub monte_carlo: Option<MonteCarlo>,
    pub contributions: Vec<Contribution>,
}

// ------------------------------------------------------------------------- numerics

/// Complementary error function, fractional error under 1.2e-7 (Numerical Recipes `erfcc`).
pub fn erfc(x: f64) -> f64 {
    let z = x.abs();
    let t = 1.0 / (1.0 + 0.5 * z);
    let r = t * (-z * z - 1.265_512_23
        + t * (1.000_023_68
            + t * (0.374_091_96
                + t * (0.096_784_18
                    + t * (-0.186_288_06
                        + t * (0.278_868_07 + t * (-1.135_203_98 + t * (1.488_515_87 + t * (-0.822_152_23 + t * 0.170_872_77)))))))))
        .exp();
    if x >= 0.0 { r } else { 2.0 - r }
}

/// Standard normal cumulative distribution.
pub fn normal_cdf(x: f64) -> f64 {
    0.5 * erfc(-x / std::f64::consts::SQRT_2)
}

/// Deterministic xoshiro256** generator seeded through splitmix64.
#[derive(Debug, Clone)]
pub struct Rng {
    s: [u64; 4],
    spare: Option<f64>,
}

impl Rng {
    pub fn new(seed: u64) -> Self {
        let mut z = seed;
        let mut next = || {
            z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut x = z;
            x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            x ^ (x >> 31)
        };
        Rng {
            s: [next(), next(), next(), next()],
            spare: None,
        }
    }
    pub fn next_u64(&mut self) -> u64 {
        let r = self.s[1].wrapping_mul(5).rotate_left(7).wrapping_mul(9);
        let t = self.s[1] << 17;
        self.s[2] ^= self.s[0];
        self.s[3] ^= self.s[1];
        self.s[1] ^= self.s[2];
        self.s[0] ^= self.s[3];
        self.s[2] ^= t;
        self.s[3] = self.s[3].rotate_left(45);
        r
    }
    /// Uniform in (0, 1).
    pub fn uniform(&mut self) -> f64 {
        ((self.next_u64() >> 11) as f64 + 0.5) / (1u64 << 53) as f64
    }
    /// Standard normal (Box-Muller, pairs cached).
    pub fn normal(&mut self) -> f64 {
        if let Some(z) = self.spare.take() {
            return z;
        }
        let u1 = self.uniform();
        let u2 = self.uniform();
        let r = (-2.0 * u1.ln()).sqrt();
        let a = 2.0 * std::f64::consts::PI * u2;
        self.spare = Some(r * a.sin());
        r * a.cos()
    }
}

fn wilson(k: usize, n: usize) -> [f64; 2] {
    let n = n as f64;
    let p = k as f64 / n;
    let z = 1.959_963_985;
    let d = 1.0 + z * z / n;
    let c = (p + z * z / (2.0 * n)) / d;
    let h = z * ((p * (1.0 - p) / n) + z * z / (4.0 * n * n)).sqrt() / d;
    [((c - h).max(0.0)) * 1e6, ((c + h).min(1.0)) * 1e6]
}

fn quantile(sorted: &[f64], q: f64) -> f64 {
    let n = sorted.len();
    if n == 1 {
        return sorted[0];
    }
    let pos = q * (n - 1) as f64;
    let i = pos.floor() as usize;
    let f = pos - i as f64;
    if i + 1 >= n { sorted[n - 1] } else { sorted[i] * (1.0 - f) + sorted[i + 1] * f }
}

/// Analyse a stack-up.
pub fn analyze(st: &Stackup, opt: &AnalysisOptions) -> Result<Analysis, String> {
    if st.contributors.is_empty() {
        return Err(format!("stack-up `{}` has no contributor", st.id));
    }
    if let (Some(l), Some(u)) = (st.lsl_mm, st.usl_mm)
        && l >= u
    {
        return Err(format!("gap limits: lsl {l} must be below usl {u}"));
    }
    let links: Vec<Contributor> = st.contributors.iter().map(Contributor::resolved).collect::<Result<_, _>>()?;
    let mut sens = Vec::with_capacity(links.len());
    for c in &links {
        sens.push(sensitivity(&st.closure, &c.variable).map_err(|e| format!("contributor `{}`: {e}", c.id))?);
        match c.distribution {
            Distribution::Normal { sigmas } | Distribution::ShiftedNormal { sigmas, .. } if sigmas.is_nan() || sigmas <= 0.0 => {
                return Err(format!("contributor `{}`: sigmas must be positive", c.id));
            }
            _ => {}
        }
    }
    let nominal: f64 = links.iter().zip(&sens).map(|(c, s)| s * c.nominal).sum();
    let wc_mean: f64 = links.iter().zip(&sens).map(|(c, s)| s * c.mid()).sum();
    let wc_half: f64 = links.iter().zip(&sens).map(|(c, s)| s.abs() * c.half()).sum();
    let moments: Vec<(f64, f64)> = links.iter().map(Contributor::moments).collect();
    let mean: f64 = moments.iter().zip(&sens).map(|((m, _), s)| s * m).sum();
    let var: f64 = moments.iter().zip(&sens).map(|((_, sd), s)| (s * sd).powi(2)).sum();
    let sigma = var.sqrt();
    let limits = |lo: f64, hi: f64| -> Option<bool> {
        if st.lsl_mm.is_none() && st.usl_mm.is_none() {
            return None;
        }
        Some(st.lsl_mm.is_none_or(|l| lo >= l) && st.usl_mm.is_none_or(|u| hi <= u))
    };
    let want = |m: AnalysisMethod| opt.methods.contains(&m);
    let worst_case = want(AnalysisMethod::WorstCase).then(|| WorstCase {
        mean_mm: wc_mean,
        half_range_mm: wc_half,
        min_mm: wc_mean - wc_half,
        max_mm: wc_mean + wc_half,
        within_limits: limits(wc_mean - wc_half, wc_half + wc_mean),
    });
    let normal_ppm = |m: f64, s: f64| -> Option<f64> {
        if st.lsl_mm.is_none() && st.usl_mm.is_none() {
            return None;
        }
        if s <= 0.0 {
            let out = st.lsl_mm.is_some_and(|l| m < l) || st.usl_mm.is_some_and(|u| m > u);
            return Some(if out { 1e6 } else { 0.0 });
        }
        let below = st.lsl_mm.map_or(0.0, |l| normal_cdf((l - m) / s));
        let above = st.usl_mm.map_or(0.0, |u| normal_cdf((m - u) / s));
        Some((below + above) * 1e6)
    };
    let rss = want(AnalysisMethod::Rss).then(|| Rss {
        mean_mm: mean,
        sigma_mm: sigma,
        z: opt.z,
        min_mm: mean - opt.z * sigma,
        max_mm: mean + opt.z * sigma,
        nonconforming_ppm: normal_ppm(mean, sigma),
    });
    let mut mc_pct: Option<Vec<f64>> = None;
    let monte_carlo = if want(AnalysisMethod::MonteCarlo) {
        if opt.samples < 100 {
            return Err("Monte Carlo needs at least 100 samples".into());
        }
        if opt.samples > 20_000_000 {
            return Err("Monte Carlo is capped at 20 million samples".into());
        }
        let mut rng = Rng::new(opt.seed);
        let n = opt.samples;
        let mut gaps = Vec::with_capacity(n);
        let m = links.len();
        let mut sum = vec![0.0; m];
        let mut sum2 = vec![0.0; m];
        for _ in 0..n {
            let mut g = 0.0;
            for (j, c) in links.iter().enumerate() {
                let h = c.half();
                let x = match c.distribution {
                    Distribution::Normal { sigmas } => c.mid() + rng.normal() * h / sigmas,
                    Distribution::Uniform => c.mid() + (2.0 * rng.uniform() - 1.0) * h,
                    Distribution::ShiftedNormal { sigmas, shift } => c.mid() + shift * h + rng.normal() * h / sigmas,
                };
                let dx = x - c.mid();
                sum[j] += dx;
                sum2[j] += dx * dx;
                g += sens[j] * x;
            }
            gaps.push(g);
        }
        let nf = n as f64;
        let gm = gaps.iter().sum::<f64>() / nf;
        let gv = gaps.iter().map(|g| (g - gm).powi(2)).sum::<f64>() / (nf - 1.0);
        let out = (st.lsl_mm.is_some() || st.usl_mm.is_some()).then(|| {
            gaps.iter()
                .filter(|&&g| st.lsl_mm.is_some_and(|l| g < l) || st.usl_mm.is_some_and(|u| g > u))
                .count()
        });
        let var_j: Vec<f64> = (0..m)
            .map(|j| {
                let mj = sum[j] / nf;
                (sum2[j] / nf - mj * mj) * nf / (nf - 1.0)
            })
            .collect();
        let tot: f64 = var_j.iter().zip(&sens).map(|(v, s)| s * s * v).sum();
        mc_pct = Some(var_j.iter().zip(&sens).map(|(v, s)| if tot > 0.0 { 100.0 * s * s * v / tot } else { 0.0 }).collect());
        gaps.sort_by(f64::total_cmp);
        Some(MonteCarlo {
            samples: n,
            seed: opt.seed,
            mean_mm: gm,
            sigma_mm: gv.sqrt(),
            min_mm: gaps[0],
            max_mm: gaps[n - 1],
            p00135_mm: quantile(&gaps, 0.00135),
            p99865_mm: quantile(&gaps, 0.99865),
            nonconforming: out,
            nonconforming_ppm: out.map(|k| k as f64 / nf * 1e6),
            nonconforming_ci95_ppm: out.map(|k| wilson(k, n)),
        })
    } else {
        None
    };
    let contributions = links
        .iter()
        .zip(&sens)
        .zip(&moments)
        .enumerate()
        .map(|(j, ((c, s), (m, sd)))| Contribution {
            id: c.id.clone(),
            name: c.name.clone(),
            sensitivity: *s,
            mean: *m,
            half_tolerance: c.half(),
            sigma: *sd,
            worst_case_pct: if wc_half > 0.0 { 100.0 * s.abs() * c.half() / wc_half } else { 0.0 },
            rss_pct: if var > 0.0 { 100.0 * (s * sd).powi(2) / var } else { 0.0 },
            monte_carlo_pct: mc_pct.as_ref().map(|p| p[j]),
        })
        .collect();
    Ok(Analysis {
        stackup_id: st.id.clone(),
        nominal_mm: nominal,
        lsl_mm: st.lsl_mm,
        usl_mm: st.usl_mm,
        worst_case,
        rss,
        monte_carlo,
        contributions,
    })
}
