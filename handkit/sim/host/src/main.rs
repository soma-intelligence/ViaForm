//! handkit-host: the HandKit fast-start driver. Runs the fw-core firmware on the Mac and drives
//! the Feetech servo buses through 1 to 3 USB to half-duplex TTL bus adapters, no carrier
//! board. Guide: docs/handkit/firmware/fast-start.md.

mod adapter;
mod hand;
mod keys;
mod policy;
mod rate;
mod serial;

use std::cell::RefCell;
use std::io::{Read, Write};
use std::rc::Rc;
use std::time::Duration;

use handkit_fw_core::host::{self, Msg, fault, flag};
use handkit_fw_core::{BAUD, Config, GraspMode, JOINT_NAMES, N_BUSES, N_SERVOS, SERVO_NAMES, Series, bus, feetech, is_sts, mapping};

use adapter::{Adapter, Clock, Echo, Opts, SysClock};
use hand::Hand;
use policy::CatchPlan;

const USAGE: &str = "\
handkit-host: HandKit fast start, the fw-core firmware on the Mac over USB bus adapters

USAGE: handkit-host [OPTIONS] <COMMAND> [ARGS]

Bus mapping (a path given for several buses means they share that adapter, run in turn):
  --port PATH            all three buses on one adapter
  --fingers PATH         fingers bus: ids 2 3 5 6 8 9 11 12 (STS3215)
  --thumb PATH           thumb bus: ids 13 15 16 (STS3215) + 1 4 7 10 14 (SC09, palm lead)
  --wrist PATH           wrist bus: ids 17 18 (STS3215)
  Use /dev/cu.* on macOS (not /dev/tty.*). An unmapped bus reads as absent servos.

Options:
  --hz N|auto            control tick rate (default auto: measured, 500 Hz if the buses fit)
  --usb-timeout-ms N     USB round-trip allowance per read (default 4; FTDI at 16 ms latency: 20)
  --latency-us N         macOS driver receive latency, IOSSDATALAT (default 1, 0 = leave)
  --echo auto|on|off     adapter echoes its own TX bytes (default auto-detect)
  --cap-pm N             clamp every torque cap to N per mille (bring-up: 250)
  --calib FILE           lines 'id dir offset_counts' (dir +1 or -1), '#' comments
  --thumb-reads N        SC09 READs per tick on the thumb bus (default 3 of 5)
  --policy FILE          catch policy (default docs/handkit/sim/train/policy.json)
  --default-poses        ignore the policy, use fw-core's preshape and close poses
  --no-current-estimate  do not feed the load-based current estimate to the limiter
  --for-ms N             run N ms, then release, relax and exit (no keyboard needed)
  --listen ADDR          serve: TCP address (default 127.0.0.1:7878)
  -h, --help

Commands:
  scan                   ping ids 1..18 on every adapter, read model, firmware, position
  set-id FROM TO [--series sts|scs]   change one servo's id (one servo with FROM on the wires)
  center                 read every mapped servo, print counts and joint angles (torque untouched)
  hold                   arm at the present pose and hold
  open | preshape        arm, then go to the open (all zero) or preshape pose
  close [SPEED] [STRENGTH]  arm, preshape 0.4 s, then close (fractions 0..1)
  release                arm, ramp to preshape over 0.3 s, then open
  catch --in-ms N        arm, preshape, fire the closure N ms from now (policy speed, strength,
                         wrist softening), or earlier on a load contact
  relax                  torque off broadcast on every adapter, exit
  estop                  torque off broadcast three times on every adapter, exit
  monitor                read the servos (torque untouched): temperatures, loads, derate, current
  serve                  firmware + TCP socket speaking the Pico's host protocol (protocol.md)
  bench [--n N]          measure USB round trips and tick time on every adapter
  estimate [--rt-us N]   print estimated tick rates per adapter layout (no hardware)

Keys while running: SPACE e-stop (latched), c clear + re-arm, r release, q release, relax
and quit. Ctrl-C: e-stop (torque off x3 on every bus) and exit.
";

struct Args {
    buses: [Option<String>; N_BUSES],
    hz: Option<u32>,
    opts: Opts,
    latency_us: u32,
    cap_pm: Option<u16>,
    calib: Option<String>,
    thumb_reads: Option<u8>,
    policy: Option<String>,
    default_poses: bool,
    no_current_estimate: bool,
    for_ms: Option<u64>,
    listen: String,
    in_ms: Option<u64>,
    series: Option<Series>,
    n: usize,
    rt_us: Vec<u32>,
    cmd: String,
    pos: Vec<String>,
}

fn die(msg: &str) -> ! {
    keys::restore_stdin();
    eprintln!("error: {msg}");
    std::process::exit(2);
}

