//! Where a measurement sits on the design.
//!
//! A record points at one revision of one project ([`ModelLink`]). Inside it, an [`Anchor`]
//! names what was measured: a whole body, a face, an edge or a point by its SolidCraft persistent
//! name (`F12:hole`), or a virtual sensor placed on a face with its own local frame. Persistent
//! names survive upstream edits, so a measurement stays attached when the design moves on.
//! Coordinates are millimetres in the design frame (Z up).

use serde::{Deserialize, Serialize};

use crate::validate::Ctx;

/// The design a record belongs to.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelLink {
    /// Project id (or content hash of the `.viaform`).
    pub project: String,
    /// Design revision measured (history commit or version id).
    pub revision: String,
    /// What the whole record is about, when it is about one thing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor: Option<Anchor>,
}

/// A right-handed local frame: `x_axis` is the measuring direction, `z_axis` the outward normal.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Frame {
    pub origin_mm: [f64; 3],
    pub x_axis: [f64; 3],
    pub z_axis: [f64; 3],
}

impl Frame {
    /// `y = z x x`, completing the frame.
    pub fn y_axis(&self) -> [f64; 3] {
        let (z, x) = (self.z_axis, self.x_axis);
        [
            z[1] * x[2] - z[2] * x[1],
            z[2] * x[0] - z[0] * x[2],
            z[0] * x[1] - z[1] * x[0],
        ]
    }
}

/// How a virtual sensor's position was set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Placement {
    /// Clicked on the model.
    Manual,
    /// Placed on the real part through the camera (pose from the scan loop).
    Ar,
    /// Held by a jig whose position is known.
    Fixture,
}

/// What, on the design, a value refers to.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Anchor {
    Body {
        body: String,
    },
    Face {
        body: String,
        persistent_name: String,
    },
    Edge {
        body: String,
        persistent_name: String,
    },
    /// A vertex or a named construction point.
    Point {
        body: String,
        persistent_name: String,
    },
    /// A sensor placed on a face: strain gauge, accelerometer, thermocouple, thermal camera spot.
    VirtualSensor {
        sensor_id: String,
        body: String,
        /// Persistent name of the face it sits on.
        face: String,
        frame: Frame,
        /// Grid length of a strain gauge, along `frame.x_axis`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        gauge_length_mm: Option<f64>,
        placement: Placement,
        /// Standard uncertainty of the position on the face.
        placement_u_mm: f64,
    },
}

impl Anchor {
    pub(crate) fn validate(&self, cx: &mut Ctx, path: &str) {
        match self {
            Anchor::Body { body } => cx.non_empty(&format!("{path}.body"), body),
            Anchor::Face {
                body,
                persistent_name,
            }
            | Anchor::Edge {
                body,
                persistent_name,
            }
            | Anchor::Point {
                body,
                persistent_name,
            } => {
                cx.non_empty(&format!("{path}.body"), body);
                cx.non_empty(&format!("{path}.persistent_name"), persistent_name);
            }
            Anchor::VirtualSensor {
                sensor_id,
                body,
                face,
                frame,
                gauge_length_mm,
                placement: _,
                placement_u_mm,
            } => {
                cx.non_empty(&format!("{path}.sensor_id"), sensor_id);
                cx.non_empty(&format!("{path}.body"), body);
                cx.non_empty(&format!("{path}.face"), face);
                cx.point(&format!("{path}.frame.origin_mm"), &frame.origin_mm);
                cx.unit_vector(&format!("{path}.frame.x_axis"), &frame.x_axis);
                cx.unit_vector(&format!("{path}.frame.z_axis"), &frame.z_axis);
                let (x, z) = (frame.x_axis, frame.z_axis);
                let dot = x[0] * z[0] + x[1] * z[1] + x[2] * z[2];
                if dot.abs() > 1e-3 {
                    cx.err(
                        &format!("{path}.frame"),
                        format!("x_axis and z_axis must be orthogonal (dot {dot:.6})"),
                    );
                }
                if let Some(g) = gauge_length_mm {
                    cx.positive(&format!("{path}.gauge_length_mm"), *g);
                }
                let pu = format!("{path}.placement_u_mm");
                if cx.finite(&pu, *placement_u_mm) && *placement_u_mm < 0.0 {
                    cx.err(&pu, "must not be negative");
                }
            }
        }
    }
}

impl ModelLink {
    pub(crate) fn validate(&self, cx: &mut Ctx, path: &str) {
        cx.non_empty(&format!("{path}.project"), &self.project);
        cx.non_empty(&format!("{path}.revision"), &self.revision);
        if let Some(a) = &self.anchor {
            a.validate(cx, &format!("{path}.anchor"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sensor(x: [f64; 3], z: [f64; 3]) -> Anchor {
        Anchor::VirtualSensor {
            sensor_id: "vs-7".into(),
            body: "Bracket".into(),
            face: "F3:top".into(),
            frame: Frame {
                origin_mm: [12.0, 3.5, 0.0],
                x_axis: x,
                z_axis: z,
            },
            gauge_length_mm: Some(3.0),
            placement: Placement::Manual,
            placement_u_mm: 1.0,
        }
    }

    #[test]
    fn frame_completes_right_handed() {
        let f = Frame {
            origin_mm: [0.0; 3],
            x_axis: [1.0, 0.0, 0.0],
            z_axis: [0.0, 0.0, 1.0],
        };
        assert_eq!(f.y_axis(), [0.0, 1.0, 0.0]);
    }

    #[test]
    fn virtual_sensor_frame_is_checked() {
        let mut cx = Ctx::default();
        sensor([1.0, 0.0, 0.0], [0.0, 0.0, 1.0]).validate(&mut cx, "a");
        assert!(cx.errors.is_empty(), "{:?}", cx.errors);

        let mut cx = Ctx::default();
        sensor([2.0, 0.0, 0.0], [1.0, 0.0, 0.0]).validate(&mut cx, "a");
        let paths: Vec<_> = cx.errors.iter().map(|e| e.path.as_str()).collect();
        assert_eq!(paths, ["a.frame.x_axis", "a.frame"]);
    }

    #[test]
    fn anchors_serialise_with_a_type_tag() {
        let a = Anchor::Face {
            body: "Palm".into(),
            persistent_name: "F12:hole".into(),
        };
        let json = serde_json::to_string(&a).unwrap();
        assert_eq!(
            json,
            r#"{"type":"face","body":"Palm","persistent_name":"F12:hole"}"#
        );
        assert_eq!(serde_json::from_str::<Anchor>(&json).unwrap(), a);
        let bad = r#"{"type":"face","body":"Palm","persistent_name":"F12:hole","extra":1}"#;
        assert!(serde_json::from_str::<Anchor>(bad).is_err());
    }
}
