//! The `si.*` and `pi.*` commands: one JSON parameter object in, one JSON result out, each
//! with a JSON Schema generated from its parameter type and a runnable example.

use crate::channel::{Block, FreqChain, impulse_from_sparams, convolve};
use crate::eye::{self, Prbs};
use crate::math::{linspace, logspace};
use crate::pdn::{self, DcPlane, DecapRequest, Pdn};
use crate::rules::{self, RulesInput};
use crate::sparams::{self, SParams, SParamsJson, db};
use crate::tline::{CoupledSpec, LineSpec};
use crate::touchstone::{self, WriteOptions};
use crate::transient::{self, Chain, Segment, Stimulus, Termination};
use schemars::JsonSchema;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// A command as front ends list it.
#[derive(Clone, Debug, Serialize)]
pub struct CommandSpec {
    pub id: &'static str,
    pub summary: &'static str,
    /// JSON Schema of the parameter object.
    pub schema: Value,
    /// Parameters that run as they are.
    pub example: Value,
}

/// Frequency sweep.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Sweep {
    #[serde(default = "d_f0")]
    pub f_start: f64,
    #[serde(default = "d_f1")]
    pub f_stop: f64,
    #[serde(default = "d_pts")]
    pub points: usize,
    /// Log spacing (otherwise linear).
    #[serde(default = "d_true")]
    pub log: bool,
}

fn d_f0() -> f64 {
    10e6
}
fn d_f1() -> f64 {
    20e9
}
fn d_pts() -> usize {
    201
}
fn d_true() -> bool {
    true
}
fn d_z() -> f64 {
    50.0
}

impl Default for Sweep {
    fn default() -> Self {
        Sweep { f_start: d_f0(), f_stop: d_f1(), points: d_pts(), log: true }
    }
}

impl Sweep {
    fn freqs(&self) -> Result<Vec<f64>, String> {
        if !(self.f_stop > self.f_start && self.f_start >= 0.0) || self.points < 2 || self.points > 100_000 {
            return Err("sweep needs 0 <= f_start < f_stop and 2 to 100000 points".into());
        }
        if self.log {
            if self.f_start <= 0.0 {
                return Err("a log sweep needs f_start > 0".into());
            }
            Ok(logspace(self.f_start, self.f_stop, self.points))
        } else {
            Ok(linspace(self.f_start, self.f_stop, self.points))
        }
    }
}

/// `si.line` parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LineParams {
    pub line: LineSpec,
    #[serde(default)]
    pub sweep: Sweep,
    /// Port reference impedance, ohm.
    #[serde(default = "d_z")]
    pub z_ref: f64,
    /// Also return the sweep as Touchstone text.
    #[serde(default)]
    pub touchstone: Option<WriteOptions>,
}

/// `si.coupled` parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CoupledParams {
    pub pair: CoupledSpec,
    #[serde(default)]
    pub sweep: Sweep,
    #[serde(default = "d_z")]
    pub z_ref: f64,
    /// Rise time for the closed-form FEXT estimate, s.
    #[serde(default = "d_rise")]
    pub rise_time: f64,
    #[serde(default)]
    pub touchstone: Option<WriteOptions>,
}

fn d_rise() -> f64 {
    50e-12
}

/// Touchstone text and its port count.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TouchstoneIn {
    pub text: String,
    pub ports: usize,
}

impl TouchstoneIn {
    fn parse(&self) -> Result<SParams, String> {
        touchstone::read(&self.text, self.ports)
    }
}

/// `si.sparams.cascade` parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CascadeParams {
    /// Two-ports in order from port 1; all on one frequency grid and reference.
    pub networks: Vec<TouchstoneIn>,
    #[serde(default)]
    pub options: WriteOptions,
}

/// Target representation for `si.sparams.convert`.
#[derive(Clone, Copy, Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ConvertTo {
    Z,
    Y,
    /// Two-ports only.
    Abcd,
    /// Two-ports only, scattering transfer.
    T,
    /// Four-ports only, `[d1, d2, c1, c2]` with ports 1-2 on line A and 3-4 on line B.
    MixedMode,
    /// S again, with the reference in `z_new`.
    Renormalize,
}

