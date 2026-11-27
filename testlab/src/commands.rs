//! The `test.*` commands: JSON in, JSON out, each with a published JSON Schema for its input and
//! its output. [`run`] checks the input against the schema before doing anything, so errors name
//! the offending field.
//!
//! | Command | Does |
//! |---|---|
//! | `test.ingest` | reads a WAV, finds the hits, rates each one |
//! | `test.identify` | natural frequencies and damping ratios, averaged over the hits |
//! | `test.calibrate` | recalibrates a model on measured modes and deflections (LM + Laplace) |
//! | `test.apply` | turns a calibration into a project material (with its undo) |
//! | `test.record` | writes a `viaform.measure/1` record (`modal_test` or `deflection_test`) |
//!
//! Stateless: a session id is a content hash, and the WAV path is given again to `test.identify`.
//! Storage in the `.viaform` file and long-running jobs belong to the core.

use std::fmt;

use serde::Deserialize;
use serde_json::{Value, json};
use viaform_measure::{DeflectionMethod, Excitation, SupportKind};

use crate::astm;
use crate::record::{self, DeflectionReading, InstrumentSpec, ModalInput, RawAudio, RecordMeta};
use crate::schema::{self, *};
use crate::signal::{self, Identification, IdentifiedMode, IdentifyOptions, hits, wav};
use crate::update::beam::{BeamModel, BeamSupport};
use crate::update::{self, CalibrationRequest, ForwardModel};

/// Every command, in the order of a workflow.
pub const COMMANDS: [&str; 5] = [
    "test.ingest",
    "test.identify",
    "test.calibrate",
    "test.apply",
    "test.record",
];

/// A failed command: a message, and the schema violations when the input was malformed.
#[derive(Debug, Clone, PartialEq)]
pub struct CommandError {
    pub message: String,
    pub details: Vec<String>,
}

impl CommandError {
    fn new(message: impl Into<String>) -> Self {
        CommandError {
            message: message.into(),
            details: Vec::new(),
        }
    }

    /// `{"error": message, "details": [...]}`.
    pub fn to_json(&self) -> Value {
        json!({"error": self.message, "details": self.details})
    }
}

impl fmt::Display for CommandError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)?;
        for d in &self.details {
            write!(f, "\n  {d}")?;
        }
        Ok(())
    }
}

impl std::error::Error for CommandError {}

impl From<String> for CommandError {
    fn from(s: String) -> Self {
        CommandError::new(s)
    }
}

/// Run one command.
pub fn run(id: &str, params: &Value) -> Result<Value, CommandError> {
    let s = schema(id).ok_or_else(|| {
        CommandError::new(format!(
            "unknown command `{id}` (known: {})",
            COMMANDS.join(", ")
        ))
    })?;
    let errs = schema::validate(&s["input"], params);
    if !errs.is_empty() {
        return Err(CommandError {
            message: format!("invalid parameters for `{id}`"),
            details: errs,
        });
    }
    match id {
        "test.ingest" => ingest(params),
        "test.identify" => identify(params),
        "test.calibrate" => calibrate(params),
        "test.apply" => apply(params),
        "test.record" => record_cmd(params),
        _ => unreachable!("every listed command has a handler"),
    }
}

fn parse<T: for<'de> Deserialize<'de>>(v: &Value, what: &str) -> Result<T, CommandError> {
    serde_json::from_value(v.clone()).map_err(|e| CommandError::new(format!("{what}: {e}")))
}

fn hex16(tagged: &str) -> &str {
    &tagged["sha256:".len().."sha256:".len() + 16]
}

// ---------------------------------------------------------------- ingest / identify

struct Loaded {
    wav: wav::Wav,
    samples: Vec<f64>,
    path: String,
    sha256: String,
    bytes: u64,
    channel: Option<usize>,
}

fn load(params: &Value) -> Result<Loaded, CommandError> {
    let path = params["wav"].as_str().unwrap_or_default().to_string();
    let bytes = std::fs::read(&path)
        .map_err(|e| CommandError::new(format!("cannot read `{path}`: {e}")))?;
    let w = wav::read(&bytes).map_err(|e| CommandError::new(format!("`{path}`: {e}")))?;
    let channel = params
        .get("channel")
        .and_then(Value::as_u64)
        .map(|c| c as usize);
    let samples = w
        .channel(channel)
        .map_err(|e| CommandError::new(e.to_string()))?;
    Ok(Loaded {
        sha256: record::sha256_tagged(&bytes),
        bytes: bytes.len() as u64,
        wav: w,
        samples,
        path,
        channel,
    })
}

