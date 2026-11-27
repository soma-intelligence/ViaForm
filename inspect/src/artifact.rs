//! The witness part (`compensate.artifact.generate`): a plate of known length with vertical holes
//! from 3 to 10 mm, and a square Z tower beside it. Printed once per profile and measured with a
//! caliper, it gives the first numbers of the profile (XY and Z shrinkage, contour and hole
//! growth).

use serde::Serialize;

use crate::mesh::{Mesh, box_mesh};
use crate::profile::DimKind;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Size {
    S,
    M,
    L,
}

impl Size {
    pub fn parse(s: &str) -> Option<Size> {
        match s {
            "s" => Some(Size::S),
            "m" => Some(Size::M),
            "l" => Some(Size::L),
            _ => None,
        }
    }
}

/// A dimension the user measures on the printed witness.
#[derive(Debug, Clone, Serialize)]
pub struct Expected {
    pub id: String,
    /// `length` or `diameter`.
    pub kind: &'static str,
    /// `x`, `y`, `z` for a length, `hole` for a diameter.
    pub axis: &'static str,
    pub nominal_mm: f64,
    /// Faces the jaws touch (region names of the witness mesh).
    pub faces: Vec<String>,
    /// One sentence on where to put the caliper.
    pub how: String,
}

impl Expected {
    pub fn dim_kind(&self) -> DimKind {
        match self.axis {
            "x" => DimKind::Length(0),
            "y" => DimKind::Length(1),
            "z" => DimKind::Length(2),
            _ => DimKind::Hole,
        }
    }
}

pub struct Witness {
    pub mesh: Mesh,
    pub expected: Vec<Expected>,
    pub size: Size,
}

const SEGMENTS: usize = 64;

