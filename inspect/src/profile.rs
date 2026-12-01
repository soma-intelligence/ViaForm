//! Machine + material + settings profiles and the compensation models of step E0.
//!
//! The `scale_holes` model reads a printed dimension as
//!
//! * outer length along axis `a` (X or Y): `measured = s_a * nominal + 2 c`
//! * height (Z): `measured = s_z * nominal`
//! * vertical hole diameter: `measured = s_xy * nominal - 2 h`, with `s_xy = (s_x + s_y) / 2`
//!
//! `s` is the per-axis scale (shrinkage below 1), `c` the outward growth of outer contours per
//! side and `h` the inward growth of hole walls per side (holes print small: `h > 0`). The
//! `scale` model keeps only `s`. Both are fitted by weighted least squares on caliper readings of
//! the witness part, and their inverse is what the slicer settings (or a pre-compensated mesh)
//! apply to the next print.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::geom::{V3, add, dot, least_squares, normalize, scale, solve};
use crate::grid::TriGrid;
use crate::mesh::Mesh;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Machine {
    pub vendor: String,
    pub model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nozzle_mm: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProfileMaterial {
    pub family: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brand: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub product: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CompModel {
    Scale,
    ScaleHoles,
}

/// A fitted compensation: what the printer does to a nominal dimension.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Compensation {
    pub model: CompModel,
    /// Printed over nominal, per axis.
    pub scale: [f64; 3],
    /// Outward growth of outer contours, per side, mm.
    pub contour_mm: f64,
    /// Inward growth of hole walls, per side, mm (holes print small when positive).
    pub hole_mm: f64,
    /// RMS of the fit residuals, mm.
    pub residual_rms_mm: f64,
    /// Leave-one-out prediction RMS, mm (the honest expected error).
    pub cross_residual_mm: f64,
    pub observations: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub checks: Vec<String>,
}

impl Compensation {
    pub fn identity(model: CompModel) -> Self {
        Compensation {
            model,
            scale: [1.0; 3],
            contour_mm: 0.0,
            hole_mm: 0.0,
            residual_rms_mm: 0.0,
            cross_residual_mm: 0.0,
            observations: 0,
            checks: Vec::new(),
        }
    }

    /// Printed value of a nominal dimension.
    pub fn predict(&self, kind: DimKind, nominal: f64) -> f64 {
        let s = self.scale;
        match kind {
            DimKind::Length(0) => s[0] * nominal + 2.0 * self.contour_mm,
            DimKind::Length(1) => s[1] * nominal + 2.0 * self.contour_mm,
            DimKind::Length(_) => s[2] * nominal,
            DimKind::Hole => 0.5 * (s[0] + s[1]) * nominal - 2.0 * self.hole_mm,
        }
    }

    /// The design value to send so that the print comes out at `target`.
    pub fn compensate(&self, kind: DimKind, target: f64) -> f64 {
        let s = self.scale;
        match kind {
            DimKind::Length(0) => (target - 2.0 * self.contour_mm) / s[0],
            DimKind::Length(1) => (target - 2.0 * self.contour_mm) / s[1],
            DimKind::Length(_) => target / s[2],
            DimKind::Hole => (target + 2.0 * self.hole_mm) / (0.5 * (s[0] + s[1])),
        }
    }

    /// Slicer settings that apply this compensation: per-axis scale of the build item, X-Y
    /// contour compensation (negative shrinks outer contours) and X-Y hole compensation (positive
    /// enlarges holes), as Bambu Studio and OrcaSlicer name them. The offsets are applied in
    /// model space before the printer scales, hence the division.
    pub fn slicer_settings(&self) -> SlicerSettings {
        let sxy = 0.5 * (self.scale[0] + self.scale[1]);
        SlicerSettings {
            scale: [1.0 / self.scale[0], 1.0 / self.scale[1], 1.0 / self.scale[2]],
            xy_contour_compensation_mm: -self.contour_mm / sxy,
            xy_hole_compensation_mm: self.hole_mm / sxy,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct SlicerSettings {
    pub scale: [f64; 3],
    pub xy_contour_compensation_mm: f64,
    pub xy_hole_compensation_mm: f64,
}

/// A machine + material + settings profile.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    pub id: String,
    /// Bumped at each new fit; the Make manifest cites it.
    pub version: u32,
    pub machine: Machine,
    pub material: ProfileMaterial,
    /// `layer_mm`, `walls`, `infill`, `nozzle_c`, `bed_c`, `plate`... Sorted keys.
    #[serde(default)]
    pub settings: BTreeMap<String, Value>,
    /// Default size tolerance, plus or minus, mm (FDM: 0.2).
    pub default_tolerance_mm: f64,
    /// Default form tolerance (flatness, roundness), mm.
    pub default_form_tolerance_mm: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compensation: Option<Compensation>,
}

/// What a dimension is, for the model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DimKind {
    /// Outer length along axis 0, 1 or 2.
    Length(u8),
    /// Vertical hole diameter.
    Hole,
}

/// One caliper reading of a nominal dimension.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Observation {
    pub kind: DimKind,
    pub nominal: f64,
    pub measured: f64,
    /// Standard uncertainty, mm.
    pub u: f64,
}

fn row(model: CompModel, o: &Observation) -> Vec<f64> {
    let l = o.nominal;
    let mut r = match o.kind {
        DimKind::Length(0) => vec![l, 0.0, 0.0, 2.0, 0.0],
        DimKind::Length(1) => vec![0.0, l, 0.0, 2.0, 0.0],
        DimKind::Length(_) => vec![0.0, 0.0, l, 0.0, 0.0],
        DimKind::Hole => vec![0.5 * l, 0.5 * l, 0.0, 0.0, -2.0],
    };
    if model == CompModel::Scale {
        r.truncate(3);
    }
    r
}

fn solve_model(model: CompModel, obs: &[Observation]) -> Option<Compensation> {
    let rows: Vec<Vec<f64>> = obs
        .iter()
        .map(|o| {
            let w = 1.0 / o.u.max(1e-4);
            row(model, o).into_iter().map(|x| x * w).collect()
        })
        .collect();
    let y: Vec<f64> = obs.iter().map(|o| o.measured / o.u.max(1e-4)).collect();
    let (x, _) = least_squares(&rows, &y)?;
    let mut c = Compensation::identity(model);
    c.scale = [x[0], x[1], x[2]];
    if model == CompModel::ScaleHoles {
        c.contour_mm = x[3];
        c.hole_mm = x[4];
    }
    c.scale.iter().all(|s| *s > 0.5 && *s < 1.5).then_some(c)
}

/// Fit a compensation model to observations.
pub fn fit(model: CompModel, obs: &[Observation]) -> Result<Compensation, String> {
    let axes = |k: DimKind| obs.iter().filter(|o| o.kind == k).count();
    let distinct = |k: DimKind| {
        let mut v: Vec<f64> = obs.iter().filter(|o| o.kind == k).map(|o| o.nominal).collect();
        v.sort_by(f64::total_cmp);
        v.dedup_by(|a, b| (*a - *b).abs() < 1e-9);
        v.len()
    };
    for (k, name) in [(DimKind::Length(0), "X"), (DimKind::Length(1), "Y"), (DimKind::Length(2), "Z")] {
        if axes(k) == 0 {
            return Err(format!("no {name} length measured: the witness gives one, enter it"));
        }
    }
    if model == CompModel::ScaleHoles {
        if distinct(DimKind::Length(0)) + distinct(DimKind::Length(1)) < 3 {
            return Err("scale_holes needs two different lengths on X or Y to tell scale from contour growth".into());
        }
        if axes(DimKind::Hole) == 0 {
            return Err("scale_holes needs at least one hole diameter".into());
        }
    }
    let mut comp = solve_model(model, obs).ok_or("the readings do not determine the model (singular fit)")?;
    let resid: Vec<f64> = obs.iter().map(|o| o.measured - comp.predict(o.kind, o.nominal)).collect();
    comp.residual_rms_mm = (resid.iter().map(|r| r * r).sum::<f64>() / obs.len() as f64).sqrt();
    let mut loo = Vec::new();
    for i in 0..obs.len() {
        let rest: Vec<Observation> = obs.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, o)| *o).collect();
        if let Some(c) = solve_model(model, &rest) {
            loo.push(obs[i].measured - c.predict(obs[i].kind, obs[i].nominal));
        }
    }
    comp.cross_residual_mm = if loo.is_empty() {
        comp.residual_rms_mm
    } else {
        (loo.iter().map(|r| r * r).sum::<f64>() / loo.len() as f64).sqrt()
    };
    comp.observations = obs.len();
    Ok(comp)
}