/// `si.sparams.convert` parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ConvertParams {
    pub input: TouchstoneIn,
    pub to: ConvertTo,
    #[serde(default)]
    pub z_new: Option<f64>,
}

/// `si.sparams.check` parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CheckParams {
    pub input: TouchstoneIn,
    #[serde(default = "d_tol")]
    pub passivity_tol: f64,
    #[serde(default = "d_tol")]
    pub reciprocity_tol: f64,
    /// Acausal energy ratio allowed in each impulse response.
    #[serde(default = "d_ctol")]
    pub causality_tol: f64,
}

fn d_tol() -> f64 {
    1e-6
}
fn d_ctol() -> f64 {
    1e-3
}

/// `si.touchstone.write` parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WriteParams {
    pub sparams: SParamsJson,
    #[serde(default)]
    pub options: WriteOptions,
}

/// `si.transient` parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TransientParams {
    pub chain: Chain,
    pub stimulus: Stimulus,
    /// Edge time, 0 to 100 %, s.
    pub rise_time: f64,
    pub t_stop: f64,
    #[serde(default)]
    pub dt: Option<f64>,
}

/// A frequency-domain block.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum BlockIn {
    Line(LineSpec),
    /// A two-port, port 1 toward the source.
    Touchstone(TouchstoneIn),
}

/// A linear channel solved in the frequency domain (losses included).
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LinearChannel {
    /// Source resistance, ohm.
    pub rs: f64,
    pub blocks: Vec<BlockIn>,
    /// Load resistance to ground; absent means open.
    #[serde(default)]
    pub load_r: Option<f64>,
    #[serde(default)]
    pub load_c: f64,
}

impl LinearChannel {
    fn build(&self) -> Result<FreqChain, String> {
        if self.rs < 0.0 || self.blocks.is_empty() {
            return Err("channel needs rs >= 0 and at least one block".into());
        }
        let blocks = self
            .blocks
            .iter()
            .map(|b| match b {
                BlockIn::Line(l) => l.validate().map(|_| Block::Line(l.clone())),
                BlockIn::Touchstone(t) => t.parse().map(Block::Network),
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(FreqChain { rs: self.rs, blocks, load_r: self.load_r, load_c: self.load_c })
    }
}

/// `si.channel.step` parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ChannelStepParams {
    pub channel: LinearChannel,
    pub rise_time: f64,
    pub t_stop: f64,
    pub dt: f64,
}

/// `si.tdr` parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TdrParams {
    /// Lines from the instrument outward.
    pub lines: Vec<LineSpec>,
    /// Instrument impedance, ohm.
    #[serde(default = "d_z")]
    pub z_ref: f64,
    #[serde(default)]
    pub termination: Termination,
    #[serde(default = "d_tdr_rise")]
    pub rise_time: f64,
    /// Defaults to four round trips of the whole chain.
    #[serde(default)]
    pub t_stop: Option<f64>,
    #[serde(default)]
    pub dt: Option<f64>,
}

fn d_tdr_rise() -> f64 {
    35e-12
}

/// Channel for `si.eye`.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum EyeChannel {
    /// Lossless segments, any driver (IBIS included), method of characteristics.
    Transient(Chain),
    /// Lossy lines and S-parameter blocks, linear source, superposition of step responses.
    Linear(LinearChannel),
}

/// `si.eye` parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EyeParams {
    pub channel: EyeChannel,
    /// Bit rate, bit/s.
    pub bit_rate: f64,
    #[serde(default = "d_prbs")]
    pub prbs: Prbs,
    /// Number of bits; defaults to two PRBS7 periods (254) or 512 for longer patterns.
    #[serde(default)]
    pub bits: Option<usize>,
    #[serde(default = "d_eye_rise")]
    pub rise_time: f64,
    /// Source levels for a linear channel, V (a transient chain takes them from its driver).
    #[serde(default)]
    pub v_low: f64,
    #[serde(default = "d_one")]
    pub v_high: f64,
    #[serde(default = "d_spu")]
    pub samples_per_ui: usize,
    #[serde(default = "d_skip")]
    pub skip_bits: usize,
    #[serde(default)]
    pub threshold: Option<f64>,
    /// Traces returned for plotting (0 for none).
    #[serde(default = "d_traces")]
    pub max_traces: usize,
}