fn parse_args() -> Args {
    let mut a = Args {
        buses: [None, None, None],
        hz: None,
        opts: Opts::default(),
        latency_us: 1,
        cap_pm: None,
        calib: None,
        thumb_reads: None,
        policy: None,
        default_poses: false,
        no_current_estimate: false,
        for_ms: None,
        listen: "127.0.0.1:7878".into(),
        in_ms: None,
        series: None,
        n: 200,
        rt_us: vec![],
        cmd: String::new(),
        pos: vec![],
    };
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let mut i = 0;
    let val = |i: &mut usize, name: &str| -> String {
        *i += 1;
        argv.get(*i).cloned().unwrap_or_else(|| die(&format!("{name} needs a value")))
    };
    fn num<T: std::str::FromStr>(s: &str, name: &str) -> T {
        s.parse().unwrap_or_else(|_| die(&format!("{name}: bad number '{s}'")))
    }
    while i < argv.len() {
        let s = argv[i].clone();
        match s.as_str() {
            "-h" | "--help" | "help" => {
                print!("{USAGE}");
                std::process::exit(0);
            }
            "--port" => {
                let p = val(&mut i, &s);
                a.buses = [Some(p.clone()), Some(p.clone()), Some(p)];
            }
            "--fingers" => a.buses[bus::FINGERS] = Some(val(&mut i, &s)),
            "--thumb" => a.buses[bus::THUMB] = Some(val(&mut i, &s)),
            "--wrist" => a.buses[bus::WRIST] = Some(val(&mut i, &s)),
            "--hz" => {
                let v = val(&mut i, &s);
                a.hz = if v == "auto" { None } else { Some(num::<u32>(&v, "--hz").clamp(1, 500)) };
            }
            "--usb-timeout-ms" => a.opts.usb_timeout_us = (num::<f64>(&val(&mut i, &s), &s) * 1000.0) as u32,
            "--latency-us" => a.latency_us = num(&val(&mut i, &s), &s),
            "--echo" => {
                a.opts.echo = match val(&mut i, &s).as_str() {
                    "auto" => Echo::Auto,
                    "on" => Echo::On,
                    "off" => Echo::Off,
                    o => die(&format!("--echo: auto, on or off, not {o}")),
                }
            }
            "--cap-pm" => a.cap_pm = Some(num::<u16>(&val(&mut i, &s), &s).min(1000)),
            "--calib" => a.calib = Some(val(&mut i, &s)),
            "--thumb-reads" => a.thumb_reads = Some(num::<u8>(&val(&mut i, &s), &s).clamp(1, 5)),
            "--policy" => a.policy = Some(val(&mut i, &s)),
            "--default-poses" => a.default_poses = true,
            "--no-current-estimate" => a.no_current_estimate = true,
            "--for-ms" => a.for_ms = Some(num(&val(&mut i, &s), &s)),
            "--listen" => a.listen = val(&mut i, &s),
            "--in-ms" => a.in_ms = Some(num(&val(&mut i, &s), &s)),
            "--series" => {
                a.series = Some(match val(&mut i, &s).as_str() {
                    "sts" => Series::Sts,
                    "scs" => Series::Scs,
                    o => die(&format!("--series: sts or scs, not {o}")),
                })
            }
            "--n" => a.n = num::<usize>(&val(&mut i, &s), &s).max(10),
            "--rt-us" => a.rt_us.push(num(&val(&mut i, &s), &s)),
            _ if s.starts_with('-') && s.len() > 1 && s.parse::<f64>().is_err() => die(&format!("unknown option {s} (see --help)")),
            _ => {
                if a.cmd.is_empty() {
                    a.cmd = s;
                } else {
                    a.pos.push(s);
                }
            }
        }
        i += 1;
    }
    if a.cmd.is_empty() {
        print!("{USAGE}");
        std::process::exit(2);
    }
    a
}

fn build_config(a: &Args) -> Config {
    let mut cfg = Config::default();
    if let Some(path) = &a.calib {
        let text = std::fs::read_to_string(path).unwrap_or_else(|e| die(&format!("{path}: {e}")));
        for (ln, line) in text.lines().enumerate() {
            let line = line.split('#').next().unwrap_or("").trim();
            if line.is_empty() {
                continue;
            }
            let f: Vec<&str> = line.split_whitespace().collect();
            let msg = format!("{path}:{}: want 'id dir offset'", ln + 1);
            if f.len() != 3 {
                die(&msg);
            }
            let id: usize = f[0].parse().unwrap_or_else(|_| die(&msg));
            let dir: i8 = f[1].parse().unwrap_or_else(|_| die(&msg));
            let off: i16 = f[2].parse().unwrap_or_else(|_| die(&msg));
            if !(1..=N_SERVOS).contains(&id) || !(dir == 1 || dir == -1) {
                die(&msg);
            }
            cfg.dir[id - 1] = dir;
            cfg.offset_counts[id - 1] = off;
        }
    }
    if let Some(c) = a.cap_pm {
        for i in 0..N_SERVOS {
            cfg.torque_cap[i] = cfg.torque_cap[i].min(c);
            if cfg.hold_cap[i] > 0 {
                cfg.hold_cap[i] = cfg.hold_cap[i].min(c);
            }
        }
    }
    if let Some(r) = a.thumb_reads {
        cfg.read_group[bus::THUMB] = r;
    }
    cfg
}

/// Opened adapters and, per bus, the index of its adapter.
struct Rig {
    adapters: Vec<Rc<RefCell<Adapter>>>,
    of_bus: [Option<usize>; N_BUSES],
    clock: Rc<dyn Clock>,
}