fn session_id(l: &Loaded) -> String {
    let key = format!("{}|{:?}", l.sha256, l.channel);
    format!("ts-{}", hex16(&record::sha256_tagged(key.as_bytes())))
}

fn source_json(l: &Loaded) -> Value {
    json!({
        "path": l.path,
        "sha256": l.sha256,
        "bytes": l.bytes,
        "rate_hz": l.wav.rate_hz,
        "channels": l.wav.channels.len(),
        "channel": l.channel,
        "bits": l.wav.bits,
        "format": l.wav.format,
        "samples": l.wav.len(),
        "duration_s": l.wav.duration_s(),
    })
}

fn ingest(params: &Value) -> Result<Value, CommandError> {
    let l = load(params)?;
    let opts: hits::DetectOptions = match params.get("detect") {
        Some(d) => parse(d, "detect")?,
        None => hits::DetectOptions::default(),
    };
    let det = hits::detect(&l.samples, l.wav.rate_hz as f64, l.wav.full_scale(), &opts);
    let kept = det.kept().count();
    let mut warnings = Vec::new();
    if det.hits.is_empty() {
        warnings.push("no hit found".to_string());
    } else if kept < 3 {
        warnings.push(format!("{kept} usable hit(s): five are recommended"));
    }
    Ok(json!({
        "session_id": session_id(&l),
        "source": source_json(&l),
        "hits": det.hits,
        "hits_kept": kept,
        "hits_rejected": det.rejected(),
        "noise_dbfs": det.noise_dbfs,
        "warnings": warnings,
    }))
}

fn identify_with(l: &Loaded, params: &Value) -> Result<Identification, CommandError> {
    let mut o = params.clone();
    if let Some(obj) = o.as_object_mut() {
        obj.remove("wav");
        obj.remove("channel");
    }
    let opts: IdentifyOptions = parse(&o, "options")?;
    Ok(signal::identify(
        &l.samples,
        l.wav.rate_hz as f64,
        l.wav.full_scale(),
        &opts,
    )?)
}

fn identify(params: &Value) -> Result<Value, CommandError> {
    let l = load(params)?;
    let id = identify_with(&l, params)?;
    let mut out = json!({
        "session_id": session_id(&l),
        "source": source_json(&l),
        "method": id.method,
        "modes": id.modes,
        "quality": id.quality,
        "warnings": id.warnings,
        "hits": id.detection.hits,
        "per_hit": id.per_hit,
    });
    if let Some(s) = id.spectrum {
        out["spectrum"] = json!(s);
    }
    Ok(out)
}

// ---------------------------------------------------------------- calibrate / apply

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum ModelSpec {
    Beam(BeamModel),
}

impl ModelSpec {
    fn as_model(&self) -> &dyn ForwardModel {
        match self {
            ModelSpec::Beam(b) => b,
        }
    }
}

fn calibrate(params: &Value) -> Result<Value, CommandError> {
    let spec: ModelSpec = parse(&params["model"], "model")?;
    let ModelSpec::Beam(beam) = &spec;
    beam.check()?;
    let mut req_v = params.clone();
    if let Some(obj) = req_v.as_object_mut() {
        obj.remove("model");
    }
    let req: CalibrationRequest = parse(&req_v, "request")?;
    let cal = update::calibrate(spec.as_model(), &req)?;
    let astm = match &spec {
        ModelSpec::Beam(b) if b.support == BeamSupport::Free => cal
            .residuals
            .iter()
            .find(|r| r.model == "flex_t1")
            .zip(cal.param("e_gpa"))
            .map(|(r, e)| {
                let mass_g = b.density() * b.length_mm * b.width_mm * b.thickness_mm * 1e-6;
                let e_astm = astm::flexural_modulus_pa(
                    mass_g,
                    b.length_mm,
                    b.width_mm,
                    b.thickness_mm,
                    r.measured,
                    b.nu,
                ) * 1e-9;
                json!({
                    "f_hz": r.measured,
                    "t1": astm::t1(b.thickness_mm / b.length_mm, b.nu),
                    "e_gpa": e_astm,
                    "delta_pct": 100.0 * (e_astm / e.value - 1.0),
                })
            }),
        _ => None,
    };
    let mut out = serde_json::to_value(&cal).map_err(|e| CommandError::new(e.to_string()))?;
    out["model_spec"] = params["model"].clone();
    out["astm_e1876"] = astm.unwrap_or(Value::Null);
    let id = format!(
        "cal-{}",
        hex16(&record::sha256_tagged(out.to_string().as_bytes()))
    );
    out["calibration_id"] = json!(id);
    Ok(out)
}

