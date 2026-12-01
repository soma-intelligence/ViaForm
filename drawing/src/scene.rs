//! The paper scene: 2D primitives in sheet millimetres (origin at the lower-left corner, y up)
//! that the apps draw as is and that the PDF and DXF writers write as is.

use serde::{Deserialize, Serialize};

/// One piece of a path. Arcs run counter-clockwise from `a0` to `a1` (degrees, `a1 > a0`).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Seg {
    Line([f64; 2], [f64; 2]),
    Arc { c: [f64; 2], r: f64, a0: f64, a1: f64 },
    Cubic([f64; 2], [f64; 2], [f64; 2], [f64; 2]),
}

impl Seg {
    pub fn start(&self) -> [f64; 2] {
        match *self {
            Seg::Line(a, _) => a,
            Seg::Arc { c, r, a0, .. } => polar(c, r, a0),
            Seg::Cubic(a, ..) => a,
        }
    }
    pub fn end(&self) -> [f64; 2] {
        match *self {
            Seg::Line(_, b) => b,
            Seg::Arc { c, r, a1, .. } => polar(c, r, a1),
            Seg::Cubic(.., d) => d,
        }
    }
    /// Points along the piece no farther than `tol` mm from it (ends included).
    pub fn sample(&self, tol: f64, out: &mut Vec<[f64; 2]>) {
        match *self {
            Seg::Line(a, b) => {
                out.push(a);
                out.push(b);
            }
            Seg::Arc { c, r, a0, a1 } => {
                let sweep = (a1 - a0).to_radians();
                let step = if r > tol { 2.0 * (1.0 - tol / r).acos() } else { sweep };
                let n = ((sweep / step.max(1e-6)).ceil() as usize).clamp(1, 4096);
                for i in 0..=n {
                    out.push(polar(c, r, a0 + (a1 - a0) * i as f64 / n as f64));
                }
            }
            Seg::Cubic(p0, p1, p2, p3) => {
                let n = 32;
                for i in 0..=n {
                    out.push(cubic_at([p0, p1, p2, p3], i as f64 / n as f64));
                }
            }
        }
    }
    /// The same piece moved by `d`.
    pub fn moved(&self, d: [f64; 2]) -> Seg {
        let m = |p: [f64; 2]| [p[0] + d[0], p[1] + d[1]];
        match *self {
            Seg::Line(a, b) => Seg::Line(m(a), m(b)),
            Seg::Arc { c, r, a0, a1 } => Seg::Arc { c: m(c), r, a0, a1 },
            Seg::Cubic(a, b, c, e) => Seg::Cubic(m(a), m(b), m(c), m(e)),
        }
    }
    /// The bounding box `[x0, y0, x1, y1]`.
    pub fn bbox(&self) -> [f64; 4] {
        let mut pts = Vec::new();
        match *self {
            Seg::Arc { .. } => self.sample(0.001, &mut pts),
            Seg::Line(a, b) => pts.extend([a, b]),
            Seg::Cubic(a, b, c, d) => pts.extend([a, b, c, d]),
        }
        bbox_of(&pts)
    }
}

pub fn polar(c: [f64; 2], r: f64, deg: f64) -> [f64; 2] {
    let (s, co) = deg.to_radians().sin_cos();
    [c[0] + r * co, c[1] + r * s]
}

pub fn cubic_at(p: [[f64; 2]; 4], t: f64) -> [f64; 2] {
    let u = 1.0 - t;
    let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
    [a * p[0][0] + b * p[1][0] + c * p[2][0] + d * p[3][0], a * p[0][1] + b * p[1][1] + c * p[2][1] + d * p[3][1]]
}

pub fn bbox_of(pts: &[[f64; 2]]) -> [f64; 4] {
    let mut b = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    for p in pts {
        b = [b[0].min(p[0]), b[1].min(p[1]), b[2].max(p[0]), b[3].max(p[1])];
    }
    b
}

pub fn bbox_union(a: [f64; 4], b: [f64; 4]) -> [f64; 4] {
    [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]
}

/// Line types (ISO 128): each with its width and dash.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Layer {
    Visible,
    /// Edges between tangent faces: thin continuous.
    Tangent,
    Hidden,
    Center,
    Hatch,
    Dim,
    Text,
    Border,
    Title,
    Section,
    Thread,
    Orphan,
}

