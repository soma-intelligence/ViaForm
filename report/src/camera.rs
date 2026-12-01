//! Cameras shared by the software rasterizer, the overlays and the Blender backend.
//!
//! Image coordinates: pixels, origin top-left, x right, y down. Perspective cameras follow
//! Blender's convention (sensor 36 mm wide, horizontal fit) so overlays drawn on Blender frames
//! line up with them.

use crate::math::{v3, M4, V3};

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Projection {
    /// World width (mm) covered by the image width.
    Ortho { width_mm: f64 },
    /// Focal length on a 36 mm wide sensor.
    Persp { lens_mm: f64 },
}

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Camera {
    pub eye: [f64; 3],
    pub target: [f64; 3],
    pub up: [f64; 3],
    pub projection: Projection,
}

impl Camera {
    pub fn ortho(view_dir: V3, up: V3, centre: V3, width_mm: f64) -> Camera {
        // view_dir points from the subject toward the viewer.
        let eye = centre + view_dir.norm() * 10_000.0;
        Camera { eye: eye.arr(), target: centre.arr(), up: up.arr(), projection: Projection::Ortho { width_mm } }
    }
    pub fn persp(eye: V3, target: V3, up: V3, lens_mm: f64) -> Camera {
        Camera { eye: eye.arr(), target: target.arr(), up: up.arr(), projection: Projection::Persp { lens_mm } }
    }
    pub fn eye(&self) -> V3 {
        V3::from_slice(&self.eye)
    }
    pub fn target(&self) -> V3 {
        V3::from_slice(&self.target)
    }
    /// Right, up, forward (eye to target) unit vectors.
    pub fn basis(&self) -> (V3, V3, V3) {
        let fwd = (self.target() - self.eye()).norm();
        let mut r = fwd.cross(V3::from_slice(&self.up));
        if r.len() < 1e-9 {
            r = fwd.any_perp();
        }
        let r = r.norm();
        let u = r.cross(fwd).norm();
        (r, u, fwd)
    }
    /// World to camera matrix (camera looks down its -Z, Y up, like Blender and OpenGL).
    pub fn view(&self) -> M4 {
        let (r, u, f) = self.basis();
        M4::from_cols(r, u, -f, self.eye()).inverse()
    }
    /// Camera to world (Blender object matrix).
    pub fn to_world(&self) -> M4 {
        let (r, u, f) = self.basis();
        M4::from_cols(r, u, -f, self.eye())
    }
    /// Projects a world point to pixels for an image of w x h; returns (x, y, depth along the
    /// view direction). Depth is positive in front of the camera.
    pub fn project(&self, p: V3, w: u32, h: u32) -> (f64, f64, f64) {
        let c = self.view().pt(p);
        let depth = -c.z;
        let (w, h) = (w as f64, h as f64);
        match self.projection {
            Projection::Ortho { width_mm } => {
                let s = w / width_mm;
                (w * 0.5 + c.x * s, h * 0.5 - c.y * s, depth)
            }
            Projection::Persp { lens_mm } => {
                let s = (lens_mm / 36.0) * w;
                let d = depth.max(1e-9);
                (w * 0.5 + c.x / d * s, h * 0.5 - c.y / d * s, depth)
            }
        }
    }
    /// Pixels per mm at a given depth (ortho: constant).
    pub fn px_per_mm(&self, w: u32, depth: f64) -> f64 {
        match self.projection {
            Projection::Ortho { width_mm } => w as f64 / width_mm,
            Projection::Persp { lens_mm } => (lens_mm / 36.0) * w as f64 / depth.max(1e-9),
        }
    }
    /// The six principal views plus isometric, named by their view direction.
    pub fn view_dir(name: &str) -> Option<(V3, V3)> {
        Some(match name {
            "front" => (v3(0.0, -1.0, 0.0), V3::Z),
            "back" => (v3(0.0, 1.0, 0.0), V3::Z),
            "right" => (v3(1.0, 0.0, 0.0), V3::Z),
            "left" => (v3(-1.0, 0.0, 0.0), V3::Z),
            "top" => (v3(0.0, 0.0, 1.0), V3::Y),
            "bottom" => (v3(0.0, 0.0, -1.0), -V3::Y),
            "iso" => (v3(1.0, -1.0, 1.0).norm(), V3::Z),
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ortho_centre_and_scale() {
        let c = Camera::ortho(V3::Z, V3::Y, V3::ZERO, 100.0);
        let (x, y, _) = c.project(v3(10.0, 5.0, 0.0), 1000, 800);
        assert!((x - 600.0).abs() < 1e-9 && (y - 350.0).abs() < 1e-9, "{x} {y}");
    }
}