fn apply(params: &Value) -> Result<Value, CommandError> {
    let cal = &params["calibration"];
    let name = params["name"].as_str().unwrap_or_default();
    if name.trim().is_empty() {
        return Err(CommandError::new("name must not be empty"));
    }
    let scope = params
        .get("scope")
        .and_then(Value::as_str)
        .unwrap_or("project_material");
    let body = params.get("body").and_then(Value::as_str);
    if scope == "body" && body.is_none() {
        return Err(CommandError::new("scope `body` needs the `body` name"));
    }
    let kind = params
        .get("modulus_kind")
        .and_then(Value::as_str)
        .unwrap_or("dynamic");
    let list: Vec<update::ParamResult> = parse(&cal["params"], "calibration.params")?;
    let mut props = serde_json::Map::new();
    for p in &list {
        props.insert(
            p.name.clone(),
            json!({
                "value": p.value,
                "sigma": p.sigma,
                "unit": p.unit,
                "interval95": p.interval95,
                "calibrated": p.free,
                "identifiable": p.identifiable,
            }),
        );
    }
    let cal_id = cal["calibration_id"].as_str().unwrap_or_default();
    let mut material = json!({
        "name": name,
        "scope": scope,
        "modulus_kind": kind,
        "properties": Value::Object(props),
        "source": {
            "calibration_id": cal_id,
            "model": cal["model"],
            "method": "levenberg_marquardt+laplace",
        },
    });
    if let Some(b) = body {
        material["body"] = json!(b);
    }
    let spec = &cal["model_spec"];
    let beam_json = {
        let mut s = spec.clone();
        if let Some(o) = s.as_object_mut() {
            o.remove("type");
        }
        s
    };
    if spec["type"] == "beam"
        && let Ok(b) = serde_json::from_value::<BeamModel>(beam_json)
    {
        material["density_kg_m3"] = json!(b.density());
        material["nu"] = json!(b.nu);
    }
    if kind == "dynamic" {
        material["note"] = json!(
            "modulus from a vibration test: for polymers it exceeds the static modulus; confirm with a deflection test before a strength study"
        );
    }
    let mid = format!(
        "mat-{}",
        hex16(&record::sha256_tagged(material.to_string().as_bytes()))
    );
    material["id"] = json!(mid);
    Ok(json!({
        "material": material,
        "undo": {"command": "material.remove", "params": {"id": mid}},
    }))
}

// ---------------------------------------------------------------- record

#[derive(Deserialize)]
struct ModalExtra {
    identify: Value,
    #[serde(default)]
    mass_g: Option<f64>,
    #[serde(default)]
    mass_sigma_g: Option<f64>,
    #[serde(default)]
    support: Option<SupportKind>,
    #[serde(default)]
    excitation: Option<Excitation>,
    #[serde(default)]
    instrument: Option<InstrumentSpec>,
    #[serde(default)]
    tap_points_mm: Vec<[f64; 3]>,
    #[serde(default)]
    sensor_spot_mm: Option<[f64; 3]>,
    #[serde(default)]
    raw_uri: Option<String>,
}

#[derive(Deserialize)]
struct DeflectionExtra {
    method: DeflectionMethod,
    #[serde(default)]
    support: Option<SupportKind>,
    #[serde(default)]
    instrument: Option<InstrumentSpec>,
    points: Vec<DeflectionReading>,
}

const META_KEYS: [&str; 8] = [
    "id",
    "created_utc",
    "project",
    "revision",
    "body",
    "consent",
    "fabrication",
    "notes",
];

