//! Results: traces of every analysis (JSON through serde, CSV by `Dataset::to_csv`),
//! the operating point report and measure values.

use std::collections::BTreeMap;
use std::fmt::Write;

use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Trace {
    /// `v(node)`, `i(element)`, `onoise`, `inoise`.
    pub name: String,
    /// Real part (or the value of a real analysis).
    pub values: Vec<f64>,
    /// Imaginary part (AC only).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub imag: Option<Vec<f64>>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Dataset {
    /// `dc`, `ac`, `tran` or `noise`.
    pub analysis: String,
    /// Name of the swept variable: `time`, `frequency` or the swept source.
    pub sweep: String,
    pub x: Vec<f64>,
    pub traces: Vec<Trace>,
    /// Scalar results attached to the run (integrated noise, step counts).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub scalars: BTreeMap<String, f64>,
}

impl Dataset {
    pub fn trace(&self, name: &str) -> Option<&Trace> {
        let n = name.to_ascii_lowercase();
        self.traces.iter().find(|t| t.name == n)
    }

    /// Keeps only the named traces (unknown names are ignored).
    pub fn retain(&mut self, names: &[String]) {
        let wanted: Vec<String> = names.iter().map(|n| n.to_ascii_lowercase()).collect();
        self.traces.retain(|t| wanted.contains(&t.name));
    }

    /// CSV with a header. Complex traces give magnitude in dB and phase in degrees.
    pub fn to_csv(&self) -> String {
        let mut s = String::new();
        s.push_str(&self.sweep);
        for t in &self.traces {
            if t.imag.is_some() {
                let _ = write!(s, ",{}_db,{}_deg", t.name, t.name);
            } else {
                let _ = write!(s, ",{}", t.name);
            }
        }
        s.push('\n');
        for (i, x) in self.x.iter().enumerate() {
            let _ = write!(s, "{x:e}");
            for t in &self.traces {
                match &t.imag {
                    Some(im) => {
                        let (re, im) = (t.values[i], im[i]);
                        let mag = re.hypot(im);
                        let db = if mag > 0.0 { 20.0 * mag.log10() } else { -400.0 };
                        let _ = write!(s, ",{db:e},{:e}", im.atan2(re).to_degrees());
                    }
                    None => {
                        let _ = write!(s, ",{:e}", t.values[i]);
                    }
                }
            }
            s.push('\n');
        }
        s
    }
}

/// Operating point of one device.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DeviceOp {
    pub name: String,
    pub kind: String,
    pub values: BTreeMap<String, f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub region: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct OpReport {
    /// `newton`, `gmin_stepping` or `source_stepping`.
    pub method: String,
    pub iterations: usize,
    pub nodes: BTreeMap<String, f64>,
    pub currents: BTreeMap<String, f64>,
    pub devices: Vec<DeviceOp>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MeasResult {
    pub name: String,
    pub analysis: String,
    pub value: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SimResult {
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub op: Option<OpReport>,
    pub datasets: Vec<Dataset>,
    pub measures: Vec<MeasResult>,
    pub warnings: Vec<String>,
}

impl SimResult {
    pub fn dataset(&self, analysis: &str) -> Option<&Dataset> {
        self.datasets.iter().find(|d| d.analysis == analysis)
    }
    pub fn measure(&self, name: &str) -> Option<f64> {
        self.measures.iter().find(|m| m.name == name).and_then(|m| m.value)
    }
}