/// How a layer's lines look on paper.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Style {
    pub width_mm: f64,
    pub dash_mm: &'static [f64],
    /// sRGB.
    pub color: [u8; 3],
}

const BLACK: [u8; 3] = [0, 0, 0];
/// Orphan red, `#E5322D`.
pub const ORPHAN_RED: [u8; 3] = [0xE5, 0x32, 0x2D];

impl Layer {
    pub const ALL: [Layer; 12] = [
        Layer::Visible,
        Layer::Tangent,
        Layer::Hidden,
        Layer::Center,
        Layer::Hatch,
        Layer::Dim,
        Layer::Text,
        Layer::Border,
        Layer::Title,
        Layer::Section,
        Layer::Thread,
        Layer::Orphan,
    ];
    pub fn style(self) -> Style {
        let thin = |dash: &'static [f64]| Style { width_mm: 0.25, dash_mm: dash, color: BLACK };
        match self {
            Layer::Visible => Style { width_mm: 0.5, dash_mm: &[], color: BLACK },
            Layer::Hidden => thin(&[3.0, 0.75]),
            Layer::Center => thin(&[6.0, 0.75, 0.125, 0.75]),
            Layer::Tangent | Layer::Hatch | Layer::Dim | Layer::Text | Layer::Thread => thin(&[]),
            Layer::Title => Style { width_mm: 0.35, dash_mm: &[], color: BLACK },
            Layer::Section | Layer::Border => Style { width_mm: 0.7, dash_mm: &[], color: BLACK },
            Layer::Orphan => Style { width_mm: 0.25, dash_mm: &[], color: ORPHAN_RED },
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Layer::Visible => "VISIBLE",
            Layer::Tangent => "TANGENT",
            Layer::Hidden => "HIDDEN",
            Layer::Center => "CENTER",
            Layer::Hatch => "HATCH",
            Layer::Dim => "DIM",
            Layer::Text => "TEXT",
            Layer::Border => "BORDER",
            Layer::Title => "TITLE",
            Layer::Section => "SECTION",
            Layer::Thread => "THREAD",
            Layer::Orphan => "ORPHAN",
        }
    }
}

/// What an item belongs to, written `"sheet"`, `"view:v3"`, `"dim:d7"` and so on: picking and
/// highlighting read it.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(into = "String", try_from = "String")]
pub enum Owner {
    Sheet,
    View(String),
    Dim(String),
    Annot(String),
    Table(String),
    Balloon(String),
}

impl From<Owner> for String {
    fn from(o: Owner) -> String {
        match o {
            Owner::Sheet => "sheet".into(),
            Owner::View(id) => format!("view:{id}"),
            Owner::Dim(id) => format!("dim:{id}"),
            Owner::Annot(id) => format!("annot:{id}"),
            Owner::Table(id) => format!("table:{id}"),
            Owner::Balloon(id) => format!("balloon:{id}"),
        }
    }
}

impl TryFrom<String> for Owner {
    type Error = String;
    fn try_from(s: String) -> std::result::Result<Owner, String> {
        if s == "sheet" {
            return Ok(Owner::Sheet);
        }
        let (k, id) = s.split_once(':').ok_or_else(|| format!("owner {s}"))?;
        let id = id.to_string();
        Ok(match k {
            "view" => Owner::View(id),
            "dim" => Owner::Dim(id),
            "annot" => Owner::Annot(id),
            "table" => Owner::Table(id),
            "balloon" => Owner::Balloon(id),
            _ => return Err(format!("owner {s}")),
        })
    }
}

impl Owner {
    pub fn kind(&self) -> &'static str {
        match self {
            Owner::Sheet => "sheet",
            Owner::View(_) => "view",
            Owner::Dim(_) => "dim",
            Owner::Annot(_) => "annot",
            Owner::Table(_) => "table",
            Owner::Balloon(_) => "balloon",
        }
    }
    pub fn id(&self) -> &str {
        match self {
            Owner::Sheet => "",
            Owner::View(i) | Owner::Dim(i) | Owner::Annot(i) | Owner::Table(i) | Owner::Balloon(i) => i,
        }
    }
}

/// Where `at` sits on a text's box: the baseline (bottom), the middle of the capitals, or their
/// top, at the left, centre or right.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Anchor {
    #[default]
    BottomLeft,
    BottomCentre,
    BottomRight,
    MiddleLeft,
    MiddleCentre,
    MiddleRight,
    TopLeft,
    TopCentre,
    TopRight,
}