fn record_cmd(params: &Value) -> Result<Value, CommandError> {
    let obj = params.as_object().expect("schema checked an object");
    let mut meta_v = serde_json::Map::new();
    let mut rest = serde_json::Map::new();
    for (k, v) in obj {
        if META_KEYS.contains(&k.as_str()) {
            meta_v.insert(k.clone(), v.clone());
        } else if k != "kind" {
            rest.insert(k.clone(), v.clone());
        }
    }
    let meta: RecordMeta = parse(&Value::Object(meta_v), "record")?;
    let rest = Value::Object(rest);
    let kind = params["kind"].as_str().unwrap_or_default();
    let rec = match kind {
        "modal_test" => {
            let x: ModalExtra = parse(&rest, "modal_test")?;
            let modes: Vec<IdentifiedMode> = parse(&x.identify["modes"], "identify.modes")?;
            let q = &x.identify["quality"];
            let src = &x.identify["source"];
            let raw = src.get("sha256").and_then(Value::as_str).map(|h| RawAudio {
                uri: x
                    .raw_uri
                    .clone()
                    .or_else(|| {
                        src["path"]
                            .as_str()
                            .map(|p| p.rsplit('/').next().unwrap_or(p).to_string())
                    })
                    .unwrap_or_else(|| "audio.wav".into()),
                sha256: h.to_string(),
                rate_hz: src["rate_hz"].as_f64().unwrap_or(0.0),
                samples: src["samples"].as_u64().unwrap_or(0),
                bytes: src["bytes"].as_u64().unwrap_or(0),
            });
            let input = ModalInput {
                modes,
                hits: q["hits_kept"].as_u64().unwrap_or(0) as u32,
                rejected: q["hits_rejected"].as_u64().unwrap_or(0) as u32,
                mass_g: x.mass_g,
                mass_sigma_g: x.mass_sigma_g,
                support: x.support.unwrap_or(SupportKind::Free),
                excitation: x.excitation.unwrap_or(Excitation::Tap),
                instrument: x.instrument.unwrap_or_default(),
                tap_points_mm: x.tap_points_mm,
                sensor_spot_mm: x.sensor_spot_mm,
                raw,
            };
            record::modal_record(&meta, &input)?
        }
        "deflection_test" => {
            let x: DeflectionExtra = parse(&rest, "deflection_test")?;
            record::deflection_record(
                &meta,
                x.method,
                x.support.unwrap_or(SupportKind::Clamped),
                &x.instrument.unwrap_or_default(),
                &x.points,
            )?
        }
        other => return Err(CommandError::new(format!("unknown record kind `{other}`"))),
    };
    let fingerprint = rec.fingerprint();
    let value = serde_json::to_value(&rec).map_err(|e| CommandError::new(e.to_string()))?;
    Ok(json!({"kind": kind, "record": value, "fingerprint": fingerprint}))
}

// ---------------------------------------------------------------- schemas

fn detect_schema() -> Value {
    object(
        vec![
            (
                "threshold_db",
                num_gt(0.0, "hit threshold above the noise floor, dB (20)"),
            ),
            ("min_gap_ms", num_ge(0.0, "minimum time between hits (80)")),
            ("block_ms", num_gt(0.0, "envelope block (2)")),
            (
                "skip_ms",
                num_ge(0.0, "analysis starts this long after the peak (1)"),
            ),
            ("max_len_s", num_gt(0.0, "longest analysed decay (1)")),
            ("min_len_ms", num_ge(0.0, "shortest usable decay (20)")),
            (
                "double_window_ms",
                num_ge(
                    0.0,
                    "a second rise within this time is a double impact (40)",
                ),
            ),
            (
                "min_snr_db",
                num("hits below this peak SNR are rejected (20)"),
            ),
            (
                "highpass_hz",
                num_ge(0.0, "high-pass of the detection copy (20)"),
            ),
        ],
        &[],
        "hit detection settings",
    )
}

fn window_schema() -> Value {
    object(
        vec![
            (
                "type",
                one_of(
                    &[
                        "rectangular",
                        "hann",
                        "hamming",
                        "blackman_harris",
                        "exponential",
                    ],
                    "window before the FFT (rectangular)",
                ),
            ),
            (
                "tau_s",
                num_gt(0.0, "time constant of the exponential window"),
            ),
        ],
        &["type"],
        "time window",
    )
}

fn source_schema() -> Value {
    object(
        vec![
            ("path", string("WAV path as given")),
            ("sha256", string("`sha256:<hex>` of the file")),
            ("bytes", int_ge(0, "file size")),
            ("rate_hz", num_gt(0.0, "sample rate")),
            ("channels", int_ge(1, "channels in the file")),
            (
                "channel",
                nullable(int_ge(0, "channel analysed (null: mean of all)")),
            ),
            ("bits", int_ge(8, "bits per sample")),
            ("format", one_of(&["pcm", "float"], "sample format")),
            ("samples", int_ge(0, "samples per channel")),
            ("duration_s", num_ge(0.0, "duration")),
        ],
        &[
            "path",
            "sha256",
            "bytes",
            "rate_hz",
            "channels",
            "channel",
            "bits",
            "format",
            "samples",
            "duration_s",
        ],
        "the recording",
    )
}

fn hit_schema() -> Value {
    object(
        vec![
            ("index", int_ge(0, "hit number from 0")),
            ("onset", int_ge(0, "onset sample")),
            ("peak", int_ge(0, "peak sample")),
            ("start", int_ge(0, "first analysed sample")),
            ("end", int_ge(0, "one past the last analysed sample")),
            ("t_s", num_ge(0.0, "onset time")),
            ("peak_amp", num_ge(0.0, "peak, full scale = 1")),
            ("snr_db", num("peak over noise RMS, dB")),
            (
                "clipped_samples",
                int_ge(0, "samples at full scale or in flat tops"),
            ),
            ("double_impact", boolean("the hammer bounced")),
            ("kept", boolean("used for identification")),
            (
                "reasons",
                array(
                    one_of(&["saturated", "double_impact", "too_short", "low_snr"], ""),
                    "why it was rejected",
                ),
            ),
        ],
        &[
            "index",
            "onset",
            "peak",
            "start",
            "end",
            "t_s",
            "peak_amp",
            "snr_db",
            "clipped_samples",
            "double_impact",
            "kept",
        ],
        "one detected hit",
    )
}