// ---------------------------------------------------------------- mesh compensation

/// Move vertical walls along their outward (material) normal in XY: outer contours by
/// `outer_mm`, hole walls by `hole_mm`. A wall is a hole wall when horizontal rays from it in
/// every direction hit the part (an enclosed void, as a slicer's inner loop).
pub fn grow_xy(mesh: &Mesh, outer_mm: f64, hole_mm: f64) -> Mesh {
    if outer_mm == 0.0 && hole_mm == 0.0 {
        return mesh.clone();
    }
    let grid = TriGrid::new(mesh);
    let diag = mesh.bbox().diagonal() * 2.0 + 1.0;
    // Horizontal unit normals of steep faces around each vertex.
    let mut around: Vec<Vec<[f64; 2]>> = vec![Vec::new(); mesh.vertices.len()];
    let mut faces_of: Vec<Vec<u32>> = vec![Vec::new(); mesh.vertices.len()];
    for (t, tri) in mesh.triangles.iter().enumerate() {
        let n = mesh.face_normal(t);
        let h = (n[0] * n[0] + n[1] * n[1]).sqrt();
        if h < 0.5 {
            continue;
        }
        let nh = [n[0] / h, n[1] / h];
        for &v in tri {
            let list = &mut around[v as usize];
            if !list.iter().any(|m| m[0] * nh[0] + m[1] * nh[1] > 0.9995) {
                list.push(nh);
            }
            faces_of[v as usize].push(t as u32);
        }
    }
    let mut out = mesh.clone();
    for (v, normals) in around.iter().enumerate() {
        if normals.is_empty() {
            continue;
        }
        // Mean direction decides inner or outer.
        let mut m = [0.0, 0.0];
        for n in normals {
            m[0] += n[0];
            m[1] += n[1];
        }
        let Some(dir) = normalize([m[0], m[1], 0.0]) else {
            continue;
        };
        // Start at the mid height of the walls around the vertex, so rays from a top or bottom
        // edge do not graze the cap faces or the opposite wall's edge.
        let zmid = faces_of[v]
            .iter()
            .map(|&t| mesh.tri(t as usize).iter().map(|p| p[2]).sum::<f64>() / 3.0)
            .sum::<f64>()
            / faces_of[v].len() as f64;
        let p = mesh.vertices[v];
        let start = add([p[0], p[1], zmid], scale(dir, 1e-3));
        let enclosed = (0..8).all(|k| {
            let a = std::f64::consts::TAU * k as f64 / 8.0 + 0.1;
            let d = [a.cos(), a.sin(), 0.0];
            if dot(d, dir) < -0.2 {
                // Rays back into the wall's own material always hit; skip them.
                return true;
            }
            grid.ray(start, d, diag, &faces_of[v]).is_some()
        });
        let e = if enclosed { hole_mm } else { outer_mm };
        if e == 0.0 {
            continue;
        }
        // Displacement d with d . n_i = e for every distinct wall normal (least squares).
        let mut a = vec![vec![0.0; 2]; 2];
        let mut b = vec![0.0; 2];
        for n in normals {
            for i in 0..2 {
                b[i] += e * n[i];
                for j in 0..2 {
                    a[i][j] += n[i] * n[j];
                }
            }
        }
        let d = if normals.len() >= 2 {
            solve(a, b).unwrap_or_else(|| vec![e * dir[0], e * dir[1]])
        } else {
            vec![e * normals[0][0], e * normals[0][1]]
        };
        out.vertices[v][0] += d[0];
        out.vertices[v][1] += d[1];
    }
    out
}

