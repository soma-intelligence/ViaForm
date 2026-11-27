//! The drawing document, `viaform-drawing/1`: sheets, views, dimensions, annotations, tables and
//! balloons. Paper positions are millimetres from the sheet's lower-left corner; model sizes are
//! millimetres; angles are degrees. The JSON is the same bytes for the same document.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{DrawError, Result};

pub const FORMAT: &str = "viaform-drawing/1";
const FORMAT_PREFIX: &str = "viaform-drawing/";
const FORMAT_VERSION: u32 = 1;
pub const MAX_SHEETS: usize = 200;
pub const MAX_NAME_BYTES: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Standard {
    #[default]
    Iso,
    Ansi,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Projection {
    #[default]
    First,
    Third,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Units {
    #[default]
    Mm,
    In,
}

/// The paper sizes a sheet may have: ISO 216 A4 to A0 and ANSI A to E.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum SheetSize {
    A4,
    #[default]
    A3,
    A2,
    A1,
    A0,
    #[serde(rename = "ANSI-A")]
    AnsiA,
    #[serde(rename = "ANSI-B")]
    AnsiB,
    #[serde(rename = "ANSI-C")]
    AnsiC,
    #[serde(rename = "ANSI-D")]
    AnsiD,
    #[serde(rename = "ANSI-E")]
    AnsiE,
}

impl SheetSize {
    pub const ALL: [SheetSize; 10] = [
        SheetSize::A4,
        SheetSize::A3,
        SheetSize::A2,
        SheetSize::A1,
        SheetSize::A0,
        SheetSize::AnsiA,
        SheetSize::AnsiB,
        SheetSize::AnsiC,
        SheetSize::AnsiD,
        SheetSize::AnsiE,
    ];
    pub fn name(self) -> &'static str {
        match self {
            SheetSize::A4 => "A4",
            SheetSize::A3 => "A3",
            SheetSize::A2 => "A2",
            SheetSize::A1 => "A1",
            SheetSize::A0 => "A0",
            SheetSize::AnsiA => "ANSI-A",
            SheetSize::AnsiB => "ANSI-B",
            SheetSize::AnsiC => "ANSI-C",
            SheetSize::AnsiD => "ANSI-D",
            SheetSize::AnsiE => "ANSI-E",
        }
    }
    pub fn parse(text: &str) -> Result<SheetSize> {
        SheetSize::ALL.into_iter().find(|s| s.name().eq_ignore_ascii_case(text)).ok_or_else(|| {
            let names: Vec<&str> = SheetSize::ALL.iter().map(|s| s.name()).collect();
            DrawError::params(format!("unknown sheet size \"{text}\": use one of {}", names.join(", ")))
        })
    }
}

/// How the paper lies.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Orientation {
    #[default]
    Landscape,
    Portrait,
}

/// The named directions a view may look from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Named {
    Front,
    Back,
    Top,
    Bottom,
    Left,
    Right,
    IsoFrontRight,
    IsoFrontLeft,
    IsoBackRight,
    IsoBackLeft,
}

impl Named {
    pub fn is_iso(self) -> bool {
        matches!(self, Named::IsoFrontRight | Named::IsoFrontLeft | Named::IsoBackRight | Named::IsoBackLeft)
    }
}

/// Where a view looks from: a named direction or a direction of sight with an up vector.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Orientation3 {
    Named(Named),
    Dir { dir: [f64; 3], up: [f64; 3] },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ViewKind {
    Base,
    Projected,
    Section,
    Detail,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ViewStyle {
    /// Hidden edges drawn dashed.
    pub hidden: bool,
    /// Edges between tangent faces drawn thin.
    pub tangent: bool,
    /// Cosmetic threads drawn.
    pub threads: bool,
}

impl Default for ViewStyle {
    fn default() -> Self {
        ViewStyle { hidden: true, tangent: false, threads: true }
    }
}

/// A section: the cut line on the parent (paper mm), its letter and which side is kept.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SectionDef {
    pub line: Vec<[f64; 2]>,
    pub label: String,
    #[serde(default)]
    pub flip: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pitch_mm: Option<f64>,
}

