//! Load and stress histories, and the bridge from motion studies and linear stress solves.
//!
//! A motion study (this crate's [`crate::motion`], or `phys/` through its G3 wrench histories)
//! gives load channels over time. A linear stress solve (the voxel FEM in `generative/`, or
//! any other) gives, at a point, the stress tensor per unit of each channel. Linear
//! superposition `σ(t) = Σ_k L_k(t) σ_k` gives the stress history fatigue counts.

use serde::{Deserialize, Serialize};

/// Named load channels sampled together. `values[i][k]` is channel `k` at `t[i]`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LoadHistory {
    pub t: Vec<f64>,
    pub channels: Vec<String>,
    pub values: Vec<Vec<f64>>,
    /// Unit of each channel (`N`, `N m`...), informative.
    #[serde(default)]
    pub units: Vec<String>,
    /// Where it comes from (`motion:<joint>`...).
    #[serde(default)]
    pub source: String,
}

/// The wrench a body receives over time, in the shape of `phys/` (RUST-ENGINES G3): `force`
/// (N) and `torque` (N m about `at`), body frame. Field names match `viaform_phys::record::
/// WrenchHistory`, so its JSON reads here unchanged (`at` and `accel` are optional).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct WrenchSeries {
    pub body: String,
    #[serde(default)]
    pub source: String,
    pub t: Vec<f64>,
    pub force: Vec<[f64; 3]>,
    pub torque: Vec<[f64; 3]>,
    #[serde(default)]
    pub at: Vec<[f64; 3]>,
    #[serde(default)]
    pub accel: Vec<[f64; 6]>,
}

impl LoadHistory {
    /// Six channels `fx fy fz mx my mz` from a wrench series.
    pub fn from_wrench(w: &WrenchSeries) -> Result<LoadHistory, String> {
        if w.force.len() != w.t.len() || w.torque.len() != w.t.len() {
            return Err(format!("wrench `{}`: t, force and torque lengths differ", w.body));
        }
        Ok(LoadHistory {
            t: w.t.clone(),
            channels: ["fx", "fy", "fz", "mx", "my", "mz"].map(String::from).to_vec(),
            values: w.force.iter().zip(&w.torque).map(|(f, m)| vec![f[0], f[1], f[2], m[0], m[1], m[2]]).collect(),
            units: ["N", "N", "N", "N m", "N m", "N m"].map(String::from).to_vec(),
            source: if w.source.is_empty() { w.body.clone() } else { format!("{}:{}", w.body, w.source) },
        })
    }

    pub fn check(&self) -> Result<(), String> {
        if self.values.len() != self.t.len() {
            return Err(format!("load history: {} samples for {} times", self.values.len(), self.t.len()));
        }
        if let Some((i, row)) = self.values.iter().enumerate().find(|(_, r)| r.len() != self.channels.len()) {
            return Err(format!("load history: sample {i} has {} values for {} channels", row.len(), self.channels.len()));
        }
        Ok(())
    }

    pub fn channel(&self, name: &str) -> Option<Vec<f64>> {
        let k = self.channels.iter().position(|c| c == name)?;
        Some(self.values.iter().map(|r| r[k]).collect())
    }
}

/// Stress at one point per unit of one load channel (MPa per N, or per N m...), Voigt order
/// `xx yy zz xy yz zx`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UnitStress {
    pub channel: String,
    pub stress: [f64; 6],
}

/// Stress tensor history at one point, MPa.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct StressHistory {
    #[serde(default)]
    pub t: Vec<f64>,
    pub stress: Vec<[f64; 6]>,
}

/// `σ(t) = Σ_k L_k(t) σ_k`. Channels without a unit stress are ignored; a unit stress naming
/// a missing channel is an error.
pub fn superpose(loads: &LoadHistory, unit: &[UnitStress]) -> Result<StressHistory, String> {
    loads.check()?;
    let mut idx = Vec::new();
    for u in unit {
        let k = loads
            .channels
            .iter()
            .position(|c| *c == u.channel)
            .ok_or_else(|| format!("unit stress for `{}`: no such load channel (have {})", u.channel, loads.channels.join(", ")))?;
        idx.push((k, u.stress));
    }
    let stress = loads
        .values
        .iter()
        .map(|row| {
            let mut s = [0.0; 6];
            for (k, su) in &idx {
                for c in 0..6 {
                    s[c] += row[*k] * su[c];
                }
            }
            s
        })
        .collect();
    Ok(StressHistory { t: loads.t.clone(), stress })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn superposition_of_two_channels() {
        let loads = LoadHistory {
            t: vec![0.0, 1.0],
            channels: vec!["fx".into(), "mz".into()],
            values: vec![vec![10.0, 0.0], vec![-5.0, 2.0]],
            ..Default::default()
        };
        let unit = [
            UnitStress { channel: "fx".into(), stress: [0.1, 0.0, 0.0, 0.0, 0.0, 0.0] },
            UnitStress { channel: "mz".into(), stress: [0.0, 0.0, 0.0, 3.0, 0.0, 0.0] },
        ];
        let h = superpose(&loads, &unit).unwrap();
        assert_eq!(h.stress[0], [1.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
        assert_eq!(h.stress[1], [-0.5, 0.0, 0.0, 6.0, 0.0, 0.0]);
        assert!(superpose(&loads, &[UnitStress { channel: "fy".into(), stress: [0.0; 6] }]).is_err());
    }
}
