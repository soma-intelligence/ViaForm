//! Touchstone reader and writer (`.s1p` to `.sNp`, version 1 data with the common version 2
//! keywords), written from the published format description.
//!
//! The reader takes S, Z or Y data in RI, MA or DB form and returns S parameters (Z and Y
//! are denormalised by `R` and converted). The writer emits S data; with RI values and
//! hertz units the text reads back to the same bits, because each number is printed with
//! the shortest digits that round-trip.

use crate::math::{C64, CMat};
use crate::sparams::{SParams, y_to_s, z_to_s};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// How complex values are written.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "UPPERCASE")]
pub enum Format {
    /// Real and imaginary parts.
    #[default]
    Ri,
    /// Magnitude and angle in degrees.
    Ma,
    /// Magnitude in dB and angle in degrees.
    Db,
}

/// Frequency unit of the file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "UPPERCASE")]
pub enum FreqUnit {
    #[default]
    Hz,
    Khz,
    Mhz,
    Ghz,
}

impl FreqUnit {
    fn scale(self) -> f64 {
        match self {
            FreqUnit::Hz => 1.0,
            FreqUnit::Khz => 1e3,
            FreqUnit::Mhz => 1e6,
            FreqUnit::Ghz => 1e9,
        }
    }
    fn name(self) -> &'static str {
        match self {
            FreqUnit::Hz => "HZ",
            FreqUnit::Khz => "KHZ",
            FreqUnit::Mhz => "MHZ",
            FreqUnit::Ghz => "GHZ",
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Param {
    S,
    Y,
    Z,
}

/// Port count from a file name such as `channel.s4p`.
pub fn ports_from_name(name: &str) -> Option<usize> {
    let lower = name.to_ascii_lowercase();
    let ext = lower.rsplit('.').next()?;
    let digits = ext.strip_prefix('s')?.strip_suffix('p')?;
    digits.parse().ok().filter(|n| *n > 0)
}

/// Reads Touchstone text holding `ports` ports. A `[Number of Ports]` keyword wins over
/// the argument.
pub fn read(text: &str, ports: usize) -> Result<SParams, String> {
    let mut unit = FreqUnit::Ghz;
    let mut param = Param::S;
    let mut fmt = Format::Ma;
    let mut r = 50.0;
    let mut seen_option = false;
    let mut n = ports;
    let mut order_12_21 = false;
    let mut nums: Vec<f64> = Vec::new();
    for (ln, raw) in text.lines().enumerate() {
        let line = raw.split('!').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix('#') {
            if seen_option {
                continue; // later option lines are ignored by the format
            }
            seen_option = true;
            let toks: Vec<String> = rest.split_whitespace().map(|t| t.to_ascii_uppercase()).collect();
            let mut i = 0;
            while i < toks.len() {
                match toks[i].as_str() {
                    "HZ" => unit = FreqUnit::Hz,
                    "KHZ" => unit = FreqUnit::Khz,
                    "MHZ" => unit = FreqUnit::Mhz,
                    "GHZ" => unit = FreqUnit::Ghz,
                    "S" => param = Param::S,
                    "Y" => param = Param::Y,
                    "Z" => param = Param::Z,
                    "G" | "H" => return Err(format!("line {}: {} parameters are not supported", ln + 1, toks[i])),
                    "RI" => fmt = Format::Ri,
                    "MA" => fmt = Format::Ma,
                    "DB" => fmt = Format::Db,
                    "R" => {
                        i += 1;
                        r = toks
                            .get(i)
                            .and_then(|t| t.parse().ok())
                            .ok_or_else(|| format!("line {}: R needs a number", ln + 1))?;
                    }
                    other => return Err(format!("line {}: unknown option `{other}`", ln + 1)),
                }
                i += 1;
            }
            continue;
        }
        if line.starts_with('[') {
            let lower = line.to_ascii_lowercase();
            let value = line.split(']').nth(1).unwrap_or("").trim();
            if lower.starts_with("[number of ports]") {
                n = value.parse().map_err(|_| format!("line {}: bad port count", ln + 1))?;
            } else if lower.starts_with("[two-port data order]") {
                order_12_21 = value.starts_with("12_21");
            } else if lower.starts_with("[end]") {
                break;
            }
            continue;
        }
        for tok in line.split_whitespace() {
            nums.push(tok.parse().map_err(|_| format!("line {}: `{tok}` is not a number", ln + 1))?);
        }
    }
    if n == 0 {
        return Err("port count must be at least 1".into());
    }
    let rec = 1 + 2 * n * n;
    let mut sp = SParams::new(r, n);
    let mut i = 0;
    while i + rec <= nums.len() {
        let f = nums[i] * unit.scale();
        if let Some(&last) = sp.freqs.last()
            && f <= last
        {
            break; // two-port noise data follows
        }
        let mut m = CMat::zeros(n, n);
        for k in 0..n * n {
            let (a, b) = (nums[i + 1 + 2 * k], nums[i + 2 + 2 * k]);
            let v = match fmt {
                Format::Ri => C64::new(a, b),
                Format::Ma => C64::polar(a, b.to_radians()),
                Format::Db => C64::polar(10f64.powf(a / 20.0), b.to_radians()),
            };
            let (row, col) = if n == 2 && !order_12_21 { (k % 2, k / 2) } else { (k / n, k % n) };
            m.set(row, col, v);
        }
        let s = match param {
            Param::S => m,
            Param::Z => z_to_s(&m.scale(C64::real(r)), r).ok_or_else(|| format!("singular Z at {f} Hz"))?,
            Param::Y => y_to_s(&m.scale(C64::real(1.0 / r)), r).ok_or_else(|| format!("singular Y at {f} Hz"))?,
        };
        sp.push(f, s);
        i += rec;
    }
    if sp.is_empty() {
        return Err(format!("no complete {n}-port data record"));
    }
    if i < nums.len() && sp.ports != 2 {
        return Err(format!("{} numbers left over after the last {n}-port record", nums.len() - i));
    }
    Ok(sp)
}

/// Writer options.
#[derive(Clone, Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WriteOptions {
    #[serde(default)]
    pub format: Format,
    #[serde(default)]
    pub unit: FreqUnit,
    /// Comment lines written at the top (each prefixed with `!`).
    #[serde(default)]
    pub comment: Option<String>,
}

fn pair(v: C64, fmt: Format) -> (f64, f64) {
    match fmt {
        Format::Ri => (v.re, v.im),
        Format::Ma => (v.abs(), v.arg().to_degrees()),
        Format::Db => (crate::sparams::db(v), v.arg().to_degrees()),
    }
}

/// Writes S parameters as Touchstone version 1 text.
pub fn write(sp: &SParams, opt: &WriteOptions) -> String {
    let n = sp.ports;
    let mut out = String::new();
    if let Some(c) = &opt.comment {
        for l in c.lines() {
            out.push_str("! ");
            out.push_str(l);
            out.push('\n');
        }
    }
    let fname = match opt.format {
        Format::Ri => "RI",
        Format::Ma => "MA",
        Format::Db => "DB",
    };
    out.push_str(&format!("# {} S {} R {:e}\n", opt.unit.name(), fname, sp.z0));
    for (f, m) in sp.freqs.iter().zip(&sp.data) {
        out.push_str(&format!("{:e}", f / opt.unit.scale()));
        let order: Vec<(usize, usize)> = if n == 2 {
            vec![(0, 0), (1, 0), (0, 1), (1, 1)]
        } else {
            (0..n).flat_map(|r| (0..n).map(move |c| (r, c))).collect()
        };
        for (k, (r, c)) in order.iter().enumerate() {
            if n > 2 && k > 0 && (k % n).is_multiple_of(4) {
                out.push_str("\n ");
            }
            let (a, b) = pair(m.get(*r, *c), opt.format);
            out.push_str(&format!(" {a:e} {b:e}"));
        }
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn port_count_from_name() {
        assert_eq!(ports_from_name("a/b/chan.S4P"), Some(4));
        assert_eq!(ports_from_name("x.s12p"), Some(12));
        assert_eq!(ports_from_name("x.txt"), None);
    }

    #[test]
    fn reads_ma_ghz_two_port_in_21_order() {
        let t = "! demo\n# GHz S MA R 50\n1 0.5 0 0.9 -90 0.8 -90 0.4 180\n";
        let s = read(t, 2).unwrap();
        assert_eq!(s.freqs, vec![1e9]);
        let m = &s.data[0];
        assert!((m.get(1, 0) - C64::new(0.0, -0.9)).abs() < 1e-12); // second pair is S21
        assert!((m.get(0, 1) - C64::new(0.0, -0.8)).abs() < 1e-12);
        assert!((m.get(1, 1) - C64::new(-0.4, 0.0)).abs() < 1e-12);
    }

    #[test]
    fn reads_db_and_z() {
        let t = "# MHZ Z RI R 50\n100 1 0 0 0 0 0 1 0\n";
        let s = read(t, 2).unwrap();
        // Z = 50 ohm on the diagonal and no coupling: matched, no transmission.
        assert!(s.data[0].get(0, 0).abs() < 1e-12);
        let t = "# HZ S DB R 50\n1e9 -6.020599913279624 0\n";
        let s = read(t, 1).unwrap();
        assert!((s.data[0].get(0, 0).re - 0.5).abs() < 1e-12);
    }
}
