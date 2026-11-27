//! Domain "real": measure records, test lab (testlab), inspection (inspect), scan to CAD
//! (scancad) and the sensor kit (probe, on the simulated hub).

use serde_json::{Value, json};

use crate::registry::Registry;
use crate::sch::{self, a, b, e, i, n, o, obj, out, s, sess, with_session};
use crate::{Cmd, Error, Res, detail_err, opt_str, req_str, reset, session_of, strip_session, to_value};

const D: &str = "real";

pub fn run(domain: &str, id: &str, p: &Value) -> Res {
    match domain {
        "measure" => measure(id, p),
        "test" => test(id, p),
        "inspect" => inspect(id, p),
        "scan" => scan(id, p),
        "probe" => probe::run(id, p),
        _ => Err(Error::unknown(id)),
    }
}

pub fn commands() -> Vec<Cmd> {
    let mut v = measure_commands();
    v.extend(test_commands());
    v.extend(inspect_commands());
    v.extend(scan_commands());
    v.extend(probe::commands());
    v
}

// ---------------------------------------------------------------- measure

const KINDS: [&str; 5] = ["scan", "modal_test", "deflection_test", "inspection", "sensor_stream"];

fn example_text(kind: &str) -> Option<&'static str> {
    Some(match kind {
        "scan" => include_str!("../../measure/examples/scan.json"),
        "modal_test" => include_str!("../../measure/examples/modal_test.json"),
        "deflection_test" => include_str!("../../measure/examples/deflection_test.json"),
        "inspection" => include_str!("../../measure/examples/inspection.json"),
        "sensor_stream" => include_str!("../../measure/examples/sensor_stream.json"),
        _ => return None,
    })
}

/// Read and validate a record value: `{valid, kind, fingerprint, errors, shareable}`.
fn check_record(record: &Value) -> Value {
    let text = record.to_string();
    match viaform_measure::MeasureRecord::from_json(&text) {
        Err(e) => json!({"valid": false, "kind": record.get("kind"), "fingerprint": null,
                         "errors": [{"path": "", "message": e.to_string()}], "shareable": false}),
        Ok(r) => {
            let errors: Vec<Value> = match r.validate() {
                Ok(()) => Vec::new(),
                Err(es) => es.0.iter().map(|e| json!({"path": e.path, "message": e.message})).collect(),
            };
            json!({"valid": errors.is_empty(), "kind": r.kind(), "fingerprint": r.fingerprint(),
                   "errors": errors, "shareable": r.consent.shared_model, "record": serde_json::from_str::<Value>(&r.to_json()).unwrap_or(Value::Null)})
        }
    }
}

fn measure(id: &str, p: &Value) -> Res {
    match id {
        "measure.example" => {
            let kind = opt_str(p, "kind").unwrap_or("deflection_test");
            let t = example_text(kind).ok_or_else(|| Error::bad(format!("kind must be one of {}", KINDS.join(", "))))?;
            serde_json::from_str(t).map_err(|e| Error::failed(e.to_string()))
        }
        "measure.validate" => {
            let r = p.get("record").filter(|r| r.is_object()).ok_or_else(|| Error::bad("`record` (object) is required"))?;
            Ok(check_record(r))
        }
        "measure.create" => {
            let kind = req_str(p, "kind")?;
            if !KINDS.contains(&kind) {
                return Err(Error::bad(format!("kind must be one of {}", KINDS.join(", "))));
            }
            let content = p.get("content").filter(|c| c.is_object()).ok_or_else(|| Error::bad("`content` (object) is required"))?;
            let consent = match p.get("consent") {
                Some(c) => c.clone(),
                None => to_value(&viaform_measure::Consent::local_only("2026-11-27"))?,
            };
            let mut r = json!({
                "schema": viaform_measure::SCHEMA,
                "id": opt_str(p, "id").map(str::to_string).unwrap_or_else(new_id),
                "created_utc": opt_str(p, "created_utc").map(str::to_string).unwrap_or_else(now_utc),
                "producer": p.get("producer").cloned().unwrap_or(json!({"app": "viaform", "version": env!("CARGO_PKG_VERSION")})),
                "consent": consent,
                "kind": kind,
                "content": content,
            });
            for k in ["operator", "model", "fabrication", "instruments", "conditions", "related", "notes"] {
                if let Some(v) = p.get(k) {
                    r[k] = v.clone();
                }
            }
            let mut c = check_record(&r);
            if c.get("record").is_none_or(Value::is_null) {
                c["record"] = r;
            }
            Ok(c)
        }
        "measure.shareable" => {
            let r = p.get("record").filter(|r| r.is_object()).ok_or_else(|| Error::bad("`record` (object) is required"))?;
            let rec = viaform_measure::MeasureRecord::from_json(&r.to_string()).map_err(|e| Error::bad(e.to_string()))?;
            Ok(json!({"shareable": rec.shareable()}))
        }
        "measure.units.convert" => {
            let value = p.get("value").and_then(Value::as_f64).ok_or_else(|| Error::bad("`value` (number) is required"))?;
            let from: viaform_measure::Unit = req_str(p, "from")?.parse().map_err(|_| Error::bad("`from` is not a unit"))?;
            let to: viaform_measure::Unit = req_str(p, "to")?.parse().map_err(|_| Error::bad("`to` is not a unit"))?;
            let delta = p.get("delta").and_then(Value::as_bool).unwrap_or(false);
            let r = if delta { from.convert_delta(value, to) } else { from.convert(value, to) };
            let v = r.map_err(|e| Error::bad(format!("{e:?}")))?;
            Ok(json!({"value": v, "unit": to.symbol()}))
        }
        _ => Err(Error::unknown(id)),
    }
}