impl Rig {
    fn open(a: &Args) -> Rig {
        let clock: Rc<dyn Clock> = Rc::new(SysClock::new());
        let mut paths: Vec<String> = Vec::new();
        let mut of_bus = [None; N_BUSES];
        for b in 0..N_BUSES {
            if let Some(p) = &a.buses[b] {
                let k = paths.iter().position(|x| x == p).unwrap_or_else(|| {
                    paths.push(p.clone());
                    paths.len() - 1
                });
                of_bus[b] = Some(k);
            }
        }
        if paths.is_empty() {
            die("no adapter: give --port PATH, or --fingers / --thumb / --wrist PATH");
        }
        let mut adapters = Vec::new();
        for p in &paths {
            if p.starts_with("/dev/tty.") {
                eprintln!("warning: {p}: use the /dev/cu.* node on macOS (tty.* waits for carrier)");
            }
            let tty = serial::Tty::open(p, BAUD, a.latency_us).unwrap_or_else(|e| die(&format!("{p}: {e}")));
            adapters.push(Rc::new(RefCell::new(Adapter::new(p, Box::new(tty), clock.clone(), a.opts))));
        }
        for b in 0..N_BUSES {
            if of_bus[b].is_none() {
                eprintln!("note: {} bus not mapped, its servos read as absent", bus::NAMES[b]);
            }
        }
        Rig { adapters, of_bus, clock }
    }

    fn buses_of(&self, k: usize) -> Vec<&'static str> {
        (0..N_BUSES).filter(|&b| self.of_bus[b] == Some(k)).map(|b| bus::NAMES[b]).collect()
    }

    fn adapter_for_servo(&self, i: usize) -> Option<Rc<RefCell<Adapter>>> {
        self.of_bus[bus::of(i)].map(|k| self.adapters[k].clone())
    }
}

/// One unicast instruction with a status reply: (error byte, params).
fn ask(ad: &mut Adapter, id: u8, tx: &[u8], params: usize) -> Option<(u8, Vec<u8>)> {
    let expect = feetech::OVERHEAD + params;
    let rx = ad.run(tx, expect, feetech::wire_us(expect, BAUD) + 200);
    let (p, _) = feetech::find_packet(&rx)?;
    (p.id == id && p.params.len() == params).then(|| (p.code, p.params.to_vec()))
}

fn ping(ad: &mut Adapter, id: u8) -> bool {
    let mut b = [0u8; 16];
    let n = feetech::encode_ping(id, &mut b);
    ask(ad, id, &b[..n], 0).is_some()
}

fn read(ad: &mut Adapter, id: u8, addr: u8, len: u8) -> Option<Vec<u8>> {
    let mut b = [0u8; 16];
    let n = feetech::encode_read(id, addr, len, &mut b);
    ask(ad, id, &b[..n], len as usize).map(|r| r.1)
}

fn write(ad: &mut Adapter, id: u8, addr: u8, data: &[u8]) -> bool {
    let mut b = [0u8; 32];
    let n = feetech::encode_write(id, addr, data, &mut b);
    ask(ad, id, &b[..n], 0).is_some()
}

/// Model from registers 0..4 (firmware major, minor, END byte, model low, model high).
fn model_of(r: &[u8]) -> (String, Option<Series>) {
    let le = r[3] as u16 | (r[4] as u16) << 8;
    let be = (r[3] as u16) << 8 | r[4] as u16;
    let known = |m: u16| match m {
        777 => Some(("STS3215", Series::Sts)),
        2825 => Some(("STS3250", Series::Sts)),
        1284 => Some(("SCS0009 (SC09)", Series::Scs)),
        _ => None,
    };
    for m in [le, be] {
        if let Some((n, s)) = known(m) {
            return (format!("{n} (model {m})"), Some(s));
        }
    }
    // Unknown model number: the END byte gives the protocol (1 = SCS big-endian).
    let s = match r[2] {
        1 => Some(Series::Scs),
        0 => Some(Series::Sts),
        _ => None,
    };
    (format!("unknown model bytes {:02X} {:02X} END {} (series guessed)", r[3], r[4], r[2]), s)
}

fn series_name(s: Series) -> &'static str {
    match s {
        Series::Sts => "STS3215",
        Series::Scs => "SC09",
    }
}

fn expected_series(i: usize) -> Series {
    if is_sts(i) { Series::Sts } else { Series::Scs }
}

