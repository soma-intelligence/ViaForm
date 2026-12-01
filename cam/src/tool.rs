//! Tool library, materials, spindle speed and feed.

use crate::{invalid, positive, Result};
use serde::{Deserialize, Serialize};
use std::f64::consts::PI;

/// Cutting end of a tool.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ToolKind {
    /// Flat end mill.
    Flat,
    /// Ball end mill (radius = half the diameter).
    Ball,
    /// Toroidal (bull nose) end mill.
    Bull { corner_radius: f64 },
    /// Twist drill, `point_angle` included angle in degrees (118 typical).
    Drill { point_angle: f64 },
    /// Chamfer (V) mill, `angle` included angle in degrees (90 for 45 degree chamfers).
    Chamfer { angle: f64, tip_diameter: f64 },
}

/// A cutting tool. Lengths in mm.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tool {
    /// Tool number (T word, length and radius offset registers).
    pub id: u32,
    pub name: String,
    pub kind: ToolKind,
    pub diameter: f64,
    /// Cutting length from the tip (longueur utile).
    pub flute_length: f64,
    /// Length out of the holder from the tip.
    pub stickout: f64,
    /// Diameter of the holder (porte-outil) above the stickout.
    pub holder_diameter: f64,
    /// Number of teeth.
    pub flutes: u32,
}

impl Tool {
    fn base(id: u32, name: String, kind: ToolKind, diameter: f64, flutes: u32) -> Tool {
        let flute_length = (diameter * 3.0).max(6.0);
        Tool {
            id,
            name,
            kind,
            diameter,
            flute_length,
            stickout: flute_length + diameter.max(6.0) * 2.0,
            holder_diameter: (diameter * 2.5).max(20.0),
            flutes,
        }
    }
    pub fn flat(id: u32, diameter: f64, flutes: u32) -> Tool {
        Tool::base(
            id,
            format!("Flat end mill {diameter} mm"),
            ToolKind::Flat,
            diameter,
            flutes,
        )
    }
    pub fn ball(id: u32, diameter: f64, flutes: u32) -> Tool {
        Tool::base(
            id,
            format!("Ball end mill {diameter} mm"),
            ToolKind::Ball,
            diameter,
            flutes,
        )
    }
    pub fn bull(id: u32, diameter: f64, corner_radius: f64, flutes: u32) -> Tool {
        Tool::base(
            id,
            format!("Bull nose {diameter} mm R{corner_radius}"),
            ToolKind::Bull { corner_radius },
            diameter,
            flutes,
        )
    }
    pub fn drill(id: u32, diameter: f64) -> Tool {
        let mut t = Tool::base(
            id,
            format!("Drill {diameter} mm"),
            ToolKind::Drill { point_angle: 118.0 },
            diameter,
            2,
        );
        t.flute_length = (diameter * 6.0).max(20.0);
        t.stickout = t.flute_length + 10.0;
        t
    }
    pub fn chamfer(id: u32, diameter: f64, angle: f64) -> Tool {
        let mut t = Tool::base(
            id,
            format!("Chamfer mill {diameter} mm {angle} deg"),
            ToolKind::Chamfer {
                angle,
                tip_diameter: 0.2,
            },
            diameter,
            2,
        );
        t.flute_length = diameter;
        t
    }

    pub fn radius(&self) -> f64 {
        self.diameter * 0.5
    }

    /// Height of the cutting surface above the tip at radial distance `rho`, none outside the
    /// tool's radius.
    pub fn profile(&self, rho: f64) -> Option<f64> {
        let r = self.radius();
        if rho > r + 1e-12 {
            return None;
        }
        let rho = rho.min(r);
        Some(match &self.kind {
            ToolKind::Flat => 0.0,
            ToolKind::Ball => r - (r * r - rho * rho).max(0.0).sqrt(),
            ToolKind::Bull { corner_radius } => {
                let rc = corner_radius.min(r);
                let flat = r - rc;
                if rho <= flat {
                    0.0
                } else {
                    let e = rho - flat;
                    rc - (rc * rc - e * e).max(0.0).sqrt()
                }
            }
            ToolKind::Drill { point_angle } => rho / (point_angle.to_radians() * 0.5).tan(),
            ToolKind::Chamfer {
                angle,
                tip_diameter,
            } => {
                let rt = tip_diameter * 0.5;
                if rho <= rt {
                    0.0
                } else {
                    (rho - rt) / (angle.to_radians() * 0.5).tan()
                }
            }
        })
    }

    /// Length of the drill point (from the tip to full diameter), zero for other tools.
    pub fn tip_length(&self) -> f64 {
        match &self.kind {
            ToolKind::Drill { .. } => self.profile(self.radius()).unwrap_or(0.0),
            _ => 0.0,
        }
    }

