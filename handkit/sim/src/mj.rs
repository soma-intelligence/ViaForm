//! MuJoCo cross-check engine: the same scene exported by viaform-mujoco (MJCF from the phys
//! model) and run through the same controller and hand link.

use std::sync::Arc;

use viaform_kin::math::Iso3;
use viaform_mujoco::world::MjWorld;
use viaform_phys::world::ExtForce;

use crate::catch::{DirectHand, Engine, EpisodeCfg, Kinematics, Outcome, Policy, run_on, setup};
use crate::net::Net;
use crate::spec::HandSpec;

impl Engine for MjWorld {
    fn t(&self) -> f64 {
        self.t
    }
    fn q(&self) -> Vec<f64> {
        MjWorld::q(self)
    }
    fn v(&self) -> Vec<f64> {
        MjWorld::v(self)
    }
    fn set_control(&mut self, a: usize, x: f64) {
        MjWorld::set_control(self, a, x)
    }
    fn set_ext(&mut self, e: Vec<ExtForce>) {
        self.ext = e;
    }
    fn step(&mut self) -> Result<(), String> {
        MjWorld::step(self).map_err(|e| e.to_string())
    }
    fn contacts(&self) -> Vec<(usize, usize, f64)> {
        MjWorld::contacts(self)
            .iter()
            .map(|c| (c.b1, c.b2, (c.f[0] * c.n[0] + c.f[1] * c.n[1] + c.f[2] * c.n[2]).abs()))
            .collect()
    }
    fn effort(&self, a: usize) -> f64 {
        self.effort[a]
    }
    fn poses(&mut self) -> Vec<Iso3> {
        let n = self.nlinks();
        let mut f = vec![0.0; 7 * n];
        self.poses_flat(&mut f);
        (0..n).map(|l| viaform_kin::math::pose_from7(&f[7 * l..7 * l + 7].try_into().unwrap())).collect()
    }
}

/// Contact settings of the MuJoCo twin (handkit-sim side; the exporter's defaults are kept for
/// every other use). The exporter writes MuJoCo's default contact `solref` (0.02 s time
/// constant), ten times softer than phys's ball contact: a grasped ball sinks into the
/// fingers and squeezes out after the first hold. The twin instead uses phys's own contact
/// time scale (`max(2 dt, dissipation)`), a hard impedance, and `impratio` so the elliptic
/// friction cone is as stiff as phys's.
#[derive(Clone, Copy, Debug, serde::Serialize)]
pub struct MjTuning {
    /// Contact `solref` time constant, s (None = exporter default).
    pub timeconst: Option<f64>,
    pub dampratio: f64,
    /// Contact `solimp` (dmin, dmax, width, m).
    pub solimp: Option<[f64; 3]>,
    pub impratio: Option<f64>,
    pub condim: u8,
    /// Contact classes (design-rules H5, after DEX-EE): pairs with a TPU pad hull get
    /// condim 6 (torsional and rolling friction 0.005 / 0.0001), PETG pairs condim 4.
    pub classes: bool,
}

impl MjTuning {
    /// The exporter's settings, untouched.
    pub const EXPORTER: MjTuning = MjTuning { timeconst: None, dampratio: 1.0, solimp: None, impratio: None, condim: 3, classes: false };
    /// Matched to phys's contact (see the struct note).
    pub fn matched(dt: f64, dissipation: f64) -> MjTuning {
        MjTuning { timeconst: Some((2.0 * dt).max(dissipation)), dampratio: 1.0, solimp: Some([0.95, 0.99, 0.001]), impratio: Some(10.0), condim: 3, classes: true }
    }
    /// From `HK_MJ` ("exporter" or "matched", default matched).
    pub fn from_env(dt: f64, dissipation: f64) -> MjTuning {
        match std::env::var("HK_MJ").as_deref() {
            Ok("exporter") => MjTuning::EXPORTER,
            _ => MjTuning::matched(dt, dissipation),
        }
    }
}

/// Applies `t` to an exported MJCF: every contact `<pair>` and the `<option>` line.
pub fn tune_xml(xml: &str, t: &MjTuning) -> String {
    let mut out = String::with_capacity(xml.len() + 4096);
    for line in xml.lines() {
        let mut l = line.to_string();
        if l.trim_start().starts_with("<pair ") {
            if let Some(tc) = t.timeconst {
                if let Some(a) = l.find("solref=\"") {
                    let b = a + 8 + l[a + 8..].find('"').unwrap();
                    l.replace_range(a..=b, &format!("solref=\"{tc} {}\"", t.dampratio));
                }
            }
            if let Some([d0, d1, w]) = t.solimp {
                l = l.replace("/>", &format!(" solimp=\"{d0} {d1} {w} 0.5 2\"/>"));
            }
            if t.classes {
                let pad = l.contains("padhull");
                let c = if pad { 6 } else { 4 };
                l = l.replace("condim=\"3\"", &format!("condim=\"{c}\""));
                if pad {
                    // Torsional and rolling friction of the pad class (5 entries for condim 6).
                    if let Some(a) = l.find("friction=\"") {
                        let b = a + 10 + l[a + 10..].find('"').unwrap();
                        let mu: f64 = l[a + 10..b].split_whitespace().next().and_then(|x| x.parse().ok()).unwrap_or(1.0);
                        l.replace_range(a..=b, &format!("friction=\"{mu} {mu} 0.005 0.0001 0.0001\""));
                    }
                }
            } else {
                l = l.replace("condim=\"3\"", &format!("condim=\"{}\"", t.condim));
            }
        } else if l.trim_start().starts_with("<option ") {
            if let Some(r) = t.impratio {
                l = l.replace("cone=\"elliptic\"", &format!("cone=\"elliptic\" impratio=\"{r}\""));
            }
        }
        out.push_str(&l);
        out.push('\n');
    }
    out
}

/// The MuJoCo twin of a phys world with the contact tuning applied.
pub fn twin(w: &viaform_phys::World, t: &MjTuning) -> Result<MjWorld, String> {
    let mut mj = MjWorld::from_phys(w).map_err(|e| e.to_string())?;
    if t.timeconst.is_some() || t.solimp.is_some() || t.impratio.is_some() || t.condim != 3 || t.classes {
        let xml = tune_xml(&mj.xml, t);
        mj.sim = viaform_mujoco::sim::Sim::from_xml(&xml)?;
        mj.xml = xml;
        mj.set_q(&w.q).map_err(|e| e.to_string())?;
        mj.set_v(&w.v).map_err(|e| e.to_string())?;
        mj.sim.set_time(w.t);
        mj.sim.forward();
    }
    Ok(mj)
}

/// One catch episode on MuJoCo (direct hand link).
pub fn run_episode_mj(spec: &HandSpec, kin: &Arc<Kinematics>, pol: &Policy, net: Option<Arc<Net>>, cfg: &EpisodeCfg) -> Result<Outcome, String> {
    let (b, w, th, ball) = setup(spec, kin, cfg);
    let tuning = MjTuning::from_env(w.settings.dt, b.phys.contact.dissipation);
    let mut mj = twin(&w, &tuning)?;
    let mut hand = DirectHand::new(cfg.dr.servo_temp_c);
    Ok(run_on(&mut mj, &b, &th, &ball, kin, pol, net, &mut hand, cfg, None))
}