fn cmd_scan(rig: &Rig) {
    let mut found_on: [Vec<usize>; N_SERVOS] = std::array::from_fn(|_| vec![]);
    for (k, ad) in rig.adapters.iter().enumerate() {
        let mut ad = ad.borrow_mut();
        println!("adapter {} (buses: {})", ad.name, rig.buses_of(k).join(", "));
        let mut missing = vec![];
        for id in 1..=N_SERVOS as u8 {
            let i = id as usize - 1;
            if !ping(&mut ad, id) {
                missing.push(id);
                continue;
            }
            found_on[i].push(k);
            let exp = expected_series(i);
            let (model, ser) = read(&mut ad, id, 0, 5).map(|r| model_of(&r)).unwrap_or(("model read failed".into(), None));
            let ser = ser.unwrap_or(exp);
            let fb = read(&mut ad, id, handkit_fw_core::FEEDBACK_ADDR, handkit_fw_core::FEEDBACK_LEN);
            let baud = read(&mut ad, id, feetech::sts::BAUD_RATE, 1).map(|r| r[0]);
            let mut notes = vec![];
            if ser != exp {
                notes.push(format!("WRONG SERIES: id {id} must be {}", series_name(exp)));
            }
            if rig.of_bus[bus::of(i)] != Some(k) {
                notes.push(format!("WRONG BUS: id {id} belongs on the {} bus", bus::NAMES[bus::of(i)]));
            }
            if baud.is_some_and(|b| b != 0) {
                notes.push(format!("baud register {} (want 0 = 1 Mbps)", baud.unwrap()));
            }
            let fbs = match fb {
                Some(p) => format!("pos {:4} V {:.1} T {:2}C", feetech::get_u16(ser, [p[0], p[1]]), p[6] as f32 / 10.0, p[7]),
                None => "feedback read failed".into(),
            };
            println!("  id {id:2} {:15} {model:28} {fbs}  {}", SERVO_NAMES[i], notes.join("; "));
        }
        let ms: Vec<String> = missing.iter().map(|x| x.to_string()).collect();
        println!("  no reply: {}", if ms.is_empty() { "none".into() } else { ms.join(" ") });
        let s = &ad.stats;
        println!("  echo {:?}, {} reads, {} timeouts, median round trip {} us", ad.echo(), s.reads, s.timeouts, rate::percentile(&s.rt_us.iter().copied().collect::<Vec<_>>(), 50));
    }
    for i in 0..N_SERVOS {
        if found_on[i].len() > 1 {
            println!("DUPLICATE: id {} answers on {} adapters", i + 1, found_on[i].len());
        }
    }
}

fn cmd_set_id(rig: &Rig, a: &Args) {
    if a.pos.len() != 2 {
        die("set-id FROM TO");
    }
    let from: u8 = a.pos[0].parse().unwrap_or_else(|_| die("set-id: FROM is a number"));
    let to: u8 = a.pos[1].parse().unwrap_or_else(|_| die("set-id: TO is a number"));
    if !(1..=253).contains(&from) || !(1..=N_SERVOS as u8).contains(&to) {
        die("set-id: FROM 1..253, TO 1..18");
    }
    let hits: Vec<usize> = (0..rig.adapters.len()).filter(|&k| ping(&mut rig.adapters[k].borrow_mut(), from)).collect();
    let k = match hits.as_slice() {
        [k] => *k,
        [] => die(&format!("no servo answers id {from}")),
        _ => die(&format!("id {from} answers on {} adapters: unplug all but one", hits.len())),
    };
    let mut ad = rig.adapters[k].borrow_mut();
    if from != to && ping(&mut ad, to) {
        die(&format!("id {to} already answers on {}: unplug it first", ad.name));
    }
    let ser = a.series.or_else(|| read(&mut ad, from, 0, 5).and_then(|r| model_of(&r).1)).unwrap_or_else(|| die("cannot tell the series: pass --series sts|scs"));
    let lock = if ser == Series::Sts { feetech::sts::LOCK } else { feetech::scs::LOCK };
    let exp = expected_series(to as usize - 1);
    if ser != exp {
        eprintln!("warning: id {to} ({}) must be a {}, this servo is a {}", SERVO_NAMES[to as usize - 1], series_name(exp), series_name(ser));
    }
    if !write(&mut ad, from, lock, &[0]) {
        die("unlock failed");
    }
    if !write(&mut ad, from, feetech::sts::ID, &[to]) {
        die("id write got no reply (it may still have changed: run scan)");
    }
    std::thread::sleep(Duration::from_millis(20));
    if !write(&mut ad, to, lock, &[1]) {
        eprintln!("warning: lock on the new id failed");
    }
    if ping(&mut ad, to) {
        let b = bus::of(to as usize - 1);
        println!("id {from} -> {to} ({}, {}, {} bus) on {}: ok, label the cable", SERVO_NAMES[to as usize - 1], series_name(ser), bus::NAMES[b], ad.name);
    } else {
        die(&format!("id {to} does not answer after the change"));
    }
}

fn cmd_center(rig: &Rig, cfg: &Config) {
    let mut spool = [0.0f32; N_SERVOS];
    println!("id  servo           series  counts  centre+off  delta  spool deg   V    T");
    for i in 0..N_SERVOS {
        let id = (i + 1) as u8;
        let Some(ad) = rig.adapter_for_servo(i) else {
            println!("{id:2}  {:15} bus not mapped", SERVO_NAMES[i]);
            continue;
        };
        let s = cfg.series[i];
        match read(&mut ad.borrow_mut(), id, handkit_fw_core::FEEDBACK_ADDR, handkit_fw_core::FEEDBACK_LEN) {
            Some(p) => {
                let c = feetech::get_u16(s, [p[0], p[1]]);
                let centre = mapping::series_scale(s).1 as i32 + cfg.offset_counts[i] as i32;
                spool[i] = mapping::counts_to_spool(cfg, i, c);
                println!("{id:2}  {:15} {:7} {c:6}  {centre:10}  {:5}  {:9.1}  {:4.1}  {:3}", SERVO_NAMES[i], series_name(s), c as i32 - centre, spool[i].to_degrees(), p[6] as f32 / 10.0, p[7]);
            }
            None => println!("{id:2}  {:15} no reply", SERVO_NAMES[i]),
        }
    }
    let q = mapping::spool_to_joint(cfg, &spool);
    println!("\njoint angles from these readings (missing servos count as 0):");
    for j in 0..q.len() {
        print!("  {:15} {:6.1}{}", JOINT_NAMES[j], q[j].to_degrees(), if j % 3 == 2 { "\n" } else { "" });
    }
    println!();
}