fn identified_mode_schema() -> Value {
    object(
        vec![
            ("order", int_ge(1, "mode order by frequency")),
            ("f_hz", num_gt(0.0, "mean undamped natural frequency")),
            ("sigma_hz", num_ge(0.0, "standard uncertainty of the mean")),
            ("spread_hz", num_ge(0.0, "standard deviation across hits")),
            ("zeta", num_ge(0.0, "damping ratio")),
            ("sigma_zeta", num_ge(0.0, "standard uncertainty of zeta")),
            (
                "spread_zeta",
                num_ge(0.0, "standard deviation of zeta across hits"),
            ),
            ("hits", int_ge(1, "hits the mode was seen in")),
            ("snr_db", num("mean mode energy over noise")),
            ("uncertainty", one_of(&["a", "b"], "GUM evaluation type")),
        ],
        &[
            "order",
            "f_hz",
            "sigma_hz",
            "spread_hz",
            "zeta",
            "sigma_zeta",
            "spread_zeta",
            "hits",
            "snr_db",
            "uncertainty",
        ],
        "a mode averaged over the hits",
    )
}

fn identify_input() -> Value {
    object(
        vec![
            (
                "wav",
                string("path of the WAV recording (PCM 8/16/24/32 bits or float 32/64)"),
            ),
            (
                "channel",
                nullable(int_ge(0, "channel to analyse (default: mean of all)")),
            ),
            (
                "method",
                one_of(&["fit", "half_power"], "estimation method (fit)"),
            ),
            (
                "band_hz",
                nullable(pair("[low, high] band searched (20 Hz to 0.45 fs)")),
            ),
            ("max_modes", int_ge(1, "most modes per hit (6)")),
            (
                "min_prominence_db",
                num_gt(0.0, "peak level above the spectrum median (20)"),
            ),
            ("window", window_schema()),
            (
                "match_tolerance",
                num_gt(
                    0.0,
                    "relative frequency tolerance to match modes across hits (0.01)",
                ),
            ),
            (
                "min_presence",
                num_gt(0.0, "share of hits a mode must appear in (0.5)"),
            ),
            (
                "min_mode_snr_db",
                num("fitted modes below this energy-to-noise ratio are dropped (10)"),
            ),
            ("detect", detect_schema()),
            (
                "spectrum_points",
                int_ge(0, "display spectrum points in the output (0: none)"),
            ),
        ],
        &["wav"],
        "test.identify parameters",
    )
}

fn param_result_schema() -> Value {
    object(
        vec![
            ("name", string("")),
            ("unit", string("")),
            ("initial", num("start value")),
            ("value", num("calibrated value")),
            ("sigma", num_ge(0.0, "posterior standard deviation")),
            ("interval95", pair("95 % interval")),
            ("free", boolean("calibrated (false: held fixed)")),
            ("identifiable", boolean("determined by the data")),
            ("prior", prior_schema()),
        ],
        &[
            "name",
            "unit",
            "initial",
            "value",
            "sigma",
            "interval95",
            "free",
            "identifiable",
        ],
        "one parameter",
    )
}

fn prior_schema() -> Value {
    object(
        vec![("mean", num("")), ("sigma", num_gt(0.0, ""))],
        &["mean", "sigma"],
        "Gaussian prior, in the parameter's unit",
    )
}

fn beam_schema() -> Value {
    object(
        vec![
            ("type", one_of(&["beam"], "analytical beam")),
            (
                "theory",
                one_of(
                    &["euler_bernoulli", "timoshenko"],
                    "beam theory (timoshenko)",
                ),
            ),
            (
                "support",
                one_of(
                    &["free", "clamped", "simply_supported"],
                    "free-free, clamped-free or pinned-pinned",
                ),
            ),
            ("length_mm", num_gt(0.0, "")),
            ("width_mm", num_gt(0.0, "")),
            (
                "thickness_mm",
                num_gt(0.0, "bending direction of flex_t modes and loads"),
            ),
            ("mass_g", num_gt(0.0, "weighed mass (preferred)")),
            ("density_kg_m3", num_gt(0.0, "used when no mass is given")),
            ("nu", num("Poisson ratio (0.33)")),
            (
                "flex_thickness",
                int_ge(0, "bending modes across the thickness (3)"),
            ),
            (
                "flex_width",
                int_ge(0, "bending modes across the width (0)"),
            ),
            ("torsion", int_ge(0, "torsion modes (0)")),
            (
                "loads",
                array(
                    object(
                        vec![
                            ("id", string("load case id")),
                            ("load_n", num("force across the thickness")),
                            ("at_mm", num_ge(0.0, "from the clamp or the left support")),
                            (
                                "read_mm",
                                num_ge(0.0, "where the deflection is read (default: at the load)"),
                            ),
                        ],
                        &["id", "load_n", "at_mm"],
                        "a point load",
                    ),
                    "static load cases",
                ),
            ),
        ],
        &["type", "support", "length_mm", "width_mm", "thickness_mm"],
        "analytical beam model (parameters e_gpa and g_gpa)",
    )
}