fn d_prbs() -> Prbs {
    Prbs::Prbs7
}
fn d_eye_rise() -> f64 {
    30e-12
}
fn d_one() -> f64 {
    1.0
}
fn d_spu() -> usize {
    32
}
fn d_skip() -> usize {
    16
}
fn d_traces() -> usize {
    200
}

/// `si.impulse` parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ImpulseParams {
    pub input: TouchstoneIn,
    /// Output port, 1-based.
    pub out_port: usize,
    /// Input port, 1-based.
    pub in_port: usize,
    pub dt: f64,
    /// Samples, a power of two.
    #[serde(default = "d_n")]
    pub n: usize,
    /// Signal sampled at `dt` to convolve with the impulse response.
    #[serde(default)]
    pub signal: Option<Vec<f64>>,
    #[serde(default = "d_ctol")]
    pub causality_tol: f64,
}

fn d_n() -> usize {
    4096
}

/// `pi.impedance` parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PdnParams {
    pub pdn: Pdn,
    #[serde(default = "pdn_sweep")]
    pub sweep: Sweep,
    #[serde(default)]
    pub target: Option<f64>,
}

fn pdn_sweep() -> Sweep {
    Sweep { f_start: 1e3, f_stop: 1e9, points: 301, log: true }
}

/// `pi.target` parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TargetParams {
    /// Rail voltage, V.
    pub voltage: f64,
    /// Allowed ripple as a fraction (0.03 for 3 %).
    pub ripple: f64,
    /// Transient current step, A.
    pub i_step: f64,
}

fn schema_of<T: JsonSchema>() -> Value {
    serde_json::to_value(schemars::schema_for!(T)).unwrap_or(Value::Null)
}

fn spec<T: JsonSchema>(id: &'static str, summary: &'static str, example: Value) -> CommandSpec {
    CommandSpec { id, summary, schema: schema_of::<T>(), example }
}

const DEMO_LINE: &str = r#"{"z0": 50, "delay_per_m": 6.7e-9, "length": 0.1,
  "conductor": {"r_dc": 3.4, "r_ac_1ghz": 20},
  "dielectric": {"df": 0.02}}"#;

fn demo_line() -> Value {
    serde_json::from_str(DEMO_LINE).unwrap_or(Value::Null)
}

fn demo_s2p() -> String {
    let l = LineSpec::lossless(50.0, 6.7e-9, 0.05);
    touchstone::write(&l.sparams(&linspace(1e8, 2e10, 200), 50.0), &WriteOptions::default())
}