fn measure_commands() -> Vec<Cmd> {
    let rec = o("viaform.measure/1 record");
    let checked = out("{valid, kind, fingerprint, errors: [{path, message}], shareable, record}");
    vec![
        Cmd::new("measure.example", D, "A complete example record of a kind, to start from.",
            obj(&[("kind", e(&KINDS, "Record kind (default deflection_test)"))], &[]), out("viaform.measure/1 record"))
            .example(json!({"kind": "deflection_test"})),
        Cmd::new("measure.create", D, "Build a record from its parts (id, time, producer and local-only consent filled in) and validate it.",
            obj(&[("kind", e(&KINDS, "Record kind")), ("content", o("Kind content, as in measure.example")),
                  ("consent", o("{shared_model, notice_version, accepted_utc?, withheld?}; default local only")),
                  ("model", o("{project, revision, anchor?}")), ("fabrication", o("")), ("instruments", a(o(""), "")),
                  ("conditions", o("")), ("operator", s("")), ("notes", s("")), ("related", a(o(""), "")),
                  ("id", s("Default generated")), ("created_utc", s("RFC 3339, default now")), ("producer", o("{app, version}"))],
                &["kind", "content"]), checked.clone()),
        Cmd::new("measure.validate", D, "Read and validate a record: every problem with its path, and the content fingerprint.",
            obj(&[("record", rec.clone())], &["record"]), checked).example(json!({"record": {"schema": "viaform.measure/1"}})),
        Cmd::new("measure.shareable", D, "What would be sent to the shared model (null without consent).",
            obj(&[("record", rec)], &["record"]), out("{shareable: object|null}")),
        Cmd::new("measure.units.convert", D, "Convert a value between units of one quantity (delta for temperature differences).",
            obj(&[("value", n("")), ("from", s("Unit symbol (mm, in, degC, K, N, lbf...)")), ("to", s("Unit symbol")), ("delta", b("Convert a difference"))], &["value", "from", "to"]),
            out("{value, unit}")).example(json!({"value": 1.0, "from": "in", "to": "mm"})),
    ]
}

fn new_id() -> String {
    let ns = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let x = ns ^ (u128::from(std::process::id()) << 64);
    let h = format!("{:032x}", x.wrapping_mul(0x9E37_79B9_7F4A_7C15_F39C_C060_5CED_C835));
    format!("{}-{}-4{}-8{}-{}", &h[0..8], &h[8..12], &h[13..16], &h[17..20], &h[20..32])
}

/// Now as `YYYY-MM-DDTHH:MM:SSZ`.
pub(crate) fn now_utc() -> String {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // Civil from days (Howard Hinnant).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", rem / 3600, rem % 3600 / 60, rem % 60)
}

// ---------------------------------------------------------------- test (testlab)

fn test(id: &str, p: &Value) -> Res {
    use viaform_testlab::commands as t;
    if id == "test.synth" {
        return test_synth(p);
    }
    if !t::COMMANDS.contains(&id) {
        return Err(Error::unknown(id));
    }
    t::run(id, &strip_session(p)).map_err(|e| detail_err(e.message, &e.details))
}