fn calibrate_input() -> Value {
    object(
        vec![
            ("model", beam_schema()),
            (
                "params",
                json!({
                    "type": "array", "minItems": 1, "description": "parameters (e_gpa, g_gpa for a beam)",
                    "items": object(
                        vec![
                            ("name", string("")),
                            ("initial", num("start or fixed value (default: the model's)")),
                            ("free", boolean("calibrate it (true)")),
                            ("prior", prior_schema()),
                        ],
                        &["name"],
                        "one parameter",
                    ),
                }),
            ),
            (
                "modes",
                array(
                    open_object(
                        vec![
                            ("order", int_ge(1, "")),
                            ("f_hz", num_gt(0.0, "measured natural frequency")),
                            ("sigma_hz", num_gt(0.0, "its standard uncertainty")),
                            (
                                "model_mode",
                                string("model label to pair with (default: by order)"),
                            ),
                        ],
                        &["order", "f_hz", "sigma_hz"],
                        "a measured mode (test.identify modes fit as they are)",
                    ),
                    "measured modes",
                ),
            ),
            (
                "deflections",
                array(
                    object(
                        vec![
                            ("id", string("load case id of the model")),
                            ("disp_mm", num("")),
                            ("sigma_mm", num_gt(0.0, "")),
                        ],
                        &["id", "disp_mm", "sigma_mm"],
                        "a measured deflection",
                    ),
                    "measured deflections",
                ),
            ),
            ("max_iter", int_ge(1, "iteration limit (200)")),
        ],
        &["model", "params"],
        "test.calibrate parameters",
    )
}

fn calibrate_output() -> Value {
    let matrix = array(array(json!({"type": "number"}), ""), "");
    object(
        vec![
            ("calibration_id", string("content hash")),
            ("model", string("model description")),
            ("model_spec", any_object("the model as given")),
            ("params", array(param_result_schema(), "every parameter")),
            (
                "free",
                array(string(""), "free parameter names, order of cov and corr"),
            ),
            ("cov", matrix.clone()),
            ("corr", matrix),
            (
                "residuals",
                array(
                    object(
                        vec![
                            ("kind", one_of(&["mode", "deflection"], "")),
                            ("id", string("mode order or load case")),
                            ("model", string("paired model mode or load case")),
                            ("measured", num("")),
                            ("sigma", num_gt(0.0, "")),
                            ("before", num("")),
                            ("after", num("")),
                            ("error_before_pct", num("")),
                            ("error_after_pct", num("")),
                            ("normalized", num("(after - measured) / sigma")),
                        ],
                        &[
                            "kind",
                            "id",
                            "model",
                            "measured",
                            "sigma",
                            "before",
                            "after",
                            "error_before_pct",
                            "error_after_pct",
                            "normalized",
                        ],
                        "one observation",
                    ),
                    "",
                ),
            ),
            ("chi2", num_ge(0.0, "")),
            ("dof", json!({"type": "integer"})),
            ("rms_pct_before", num_ge(0.0, "")),
            ("rms_pct_after", num_ge(0.0, "")),
            ("iterations", int_ge(0, "")),
            ("converged", boolean("")),
            ("warnings", array(string(""), "")),
            (
                "astm_e1876",
                nullable(object(
                    vec![
                        ("f_hz", num_gt(0.0, "measured first flexural frequency")),
                        ("t1", num_gt(0.0, "ASTM correction factor")),
                        ("e_gpa", num_gt(0.0, "modulus by the ASTM closed form")),
                        ("delta_pct", num("ASTM over calibrated, percent")),
                    ],
                    &["f_hz", "t1", "e_gpa", "delta_pct"],
                    "ASTM E1876 check (free-free beam only)",
                )),
            ),
        ],
        &[
            "calibration_id",
            "model",
            "model_spec",
            "params",
            "free",
            "cov",
            "corr",
            "residuals",
            "chi2",
            "dof",
            "rms_pct_before",
            "rms_pct_after",
            "iterations",
            "converged",
            "warnings",
            "astm_e1876",
        ],
        "calibration result",
    )
}