impl Anchor {
    /// The fraction of the width left of `at` and of the cap height below it.
    pub fn fractions(self) -> (f64, f64) {
        let fx = match self {
            Anchor::BottomLeft | Anchor::MiddleLeft | Anchor::TopLeft => 0.0,
            Anchor::BottomCentre | Anchor::MiddleCentre | Anchor::TopCentre => 0.5,
            _ => 1.0,
        };
        let fy = match self {
            Anchor::BottomLeft | Anchor::BottomCentre | Anchor::BottomRight => 0.0,
            Anchor::MiddleLeft | Anchor::MiddleCentre | Anchor::MiddleRight => 0.5,
            _ => 1.0,
        };
        (fx, fy)
    }
}

/// Text heights are font sizes (the em, in paper mm); Helvetica's capitals are 0.718 of it.
pub const CAP_OF_EM: f64 = 0.718;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Item {
    Path { layer: Layer, segs: Vec<Seg>, closed: bool, owner: Owner },
    Fill { layer: Layer, rings: Vec<Vec<[f64; 2]>>, owner: Owner },
    Text { layer: Layer, at: [f64; 2], height: f64, angle_deg: f64, anchor: Anchor, text: String, owner: Owner },
}

impl Item {
    pub fn owner(&self) -> &Owner {
        match self {
            Item::Path { owner, .. } | Item::Fill { owner, .. } | Item::Text { owner, .. } => owner,
        }
    }
    pub fn layer(&self) -> Layer {
        match self {
            Item::Path { layer, .. } | Item::Fill { layer, .. } | Item::Text { layer, .. } => *layer,
        }
    }
    pub fn set_layer(&mut self, l: Layer) {
        match self {
            Item::Path { layer, .. } | Item::Fill { layer, .. } | Item::Text { layer, .. } => *layer = l,
        }
    }
    /// The bounding box on paper.
    pub fn bbox(&self) -> [f64; 4] {
        match self {
            Item::Path { segs, .. } => segs.iter().map(Seg::bbox).fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], bbox_union),
            Item::Fill { rings, .. } => bbox_of(&rings.concat()),
            Item::Text { at, height, anchor, text, angle_deg, .. } => {
                let w = crate::font::text_width(text, *height);
                let h = height * CAP_OF_EM;
                let (fx, fy) = anchor.fractions();
                let corners = [[-fx * w, -fy * h], [(1.0 - fx) * w, -fy * h], [(1.0 - fx) * w, (1.0 - fy) * h], [-fx * w, (1.0 - fy) * h]];
                let (s, c) = angle_deg.to_radians().sin_cos();
                let pts: Vec<[f64; 2]> = corners.iter().map(|p| [at[0] + p[0] * c - p[1] * s, at[1] + p[0] * s + p[1] * c]).collect();
                bbox_of(&pts)
            }
        }
    }
}

/// A view's box on paper, for picking and selection.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ViewBox {
    pub id: String,
    pub bbox: [f64; 4],
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
pub struct Scene {
    pub size_mm: [f64; 2],
    pub items: Vec<Item>,
    pub views: Vec<ViewBox>,
    /// Ids of the dimensions, annotations and balloons whose edge is gone.
    pub orphans: Vec<String>,
}

impl Scene {
    pub fn path(&mut self, layer: Layer, segs: Vec<Seg>, closed: bool, owner: Owner) {
        if !segs.is_empty() {
            self.items.push(Item::Path { layer, segs, closed, owner });
        }
    }
    pub fn text(&mut self, layer: Layer, at: [f64; 2], height: f64, anchor: Anchor, text: impl Into<String>, owner: Owner) {
        let text = text.into();
        if !text.is_empty() {
            self.items.push(Item::Text { layer, at, height, angle_deg: 0.0, anchor, text, owner });
        }
    }
}

/// A closed rectangle `[x0, y0, x1, y1]` as four lines.
pub fn rect(b: [f64; 4]) -> Vec<Seg> {
    let [x0, y0, x1, y1] = b;
    vec![Seg::Line([x0, y0], [x1, y0]), Seg::Line([x1, y0], [x1, y1]), Seg::Line([x1, y1], [x0, y1]), Seg::Line([x0, y1], [x0, y0])]
}

/// A whole circle.
pub fn circle(c: [f64; 2], r: f64) -> Seg {
    Seg::Arc { c, r, a0: 0.0, a1: 360.0 }
}