/// Writes a synthetic tap recording (decaying modes, evenly spaced hits, white noise) as a WAV.
fn test_synth(p: &Value) -> Res {
    use viaform_testlab::signal::synth::{SynthMode, SynthOptions, tap_signal};
    use viaform_testlab::signal::wav::{self, SampleFormat};
    let path = req_str(p, "path")?;
    let modes: Vec<SynthMode> = match p.get("modes").and_then(Value::as_array) {
        Some(list) => list
            .iter()
            .map(|m| {
                let f_hz = m.get("f_hz").and_then(Value::as_f64).ok_or_else(|| Error::bad("each mode needs f_hz"))?;
                Ok(SynthMode {
                    f_hz,
                    zeta: m.get("zeta").and_then(Value::as_f64).unwrap_or(0.002),
                    amp: m.get("amp").and_then(Value::as_f64).unwrap_or(0.2),
                    phase: 0.3,
                })
            })
            .collect::<Result<_, Error>>()?,
        // Aluminium bar 100 x 20 x 5 mm, free-free.
        None => [(2574.82, 0.002), (6982.11, 0.0025), (13377.6, 0.003)]
            .iter()
            .map(|&(f_hz, zeta)| SynthMode { f_hz, zeta, amp: 0.2, phase: 0.3 })
            .collect(),
    };
    if modes.is_empty() || modes.iter().any(|m| !(m.f_hz > 0.0 && m.f_hz < 24_000.0 && m.zeta > 0.0 && m.zeta < 1.0)) {
        return Err(Error::bad("modes need 0 < f_hz < 24000 and 0 < zeta < 1"));
    }
    let hits = p.get("hits").and_then(Value::as_u64).unwrap_or(5).clamp(1, 50) as usize;
    let mut o = SynthOptions::evenly(48_000.0, modes, hits, 1.0);
    o.snr_db = Some(p.get("snr_db").and_then(Value::as_f64).unwrap_or(30.0));
    o.seed = p.get("seed").and_then(Value::as_u64).unwrap_or(1);
    let bytes = wav::write(48_000, 24, SampleFormat::Pcm, &[tap_signal(&o)]);
    if let Some(dir) = std::path::Path::new(path).parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|e| Error::failed(format!("{}: {e}", dir.display())))?;
    }
    std::fs::write(path, &bytes).map_err(|e| Error::failed(format!("{path}: {e}")))?;
    Ok(json!({"wav": path, "bytes": bytes.len(), "rate_hz": 48_000, "hits": hits, "seconds": o.duration_s}))
}

fn test_commands() -> Vec<Cmd> {
    let mut v: Vec<Cmd> = viaform_testlab::commands::COMMANDS
        .iter()
        .filter_map(|id| viaform_testlab::commands::schema(id))
        .map(|s| {
            let id = s["id"].as_str().unwrap_or_default().to_string();
            Cmd::new(id, D, s["summary"].as_str().unwrap_or_default(), s["input"].clone(), s["output"].clone())
        })
        .collect();
    v.insert(
        0,
        Cmd::new("test.synth", D, "Write a synthetic tap recording (WAV) of a part with known modes, to try the test lab without a microphone.",
            obj(&[("path", s("WAV file to write")), ("modes", a(o("{f_hz, zeta?, amp?}"), "Modes; default an aluminium bar 100 x 20 x 5 mm")),
                  ("hits", i("Taps (default 5)")), ("snr_db", n("Noise (default 30 dB)")), ("seed", i(""))], &["path"]),
            out("{wav, bytes, rate_hz, hits, seconds}")),
    );
    v
}

// ---------------------------------------------------------------- inspect

static INSPECT: Registry<viaform_inspect::Session> = Registry::new();

fn inspect_inner(id: &str) -> Option<String> {
    let rest = id.strip_prefix("inspect.")?;
    let inner = if rest.starts_with("compensate.") { rest.to_string() } else { id.to_string() };
    viaform_inspect::commands().iter().any(|c| c.id == inner).then_some(inner)
}

fn inspect(id: &str, p: &Value) -> Res {
    if id == "inspect.reset" {
        return reset(&INSPECT, p);
    }
    let inner = inspect_inner(id).ok_or_else(|| Error::unknown(id))?;
    let params = strip_session(p);
    INSPECT
        .with(&session_of(p), viaform_inspect::Session::new, |s| s.call(&inner, &params))
        .map_err(|e| Error::new(e.code, e.message))
}