fn record_input() -> Value {
    let instrument = object(
        vec![
            (
                "kind",
                one_of(
                    &[
                        "iphone_microphone",
                        "iphone_imu",
                        "iphone_camera",
                        "kit_probe",
                        "ble_caliper",
                        "external_import",
                        "manual_entry",
                    ],
                    "instrument kind (external_import)",
                ),
            ),
            ("model", string("")),
            ("host", string("device hosting the sensor")),
        ],
        &[],
        "sensing instrument",
    );
    object(
        vec![
            (
                "kind",
                one_of(&["modal_test", "deflection_test"], "record kind"),
            ),
            ("id", string("record id (default: content hash)")),
            ("created_utc", string("RFC 3339 time")),
            ("project", string("project id")),
            ("revision", string("design revision measured")),
            ("body", string("body measured")),
            (
                "consent",
                any_object("viaform.measure consent block (default: local only)"),
            ),
            (
                "fabrication",
                any_object("viaform.measure fabrication block"),
            ),
            ("notes", string("free text, never shared")),
            ("instrument", instrument),
            (
                "support",
                one_of(&["free", "clamped", "spring", "simply_supported"], ""),
            ),
            (
                "identify",
                open_object(
                    vec![("modes", array(identified_mode_schema(), ""))],
                    &["modes"],
                    "test.identify output (modal_test)",
                ),
            ),
            ("mass_g", num_gt(0.0, "weighed mass (modal_test)")),
            ("mass_sigma_g", num_gt(0.0, "its standard uncertainty")),
            (
                "excitation",
                one_of(&["tap", "impact_hammer", "shaker", "ambient"], ""),
            ),
            ("tap_points_mm", array(triple(""), "")),
            ("sensor_spot_mm", triple("")),
            ("raw_uri", string("where the WAV is stored in the project")),
            (
                "method",
                one_of(
                    &["dic", "dial_gauge", "probe", "caliper", "laser"],
                    "deflection_test",
                ),
            ),
            (
                "points",
                array(
                    object(
                        vec![
                            ("id", string("")),
                            ("load_n", num("")),
                            ("load_sigma_n", num_gt(0.0, "")),
                            ("at_mm", triple("design frame")),
                            ("direction", triple("unit vector")),
                            ("disp_mm", num("")),
                            ("disp_sigma_mm", num_gt(0.0, "")),
                        ],
                        &[
                            "id",
                            "load_n",
                            "at_mm",
                            "direction",
                            "disp_mm",
                            "disp_sigma_mm",
                        ],
                        "one reading",
                    ),
                    "deflection_test readings",
                ),
            ),
        ],
        &["kind", "created_utc", "project", "revision"],
        "test.record parameters",
    )
}