/// Build the witness part. Plate along X centred on the origin, lying on Z = 0.
pub fn generate(size: Size) -> Witness {
    let (holes, length, thickness, tower_h): (Vec<f64>, f64, f64, f64) = match size {
        Size::S => (vec![3.0, 5.0, 8.0, 10.0], 60.0, 4.0, 20.0),
        Size::M => (vec![3.0, 4.0, 5.0, 6.0, 8.0, 10.0], 100.0, 4.0, 30.0),
        Size::L => (vec![3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0], 150.0, 5.0, 40.0),
    };
    let w = length / holes.len() as f64;
    let x0 = -length / 2.0;
    let mut mesh = Mesh::default();
    let ang = |k: usize| std::f64::consts::TAU * (k % SEGMENTS) as f64 / SEGMENTS as f64;
    let push = |m: &mut Mesh, region: &str, tri: [[f64; 3]; 3]| {
        let base = m.vertices.len() as u32;
        m.vertices.extend_from_slice(&tri);
        m.triangles.push([base, base + 1, base + 2]);
        m.regions
            .entry(region.to_string())
            .or_default()
            .push((m.triangles.len() - 1) as u32);
    };
    let n_cells = holes.len();
    for (i, &d) in holes.iter().enumerate() {
        let c = [x0 + w * (i as f64 + 0.5), 0.0];
        let r = d / 2.0;
        let circle = |k: usize, z: f64| [c[0] + r * ang(k).cos(), c[1] + r * ang(k).sin(), z];
        let square = |k: usize, z: f64| {
            let (s, co) = ang(k).sin_cos();
            let t = (w / 2.0) / co.abs().max(s.abs());
            [c[0] + t * co, c[1] + t * s, z]
        };
        let hole = format!("hole_d{}", fmt_mm(d));
        for k in 0..SEGMENTS {
            let k1 = k + 1;
            // Top and bottom rings.
            push(&mut mesh, "top", [circle(k, thickness), square(k, thickness), square(k1, thickness)]);
            push(&mut mesh, "top", [circle(k, thickness), square(k1, thickness), circle(k1, thickness)]);
            push(&mut mesh, "bottom", [circle(k, 0.0), square(k1, 0.0), square(k, 0.0)]);
            push(&mut mesh, "bottom", [circle(k, 0.0), circle(k1, 0.0), square(k1, 0.0)]);
            // Hole wall, facing the axis.
            push(&mut mesh, &hole, [circle(k, 0.0), circle(k, thickness), circle(k1, thickness)]);
            push(&mut mesh, &hole, [circle(k, 0.0), circle(k1, thickness), circle(k1, 0.0)]);
            // Outer walls where the cell edge is the plate edge.
            let quarter = k / (SEGMENTS / 8); // 0..8, eighths starting at angle 0
            let side = match quarter {
                1 | 2 => Some("y+"),
                5 | 6 => Some("y-"),
                3 | 4 if i == 0 => Some("x-"),
                7 | 0 if i == n_cells - 1 => Some("x+"),
                _ => None,
            };
            if let Some(side) = side {
                push(&mut mesh, side, [square(k, 0.0), square(k1, 0.0), square(k1, thickness)]);
                push(&mut mesh, side, [square(k, 0.0), square(k1, thickness), square(k, thickness)]);
            }
        }
    }
    mesh.weld(1e-7);
    let tower_y0 = w / 2.0 + 5.0;
    let mut tower = box_mesh([-5.0, tower_y0, 0.0], [5.0, tower_y0 + 10.0, tower_h]);
    tower.regions = tower
        .regions
        .into_iter()
        .map(|(k, v)| (format!("tower_{k}"), v))
        .collect();
    mesh.append(&tower);

    let mut expected = vec![
        Expected {
            id: "LX".into(),
            kind: "length",
            axis: "x",
            nominal_mm: length,
            faces: vec!["x-".into(), "x+".into()],
            how: "Plate length, jaws on the two short ends.".into(),
        },
        Expected {
            id: "WY".into(),
            kind: "length",
            axis: "y",
            nominal_mm: w,
            faces: vec!["y-".into(), "y+".into()],
            how: "Plate width, jaws across the plate between two holes.".into(),
        },
        Expected {
            id: "TZ".into(),
            kind: "length",
            axis: "z",
            nominal_mm: thickness,
            faces: vec!["bottom".into(), "top".into()],
            how: "Plate thickness, away from the holes.".into(),
        },
        Expected {
            id: "TX".into(),
            kind: "length",
            axis: "x",
            nominal_mm: 10.0,
            faces: vec!["tower_x-".into(), "tower_x+".into()],
            how: "Tower width along X, halfway up.".into(),
        },
        Expected {
            id: "TY".into(),
            kind: "length",
            axis: "y",
            nominal_mm: 10.0,
            faces: vec!["tower_y-".into(), "tower_y+".into()],
            how: "Tower width along Y, halfway up.".into(),
        },
        Expected {
            id: "TH".into(),
            kind: "length",
            axis: "z",
            nominal_mm: tower_h,
            faces: vec!["tower_bottom".into(), "tower_top".into()],
            how: "Tower height.".into(),
        },
    ];
    for &d in &holes {
        expected.push(Expected {
            id: format!("D{}", fmt_mm(d)),
            kind: "diameter",
            axis: "hole",
            nominal_mm: d,
            faces: vec![format!("hole_d{}", fmt_mm(d))],
            how: format!("Hole of {} mm, inside jaws, two readings 90 degrees apart.", fmt_mm(d)),
        });
    }
    Witness {
        mesh,
        expected,
        size,
    }
}

fn fmt_mm(d: f64) -> String {
    if (d - d.round()).abs() < 1e-9 {
        format!("{}", d.round() as i64)
    } else {
        format!("{d}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn witness_is_closed_with_the_right_volume() {
        let wt = generate(Size::M);
        assert!(wt.mesh.is_closed());
        let w = 100.0 / 6.0;
        let plate = 100.0 * w * 4.0;
        // Polygonal holes: area of a regular 64-gon of radius r.
        let poly = |r: f64| 0.5 * 64.0 * r * r * (std::f64::consts::TAU / 64.0).sin();
        let holes: f64 = [3.0, 4.0, 5.0, 6.0, 8.0, 10.0].iter().map(|d| poly(d / 2.0) * 4.0).sum();
        let tower = 10.0 * 10.0 * 30.0;
        let v = wt.mesh.volume();
        assert!((v - (plate - holes + tower)).abs() < 1e-6, "{v}");
        let b = wt.mesh.bbox();
        assert!((b.size()[0] - 100.0).abs() < 1e-9);
        assert_eq!(wt.expected.len(), 12);
        for e in &wt.expected {
            for f in &e.faces {
                assert!(wt.mesh.regions.contains_key(f), "{f}");
            }
        }
    }
}