fn inspect_commands() -> Vec<Cmd> {
    let mut v: Vec<Cmd> = viaform_inspect::commands()
        .into_iter()
        .map(|c| {
            let id = if c.id.starts_with("compensate.") { format!("inspect.{}", c.id) } else { c.id.to_string() };
            Cmd::new(id, D, c.summary, with_session(c.params), out("command result"))
        })
        .collect();
    v.push(Cmd::new("inspect.reset", D, "Drop the inspection session (checks, scans, profiles).", sch::reset(), out("{dropped}")));
    v
}

// ---------------------------------------------------------------- scan (scancad)

static SCAN: Registry<viaform_scancad::Session> = Registry::new();

fn scan(id: &str, p: &Value) -> Res {
    match id {
        "scan.reset" => return reset(&SCAN, p),
        "scan.list" => {
            let s = session_of(p);
            let ids = SCAN.get(&s, |st| st.scans.keys().cloned().collect::<Vec<_>>()).unwrap_or_default();
            return Ok(json!({"scans": ids}));
        }
        _ => {}
    }
    let spec = viaform_scancad::commands::spec(id).ok_or_else(|| Error::unknown(id))?;
    let params = strip_session(p);
    viaform_scancad::schema::check(&(spec.input)(), &params).map_err(|e| Error::bad(e.join("; ")))?;
    SCAN.with(&session_of(p), viaform_scancad::Session::new, |s| s.execute(id, &params))
        .map_err(|e| Error::failed(e.message))
}

fn scan_commands() -> Vec<Cmd> {
    let mut v: Vec<Cmd> = viaform_scancad::COMMANDS
        .iter()
        .map(|c| Cmd::new(c.name, D, c.title, with_session((c.input)()), (c.output)()))
        .collect();
    v.push(Cmd::new("scan.list", D, "Ids of the scans loaded in the session.", sess(&[], &[]), out("{scans: [id]}")));
    v.push(Cmd::new("scan.reset", D, "Drop the scan session.", sch::reset(), out("{dropped}")));
    v
}

// ---------------------------------------------------------------- probe (simulated hub)

mod probe {
    use std::collections::BTreeMap;

    use serde_json::{Value, json};
    use viaform_measure::{Consent, ModelLink, Producer};
    use viaform_probe::command::{ChannelRate, Command};
    use viaform_probe::descriptor::{DescriptorReader, HubInfo, ProbeDescriptor, decode_ports};
    use viaform_probe::frame::{Ping, Response, Status};
    use viaform_probe::session::{ChannelSpec, RecordMeta, Session};
    use viaform_probe::sim::rng::Rng;
    use viaform_probe::sim::{Signal, SimHub};

    use super::{D, a, i, n, now_utc, o, out, s, sess};
    use crate::registry::Registry;
    use crate::{Cmd, Error, Res, opt_str, reset, session_of};

    const KEY: [u8; 32] = [0x5A; 32];
    const EVENT_NS: u64 = 15_000_000;
    const BUDGET: usize = 8;

    /// A host and a simulated K1 hub joined by a lossless simulated link.
    pub struct Rig {
        hub: SimHub,
        session: Session,
        t_ns: u64,
        nonce: u32,
        cmd_seq: u16,
        ping_id: u32,
        rng: Rng,
        next_ack_ns: u64,
        next_ping_ns: u64,
        on_air: Vec<Vec<u8>>,
        streaming: bool,
        rates: Vec<(u8, u8, u16)>,
    }

    static PROBE: Registry<Rig> = Registry::new();

    fn signal(v: &Value) -> Option<Signal> {
        if let Some(c) = v.as_f64() {
            return Some(Signal::Constant(c));
        }
        let kind = v.get("kind").and_then(Value::as_str).unwrap_or("constant");
        let f = |k: &str, d: f64| v.get(k).and_then(Value::as_f64).unwrap_or(d);
        match kind {
            "constant" => Some(Signal::Constant(f("value", 0.0))),
            "sine" => Some(Signal::Sine { offset: f("offset", 0.0), amplitude: f("amplitude", 1.0), hz: f("hz", 1.0) }),
            "steps" => {
                let steps = v.get("steps")?.as_array()?.iter().filter_map(|s| Some((s.get(0)?.as_f64()?, s.get(1)?.as_f64()?))).collect();
                Some(Signal::Steps(steps))
            }
            _ => None,
        }
    }