/// `{id, summary, input, output}` for one command.
pub fn schema(id: &str) -> Option<Value> {
    let (summary, input, output) = match id {
        "test.ingest" => (
            "Read a tap recording, find the hits and rate each one.",
            object(
                vec![
                    ("wav", string("path of the WAV recording")),
                    (
                        "channel",
                        nullable(int_ge(0, "channel (default: mean of all)")),
                    ),
                    ("detect", detect_schema()),
                ],
                &["wav"],
                "test.ingest parameters",
            ),
            object(
                vec![
                    (
                        "session_id",
                        string("content hash of the recording and channel"),
                    ),
                    ("source", source_schema()),
                    ("hits", array(hit_schema(), "")),
                    ("hits_kept", int_ge(0, "")),
                    ("hits_rejected", int_ge(0, "")),
                    ("noise_dbfs", num("background noise RMS, dB full scale")),
                    ("warnings", array(string(""), "")),
                ],
                &[
                    "session_id",
                    "source",
                    "hits",
                    "hits_kept",
                    "hits_rejected",
                    "noise_dbfs",
                    "warnings",
                ],
                "test.ingest result",
            ),
        ),
        "test.identify" => (
            "Natural frequencies and damping ratios of a tap recording, averaged over the hits.",
            identify_input(),
            object(
                vec![
                    ("session_id", string("")),
                    ("source", source_schema()),
                    ("method", one_of(&["fit", "half_power"], "")),
                    ("modes", array(identified_mode_schema(), "")),
                    (
                        "quality",
                        object(
                            vec![
                                ("grade", one_of(&["good", "fair", "poor"], "")),
                                ("hits_kept", int_ge(0, "")),
                                ("hits_rejected", int_ge(0, "")),
                                ("noise_dbfs", num("")),
                                ("min_snr_db", num("")),
                                ("max_spread_pct", num_ge(0.0, "")),
                            ],
                            &[
                                "grade",
                                "hits_kept",
                                "hits_rejected",
                                "noise_dbfs",
                                "min_snr_db",
                                "max_spread_pct",
                            ],
                            "take quality",
                        ),
                    ),
                    ("warnings", array(string(""), "")),
                    ("hits", array(hit_schema(), "")),
                    (
                        "per_hit",
                        array(
                            object(
                                vec![
                                    ("hit", int_ge(0, "")),
                                    (
                                        "modes",
                                        array(
                                            object(
                                                vec![
                                                    ("f_hz", num_gt(0.0, "")),
                                                    ("zeta", num_ge(0.0, "")),
                                                    ("sigma_f_hz", num_ge(0.0, "")),
                                                    ("sigma_zeta", num_ge(0.0, "")),
                                                    ("amp", num_ge(0.0, "")),
                                                    ("snr_db", num("")),
                                                ],
                                                &["f_hz", "zeta", "amp", "snr_db"],
                                                "",
                                            ),
                                            "",
                                        ),
                                    ),
                                    ("residual_rms", num_ge(0.0, "")),
                                    ("converged", boolean("")),
                                ],
                                &["hit", "modes", "converged"],
                                "",
                            ),
                            "what each kept hit gave",
                        ),
                    ),
                    (
                        "spectrum",
                        object(
                            vec![
                                ("f_hz", array(json!({"type": "number"}), "")),
                                ("db", array(json!({"type": "number"}), "")),
                            ],
                            &["f_hz", "db"],
                            "display spectrum, dB below the top",
                        ),
                    ),
                ],
                &[
                    "session_id",
                    "source",
                    "method",
                    "modes",
                    "quality",
                    "warnings",
                    "hits",
                    "per_hit",
                ],
                "test.identify result",
            ),
        ),
        "test.calibrate" => (
            "Recalibrate a model on measured modes and deflections (Levenberg-Marquardt, Laplace uncertainty).",
            calibrate_input(),
            calibrate_output(),
        ),
        "test.apply" => (
            "Turn a calibration into a project material, with the command that undoes it.",
            object(
                vec![
                    (
                        "calibration",
                        open_object(
                            vec![
                                ("calibration_id", string("")),
                                ("params", array(param_result_schema(), "")),
                            ],
                            &["calibration_id", "params", "model"],
                            "test.calibrate output",
                        ),
                    ),
                    (
                        "name",
                        string(
                            "material name (`PETG, Prusa MK4, 0.2 mm, 2026-11-27 (recalibrated)`)",
                        ),
                    ),
                    (
                        "scope",
                        one_of(
                            &["body", "project_material"],
                            "where it applies (project_material)",
                        ),
                    ),
                    ("body", string("body name for scope `body`")),
                    (
                        "modulus_kind",
                        one_of(&["dynamic", "static"], "dynamic for a tap test (default)"),
                    ),
                ],
                &["calibration", "name"],
                "test.apply parameters",
            ),
            object(
                vec![
                    (
                        "material",
                        open_object(
                            vec![
                                ("id", string("content hash")),
                                ("name", string("")),
                                ("scope", one_of(&["body", "project_material"], "")),
                                ("modulus_kind", one_of(&["dynamic", "static"], "")),
                                ("properties", any_object("calibrated and fixed parameters")),
                                ("source", any_object("calibration id, model, method")),
                            ],
                            &[
                                "id",
                                "name",
                                "scope",
                                "modulus_kind",
                                "properties",
                                "source",
                            ],
                            "the new material",
                        ),
                    ),
                    (
                        "undo",
                        object(
                            vec![("command", string("")), ("params", any_object(""))],
                            &["command", "params"],
                            "command that removes it",
                        ),
                    ),
                ],
                &["material", "undo"],
                "test.apply result",
            ),
        ),
        "test.record" => (
            "Write a viaform.measure/1 record (modal_test or deflection_test), validated.",
            record_input(),
            object(
                vec![
                    ("kind", one_of(&["modal_test", "deflection_test"], "")),
                    ("record", any_object("viaform.measure/1 record")),
                    ("fingerprint", string("content fingerprint")),
                ],
                &["kind", "record", "fingerprint"],
                "test.record result",
            ),
        ),
        _ => return None,
    };
    Some(json!({"id": id, "summary": summary, "input": input, "output": output}))
}

/// Every schema, `{id: {summary, input, output}}`.
pub fn schemas() -> Value {
    let mut m = serde_json::Map::new();
    for id in COMMANDS {
        m.insert(id.to_string(), schema(id).expect("listed"));
    }
    Value::Object(m)
}