/// Every command.
pub fn commands() -> Vec<CommandSpec> {
    let s2p = demo_s2p();
    vec![
        spec::<LineParams>(
            "si.line",
            "Lossy line: RLGC per frequency (skin effect, causal dielectric), S parameters, insertion and return loss.",
            json!({"line": demo_line(), "sweep": {"f_start": 1e7, "f_stop": 2e10, "points": 21}}),
        ),
        spec::<CoupledParams>(
            "si.coupled",
            "Coupled pair by even and odd modes: 4-port S parameters, NEXT and FEXT, differential impedance, mixed-mode Sdd21.",
            json!({"pair": {"z_even": 60, "z_odd": 42, "delay_even_per_m": 7.0e-9, "delay_odd_per_m": 6.6e-9, "length": 0.1},
                   "sweep": {"f_start": 1e7, "f_stop": 2e10, "points": 21}}),
        ),
        spec::<CascadeParams>(
            "si.sparams.cascade",
            "Cascades two-port Touchstone networks (T parameters) and returns S and Touchstone text.",
            json!({"networks": [{"text": s2p, "ports": 2}, {"text": s2p, "ports": 2}]}),
        ),
        spec::<ConvertParams>(
            "si.sparams.convert",
            "Converts S parameters to Z, Y, ABCD, T, mixed mode, or renormalises them.",
            json!({"input": {"text": s2p, "ports": 2}, "to": "abcd"}),
        ),
        spec::<CheckParams>(
            "si.sparams.check",
            "Passivity (largest singular value), reciprocity and causality of every impulse response.",
            json!({"input": {"text": s2p, "ports": 2}}),
        ),
        spec::<WriteParams>(
            "si.touchstone.write",
            "Writes S parameters as Touchstone text (RI and Hz read back bit for bit).",
            json!({"sparams": {"z0": 50, "ports": 1, "freqs": [1e9], "s": [[[0.1, -0.2]]]}}),
        ),
        spec::<TransientParams>(
            "si.transient",
            "Driver (resistive or simplified IBIS), lossless segments and termination in the time domain: near and far waveforms, overshoot, ringback, settling.",
            json!({"chain": {"driver": {"kind": "resistive", "r": 25}, "segments": [{"z0": 50, "delay": 1e-9}], "termination": {"r": 100}},
                   "stimulus": {"kind": "step", "delay": 0.2e-9}, "rise_time": 100e-12, "t_stop": 8e-9}),
        ),
        spec::<ChannelStepParams>(
            "si.channel.step",
            "Step response of a lossy channel (lines and Touchstone blocks) by inverse FFT, with a causality measure.",
            json!({"channel": {"rs": 50, "blocks": [{"line": demo_line()}], "load_r": 50}, "rise_time": 50e-12, "t_stop": 3e-9, "dt": 5e-12}),
        ),
        spec::<TdrParams>(
            "si.tdr",
            "TDR of a chain of lines: near-end voltage and impedance profile against round-trip time.",
            json!({"lines": [{"z0": 50, "delay_per_m": 6.7e-9, "length": 0.05}, {"z0": 75, "delay_per_m": 6.7e-9, "length": 0.03},
                             {"z0": 50, "delay_per_m": 6.7e-9, "length": 0.05}], "termination": {"r": 50}}),
        ),
        spec::<EyeParams>(
            "si.eye",
            "Eye diagram on a PRBS: vertical and horizontal opening, deterministic jitter, plotting traces.",
            json!({"channel": {"linear": {"rs": 50, "blocks": [{"line": demo_line()}], "load_r": 50}}, "bit_rate": 10e9, "max_traces": 20}),
        ),
        spec::<ImpulseParams>(
            "si.impulse",
            "Impulse and step response of one S-parameter term, causality, optional convolution with a signal.",
            json!({"input": {"text": s2p, "ports": 2}, "out_port": 2, "in_port": 1, "dt": 10e-12, "n": 1024}),
        ),
        spec::<RulesInput>(
            "si.rules",
            "High-speed budgets: unterminated length for the rise time, via stub resonance, pair skew; DRC findings.",
            json!({"nets": [{"net": "CLK", "length": 0.05, "delay_per_m": 6e-9, "rise_time": 600e-12}],
                   "vias": [{"net": "TX0_P", "stub_length": 1.5e-3, "er": 3.8, "data_rate": 25e9}],
                   "pairs": [{"pair": "USB_D", "length_p": 0.1, "length_n": 0.1012, "delay_per_m": 6e-9, "data_rate": 5e9}]}),
        ),
        spec::<PdnParams>(
            "pi.impedance",
            "PDN impedance over frequency: regulator, plane pair, decoupling capacitors with ESR, ESL and mounting.",
            json!({"pdn": {"vrm": {"r": 0.002, "l": 20e-9}, "plane": {"area": 0.004, "separation": 100e-6, "er": 4.2},
                           "caps": [{"name": "100n 0402", "c": 100e-9, "esr": 0.02, "esl": 0.4e-9, "mount_l": 0.6e-9, "count": 10}]},
                   "target": 0.03}),
        ),
        spec::<TargetParams>(
            "pi.target",
            "Target impedance from rail voltage, allowed ripple and current step.",
            json!({"voltage": 1.0, "ripple": 0.03, "i_step": 2.0}),
        ),
        spec::<DecapRequest>(
            "pi.decap_select",
            "Chooses decoupling capacitors from a library to keep the PDN under the target impedance over a band.",
            json!({"base": {"vrm": {"r": 0.002, "l": 20e-9}}, "target": 0.03, "f_lo": 1e4, "f_hi": 1e8, "points": 120,
                   "library": [{"name": "10u 0805", "c": 10e-6, "esr": 0.005, "esl": 0.8e-9, "mount_l": 0.5e-9},
                               {"name": "1u 0402", "c": 1e-6, "esr": 0.01, "esl": 0.4e-9, "mount_l": 0.5e-9},
                               {"name": "100n 0201", "c": 100e-9, "esr": 0.03, "esl": 0.25e-9, "mount_l": 0.4e-9}]}),
        ),
        spec::<DcPlane>(
            "pi.dc_drop",
            "DC drop of a meshed plane from its sheet resistance: voltage map, worst drop, current density.",
            json!({"nx": 20, "ny": 10, "dx": 1e-3, "dy": 1e-3, "sheet_r": 0.5e-3,
                   "sources": [{"x": 0, "y": 5, "v": 1.0}], "loads": [{"x": 19, "y": 5, "i": 3.0}],
                   "voids": [{"x0": 8, "y0": 0, "x1": 9, "y1": 6}]}),
        ),
    ]
}