fn cmd_relax(rig: &Rig, times: usize) {
    let mut p = [0u8; 16];
    let n = feetech::encode_write(feetech::BROADCAST, feetech::sts::TORQUE_ENABLE, &[0], &mut p);
    for ad in &rig.adapters {
        let mut ad = ad.borrow_mut();
        for _ in 0..times {
            ad.run(&p[..n], 0, 0);
            std::thread::sleep(Duration::from_micros(300));
        }
        println!("torque off x{times} on {}", ad.name);
    }
}

fn stats_line(v: &[u32]) -> String {
    if v.is_empty() {
        return "no samples".into();
    }
    format!("min {} / median {} / p95 {} / max {} us", rate::percentile(v, 0), rate::percentile(v, 50), rate::percentile(v, 95), rate::percentile(v, 100))
}

/// Unarmed ticks back to back (reads only, torque untouched); returns the tick durations.
fn measure_ticks(rig: &Rig, cfg: &Config, n: usize) -> Vec<u32> {
    let mut h = Hand::new(rig.adapters.clone(), rig.of_bus, cfg.clone(), rig.clock.clone());
    h.current_estimate = false;
    let mut v = Vec::with_capacity(n);
    for k in 0..n + 10 {
        let t0 = h.now_us();
        h.tick();
        if k >= 10 {
            v.push((h.now_us() - t0) as u32);
        }
    }
    v
}

fn cmd_bench(rig: &Rig, cfg: &Config, n: usize) {
    for (k, ad) in rig.adapters.iter().enumerate() {
        let mut ad = ad.borrow_mut();
        let ids: Vec<u8> = (0..N_SERVOS).filter(|&i| rig.of_bus[bus::of(i)] == Some(k)).map(|i| (i + 1) as u8).collect();
        let Some(&id) = ids.iter().find(|&&id| ping(&mut ad, id)) else {
            println!("{}: no servo answers, skipped", ad.name);
            continue;
        };
        let mut rt = Vec::new();
        for _ in 0..n {
            let t0 = rig.clock.now_us();
            let ok = ping(&mut ad, id);
            if ok {
                rt.push((rig.clock.now_us() - t0) as u32);
            }
        }
        println!("{} (buses {}): PING id {id}, {} of {n} replies: {}", ad.name, rig.buses_of(k).join(", "), rt.len(), stats_line(&rt));
        println!("  wire time of a ping round trip at 1 Mbps: {} us, so USB adds about {} us", feetech::wire_us(12, BAUD) + 20, rate::percentile(&rt, 50).saturating_sub(feetech::wire_us(12, BAUD) + 20));
    }
    let v = measure_ticks(rig, cfg, n);
    let p = rate::choose_period_us(&v);
    println!("full tick (all mapped buses, reads only, unarmed): {}", stats_line(&v));
    println!("picked tick: {} us = {:.0} Hz (p95 + 15 %, from {:?})", p, 1e6 / p as f32, rate::PERIODS_US);
    for ad in &rig.adapters {
        let a = ad.borrow();
        let s = &a.stats;
        println!("  {}: {} reads, {} timeouts, {} short, echo {:?}", a.name, s.reads, s.timeouts, s.short, a.echo());
    }
}

fn cmd_estimate(a: &Args) {
    let cfg = build_config(a);
    let rts = if a.rt_us.is_empty() { vec![1000, 2000, 4000, 16000] } else { a.rt_us.clone() };
    let layouts: [(&str, [usize; N_BUSES]); 4] = [
        ("3 adapters (fingers | thumb | wrist)", [0, 1, 2]),
        ("2 adapters (fingers | thumb + wrist)", [0, 1, 1]),
        ("2 adapters (fingers + wrist | thumb)", [0, 1, 0]),
        ("1 adapter (all three buses)", [0, 0, 0]),
    ];
    let sc = cfg.read_group[bus::THUMB] as f32 / 5.0;
    println!("Estimated tick per layout; every read costs wire time + RT of USB round trip; writes are");
    println!("pipelined. STS3215 feedback = tick rate; SC09 feedback = tick rate x {}/5 (round robin).", cfg.read_group[bus::THUMB]);
    println!("{:40} {:>8} {:>10} {:>12} {:>10}", "layout", "RT us", "need us", "tick", "SC09 Hz");
    for (name, l) in layouts {
        for &rt in &rts {
            let need = rate::layout_tick_us(&cfg, l, rt);
            let p = rate::period_for(need);
            if need > *rate::PERIODS_US.last().unwrap() {
                println!("{name:40} {rt:8} {need:10} {:>11} {:>10}", "unusable", "-");
            } else {
                println!("{name:40} {rt:8} {need:10} {:>8.0} Hz {:10.0}", 1e6 / p as f32, 1e6 / p as f32 * sc);
            }
        }
    }
}