/// Pre-compensated mesh: offsets undone, then scale undone about the bed point under the part
/// (centre in X and Y, bottom in Z), so the print comes out at the design size.
pub fn compensate_mesh(mesh: &Mesh, comp: &Compensation) -> Mesh {
    let grown = grow_xy(mesh, -comp.contour_mm, -comp.hole_mm);
    let b = mesh.bbox();
    let o: V3 = [b.center()[0], b.center()[1], b.min[2]];
    grown.transformed(|p| {
        [
            o[0] + (p[0] - o[0]) / comp.scale[0],
            o[1] + (p[1] - o[1]) / comp.scale[1],
            o[2] + (p[2] - o[2]) / comp.scale[2],
        ]
    })
}

/// What a printer with this behaviour makes of a mesh (for tests and previews).
pub fn simulate_print(mesh: &Mesh, comp: &Compensation) -> Mesh {
    let b = mesh.bbox();
    let o: V3 = [b.center()[0], b.center()[1], b.min[2]];
    let scaled = mesh.transformed(|p| {
        [
            o[0] + (p[0] - o[0]) * comp.scale[0],
            o[1] + (p[1] - o[1]) * comp.scale[1],
            o[2] + (p[2] - o[2]) * comp.scale[2],
        ]
    });
    grow_xy(&scaled, comp.contour_mm, comp.hole_mm)
}

