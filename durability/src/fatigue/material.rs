//! Fatigue materials: static strengths and the points that define the S-N curve, with where the
//! numbers come from. MPa.
//!
//! Every material is reduced to the same description, the Shigley construction: the strength at
//! 10^3 cycles `s_1e3`, the (unmodified, rotating beam) fatigue strength `se_prime` at the knee
//! `n_e`, and whether the knee is a true endurance limit (steels) or only a reference point the
//! curve goes on falling past (aluminium, polymers). A Basquin law `σa = σf' (2N)^b` is turned
//! into those points by [`FatigueMaterial::from_basquin`].
//!
//! `verified` is false for numbers not checked against a published table in this pass; their
//! `source` starts with `[non vérifié]`.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Family {
    Steel,
    Aluminium,
    Polymer,
    Other,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FatigueMaterial {
    pub name: String,
    pub family: Family,
    /// Ultimate tensile strength, MPa.
    pub su: f64,
    /// Yield strength (0.2 % offset), MPa.
    pub sy: f64,
    /// Young's modulus, MPa.
    pub e: f64,
    /// Fully reversed strength at 10^3 cycles, MPa.
    pub s_1e3: f64,
    /// Unmodified fully reversed fatigue strength at the knee, MPa.
    pub se_prime: f64,
    /// Cycles at the knee.
    pub n_e: f64,
    /// True endurance limit: no damage below `se` (Miner cut-off).
    pub endurance_limit: bool,
    pub source: String,
    #[serde(default)]
    pub verified: bool,
}

impl FatigueMaterial {
    /// From a Basquin law `σa = σf' (2N)^b`, knee at `n_e`.
    #[allow(clippy::too_many_arguments)]
    pub fn from_basquin(name: &str, family: Family, su: f64, sy: f64, e: f64, sf: f64, b: f64, n_e: f64, endurance_limit: bool, source: &str, verified: bool) -> Self {
        FatigueMaterial {
            name: name.into(),
            family,
            su,
            sy,
            e,
            s_1e3: sf * (2.0e3f64).powf(b),
            se_prime: sf * (2.0 * n_e).powf(b),
            n_e,
            endurance_limit,
            source: source.into(),
            verified,
        }
    }

    /// Shigley's estimate for a steel from its tensile strength: `Se' = 0.5 Su` (700 MPa above
    /// Su = 1400 MPa) at 10^6 cycles, `S(10^3) = f Su` with `f` from Shigley Fig. 6-18 (0.9 at
    /// Su = 480 MPa down to 0.77 at 1400 MPa, linear in between).
    pub fn steel_estimate(name: &str, su: f64, sy: f64, source: &str, verified: bool) -> Self {
        let se = if su <= 1400.0 { 0.5 * su } else { 700.0 };
        let f = if su <= 480.0 { 0.9 } else if su >= 1400.0 { 0.77 } else { 0.9 - 0.13 * (su - 480.0) / 920.0 };
        FatigueMaterial {
            name: name.into(),
            family: Family::Steel,
            su,
            sy,
            e: 207_000.0,
            s_1e3: f * su,
            se_prime: se,
            n_e: 1.0e6,
            endurance_limit: true,
            source: source.into(),
            verified,
        }
    }

    pub fn check(&self) -> Result<(), String> {
        let pos = [("su", self.su), ("sy", self.sy), ("e", self.e), ("s_1e3", self.s_1e3), ("se_prime", self.se_prime), ("n_e", self.n_e)];
        for (k, v) in pos {
            if !(v.is_finite() && v > 0.0) {
                return Err(format!("material {}: {k} must be > 0 (got {v})", self.name));
            }
        }
        if self.se_prime >= self.s_1e3 {
            return Err(format!("material {}: se_prime ({}) must be below s_1e3 ({})", self.name, self.se_prime, self.s_1e3));
        }
        if self.n_e <= 1.0e3 {
            return Err(format!("material {}: n_e must be above 1000 cycles", self.name));
        }
        Ok(())
    }