fn fault_name(c: u8) -> &'static str {
    match c {
        fault::OVERHEAT => "overheat",
        fault::OVERLOAD => "overload",
        fault::VOLTAGE => "voltage",
        fault::NO_REPLY => "no reply",
        fault::WATCHDOG => "watchdog",
        fault::ESTOP => "e-stop",
        fault::BAD_FRAME => "bad frame",
        fault::OVERCURRENT => "over current (estimate)",
        fault::FAN => "fan",
        _ => "?",
    }
}

fn flag_names(f: u16) -> String {
    let names = [
        (flag::ARMED, "armed"),
        (flag::WATCHDOG_HOLD, "wd-hold"),
        (flag::WATCHDOG_RELAXED, "wd-relaxed"),
        (flag::ESTOP_LATCHED, "ESTOP"),
        (flag::LOAD_SPIKE, "load-spike"),
        (flag::NO_REPLY, "no-reply"),
        (flag::CLAMPED, "clamped"),
        (flag::CATCH_PENDING, "catch-pending"),
        (flag::SUPPLY_LOW, "SUPPLY-LOW"),
        (flag::CURRENT_LIMIT, "current-limit"),
        (flag::FIRED_BY_CONTACT, "fired-by-contact"),
        (flag::THERMAL, "thermal"),
    ];
    names.iter().filter(|(b, _)| f & b != 0).map(|(_, n)| *n).collect::<Vec<_>>().join(" ")
}

#[derive(Clone, Copy, PartialEq)]
enum Action {
    Hold,
    Open,
    Preshape,
    Close { speed: Option<f32>, strength: Option<f32> },
    Release,
    Catch { in_ms: u64 },
    Monitor,
    Serve,
}

fn grasp(h: &mut Hand, mode: GraspMode, speed: f32, strength: f32) {
    let m = Msg::Grasp { host_us: h.host_us(), mode, speed_q8: policy::q8(speed), strength_q8: policy::q8(strength) };
    h.send(&m);
}

fn print_monitor(h: &Hand) {
    let cfg = h.fw.config();
    let t = h.fw.temperatures();
    let l = h.fw.loads();
    let d = h.fw.derate_pm();
    let hl = h.fw.hold_limited();
    let lim = h.fw.torque_limits();
    let seen = h.seen();
    let mut volt = [0u8; N_SERVOS];
    for a in &h.adapters {
        for (i, &v) in a.borrow().volt_dv.iter().enumerate() {
            if v != 0 {
                volt[i] = v;
            }
        }
    }
    println!("id servo           ser     bus      T C  load pm  limit  derate  hold  V     I est mA");
    for i in 0..N_SERVOS {
        if !seen[i] {
            println!("{:2} {:15} {:7} {:8} no feedback", i + 1, SERVO_NAMES[i], series_name(cfg.series[i]), bus::NAMES[bus::of(i)]);
            continue;
        }
        let stall = if cfg.series[i] == Series::Sts { rate::STS_STALL_MA } else { rate::SCS_STALL_MA };
        let ima = rate::IDLE_MA + l[i].unsigned_abs().min(1000) as u32 * stall / 1000;
        println!(
            "{:2} {:15} {:7} {:8} {:3}  {:7}  {:5}  {:6}  {:4}  {:4.1}  {:7}",
            i + 1,
            SERVO_NAMES[i],
            series_name(cfg.series[i]),
            bus::NAMES[bus::of(i)],
            t[i],
            l[i],
            lim[i],
            d[i],
            if hl[i] { "yes" } else { "" },
            volt[i] as f32 / 10.0,
            ima
        );
    }
    println!("current estimate {:.2} A (servo loads x datasheet stall current; no shunt)", h.est_ma as f32 / 1000.0);
}