/// A detail: the circle on the parent (paper mm) and its letter.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DetailDef {
    pub centre: [f64; 2],
    pub radius_mm: f64,
    pub label: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct View {
    pub id: String,
    pub kind: ViewKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// Body names; empty means every visible body.
    #[serde(default)]
    pub bodies: Vec<String>,
    pub orientation: Orientation3,
    /// `"1:2"`; none means the sheet's scale (or the parent's, for a projected view).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: Option<String>,
    /// Where the view's centre sits on the sheet.
    pub at: [f64; 2],
    #[serde(default)]
    pub style: ViewStyle,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section: Option<SectionDef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<DetailDef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub partial: Option<Vec<[f64; 2]>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RefPoint {
    Start,
    End,
    Centre,
    Mid,
}

/// A model edge cited by its persistent name in the kernel, as seen in one view.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Ref {
    pub body: String,
    pub edge: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub point: Option<RefPoint>,
    pub view: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DimKind {
    Linear,
    Aligned,
    Angular,
    Radius,
    Diameter,
    Ordinate,
    Chain,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Orient {
    Horizontal,
    Vertical,
    Aligned,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum FitShow {
    #[default]
    Class,
    Deviations,
    Both,
}

/// A tolerance on a dimension (mm).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Tol {
    Symmetric { value: f64 },
    Deviation { upper: f64, lower: f64 },
    Limits { upper: f64, lower: f64 },
    Fit { class: String, #[serde(default)] show: FitShow },
}

fn default_decimals() -> u8 {
    2
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Dim {
    pub id: String,
    pub kind: DimKind,
    pub view: String,
    pub refs: Vec<Ref>,
    /// Where the dimension line (or text, for radius and diameter) goes.
    pub at: [f64; 2],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orient: Option<Orient>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tol: Option<Tol>,
    /// Text in place of the value; `<>` stands for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default = "default_decimals")]
    pub decimals: u8,
    /// The value last measured, kept when the dimension turns orphan.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last: Option<Vec<f64>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Annot {
    CenterMark { id: String, view: String, refs: Vec<Ref> },
    Centerline { id: String, view: String, refs: Vec<Ref> },
    HoleCallout { id: String, view: String, r: Ref, at: [f64; 2], #[serde(default, skip_serializing_if = "Option::is_none")] last: Option<String> },
    Text { id: String, at: [f64; 2], text: String, height: f64 },
}

impl Annot {
    pub fn id(&self) -> &str {
        match self {
            Annot::CenterMark { id, .. } | Annot::Centerline { id, .. } | Annot::HoleCallout { id, .. } | Annot::Text { id, .. } => id,
        }
    }
    pub fn view(&self) -> Option<&str> {
        match self {
            Annot::CenterMark { view, .. } | Annot::Centerline { view, .. } | Annot::HoleCallout { view, .. } => Some(view),
            Annot::Text { .. } => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Column {
    Item,
    Part,
    Description,
    Material,
    Qty,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BomRow {
    pub item: u32,
    pub part: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub material: String,
    pub qty: f64,
    #[serde(default)]
    pub bodies: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Table {
    pub id: String,
    /// Top-left corner.
    pub at: [f64; 2],
    pub rows: Vec<BomRow>,
    pub columns: Vec<Column>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Balloon {
    pub id: String,
    pub view: String,
    pub r: Ref,
    pub item: u32,
    pub at: [f64; 2],
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sheet {
    pub id: String,
    pub name: String,
    pub size: SheetSize,
    pub orientation: Orientation,
    pub scale: String,
    #[serde(default)]
    pub title: BTreeMap<String, String>,
    #[serde(default)]
    pub views: Vec<View>,
    #[serde(default)]
    pub dims: Vec<Dim>,
    #[serde(default)]
    pub annots: Vec<Annot>,
    #[serde(default)]
    pub tables: Vec<Table>,
    #[serde(default)]
    pub balloons: Vec<Balloon>,
}

impl Sheet {
    pub fn view(&self, id: &str) -> Option<&View> {
        self.views.iter().find(|v| v.id == id)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Drawing {
    pub format: String,
    pub id: String,
    pub name: String,
    pub standard: Standard,
    pub projection: Projection,
    pub units: Units,
    pub sheets: Vec<Sheet>,
    pub next_id: u64,
}

/// A drawing id unique across the drawings of a project: `d` and hex of the clock and a counter.
pub fn fresh_drawing_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_micros() as u64);
    format!("d{t:x}{:02x}", N.fetch_add(1, Ordering::Relaxed) & 0xff)
}

impl Default for Drawing {
    fn default() -> Self {
        let mut d = Drawing {
            format: FORMAT.into(),
            id: fresh_drawing_id(),
            name: "Drawing".into(),
            standard: Standard::Iso,
            projection: Projection::First,
            units: Units::Mm,
            sheets: Vec::new(),
            next_id: 1,
        };
        d.push_sheet(SheetSize::A3, Orientation::Landscape);
        d
    }
}

/// Checks a name: 1 to 256 bytes.
pub fn check_name(what: &str, name: &str) -> Result<()> {
    if name.trim().is_empty() || name.len() > MAX_NAME_BYTES {
        return Err(DrawError::params(format!("a {what} name is 1 to {MAX_NAME_BYTES} bytes")));
    }
    Ok(())
}

impl Drawing {
    /// A new id with `prefix`, never used before in this document.
    pub fn new_id(&mut self, prefix: &str) -> String {
        let id = format!("{prefix}{}", self.next_id);
        self.next_id += 1;
        id
    }

    /// Adds a sheet named "Sheet n" and answers its id.
    pub fn push_sheet(&mut self, size: SheetSize, orientation: Orientation) -> String {
        let id = self.new_id("s");
        let n = self.sheets.len() + 1;
        self.sheets.push(Sheet {
            id: id.clone(),
            name: format!("Sheet {n}"),
            size,
            orientation,
            scale: "1:1".into(),
            title: BTreeMap::new(),
            views: Vec::new(),
            dims: Vec::new(),
            annots: Vec::new(),
            tables: Vec::new(),
            balloons: Vec::new(),
        });
        id
    }

    pub fn sheet(&self, id: &str) -> Result<&Sheet> {
        self.sheets.iter().find(|s| s.id == id).ok_or_else(|| DrawError::not_found(format!("no sheet {id}")))
    }
    pub fn sheet_mut(&mut self, id: &str) -> Result<&mut Sheet> {
        self.sheets.iter_mut().find(|s| s.id == id).ok_or_else(|| DrawError::not_found(format!("no sheet {id}")))
    }

    /// The sheet holding view `id`, and the view's index in it.
    pub fn find_view(&self, id: &str) -> Result<(usize, usize)> {
        for (si, s) in self.sheets.iter().enumerate() {
            if let Some(vi) = s.views.iter().position(|v| v.id == id) {
                return Ok((si, vi));
            }
        }
        Err(DrawError::not_found(format!("no view {id}")))
    }

    pub fn view(&self, id: &str) -> Result<&View> {
        let (s, v) = self.find_view(id)?;
        Ok(&self.sheets[s].views[v])
    }

    /// Reads a document, refusing one a newer ViaForm wrote, by name.
    pub fn from_json(v: &Value) -> Result<Drawing> {
        let format = v.get("format").and_then(Value::as_str).ok_or_else(|| DrawError::format("not a ViaForm drawing (no format)"))?;
        let version = format
            .strip_prefix(FORMAT_PREFIX)
            .and_then(|n| n.parse::<u32>().ok())
            .ok_or_else(|| DrawError::format(format!("not a ViaForm drawing (format \"{format}\")")))?;
        if version > FORMAT_VERSION {
            return Err(DrawError::format(format!("this drawing was made by a newer ViaForm ({format}); update ViaForm to open it")));
        }
        let d: Drawing = serde_json::from_value(v.clone()).map_err(|e| DrawError::format(format!("drawing: {e}")))?;
        d.validate()?;
        Ok(d)
    }

    /// The document as JSON: the same bytes each time for the same document.
    pub fn to_json(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }

    /// Every reference resolves, 1 to 200 sheets, names 1 to 256 bytes, ids unique.
    pub fn validate(&self) -> Result<()> {
        if self.format != FORMAT {
            return Err(DrawError::format(format!("format must be {FORMAT}")));
        }
        if self.sheets.is_empty() || self.sheets.len() > MAX_SHEETS {
            return Err(DrawError::params(format!("a drawing has 1 to {MAX_SHEETS} sheets")));
        }
        check_name("drawing", &self.name)?;
        let mut ids = BTreeSet::new();
        let mut unique = |id: &str| {
            if id.is_empty() || !ids.insert(id.to_string()) {
                Err(DrawError::format(format!("id \"{id}\" is empty or used twice")))
            } else {
                Ok(())
            }
        };
        for s in &self.sheets {
            unique(&s.id)?;
            check_name("sheet", &s.name)?;
            crate::views::parse_scale(&s.scale)?;
            let views: BTreeSet<&str> = s.views.iter().map(|v| v.id.as_str()).collect();
            let has = |id: &str, what: &str| {
                if views.contains(id) { Ok(()) } else { Err(DrawError::format(format!("{what} cites view {id}, which is not on its sheet"))) }
            };
            for v in &s.views {
                unique(&v.id)?;
                if let Some(p) = &v.parent {
                    has(p, &format!("view {}", v.id))?;
                }
                if let Some(sc) = &v.scale {
                    crate::views::parse_scale(sc)?;
                }
            }
            for d in &s.dims {
                unique(&d.id)?;
                has(&d.view, &format!("dimension {}", d.id))?;
            }
            for a in &s.annots {
                unique(a.id())?;
                if let Some(v) = a.view() {
                    has(v, &format!("annotation {}", a.id()))?;
                }
            }
            for t in &s.tables {
                unique(&t.id)?;
            }
            for b in &s.balloons {
                unique(&b.id)?;
                has(&b.view, &format!("balloon {}", b.id))?;
            }
        }
        Ok(())
    }
}
