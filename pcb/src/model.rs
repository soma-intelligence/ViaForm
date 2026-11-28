//! The data model: library, schematic, board, rules. Lengths in nanometres, angles in
//! millidegrees, ids are stable `u64` values from one counter per project (never reused).

use crate::geom::{Aabb, MilliDeg, Nm, Pt};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub type Id = u64;

pub const FORMAT: &str = "viaform-pcb";
/// The highest `.vfpcb` version this engine reads. Version 1 is a two-layer board; version 2
/// adds the stackup (more than two copper layers), so an older engine refuses a multilayer
/// file instead of misreading its inner layers. Two-layer projects are still written as 1.
pub const FORMAT_VERSION: u32 = 2;
/// The version written for a board with the default two-layer stackup.
pub const FORMAT_VERSION_TWO_LAYER: u32 = 1;

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default, PartialOrd, Ord, Hash)]
#[serde(rename_all = "snake_case")]
pub enum PinKind {
    Input,
    Output,
    Bidirectional,
    TriState,
    #[default]
    Passive,
    Free,
    Unspecified,
    PowerIn,
    PowerOut,
    OpenCollector,
    OpenEmitter,
    NoConnect,
}

impl PinKind {
    pub fn parse(s: &str) -> PinKind {
        match s {
            "input" => PinKind::Input,
            "output" => PinKind::Output,
            "bidirectional" => PinKind::Bidirectional,
            "tri_state" => PinKind::TriState,
            "free" => PinKind::Free,
            "unspecified" => PinKind::Unspecified,
            "power_in" => PinKind::PowerIn,
            "power_out" => PinKind::PowerOut,
            "open_collector" => PinKind::OpenCollector,
            "open_emitter" => PinKind::OpenEmitter,
            "no_connect" => PinKind::NoConnect,
            _ => PinKind::Passive,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            PinKind::Input => "input",
            PinKind::Output => "output",
            PinKind::Bidirectional => "bidirectional",
            PinKind::TriState => "tri_state",
            PinKind::Passive => "passive",
            PinKind::Free => "free",
            PinKind::Unspecified => "unspecified",
            PinKind::PowerIn => "power_in",
            PinKind::PowerOut => "power_out",
            PinKind::OpenCollector => "open_collector",
            PinKind::OpenEmitter => "open_emitter",
            PinKind::NoConnect => "no_connect",
        }
    }
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct SymbolPin {
    pub number: String,
    pub name: String,
    /// Connection point relative to the symbol origin (schematic, y up).
    pub position: Pt,
    pub kind: PinKind,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct SymbolDef {
    pub name: String,
    pub reference_prefix: String,
    pub value: String,
    pub description: String,
    /// Default footprint name in the project library.
    pub footprint: Option<String>,
    pub pins: Vec<SymbolPin>,
    /// Body half extents, for drawing.
    pub body: Pt,
    /// A power symbol names its net by its value (GND, 3V3...).
    #[serde(default)]
    pub power: bool,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum PadKind {
    Tht,
    Smd,
    Npth,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum PadShape {
    Circle,
    Rect,
    Oval,
    RoundRect,
}

impl PadShape {
    pub fn name(self) -> &'static str {
        match self {
            PadShape::Circle => "circle",
            PadShape::Rect => "rect",
            PadShape::Oval => "oval",
            PadShape::RoundRect => "roundrect",
        }
    }
    pub fn parse(s: &str) -> PadShape {
        match s {
            "rect" | "square" => PadShape::Rect,
            "oval" => PadShape::Oval,
            "roundrect" => PadShape::RoundRect,
            _ => PadShape::Circle,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct PadDef {
    pub number: String,
    pub kind: PadKind,
    pub shape: PadShape,
    /// Relative to the footprint origin (board, y down).
    pub offset: Pt,
    pub size: Pt,
    /// Rotation relative to the footprint.
    pub rotation: MilliDeg,
    pub drill: Option<Nm>,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct FootprintDef {
    pub name: String,
    pub description: String,
    pub pads: Vec<PadDef>,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
pub struct Library {
    pub symbols: BTreeMap<String, SymbolDef>,
    pub footprints: BTreeMap<String, FootprintDef>,
    /// Provenance notices, by symbol name.
    #[serde(default)]
    pub notices: BTreeMap<String, String>,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Sheet {
    pub id: Id,
    pub name: String,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Component {
    pub id: Id,
    pub sheet: Id,
    pub reference: String,
    pub value: String,
    /// The built-in kind or the library symbol name.
    pub kind: String,
    pub symbol: String,
    pub footprint: Option<String>,
    pub position: Pt,
    pub rotation: MilliDeg,
    /// Pins marked "no connect" on purpose.
    #[serde(default)]
    pub no_connect: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug, PartialOrd, Ord, Hash)]
pub struct PinRef {
    pub component: Id,
    pub pin: String,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Wire {
    pub id: Id,
    pub from: PinRef,
    pub to: PinRef,
    /// Filled by netlist extraction.
    pub net: Id,
}

/// A net label attached to a pin: pins whose labels share a name are one net.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Label {
    pub id: Id,
    pub name: String,
    pub pin: PinRef,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Net {
    pub id: Id,
    pub name: String,
    /// Named by the user (net.create, a label, a power symbol) rather than by extraction.
    pub named: bool,
    /// Pins put on this net directly (net.connect).
    #[serde(default)]
    pub pins: Vec<PinRef>,
    #[serde(default)]
    pub class: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Front,
    Back,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Pad {
    pub number: String,
    pub kind: PadKind,
    pub shape: PadShape,
    pub offset: Pt,
    pub size: Pt,
    pub rotation: MilliDeg,
    pub drill: Option<Nm>,
    pub net: Option<Id>,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Footprint {
    pub id: Id,
    pub component: Id,
    pub name: String,
    pub position: Pt,
    pub rotation: MilliDeg,
    pub side: Side,
    pub pads: Vec<Pad>,
}

impl Footprint {
    /// Board position of a pad: mirrored in x on the back, then turned (KiCad convention).
    pub fn pad_position(&self, pad: &Pad) -> Pt {
        let o = if self.side == Side::Back { Pt::new(-pad.offset.x, pad.offset.y) } else { pad.offset };
        self.position.add(o.rotate_board(self.rotation))
    }
    pub fn pad_rotation(&self, pad: &Pad) -> MilliDeg {
        crate::geom::norm_mdeg(self.rotation + if self.side == Side::Back { -pad.rotation } else { pad.rotation })
    }
    /// The part's body footprint on the board: the extent of its pads grown by 0.5 mm (the
    /// footprint position alone when it has no pads). Used for silkscreen outlines and the 3D
    /// link boxes.
    pub fn body_box(&self) -> Aabb {
        let pts: Vec<Pt> = self
            .pads
            .iter()
            .flat_map(|q| {
                let c = self.pad_position(q);
                let h = q.size.x.max(q.size.y) / 2;
                [Pt::new(c.x - h, c.y - h), Pt::new(c.x + h, c.y + h)]
            })
            .collect();
        let b = if pts.is_empty() { Aabb { min: self.position, max: self.position } } else { Aabb::of(&pts) };
        b.grow(crate::geom::mm(0.5))
    }
    /// Copper layers a pad sits on in a given stackup: a plated through hole pad is on every
    /// copper layer, an SMD pad on its side's outer layer, a non plated hole on none.
    pub fn pad_copper(&self, pad: &Pad, stack: &Stackup) -> Vec<String> {
        match pad.kind {
            PadKind::Tht => stack.names(),
            PadKind::Npth => vec![],
            PadKind::Smd => vec![if self.side == Side::Front { FRONT_CU } else { BACK_CU }.to_string()],
        }
    }
    /// Copper layers a pad sits on, two-layer view (kept for callers that only draw the outer
    /// layers; use `pad_copper` for the full stackup).
    pub fn pad_layers(&self, pad: &Pad) -> Vec<&'static str> {
        match pad.kind {
            PadKind::Tht => vec![FRONT_CU, BACK_CU],
            PadKind::Npth => vec![],
            PadKind::Smd => vec![if self.side == Side::Front { FRONT_CU } else { BACK_CU }],
        }
    }
}

pub const FRONT_CU: &str = "F.Cu";
pub const BACK_CU: &str = "B.Cu";
pub const COPPER: [&str; 2] = [FRONT_CU, BACK_CU];
/// Inner copper layer names, top to bottom (In1.Cu is next to F.Cu).
pub const INNER_CU: [&str; 4] = ["In1.Cu", "In2.Cu", "In3.Cu", "In4.Cu"];
/// Copper layer counts the stackup supports.
pub const LAYER_COUNTS: [usize; 3] = [2, 4, 6];
/// One ounce of copper per square foot, as a thickness.
pub const OZ: Nm = 35_000;

/// What a copper layer carries. A plane layer holds solid pours (planes) assigned to nets; the
/// autorouter leaves it alone by default and reaches its nets through vias.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "snake_case")]
pub enum LayerRole {
    #[default]
    Signal,
    Plane,
    Mixed,
}

impl LayerRole {
    pub fn name(self) -> &'static str {
        match self {
            LayerRole::Signal => "signal",
            LayerRole::Plane => "plane",
            LayerRole::Mixed => "mixed",
        }
    }
    pub fn parse(s: &str) -> Option<LayerRole> {
        match s {
            "signal" => Some(LayerRole::Signal),
            "plane" | "power" => Some(LayerRole::Plane),
            "mixed" => Some(LayerRole::Mixed),
            _ => None,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct CopperLayer {
    pub name: String,
    #[serde(default)]
    pub role: LayerRole,
    /// Copper thickness (one ounce is 35 um).
    pub thickness: Nm,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum DielectricKind {
    Core,
    Prepreg,
}

impl DielectricKind {
    pub fn name(self) -> &'static str {
        match self {
            DielectricKind::Core => "core",
            DielectricKind::Prepreg => "prepreg",
        }
    }
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Dielectric {
    pub kind: DielectricKind,
    pub thickness: Nm,
    pub material: String,
    pub epsilon_r: f64,
    pub loss_tangent: f64,
}

/// The layer build, top to bottom: `copper[i]` and `copper[i + 1]` are separated by
/// `dielectrics[i]`. Two, four or six copper layers: F.Cu, In1.Cu.. In4.Cu, B.Cu.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Stackup {
    pub copper: Vec<CopperLayer>,
    pub dielectrics: Vec<Dielectric>,
    /// Solder mask thickness on each side.
    pub mask_thickness: Nm,
    /// Surface finish as a fab name (HASL, ENIG...), "None" when unspecified.
    pub finish: String,
}

impl Default for Stackup {
    fn default() -> Self {
        Stackup::preset(2, crate::geom::mm(1.6), OZ, OZ / 2).expect("two-layer preset")
    }
}

impl Stackup {
    /// The built-in builds for 2, 4 and 6 layers at board thickness `total` (copper plus
    /// dielectric, mask excluded). Outer copper `outer`, inner copper `inner`. Four layers:
    /// prepreg 0.2104 mm (7628), core takes the rest. Six layers: three prepregs of 0.1164 mm
    /// (2116), two equal cores. Roles: 4 layers signal, plane, plane, signal; 6 layers signal,
    /// plane, signal, signal, plane, signal.
    pub fn preset(layers: usize, total: Nm, outer: Nm, inner: Nm) -> std::result::Result<Stackup, String> {
        if !LAYER_COUNTS.contains(&layers) {
            return Err(format!("A board has 2, 4 or 6 copper layers, not {layers}"));
        }
        if outer <= 0 || inner <= 0 {
            return Err("Copper thickness must be positive".into());
        }
        let fr4 = |kind: DielectricKind, thickness: Nm| Dielectric { kind, thickness, material: "FR4".into(), epsilon_r: 4.5, loss_tangent: 0.02 };
        let cu = |name: &str, role: LayerRole, thickness: Nm| CopperLayer { name: name.into(), role, thickness };
        let copper_total = 2 * outer + (layers as Nm - 2) * inner;
        let (copper, dielectrics) = match layers {
            2 => {
                let core = total - copper_total;
                (vec![cu(FRONT_CU, LayerRole::Signal, outer), cu(BACK_CU, LayerRole::Signal, outer)], vec![fr4(DielectricKind::Core, core)])
            }
            4 => {
                let pp = 210_400;
                let core = total - copper_total - 2 * pp;
                (
                    vec![cu(FRONT_CU, LayerRole::Signal, outer), cu(INNER_CU[0], LayerRole::Plane, inner), cu(INNER_CU[1], LayerRole::Plane, inner), cu(BACK_CU, LayerRole::Signal, outer)],
                    vec![fr4(DielectricKind::Prepreg, pp), fr4(DielectricKind::Core, core), fr4(DielectricKind::Prepreg, pp)],
                )
            }
            _ => {
                let pp = 116_400;
                let core = (total - copper_total - 3 * pp) / 2;
                (
                    vec![
                        cu(FRONT_CU, LayerRole::Signal, outer),
                        cu(INNER_CU[0], LayerRole::Plane, inner),
                        cu(INNER_CU[1], LayerRole::Signal, inner),
                        cu(INNER_CU[2], LayerRole::Signal, inner),
                        cu(INNER_CU[3], LayerRole::Plane, inner),
                        cu(BACK_CU, LayerRole::Signal, outer),
                    ],
                    vec![
                        fr4(DielectricKind::Prepreg, pp),
                        fr4(DielectricKind::Core, core),
                        fr4(DielectricKind::Prepreg, pp),
                        fr4(DielectricKind::Core, core),
                        fr4(DielectricKind::Prepreg, pp),
                    ],
                )
            }
        };
        if dielectrics.iter().any(|d| d.thickness <= 0) {
            return Err(format!("A {layers}-layer board cannot be {:.3} mm thick with this copper", crate::geom::to_mm(total)));
        }
        Ok(Stackup { copper, dielectrics, mask_thickness: 10_000, finish: "None".into() })
    }
    pub fn count(&self) -> usize {
        self.copper.len()
    }
    /// Copper layer names, top to bottom.
    pub fn names(&self) -> Vec<String> {
        self.copper.iter().map(|c| c.name.clone()).collect()
    }
    pub fn contains(&self, name: &str) -> bool {
        self.copper.iter().any(|c| c.name == name)
    }
    pub fn index(&self, name: &str) -> Option<usize> {
        self.copper.iter().position(|c| c.name == name)
    }
    pub fn role(&self, name: &str) -> Option<LayerRole> {
        self.copper.iter().find(|c| c.name == name).map(|c| c.role)
    }
    pub fn is_plane(&self, name: &str) -> bool {
        self.role(name) == Some(LayerRole::Plane)
    }
    /// Copper plus dielectric (mask excluded), the board thickness a fab quotes.
    pub fn thickness(&self) -> Nm {
        self.copper.iter().map(|c| c.thickness).sum::<Nm>() + self.dielectrics.iter().map(|d| d.thickness).sum::<Nm>()
    }
    pub fn is_default(&self) -> bool {
        *self == Stackup::default()
    }
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Track {
    pub id: Id,
    pub net: Id,
    pub start: Pt,
    pub end: Pt,
    pub width: Nm,
    pub layer: String,
    /// Made by the autorouter (it may rip these up again).
    #[serde(default)]
    pub auto: bool,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Via {
    pub id: Id,
    pub net: Id,
    pub at: Pt,
    pub diameter: Nm,
    pub drill: Nm,
    #[serde(default)]
    pub auto: bool,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Zone {
    pub id: Id,
    pub net: Id,
    pub layer: String,
    pub outline: Vec<Pt>,
    pub clearance: Nm,
    pub thermal_gap: Nm,
    pub spoke_width: Nm,
    pub min_width: Nm,
    /// Computed fill: shapes of outer ring plus holes.
    #[serde(default)]
    pub filled: Vec<Vec<Vec<Pt>>>,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Keepout {
    pub id: Id,
    pub outline: Vec<Pt>,
    pub layers: Vec<String>,
    pub tracks: bool,
    pub vias: bool,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Cutout {
    pub id: Id,
    pub center: Pt,
    pub radius: Nm,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Board {
    pub width: Nm,
    pub height: Nm,
    /// Closed outline; a rectangle from (0, 0) to (width, height) unless set.
    pub outline: Vec<Pt>,
    pub thickness: Nm,
    pub cutouts: Vec<Cutout>,
    pub footprints: Vec<Footprint>,
    pub tracks: Vec<Track>,
    pub vias: Vec<Via>,
    pub zones: Vec<Zone>,
    pub keepouts: Vec<Keepout>,
    /// Layer build. Absent in two-layer files (the default two-layer build is assumed).
    #[serde(default, skip_serializing_if = "Stackup::is_default")]
    pub stackup: Stackup,
}

impl Board {
    pub fn rect_outline(w: Nm, h: Nm) -> Vec<Pt> {
        vec![Pt::new(0, 0), Pt::new(w, 0), Pt::new(w, h), Pt::new(0, h)]
    }
}

impl Default for Board {
    fn default() -> Self {
        let (w, h) = (crate::geom::mm(50.0), crate::geom::mm(40.0));
        Board {
            width: w,
            height: h,
            outline: Board::rect_outline(w, h),
            thickness: crate::geom::mm(1.6),
            cutouts: vec![],
            footprints: vec![],
            tracks: vec![],
            vias: vec![],
            zones: vec![],
            keepouts: vec![],
            stackup: Stackup::default(),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Rules {
    pub clearance: Nm,
    pub min_track_width: Nm,
    pub track_width: Nm,
    pub via_diameter: Nm,
    pub via_drill: Nm,
    pub min_annular_ring: Nm,
    pub min_drill: Nm,
    pub hole_to_hole: Nm,
    pub edge_clearance: Nm,
    /// Autorouter grid pitch.
    pub route_grid: Nm,
    /// Gap between a plane and a drilled item of another net (via, through hole pad) on a
    /// plane layer: the antipad. Written only when it differs from the default.
    #[serde(default = "default_antipad", skip_serializing_if = "is_default_antipad")]
    pub antipad: Nm,
    /// Minimum clearance per copper layer (inner layers often differ). Absent layers use
    /// `clearance`; a net class or this value, whichever is larger, wins.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub layer_clearance: BTreeMap<String, Nm>,
}

pub const DEFAULT_ANTIPAD: Nm = 250_000;

fn default_antipad() -> Nm {
    DEFAULT_ANTIPAD
}

fn is_default_antipad(v: &Nm) -> bool {
    *v == DEFAULT_ANTIPAD
}

impl Default for Rules {
    fn default() -> Self {
        use crate::geom::mm;
        Rules {
            clearance: mm(0.2),
            min_track_width: mm(0.15),
            track_width: mm(0.3),
            via_diameter: mm(0.6),
            via_drill: mm(0.3),
            min_annular_ring: mm(0.13),
            min_drill: mm(0.2),
            hole_to_hole: mm(0.25),
            edge_clearance: mm(0.3),
            route_grid: mm(0.1),
            antipad: DEFAULT_ANTIPAD,
            layer_clearance: BTreeMap::new(),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct NetClass {
    pub name: String,
    pub clearance: Nm,
    pub track_width: Nm,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Project {
    pub format: String,
    pub version: u32,
    pub name: String,
    pub next_id: Id,
    pub library: Library,
    pub sheets: Vec<Sheet>,
    pub components: Vec<Component>,
    pub wires: Vec<Wire>,
    pub labels: Vec<Label>,
    pub nets: Vec<Net>,
    pub board: Board,
    pub rules: Rules,
    pub net_classes: Vec<NetClass>,
}

impl Default for Project {
    fn default() -> Self {
        let mut p = Project {
            format: FORMAT.into(),
            version: FORMAT_VERSION_TWO_LAYER,
            name: "Untitled".into(),
            next_id: 1,
            library: crate::library::builtin_library(),
            sheets: vec![],
            components: vec![],
            wires: vec![],
            labels: vec![],
            nets: vec![],
            board: Board::default(),
            rules: Rules::default(),
            net_classes: vec![],
        };
        let id = p.alloc();
        p.sheets.push(Sheet { id, name: "Root".into() });
        p
    }
}

impl Project {
    pub fn alloc(&mut self) -> Id {
        let id = self.next_id;
        self.next_id += 1;
        id
    }
    pub fn component(&self, id: Id) -> Option<&Component> {
        self.components.iter().find(|c| c.id == id)
    }
    pub fn component_mut(&mut self, id: Id) -> Option<&mut Component> {
        self.components.iter_mut().find(|c| c.id == id)
    }
    pub fn footprint(&self, id: Id) -> Option<&Footprint> {
        self.board.footprints.iter().find(|f| f.id == id)
    }
    pub fn footprint_mut(&mut self, id: Id) -> Option<&mut Footprint> {
        self.board.footprints.iter_mut().find(|f| f.id == id)
    }
    pub fn net(&self, id: Id) -> Option<&Net> {
        self.nets.iter().find(|n| n.id == id)
    }
    pub fn net_name(&self, id: Id) -> String {
        self.net(id).map(|n| n.name.clone()).unwrap_or_default()
    }
    pub fn net_by_name(&self, name: &str) -> Option<&Net> {
        self.nets.iter().find(|n| n.name == name)
    }
    pub fn symbol_of(&self, c: &Component) -> Option<&SymbolDef> {
        self.library.symbols.get(&c.symbol)
    }
    /// The `.vfpcb` version this project needs: 2 with more than two copper layers, else 1.
    pub fn file_version(&self) -> u32 {
        if self.board.stackup.count() > 2 { FORMAT_VERSION } else { FORMAT_VERSION_TWO_LAYER }
    }
    /// Copper layer names of the board, top to bottom.
    pub fn copper_layers(&self) -> Vec<String> {
        self.board.stackup.names()
    }
    /// Minimum clearance on one copper layer (the board rule, or the layer's own when larger).
    pub fn layer_clearance(&self, layer: &str) -> Nm {
        self.rules.layer_clearance.get(layer).copied().unwrap_or(0).max(self.rules.clearance)
    }
    /// The largest clearance any layer asks for.
    pub fn max_layer_clearance(&self) -> Nm {
        self.rules.layer_clearance.values().copied().max().unwrap_or(0).max(self.rules.clearance)
    }
    /// Clearance and width for a net, from its class when it has one.
    pub fn net_rules(&self, net: Option<Id>) -> (Nm, Nm) {
        let class = net.and_then(|n| self.net(n)).and_then(|n| n.class.as_ref());
        match class.and_then(|c| self.net_classes.iter().find(|k| &k.name == c)) {
            Some(k) => (k.clearance.max(self.rules.clearance), k.track_width),
            None => (self.rules.clearance, self.rules.track_width),
        }
    }
}