/// Runs command `id` on its JSON parameters.
pub fn run(id: &str, params: Value) -> Result<Value, String> {
    match id {
        "si.line" => exec(params, si_line),
        "si.coupled" => exec(params, si_coupled),
        "si.sparams.cascade" => exec(params, si_cascade),
        "si.sparams.convert" => exec(params, si_convert),
        "si.sparams.check" => exec(params, si_check),
        "si.touchstone.write" => exec(params, |p: WriteParams| {
            let sp = SParams::from_json(&p.sparams)?;
            Ok(json!({"text": touchstone::write(&sp, &p.options)}))
        }),
        "si.transient" => exec(params, si_transient),
        "si.channel.step" => exec(params, |p: ChannelStepParams| {
            let ch = p.channel.build()?;
            let r = ch.ramp_response(p.rise_time, p.dt, p.t_stop)?;
            Ok(json!({"response": r, "far_summary": transient::step_summary(&r.far, r.dt)}))
        }),
        "si.tdr" => exec(params, |p: TdrParams| tdr(&p).map(|t| json!(t))),
        "si.eye" => exec(params, |p: EyeParams| eye_run(&p).map(|e| json!(e))),
        "si.impulse" => exec(params, si_impulse),
        "si.rules" => exec(params, |p: RulesInput| rules::check(&p).map(|r| json!(r))),
        "pi.impedance" => exec(params, pi_impedance),
        "pi.target" => exec(params, |p: TargetParams| {
            if !(p.voltage > 0.0 && p.ripple > 0.0 && p.i_step > 0.0) {
                return Err("voltage, ripple and i_step must be positive".into());
            }
            Ok(json!({"target": pdn::target_impedance(p.voltage, p.ripple, p.i_step)}))
        }),
        "pi.decap_select" => exec(params, |p: DecapRequest| pdn::choose_decaps(&p).map(|r| json!(r))),
        "pi.dc_drop" => exec(params, |p: DcPlane| p.solve().map(|r| json!(r))),
        other => Err(format!("unknown command `{other}`")),
    }
}

fn exec<P: DeserializeOwned>(params: Value, f: impl FnOnce(P) -> Result<Value, String>) -> Result<Value, String> {
    let p: P = serde_json::from_value(params).map_err(|e| format!("bad parameters: {e}"))?;
    f(p)
}

/// JSON text of a result (finite floats round-trip exactly with `float_roundtrip`).
pub fn to_json(v: &Value) -> String {
    serde_json::to_string(v).unwrap_or_else(|_| "null".into())
}

fn si_line(p: LineParams) -> Result<Value, String> {
    p.line.validate()?;
    let freqs = p.sweep.freqs()?;
    let sp = p.line.sparams(&freqs, p.z_ref);
    let rlgc: Vec<_> = freqs.iter().map(|&f| p.line.rlgc(f)).collect();
    let mut out = json!({
        "rlgc": rlgc,
        "s21_db": sp.trace(1, 0).iter().map(|c| db(*c)).collect::<Vec<_>>(),
        "s11_db": sp.trace(0, 0).iter().map(|c| db(*c)).collect::<Vec<_>>(),
        "delay": p.line.delay(),
        "sparams": sp.to_json(),
    });
    if let Some(o) = &p.touchstone {
        out["touchstone"] = json!(touchstone::write(&sp, o));
    }
    Ok(out)
}

