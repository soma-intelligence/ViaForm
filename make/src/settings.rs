//! The Make settings saved in the project as `make.json`: printer, bed, nozzle, layer, material,
//! the printability limits, which outputs to write and per part choices.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::Path;

use serde::{Deserialize, Serialize};

pub const ENTRY: &str = "make.json";
pub const FORMAT: &str = "viaform-make-settings";
pub const VERSION: u64 = 1;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Settings {
    pub format: String,
    pub version: u64,
    pub printer: String,
    pub bed_mm: [f64; 3],
    pub nozzle_mm: f64,
    pub layer_mm: f64,
    pub material: String,
    /// Steepest overhang allowed, degrees from the bed.
    pub overhang_deg: f64,
    /// Thinnest wall allowed; None means twice the nozzle.
    pub min_wall_mm: Option<f64>,
    pub outputs: Outputs,
    /// Keyed by the part's source name (component or body).
    pub parts: BTreeMap<String, PartSettings>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            format: FORMAT.into(),
            version: VERSION,
            printer: "Generic 256".into(),
            bed_mm: [256.0, 256.0, 256.0],
            nozzle_mm: 0.4,
            layer_mm: 0.2,
            material: "PLA".into(),
            overhang_deg: 45.0,
            min_wall_mm: None,
            outputs: Outputs::default(),
            parts: BTreeMap::new(),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Outputs {
    pub step: bool,
    pub three_mf: bool,
    pub board: bool,
    pub drawings: bool,
    pub bom: bool,
    pub guide: bool,
    pub zip: bool,
}

impl Default for Outputs {
    fn default() -> Self {
        Outputs { step: true, three_mf: true, board: true, drawings: true, bom: true, guide: true, zip: false }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default)]
pub struct PartSettings {
    /// `print`, `machine` or `buy`.
    pub process: Option<String>,
    pub material: Option<String>,
    pub nozzle_mm: Option<f64>,
    /// `print_face` or `as_modelled`.
    pub orientation: Option<String>,
}

impl Settings {
    /// The thinnest wall allowed: the setting, else twice the nozzle.
    pub fn min_wall(&self) -> f64 {
        self.min_wall_mm.unwrap_or(2.0 * self.nozzle_mm)
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.version > VERSION {
            return Err(format!("make.json was written by a newer ViaForm (settings version {}); update ViaForm to build it", self.version));
        }
        if self.bed_mm.iter().any(|s| !s.is_finite() || *s <= 0.0) {
            return Err("Every side of the printer bed must be more than 0 mm".into());
        }
        if !(0.1..=2.0).contains(&self.nozzle_mm) {
            return Err(format!("The nozzle must be between 0.1 and 2 mm (it is {} mm)", self.nozzle_mm));
        }
        if !(0.0..=90.0).contains(&self.overhang_deg) {
            return Err(format!("The overhang limit must be between 0 and 90 degrees (it is {})", self.overhang_deg));
        }
        if !self.layer_mm.is_finite() || self.layer_mm <= 0.0 {
            return Err("The layer height must be more than 0 mm".into());
        }
        if let Some(w) = self.min_wall_mm
            && (!w.is_finite() || w <= 0.0)
        {
            return Err("The minimum wall must be more than 0 mm".into());
        }
        for (key, p) in &self.parts {
            if let Some(n) = p.nozzle_mm
                && !(0.1..=2.0).contains(&n)
            {
                return Err(format!("The nozzle for {key} must be between 0.1 and 2 mm (it is {n} mm)"));
            }
            if let Some(pr) = &p.process
                && !matches!(pr.as_str(), "print" | "machine" | "buy")
            {
                return Err(format!("The process for {key} must be print, machine or buy (it is \"{pr}\")"));
            }
            if let Some(o) = &p.orientation
                && !matches!(o.as_str(), "print_face" | "as_modelled")
            {
                return Err(format!("The orientation for {key} must be print_face or as_modelled (it is \"{o}\")"));
            }
        }
        Ok(())
    }
}

/// The settings saved in the project at `path`; None for a project saved without them.
pub fn read_from(path: &Path) -> Result<Option<Settings>, String> {
    let file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| format!("not a ViaForm project: {e}"))?;
    let Ok(mut entry) = zip.by_name(ENTRY) else { return Ok(None) };
    let mut v = Vec::new();
    entry.read_to_end(&mut v).map_err(|e| e.to_string())?;
    let s: Settings = serde_json::from_slice(&v).map_err(|e| format!("{ENTRY}: {e}"))?;
    s.validate()?;
    Ok(Some(s))
}

/// Writes `make.json` into the project at `path`, keeping every other entry as it is. The project
/// is rewritten beside itself and moved into place.
pub fn write_into(path: &Path, s: &Settings) -> Result<(), String> {
    s.validate()?;
    let file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| format!("not a ViaForm project: {e}"))?;
    if zip.by_name("viaform.json").is_err() {
        return Err("not a ViaForm project (no viaform.json)".into());
    }
    let part = path.with_extension("viaform-make-part");
    let written = (|| -> Result<(), String> {
        let out = std::fs::File::create(&part).map_err(|e| e.to_string())?;
        let mut w = zip::ZipWriter::new(out);
        for i in 0..zip.len() {
            let entry = zip.by_index_raw(i).map_err(|e| e.to_string())?;
            if entry.name().is_ok_and(|n| n == ENTRY) {
                continue;
            }
            w.raw_copy_file(entry).map_err(|e| e.to_string())?;
        }
        let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        w.start_file(ENTRY, opts).map_err(|e| e.to_string())?;
        w.write_all(&serde_json::to_vec_pretty(s).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        w.finish().map_err(|e| e.to_string())?;
        Ok(())
    })();
    if let Err(e) = written {
        let _ = std::fs::remove_file(&part);
        return Err(e);
    }
    std::fs::rename(&part, path).map_err(|e| {
        let _ = std::fs::remove_file(&part);
        e.to_string()
    })
}