    fn read_descriptors(hub: &SimHub) -> Result<BTreeMap<u8, ProbeDescriptor>, String> {
        let mut out = BTreeMap::new();
        for p in decode_ports(&hub.ports()).ok_or("ports do not decode")? {
            if p.descriptor_len == 0 {
                continue;
            }
            let mut r = DescriptorReader::new(p.port);
            while let Some(req) = r.next_request() {
                r.push(&hub.read_descriptor(req)).map_err(|e| format!("descriptor chunk: {e:?}"))?;
            }
            let (d, _) = r.finish().map_err(|e| format!("descriptor: {e:?}"))?;
            out.insert(p.port, d);
        }
        Ok(out)
    }

    impl Rig {
        fn connect(seed: u64, signals: &Value) -> Result<Rig, String> {
            let mut truth: BTreeMap<(u8, u8), Signal> = BTreeMap::new();
            if let Some(m) = signals.as_object() {
                for (k, v) in m {
                    let mut it = k.split(':').map(|x| x.trim().parse::<u8>());
                    let (Some(Ok(port)), Some(Ok(voie))) = (it.next(), it.next()) else {
                        return Err(format!("signal key `{k}` is not \"port:voie\""));
                    };
                    let sg = signal(v).ok_or_else(|| format!("signal `{k}`: kind constant, sine or steps"))?;
                    truth.insert((port, voie), sg);
                }
            }
            let mut hub = SimHub::k1("7F3A", seed, |p, v| truth.remove(&(p, v)));
            hub.connect();
            let info = HubInfo::from_cbor(&hub.hub_info()).map_err(|e| format!("hub info: {e:?}"))?;
            let nonce = info.nonce;
            let probes = read_descriptors(&hub)?;
            let t_ns = 2_000_000_000;
            hub.run_until(t_ns);
            let session = Session::new(info, probes, Vec::new(), t_ns, &now_utc());
            let mut rig = Rig {
                hub,
                session,
                t_ns,
                nonce,
                cmd_seq: 0,
                ping_id: 0,
                rng: Rng::new(seed ^ 0x77),
                next_ack_ns: 0,
                next_ping_ns: 0,
                on_air: Vec::new(),
                streaming: false,
                rates: Vec::new(),
            };
            rig.command(Command::KeySetup(KEY))?;
            Ok(rig)
        }

        fn command(&mut self, cmd: Command) -> Result<(), String> {
            self.cmd_seq = self.cmd_seq.wrapping_add(1);
            let bytes = cmd.encode(self.cmd_seq, &KEY, self.nonce);
            let r = Response::decode(&self.hub.control(&bytes)).map_err(|e| format!("response: {e:?}"))?;
            if r.status == Status::Ok { Ok(()) } else { Err(format!("hub refused the command: {:?}", r.status)) }
        }

        fn run(&mut self, dur_ns: u64) -> Result<(), String> {
            let end = self.t_ns + dur_ns;
            while self.t_ns < end {
                self.t_ns += EVENT_NS;
                let t = self.t_ns;
                self.hub.run_until(t);
                for nf in std::mem::take(&mut self.on_air) {
                    let rep = self.session.ingest(&nf);
                    if let Some(e) = rep.errors.first() {
                        return Err(format!("stream frame: {e:?}"));
                    }
                }
                self.on_air = self.hub.notify(BUDGET);
                if t >= self.next_ack_ns {
                    self.next_ack_ns = t + 1_000_000_000;
                    if let Some(c) = self.session.stream.contiguous() {
                        self.command(Command::Ack(c))?;
                    }
                }
                if t >= self.next_ping_ns {
                    self.next_ping_ns = t + 1_000_000_000;
                    self.ping_id += 1;
                    let up = 1_000_000 + (self.rng.uniform() * 30e6) as u64;
                    let down = 1_000_000 + (self.rng.uniform() * 30e6) as u64;
                    let ping = Ping { id: self.ping_id, t_host_ns: t }.encode();
                    if let Some(echo) = self.hub.ping(&ping, t + up, 200_000) {
                        self.session.echo(&echo, t + up + 200_000 + down).map_err(|e| format!("echo: {e:?}"))?;
                    }
                }
            }
            Ok(())
        }
    }