fn si_coupled(p: CoupledParams) -> Result<Value, String> {
    p.pair.validate()?;
    let freqs = p.sweep.freqs()?;
    let sp = p.pair.sparams(&freqs, p.z_ref);
    let sdd21: Vec<f64> = sp.data.iter().map(|m| db(sparams::mixed_mode(m).get(1, 0))).collect();
    let mut out = json!({
        "estimate": p.pair.crosstalk(p.rise_time),
        "next_db": sp.trace(2, 0).iter().map(|c| db(*c)).collect::<Vec<_>>(),
        "fext_db": sp.trace(3, 0).iter().map(|c| db(*c)).collect::<Vec<_>>(),
        "thru_db": sp.trace(1, 0).iter().map(|c| db(*c)).collect::<Vec<_>>(),
        "sdd21_db": sdd21,
        "sparams": sp.to_json(),
    });
    if let Some(o) = &p.touchstone {
        out["touchstone"] = json!(touchstone::write(&sp, o));
    }
    Ok(out)
}

fn si_cascade(p: CascadeParams) -> Result<Value, String> {
    let nets = p.networks.iter().map(TouchstoneIn::parse).collect::<Result<Vec<_>, _>>()?;
    let sp = sparams::cascade(&nets)?;
    Ok(json!({"sparams": sp.to_json(), "touchstone": touchstone::write(&sp, &p.options)}))
}

fn mats(freqs: &[f64], m: &[crate::math::CMat]) -> Value {
    json!({
        "freqs": freqs,
        "matrices": m.iter().map(|x| x.data.iter().map(|c| [c.re, c.im]).collect::<Vec<_>>()).collect::<Vec<_>>(),
    })
}

fn si_convert(p: ConvertParams) -> Result<Value, String> {
    let sp = p.input.parse()?;
    let at = |f: &f64| format!("at {f} Hz");
    let out: Vec<crate::math::CMat> = match p.to {
        ConvertTo::Renormalize => {
            let z = p.z_new.ok_or("renormalize needs z_new")?;
            return Ok(json!({"sparams": sp.renormalize(z)?.to_json()}));
        }
        ConvertTo::Z => sp.freqs.iter().zip(&sp.data).map(|(f, m)| sparams::s_to_z(m, sp.z0).ok_or_else(|| format!("no Z {}", at(f)))).collect::<Result<_, _>>()?,
        ConvertTo::Y => sp.freqs.iter().zip(&sp.data).map(|(f, m)| sparams::s_to_y(m, sp.z0).ok_or_else(|| format!("no Y {}", at(f)))).collect::<Result<_, _>>()?,
        ConvertTo::Abcd | ConvertTo::T => {
            if sp.ports != 2 {
                return Err("ABCD and T need a two-port".into());
            }
            sp.freqs
                .iter()
                .zip(&sp.data)
                .map(|(f, m)| {
                    let r = if matches!(p.to, ConvertTo::Abcd) { sparams::s_to_abcd(m, sp.z0) } else { sparams::s_to_t(m) };
                    r.ok_or_else(|| format!("no transmission {}", at(f)))
                })
                .collect::<Result<_, _>>()?
        }
        ConvertTo::MixedMode => {
            if sp.ports != 4 {
                return Err("mixed mode needs a four-port".into());
            }
            sp.data.iter().map(sparams::mixed_mode).collect()
        }
    };
    Ok(mats(&sp.freqs, &out))
}