/// Expected deviation of each vertex of `mesh` once printed without compensation (along the
/// vertex normal), for the preview.
pub fn predicted_deviation(mesh: &Mesh, comp: &Compensation) -> Vec<f64> {
    let printed = simulate_print(mesh, comp);
    let n = mesh.vertex_normals();
    mesh.vertices
        .iter()
        .zip(&printed.vertices)
        .zip(&n)
        .map(|((a, b), n)| dot(crate::geom::sub(*b, *a), *n))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::Rng;

    fn truth() -> Compensation {
        Compensation {
            scale: [0.9952, 0.9961, 0.9985],
            contour_mm: 0.04,
            hole_mm: 0.11,
            ..Compensation::identity(CompModel::ScaleHoles)
        }
    }

    fn readings(t: &Compensation, rng: &mut Rng) -> Vec<Observation> {
        let mut obs = Vec::new();
        let mut add = |kind, nominal: f64| {
            obs.push(Observation {
                kind,
                nominal,
                measured: t.predict(kind, nominal) + 0.01 * rng.normal(),
                u: 0.01,
            })
        };
        add(DimKind::Length(0), 100.0);
        add(DimKind::Length(0), 10.0);
        add(DimKind::Length(1), 16.667);
        add(DimKind::Length(1), 10.0);
        add(DimKind::Length(2), 30.0);
        add(DimKind::Length(2), 4.0);
        for d in [3.0, 4.0, 5.0, 6.0, 8.0, 10.0] {
            add(DimKind::Hole, d);
        }
        obs
    }

    #[test]
    fn scale_holes_recovers_the_printer() {
        let mut rng = Rng::new(4);
        let t = truth();
        let obs = readings(&t, &mut rng);
        let c = fit(CompModel::ScaleHoles, &obs).unwrap();
        assert!((c.scale[0] - t.scale[0]).abs() < 6e-4, "{:?}", c.scale);
        assert!((c.hole_mm - t.hole_mm).abs() < 0.02);
        assert!(c.cross_residual_mm < 0.03);
        // The scale-only model cannot explain the holes.
        let s = fit(CompModel::Scale, &obs).unwrap();
        assert!(s.residual_rms_mm > 3.0 * c.residual_rms_mm);
    }

    #[test]
    fn compensated_numbers_print_at_size() {
        let mut rng = Rng::new(8);
        let t = truth();
        let c = fit(CompModel::ScaleHoles, &readings(&t, &mut rng)).unwrap();
        for (kind, target) in [(DimKind::Length(0), 100.0), (DimKind::Hole, 3.0), (DimKind::Hole, 10.0)] {
            let before = (t.predict(kind, target) - target).abs();
            let after = (t.predict(kind, c.compensate(kind, target)) - target).abs();
            assert!(after < 0.03 && after < before, "{kind:?}: {before} -> {after}");
        }
    }
}