    /// The built-in materials.
    pub fn presets() -> Vec<FatigueMaterial> {
        vec![
            FatigueMaterial::steel_estimate(
                "AISI 1020 HR",
                380.0,
                210.0,
                "Su, Sy: Shigley's Mechanical Engineering Design 10th ed., Table A-20 (hot rolled). Fatigue: Shigley estimate Se' = 0.5 Su at 1e6 cycles, f from Fig. 6-18.",
                true,
            ),
            FatigueMaterial::steel_estimate(
                "AISI 1045 CD",
                630.0,
                530.0,
                "Su, Sy: Shigley's Mechanical Engineering Design 10th ed., Table A-20 (cold drawn). Fatigue: Shigley estimate Se' = 0.5 Su at 1e6 cycles, f from Fig. 6-18.",
                true,
            ),
            FatigueMaterial::from_basquin(
                "AISI 4340",
                Family::Steel,
                1240.0,
                1170.0,
                207_000.0,
                1758.0,
                -0.0977,
                1.0e6,
                true,
                "[non vérifié] Basquin sf' = 1758 MPa, b = -0.0977, Su = 1240 MPa as tabulated by Dowling, Mechanical Behavior of Materials, Table 14.1 (aircraft quality); values quoted from memory, check against the table before design use.",
                false,
            ),
            FatigueMaterial {
                name: "Al 6061-T6".into(),
                family: Family::Aluminium,
                su: 310.0,
                sy: 276.0,
                e: 68_900.0,
                s_1e3: 0.9 * 310.0,
                se_prime: 96.5,
                n_e: 5.0e8,
                endurance_limit: false,
                source: "Su, Sy, E and fatigue strength 96.5 MPa at 5e8 cycles (R. R. Moore, fully reversed): ASM Handbook Vol. 2 / Aluminum Association data as listed by MatWeb. S(1e3) = 0.9 Su (Shigley construction). No endurance limit: the slope continues past 5e8.".into(),
                verified: true,
            },
            FatigueMaterial {
                name: "Al 7075-T6".into(),
                family: Family::Aluminium,
                su: 572.0,
                sy: 503.0,
                e: 71_700.0,
                s_1e3: 0.9 * 572.0,
                se_prime: 159.0,
                n_e: 5.0e8,
                endurance_limit: false,
                source: "Su, Sy, E and fatigue strength 159 MPa at 5e8 cycles (R. R. Moore, fully reversed): ASM Handbook Vol. 2 / Aluminum Association data as listed by MatWeb. S(1e3) = 0.9 Su (Shigley construction). No endurance limit.".into(),
                verified: true,
            },
            FatigueMaterial {
                name: "PLA printed".into(),
                family: Family::Polymer,
                su: 52.0,
                sy: 45.0,
                e: 3300.0,
                s_1e3: 0.6 * 52.0,
                se_prime: 0.25 * 52.0,
                n_e: 1.0e7,
                endurance_limit: false,
                source: "[non vérifié] Static values as the generative PLA+ preset (eSun PLA+ data sheet, printed XY). Fatigue points assumed from the trend of published FDM PLA tests (Afrose et al. 2016, Ezeh and Susmel 2018: run-outs near 20 to 30 % of UTS): 0.6 Su at 1e3, 0.25 Su at 1e7. Fit to a coupon test before relying on it; infill, raster and layer direction move it a lot.".into(),
                verified: false,
            },
            FatigueMaterial {
                name: "PETG printed".into(),
                family: Family::Polymer,
                su: 47.0,
                sy: 45.0,
                e: 2000.0,
                s_1e3: 0.6 * 47.0,
                se_prime: 0.22 * 47.0,
                n_e: 1.0e7,
                endurance_limit: false,
                source: "[non vérifié] Static values as the generative PETG preset (Prusament PETG data sheet, printed XY). Fatigue points assumed (0.6 Su at 1e3, 0.22 Su at 1e7) by analogy with FDM PLA and PETG coupon studies; no S-N table checked in this pass.".into(),
                verified: false,
            },
            FatigueMaterial {
                name: "ABS printed".into(),
                family: Family::Polymer,
                su: 33.0,
                sy: 30.0,
                e: 2000.0,
                s_1e3: 0.6 * 33.0,
                se_prime: 0.2 * 33.0,
                n_e: 1.0e7,
                endurance_limit: false,
                source: "[non vérifié] Static values typical of FDM ABS printed XY (data sheets 30 to 40 MPa). Fatigue points assumed (0.6 Su at 1e3, 0.2 Su at 1e7) after the trend of Ziemian et al. 2015 (FDM ABS tension-tension fatigue); not checked against their tables in this pass.".into(),
                verified: false,
            },
        ]
    }

    /// A preset by name, case, spaces and dashes ignored ("6061", "al6061t6", "aisi 1045 cd").
    pub fn preset(name: &str) -> Option<FatigueMaterial> {
        let norm = |s: &str| -> String { s.to_lowercase().chars().filter(|c| c.is_ascii_alphanumeric()).collect() };
        let key = norm(name);
        if key.is_empty() {
            return None;
        }
        let all = Self::presets();
        if let Some(m) = all.iter().find(|m| norm(&m.name) == key) {
            return Some(m.clone());
        }
        let hits: Vec<&FatigueMaterial> = all.iter().filter(|m| norm(&m.name).contains(&key)).collect();
        (hits.len() == 1).then(|| hits[0].clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_are_consistent() {
        for m in FatigueMaterial::presets() {
            m.check().unwrap();
            assert_eq!(m.verified, !m.source.starts_with("[non vérifié]"), "{}", m.name);
        }
    }

    #[test]
    fn preset_lookup() {
        assert_eq!(FatigueMaterial::preset("6061").unwrap().name, "Al 6061-T6");
        assert_eq!(FatigueMaterial::preset("aisi 1045 cd").unwrap().name, "AISI 1045 CD");
        assert!(FatigueMaterial::preset("AISI").is_none(), "ambiguous");
    }
}