fn si_check(p: CheckParams) -> Result<Value, String> {
    let sp = p.input.parse()?;
    let fmax = *sp.freqs.last().ok_or("no data")?;
    // Sample at four points per period of the top frequency, over a long enough window.
    let dt = 1.0 / (4.0 * fmax);
    let df_data = sp.freqs.windows(2).map(|w| w[1] - w[0]).fold(f64::INFINITY, f64::min);
    let n = ((1.0 / (df_data.max(fmax / 65536.0) * dt)).ceil() as usize).next_power_of_two().clamp(1024, 1 << 17);
    let mut terms = Vec::new();
    for i in 0..sp.ports {
        for j in 0..sp.ports {
            let imp = impulse_from_sparams(&sp, i, j, dt, n, p.causality_tol)?;
            terms.push(json!({"term": format!("S{}{}", i + 1, j + 1), "causality": imp.causality}));
        }
    }
    let pas = sp.passivity(p.passivity_tol);
    let rec = sp.reciprocity(p.reciprocity_tol);
    let causal = terms.iter().all(|t| t["causality"]["causal"].as_bool().unwrap_or(false));
    Ok(json!({"passivity": pas, "reciprocity": rec, "causal": causal, "terms": terms, "ok": pas.ok && causal}))
}

fn si_transient(p: TransientParams) -> Result<Value, String> {
    let w = p.chain.simulate(&p.stimulus, p.rise_time, p.t_stop, p.dt)?;
    let z_first = p.chain.segments[0].z0;
    let z_last = p.chain.segments[p.chain.segments.len() - 1].z0;
    let gs = match &p.chain.driver {
        transient::Driver::Resistive { r, .. } => Some(transient::gamma(*r, z_first)),
        transient::Driver::Ibis { .. } => None,
    };
    let gl = transient::gamma(p.chain.termination.r.unwrap_or(f64::INFINITY), z_last);
    Ok(json!({
        "waveforms": w,
        "near_summary": transient::step_summary(&w.near, w.dt),
        "far_summary": transient::step_summary(&w.far, w.dt),
        "gamma_source": gs,
        "gamma_load": gl,
    }))
}

/// TDR result.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Tdr {
    /// `method_of_characteristics` for lossless lines, `frequency_domain` otherwise.
    pub method: String,
    pub dt: f64,
    pub near: Vec<f64>,
    /// Impedance seen at each round-trip time, ohm (`z_ref` during the launch edge).
    pub impedance: Vec<f64>,
}

/// TDR of a chain of lines through `z_ref`, with a 1 V source step (0.5 V incident).
pub fn tdr(p: &TdrParams) -> Result<Tdr, String> {
    if p.lines.is_empty() {
        return Err("TDR needs at least one line".into());
    }
    for l in &p.lines {
        l.validate()?;
    }
    let total: f64 = p.lines.iter().map(LineSpec::delay).sum();
    let t_stop = p.t_stop.unwrap_or(4.0 * 2.0 * total + 5.0 * p.rise_time);
    let lossless = p.lines.iter().all(|l| l.dielectric.is_none() && l.conductor.r_dc == 0.0 && l.conductor.r_ac_1ghz == 0.0);
    let (method, dt, near) = if lossless {
        let chain = Chain {
            driver: transient::Driver::Resistive { r: p.z_ref, v_low: 0.0, v_high: 1.0 },
            segments: p.lines.iter().map(|l| Segment { z0: l.z0, delay: l.delay() }).collect(),
            termination: p.termination.clone(),
        };
        let w = chain.simulate(&Stimulus::Step { delay: 0.0 }, p.rise_time, t_stop, p.dt)?;
        ("method_of_characteristics", w.dt, w.near)
    } else {
        if p.termination.vtt != 0.0 {
            return Err("a lossy TDR takes a termination to ground (vtt = 0)".into());
        }
        let ch = FreqChain {
            rs: p.z_ref,
            blocks: p.lines.iter().cloned().map(Block::Line).collect(),
            load_r: p.termination.r,
            load_c: p.termination.c,
        };
        let dt = p.dt.unwrap_or(p.rise_time / 10.0);
        let r = ch.ramp_response(p.rise_time, dt, t_stop)?;
        ("frequency_domain", r.dt, r.near)
    };
    let mut impedance = transient::tdr_impedance(&near, 1.0, p.z_ref);
    // Until the edge is fully launched the ratio means nothing: show the instrument.
    let launch = ((p.rise_time / dt).ceil() as usize).min(impedance.len());
    impedance[..launch].fill(p.z_ref);
    Ok(Tdr { method: method.into(), dt, near, impedance })
}