    fn probes_json(rig: &Rig) -> Value {
        let list: Vec<Value> = rig
            .session
            .probes
            .iter()
            .map(|(port, d)| {
                let ch: Vec<Value> = d
                    .channels
                    .iter()
                    .map(|c| json!({"voie": c.voie, "quantity": c.quantity, "unit": c.unit, "label": c.label, "max_rate_hz": c.max_rate_hz, "range": c.range}))
                    .collect();
                json!({"port": port, "model": d.model, "serial": d.serial, "chip": d.chip, "channels": ch})
            })
            .collect();
        let h = &rig.session.hub;
        json!({"hub": {"model": h.model, "serial": h.serial, "firmware": h.firmware, "battery": h.battery, "ring_frames": h.ring_frames},
               "probes": list})
    }

    fn summary_json(rig: &Rig) -> Value {
        let s = rig.session.summary();
        let holes: BTreeMap<&String, usize> = s.holes.iter().map(|(k, v)| (k, v.len())).collect();
        json!({"t_s": rig.t_ns as f64 / 1e9, "streaming": rig.streaming, "frames": s.frames, "duplicates": s.duplicates,
               "missing": s.missing, "lost": s.lost, "holes": holes, "samples": s.samples})
    }

    fn need<R>(p: &Value, f: impl FnOnce(&mut Rig) -> Result<R, Error>) -> Result<R, Error> {
        let s = session_of(p);
        PROBE.get(&s, f).unwrap_or_else(|| Err(Error::new("not_found", format!("no hub connected in session `{s}`: call probe.connect"))))
    }

    pub fn run(id: &str, p: &Value) -> Res {
        match id {
            "probe.reset" => reset(&PROBE, p),
            "probe.connect" => {
                let seed = p.get("seed").and_then(Value::as_u64).unwrap_or(1);
                let rig = Rig::connect(seed, p.get("signals").unwrap_or(&Value::Null)).map_err(Error::bad)?;
                let v = probes_json(&rig);
                PROBE.put(&session_of(p), rig);
                Ok(v)
            }
            "probe.stream" => need(p, |rig| {
                let rates: Vec<(u8, u8, u16)> = match p.get("rates").and_then(Value::as_array) {
                    Some(list) => list
                        .iter()
                        .map(|r| {
                            let g = |k: &str, i: usize| r.get(k).or_else(|| r.get(i)).and_then(Value::as_u64);
                            match (g("port", 0), g("voie", 1), g("rate_hz", 2)) {
                                (Some(a), Some(b), Some(c)) => Ok((a as u8, b as u8, c as u16)),
                                _ => Err(Error::bad("each rate is {port, voie, rate_hz} or [port, voie, rate_hz]")),
                            }
                        })
                        .collect::<Result<_, _>>()?,
                    None => vec![(1, 0, 80), (1, 1, 80)],
                };
                if !rig.streaming || (p.get("rates").is_some() && rates != rig.rates) {
                    let list = rates.iter().map(|&(port, voie, rate_hz)| ChannelRate { port, voie, rate_hz }).collect();
                    rig.command(Command::Start(list)).map_err(Error::failed)?;
                    rig.session.channels = rates.iter().map(|&(p, v, _)| ChannelSpec::new(p, v)).collect();
                    rig.streaming = true;
                    rig.rates = rates;
                }
                let secs = p.get("seconds").and_then(Value::as_f64).unwrap_or(1.0);
                if !(secs > 0.0 && secs <= 3600.0) {
                    return Err(Error::bad("seconds must be in (0, 3600]"));
                }
                rig.run((secs * 1e9) as u64).map_err(Error::failed)?;
                Ok(summary_json(rig))
            }),
            "probe.read" => need(p, |rig| {
                let port = p.get("port").and_then(Value::as_u64).ok_or_else(|| Error::bad("`port` is required"))? as u8;
                let voie = p.get("voie").and_then(Value::as_u64).unwrap_or(0) as u8;
                let max = p.get("max").and_then(Value::as_u64).unwrap_or(200) as usize;
                let smp = rig.session.samples(port, voie).ok_or_else(|| Error::new("not_found", format!("no samples on {port}:{voie}")))?;
                let conv = rig.session.converter(port, voie).ok();
                let start = smp.raw.len().saturating_sub(max);
                let t: Vec<f64> = smp.t_us[start..].iter().map(|t| *t as f64 / 1e6).collect();
                let raw = &smp.raw[start..];
                let values: Option<Vec<f64>> = conv.as_ref().map(|c| raw.iter().map(|r| c.value_in_unit(f64::from(*r))).collect());
                let unit = rig.session.probes.get(&port).and_then(|d| d.channel(voie)).map(|c| c.unit.clone());
                Ok(json!({"port": port, "voie": voie, "rate_hz": smp.rate_hz(), "total": smp.raw.len(), "continuous": smp.is_continuous(),
                          "unit": unit, "t_s": t, "raw": raw, "values": values}))
            }),
            "probe.summary" => need(p, |rig| Ok(summary_json(rig))),
            "probe.info" => need(p, |rig| Ok(probes_json(rig))),
            "probe.record" => need(p, |rig| {
                let meta = RecordMeta {
                    id: opt_str(p, "id").map(str::to_string).unwrap_or_else(super::new_id),
                    created_utc: now_utc(),
                    producer: Producer { app: "viaform".into(), version: env!("CARGO_PKG_VERSION").into(), engine: Some("viaform-probe".into()) },
                    consent: Consent::local_only("2026-11-27"),
                    model: Some(ModelLink {
                        project: opt_str(p, "project").unwrap_or("local").into(),
                        revision: opt_str(p, "revision").unwrap_or("r1").into(),
                        anchor: None,
                    }),
                    operator: None,
                    notes: None,
                    load_case: opt_str(p, "load_case").map(str::to_string),
                    predictions: Vec::new(),
                };
                let (rec, _) = rig.session.to_record(meta).map_err(|e| Error::failed(format!("{e:?}")))?;
                serde_json::from_str::<Value>(&rec.to_json()).map_err(|e| Error::failed(e.to_string()))
            }),
            _ => Err(Error::unknown(id)),
        }
    }