    pub fn validate(&self) -> Result<()> {
        positive("tool diameter", self.diameter)?;
        positive("tool flute_length", self.flute_length)?;
        positive("tool stickout", self.stickout)?;
        positive("tool holder_diameter", self.holder_diameter)?;
        if self.flutes == 0 {
            return invalid("tool needs at least one flute");
        }
        if self.stickout < self.flute_length {
            return invalid("tool stickout is shorter than its flute length");
        }
        match &self.kind {
            ToolKind::Bull { corner_radius } if !(*corner_radius > 0.0 && *corner_radius <= self.radius()) => invalid("bull nose corner radius must be in (0, diameter / 2]"),
            ToolKind::Drill { point_angle } if !(*point_angle > 10.0 && *point_angle < 180.0) => invalid("drill point angle must be in (10, 180) degrees"),
            ToolKind::Chamfer { angle, tip_diameter } if !(*angle > 10.0 && *angle < 170.0 && *tip_diameter >= 0.0 && *tip_diameter < self.diameter) => {
                invalid("chamfer angle must be in (10, 170) degrees and the tip smaller than the diameter")
            }
            _ => Ok(()),
        }
    }
}

/// The default tool library.
pub fn library() -> Vec<Tool> {
    vec![
        Tool::flat(1, 3.0, 2),
        Tool::flat(2, 6.0, 3),
        Tool::flat(3, 10.0, 4),
        Tool::ball(4, 3.0, 2),
        Tool::ball(5, 6.0, 2),
        Tool::bull(6, 6.0, 1.0, 4),
        Tool::drill(7, 3.0),
        Tool::drill(8, 5.0),
        Tool::drill(9, 6.8),
        Tool::drill(10, 8.5),
        Tool::chamfer(11, 6.0, 90.0),
    ]
}

/// A work material with starting cutting data for carbide tools.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Material {
    pub id: String,
    pub name: String,
    /// Cutting speed Vc, m/min.
    pub cutting_speed: f64,
    /// Feed per tooth (charge par dent) for a 6 mm tool, mm.
    pub chip_load: f64,
    /// Plunge feed as a share of the cutting feed.
    pub plunge_factor: f64,
    /// Suggested step down as a share of the tool diameter.
    pub stepdown_factor: f64,
}

fn mat(id: &str, name: &str, vc: f64, fz: f64, plunge: f64, ap: f64) -> Material {
    Material {
        id: id.into(),
        name: name.into(),
        cutting_speed: vc,
        chip_load: fz,
        plunge_factor: plunge,
        stepdown_factor: ap,
    }
}

/// Built-in materials (conservative starting points for a hobby or light machine).
pub fn materials() -> Vec<Material> {
    vec![
        mat("aluminium_6061", "Aluminium 6061", 250.0, 0.05, 0.3, 0.5),
        mat("mild_steel", "Mild steel S235", 90.0, 0.03, 0.25, 0.25),
        mat(
            "stainless_304",
            "Stainless steel 304",
            60.0,
            0.025,
            0.2,
            0.2,
        ),
        mat("brass", "Brass", 180.0, 0.04, 0.3, 0.5),
        mat("pom", "Acetal (POM)", 250.0, 0.08, 0.4, 1.0),
        mat("hdpe", "HDPE", 250.0, 0.1, 0.4, 1.0),
        mat("pmma", "Acrylic (PMMA)", 200.0, 0.06, 0.3, 0.5),
        mat("hardwood", "Hardwood", 400.0, 0.1, 0.4, 1.0),
        mat("mdf", "MDF", 450.0, 0.12, 0.5, 1.0),
    ]
}

/// Finds a built-in material by id.
pub fn material(id: &str) -> Option<Material> {
    materials().into_iter().find(|m| m.id == id)
}

/// Spindle speed and feeds for a tool in a material.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Feeds {
    /// Spindle speed, rev/min.
    pub rpm: f64,
    /// Cutting feed, mm/min.
    pub feed: f64,
    /// Plunge feed, mm/min.
    pub plunge: f64,
    /// Feed per tooth used, mm.
    pub chip_load: f64,
    /// Cutting speed reached, m/min (lower than the material's when the spindle is capped).
    pub cutting_speed: f64,
    /// Suggested step down, mm.
    pub stepdown: f64,
}

/// Spindle speed n = Vc x 1000 / (pi D), capped at `max_rpm`; feed F = n x z x fz with fz
/// scaled with the diameter (linear, between a quarter and twice the 6 mm value). Drills take
/// the feed per revolution of two teeth and plunge at that feed.
pub fn feeds(tool: &Tool, m: &Material, max_rpm: f64) -> Result<Feeds> {
    tool.validate()?;
    positive("max_rpm", max_rpm)?;
    positive("material cutting_speed", m.cutting_speed)?;
    positive("material chip_load", m.chip_load)?;
    let d = tool.diameter;
    let rpm = (m.cutting_speed * 1000.0 / (PI * d)).min(max_rpm);
    let fz = m.chip_load * (d / 6.0).clamp(0.25, 2.0);
    let teeth = tool.flutes.max(1) as f64;
    let feed = rpm * teeth * fz;
    let (feed, plunge) = match tool.kind {
        ToolKind::Drill { .. } => (feed, feed),
        _ => (feed, feed * m.plunge_factor.clamp(0.05, 1.0)),
    };
    Ok(Feeds {
        rpm,
        feed,
        plunge,
        chip_load: fz,
        cutting_speed: rpm * PI * d / 1000.0,
        stepdown: d * m.stepdown_factor,
    })
}