/// Runs an eye simulation.
pub fn eye_run(p: &EyeParams) -> Result<eye::Eye, String> {
    if p.bit_rate.is_nan() || p.bit_rate <= 0.0 || p.samples_per_ui < 4 {
        return Err("need bit_rate > 0 and samples_per_ui >= 4".into());
    }
    let ui = 1.0 / p.bit_rate;
    let nbits = p.bits.unwrap_or(if p.prbs == Prbs::Prbs7 { 254 } else { 512 }).clamp(p.skip_bits + 8, 100_000);
    let bits = p.prbs.bits(nbits);
    let dt = ui / p.samples_per_ui as f64;
    match &p.channel {
        EyeChannel::Transient(chain) => {
            let stim = Stimulus::Bits { bits: bits.clone(), ui, delay: 0.0 };
            let delay: f64 = chain.segments.iter().map(|s| s.delay).sum();
            let t_stop = nbits as f64 * ui + 4.0 * delay;
            let w = chain.simulate(&stim, p.rise_time, t_stop, Some(dt))?;
            eye::analyze(&w.far, w.dt, &bits, ui, p.skip_bits, p.threshold, p.max_traces)
        }
        EyeChannel::Linear(lc) => {
            let ch = lc.build()?;
            let delay: f64 = ch.blocks.iter().map(|b| match b { Block::Line(l) => l.delay(), Block::Network(_) => 0.0 }).sum();
            let span = (delay * 3.0 + 64.0 * ui).max(32.0 * ui);
            let r = ch.ramp_response(p.rise_time, dt, span)?;
            let wave = eye::synthesize(&r.far, dt, &bits, ui, p.v_low, p.v_high);
            eye::analyze(&wave, dt, &bits, ui, p.skip_bits, p.threshold, p.max_traces)
        }
    }
}

fn si_impulse(p: ImpulseParams) -> Result<Value, String> {
    let sp = p.input.parse()?;
    if p.out_port == 0 || p.in_port == 0 {
        return Err("ports are 1-based".into());
    }
    let imp = impulse_from_sparams(&sp, p.out_port - 1, p.in_port - 1, p.dt, p.n, p.causality_tol)?;
    let output = p.signal.as_ref().map(|x| convolve(&imp.h, x));
    Ok(json!({"impulse": imp, "output": output}))
}

fn pi_impedance(p: PdnParams) -> Result<Value, String> {
    let freqs = p.sweep.freqs()?;
    let z: Vec<_> = freqs.iter().map(|&f| p.pdn.z(f)).collect();
    let mag: Vec<f64> = z.iter().map(|c| c.abs()).collect();
    let (wi, wz) = mag.iter().enumerate().fold((0, 0.0), |a, (i, v)| if *v > a.1 { (i, *v) } else { a });
    let srf: Vec<Value> = p.pdn.caps.iter().map(|c| json!({"name": c.name, "srf": c.srf()})).collect();
    Ok(json!({
        "freqs": freqs,
        "z": mag,
        "phase_deg": z.iter().map(|c| c.arg().to_degrees()).collect::<Vec<_>>(),
        "max_z": wz,
        "max_z_freq": freqs[wi],
        "plane_capacitance": p.pdn.plane.as_ref().map(|pl| pl.capacitance()),
        "capacitor_srf": srf,
        "target": p.target,
        "pass": p.target.map(|t| wz <= t),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_example_runs_and_has_a_schema() {
        for c in commands() {
            assert!(c.schema.is_object(), "{} schema", c.id);
            assert!(c.id.starts_with("si.") || c.id.starts_with("pi."));
            let out = run(c.id, c.example.clone()).unwrap_or_else(|e| panic!("{}: {e}", c.id));
            let text = to_json(&out);
            let back: Value = serde_json::from_str(&text).unwrap();
            assert_eq!(back, out, "{} JSON round trip", c.id);
        }
    }

    #[test]
    fn unknown_fields_and_commands_are_refused() {
        assert!(run("si.nope", json!({})).is_err());
        let e = run("pi.target", json!({"voltage": 1, "ripple": 0.05, "i_step": 1, "extra": 2})).unwrap_err();
        assert!(e.contains("extra"), "{e}");
    }
}