fn run(rig: &Rig, a: &Args, action: Action) {
    let mut cfg = build_config(a);
    // Tick period: measured (auto) or forced.
    let period = match a.hz {
        Some(hz) => 1_000_000 / hz,
        None => {
            let v = measure_ticks(rig, &cfg, 120);
            let p = rate::choose_period_us(&v);
            println!("tick measured over 120 unarmed ticks: {}; running at {:.0} Hz", stats_line(&v), 1e6 / p as f32);
            p
        }
    };
    let (te, th) = rate::telemetry_divisors(period);
    cfg.telemetry_every = te;
    cfg.thermal_every = th;
    let plan = if a.default_poses {
        CatchPlan::defaults()
    } else {
        let path = a.policy.clone().unwrap_or_else(|| policy::DEFAULT_PATH.to_string());
        CatchPlan::load(&path).unwrap_or_else(|| {
            if a.policy.is_some() {
                die(&format!("{path}: cannot read"));
            }
            CatchPlan::defaults()
        })
    };
    let mut h = Hand::new(rig.adapters.clone(), rig.of_bus, cfg, rig.clock.clone());
    h.current_estimate = !a.no_current_estimate;
    let keys_on = keys::raw_stdin();
    let serving = action == Action::Serve;
    if action != Action::Monitor {
        h.init();
        let present = h.fw.servos_present();
        let miss: Vec<String> = (0..N_SERVOS).filter(|&i| !present[i]).map(|i| (i + 1).to_string()).collect();
        println!("armed, holding the present pose; servos missing: {}", if miss.is_empty() { "none".into() } else { miss.join(" ") });
    }
    if matches!(action, Action::Preshape | Action::Close { .. } | Action::Catch { .. }) {
        let m = Msg::Poses { preshape_mrad: policy::mrad(&plan.preshape), close_mrad: policy::mrad(&plan.close) };
        h.send(&m);
        println!("poses from {}{}", plan.source, if plan.missing.is_empty() { String::new() } else { format!(" (scripted values for {})", plan.missing.join(", ")) });
    }
    let t_start = h.now_us();
    let mut close_at: Option<(u64, f32, f32)> = None;
    match action {
        Action::Open => grasp(&mut h, GraspMode::Open, 1.0, 1.0),
        Action::Preshape => grasp(&mut h, GraspMode::Preshape, 1.0, 1.0),
        Action::Release => grasp(&mut h, GraspMode::Release, 1.0, 1.0),
        Action::Close { speed, strength } => {
            grasp(&mut h, GraspMode::Preshape, 1.0, 1.0);
            let s = speed.unwrap_or(plan.speed_limit());
            if s > plan.speed_limit() + 1e-3 {
                println!("note: speed {s:.2} is above what the MCPs follow ({:.2}); the servos saturate", plan.speed_limit());
            }
            close_at = Some((t_start + 400_000, s, strength.unwrap_or(1.0)));
        }
        Action::Catch { in_ms } => {
            if in_ms < 300 {
                println!("note: --in-ms {in_ms} leaves the preshape little time (300 ms or more advised)");
            }
            if plan.speed > plan.speed_limit() + 1e-3 {
                println!("note: policy speed {:.2} is above what the MCPs follow ({:.2})", plan.speed, plan.speed_limit());
            }
            let hu = h.host_us();
            let m = Msg::Catch {
                host_us: hu,
                fire_at_host_us: hu.wrapping_add((in_ms * 1000) as u32),
                speed_q8: policy::q8(plan.speed),
                strength_q8: policy::q8(plan.strength),
                wrist_q8: policy::q8(plan.wrist_soft),
                soft_10ms: (plan.soft_time_s * 100.0).round().clamp(0.0, 255.0) as u8,
            };
            h.send(&m);
            println!("catch fires in {in_ms} ms: speed {:.2}, strength {:.2}, wrist {:.2} for {:.0} ms; contact trigger: servo load only (no FSR)", plan.speed, plan.strength, plan.wrist_soft, plan.soft_time_s * 1000.0);
        }
        _ => {}
    }
    // serve: TCP socket.
    let listener = if serving {
        let l = std::net::TcpListener::bind(&a.listen).unwrap_or_else(|e| die(&format!("{}: {e}", a.listen)));
        l.set_nonblocking(true).ok();
        println!("serving the HandKit host protocol on tcp://{} (one client; the watchdog relaxes the hand 0.6 s without frames)", a.listen);
        Some(l)
    } else {
        None
    };
    let mut client: Option<std::net::TcpStream> = None;
    let mut out_pending: Vec<u8> = Vec::new();
    if keys_on {
        println!("keys: SPACE e-stop, c clear + arm, r release, q quit");
    }

    let mut deframer = host::Deframer::new();
    let mut last_ping = 0u64;
    let mut last_print = t_start;
    let mut durations: Vec<u32> = Vec::new();
    let mut overruns = 0u64;
    let mut quitting: Option<u64> = None;
    let mut out = [0u8; 4096];
    let mut next = h.now_us();
    loop {
        let t0 = h.now_us();
        if keys::stop_requested() {
            println!("\nstop signal: e-stop");
            h.send(&Msg::Estop);
            h.tick();
            h.torque_off_direct();
            keys::restore_stdin();
            std::process::exit(130);
        }
        if keys_on {
            while let Some(k) = keys::key() {
                match k {
                    b' ' => {
                        h.send(&Msg::Estop);
                        println!("E-STOP (latched; c clears and re-arms)");
                    }
                    b'c' => {
                        h.send(&Msg::Clear);
                        h.send(&Msg::Arm { enable: true });
                        println!("clear + arm");
                    }
                    b'r' => grasp(&mut h, GraspMode::Release, 1.0, 1.0),
                    b'q' => quitting = quitting.or(Some(t0)),
                    3 => quitting = quitting.or(Some(t0)),
                    _ => {}
                }
            }
        }
        if let Some(ms) = a.for_ms {
            if t0 >= t_start + ms * 1000 && quitting.is_none() {
                quitting = Some(t0);
            }
        }
        if let Some((at, s, st)) = close_at {
            if t0 >= at {
                grasp(&mut h, GraspMode::Close, s, st);
                close_at = None;
            }
        }
        // Host side: our own keepalive, or the TCP client.
        if let Some(l) = &listener {
            if let Ok((s, peer)) = l.accept() {
                s.set_nonblocking(true).ok();
                s.set_nodelay(true).ok();
                println!("client {peer} connected");
                client = Some(s);
                out_pending.clear();
            }
            let mut drop_client = false;
            if let Some(s) = client.as_mut() {
                let mut buf = [0u8; 4096];
                loop {
                    match s.read(&mut buf) {
                        Ok(0) => {
                            drop_client = true;
                            break;
                        }
                        Ok(n) => {
                            let now = h.now_us();
                            h.fw.on_host_bytes(&buf[..n], now);
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                        Err(_) => {
                            drop_client = true;
                            break;
                        }
                    }
                }
            }
            if drop_client {
                println!("client gone (watchdog takes over)");
                client = None;
            }
        } else if action != Action::Monitor && t0.saturating_sub(last_ping) >= 10_000 {
            last_ping = t0;
            let m = Msg::Ping { host_us: h.host_us() };
            h.send(&m);
        }

        h.tick();

        // Firmware output: faults to the terminal, everything to the client.
        let n = h.fw.host_tx(&mut out);
        if n > 0 {
            if client.is_some() {
                out_pending.extend_from_slice(&out[..n]);
            }
            for &b in &out[..n] {
                if let Some(Msg::Fault { code, servo }) = deframer.push(b) {
                    let who = if servo == 0 { "all".to_string() } else { format!("id {servo} {}", SERVO_NAMES.get(servo as usize - 1).unwrap_or(&"?")) };
                    println!("FAULT {} ({who})", fault_name(code));
                }
            }
            while let Some(m) = deframer.poll() {
                if let Msg::Fault { code, servo } = m {
                    println!("FAULT {} (servo {servo})", fault_name(code));
                }
            }
        }
        if let Some(s) = client.as_mut() {
            if !out_pending.is_empty() {
                match s.write(&out_pending) {
                    Ok(w) => {
                        out_pending.drain(..w);
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                    Err(_) => client = None,
                }
                if out_pending.len() > 1 << 16 {
                    out_pending.clear();
                }
            }
        }

        // Status.
        let now = h.now_us();
        let dt = (now - t0) as u32;
        durations.push(dt);
        if dt > period {
            overruns += 1;
        }
        let every = if action == Action::Monitor { 1_000_000 } else { 500_000 };
        if now - last_print >= every {
            last_print = now;
            if action == Action::Monitor {
                print_monitor(&h);
            }
            let tmax = h.fw.temperatures().iter().copied().max().unwrap_or(0);
            println!(
                "{:?} | {} | I est {:.1} A | V {:.1} | Tmax {} C | tick {:.0} Hz, loop {} | overruns {}",
                h.fw.mode(),
                flag_names(h.fw.flags()),
                h.est_ma as f32 / 1000.0,
                h.supply_mv() as f32 / 1000.0,
                tmax,
                1e6 / period as f32,
                stats_line(&durations),
                overruns
            );
            durations.clear();
        }

        // Quit: release (armed), then relax, then exit.
        if let Some(tq) = quitting {
            if action == Action::Monitor {
                break;
            }
            let el = now - tq;
            if el < 2 * period as u64 && h.fw.armed() && !matches!(h.fw.mode(), GraspMode::Open | GraspMode::Release) {
                grasp(&mut h, GraspMode::Release, 1.0, 1.0);
            }
            let released = matches!(h.fw.mode(), GraspMode::Open | GraspMode::Relaxed | GraspMode::Estop);
            if released || el > 800_000 {
                h.send(&Msg::Arm { enable: false });
                for _ in 0..3 {
                    h.tick();
                }
                println!("relaxed, exit");
                break;
            }
        }

        // Pace.
        next += period as u64;
        let now = h.now_us();
        if next < now {
            next = now;
        } else {
            let wait = next - now;
            if wait > 300 {
                std::thread::sleep(Duration::from_micros(wait - 250));
            }
            while h.now_us() < next {
                std::hint::spin_loop();
            }
        }
    }
    keys::restore_stdin();
}

fn main() {
    let a = parse_args();
    keys::install_signals();
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        serial::emergency_torque_off_all();
        keys::restore_stdin();
        prev(info);
    }));
    if a.cmd == "estimate" {
        cmd_estimate(&a);
        return;
    }
    let known = ["scan", "set-id", "center", "hold", "open", "preshape", "close", "release", "catch", "relax", "estop", "monitor", "serve", "bench"];
    if !known.contains(&a.cmd.as_str()) {
        die(&format!("unknown command {} (see --help)", a.cmd));
    }
    let rig = Rig::open(&a);
    let cfg = build_config(&a);
    let f = |k: usize| a.pos.get(k).map(|s| s.parse::<f32>().unwrap_or_else(|_| die("close SPEED STRENGTH are fractions 0..1")).clamp(0.0, 1.0));
    match a.cmd.as_str() {
        "scan" => cmd_scan(&rig),
        "set-id" => cmd_set_id(&rig, &a),
        "center" => cmd_center(&rig, &cfg),
        "relax" => cmd_relax(&rig, 1),
        "estop" => cmd_relax(&rig, handkit_fw_core::ESTOP_REPEAT),
        "bench" => cmd_bench(&rig, &cfg, a.n),
        "hold" => run(&rig, &a, Action::Hold),
        "open" => run(&rig, &a, Action::Open),
        "preshape" => run(&rig, &a, Action::Preshape),
        "close" => run(&rig, &a, Action::Close { speed: f(0), strength: f(1) }),
        "release" => run(&rig, &a, Action::Release),
        "catch" => {
            let ms = a.in_ms.or_else(|| a.pos.first().and_then(|s| s.parse().ok())).unwrap_or_else(|| die("catch --in-ms N"));
            run(&rig, &a, Action::Catch { in_ms: ms })
        }
        "monitor" => run(&rig, &a, Action::Monitor),
        "serve" => run(&rig, &a, Action::Serve),
        _ => unreachable!(),
    }
}