    pub fn commands() -> Vec<Cmd> {
        let rate = o("{port, voie, rate_hz} or [port, voie, rate_hz]");
        vec![
            Cmd::new("probe.connect", D, "Connect a simulated K1 hub (ambient port 0, bridge 1, thermocouples 2, power 3) and read its probe descriptors.",
                sess(&[("seed", i("Noise seed (default 1)")),
                       ("signals", o("Physical truth per \"port:voie\": a number, {kind: constant, value}, {kind: sine, offset, amplitude, hz} or {kind: steps, steps: [[t_s, value]]}"))], &[]),
                out("{hub, probes: [{port, model, serial, chip, channels: [{voie, quantity, unit, max_rate_hz, range}]}]}"))
                .example(json!({"signals": {"1:0": {"kind": "sine", "offset": 20, "amplitude": 15, "hz": 0.5}}})),
            Cmd::new("probe.stream", D, "Start streaming (once, or again when rates change) and run the link for some seconds.",
                sess(&[("rates", a(rate, "Channels and rates; default bridge 1:0 and 1:1 at 80 Hz")), ("seconds", n("Link time to run (default 1, at most 3600)"))], &[]),
                out("{t_s, streaming, frames, duplicates, missing, lost, holes, samples}"))
                .example(json!({"seconds": 2})),
            Cmd::new("probe.read", D, "Latest samples of a channel: hub time, raw codes and calibrated values.",
                sess(&[("port", i("Port")), ("voie", i("Channel on the port (default 0)")), ("max", i("Latest samples to return (default 200)"))], &["port"]),
                out("{port, voie, rate_hz, total, continuous, unit, t_s, raw, values}"))
                .example(json!({"port": 1, "voie": 0, "max": 50})),
            Cmd::new("probe.summary", D, "Frames, gaps and sample counts of the session.", sess(&[], &[]), out("{t_s, frames, missing, lost, samples}")),
            Cmd::new("probe.info", D, "Hub and probe descriptors.", sess(&[], &[]), out("{hub, probes}")),
            Cmd::new("probe.record", D, "The viaform.measure/1 sensor_stream record of the session (local only consent).",
                sess(&[("project", s("Project id (default local)")), ("revision", s("Revision (default r1)")), ("load_case", s("")), ("id", s(""))], &[]),
                out("viaform.measure/1 record")),
            Cmd::new("probe.reset", D, "Disconnect and drop the hub session.", crate::sch::reset(), out("{dropped}")),
        ]
    }
}
