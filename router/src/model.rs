//! The board the router works on: copper layers, nets with classes, items (track segments,
//! arc tracks, vias, pads, keep-outs), an optional outline, and a uniform grid index.
//!
//! Conventions follow `viaform-pcb`: integer nanometres inside, millimetres at the JSON
//! boundary, KiCad layer names (`F.Cu`, `In1.Cu`.., `B.Cu`), stable `u64` item ids from one
//! counter (never reused). Net 0 is "no net" (it collides with every other copper).

use crate::geom::{Bbox, Nm, Pt, mm, mm_serde, to_mm};
#[allow(unused_imports)]
use crate::geom::NM_PER_MM;
use crate::shape::{ArcGeom, Shape};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};

pub type ItemId = u64;
pub type NetId = u32;
/// One bit per copper layer, bit 0 = first layer of `Board::layers`.
pub type LayerSet = u64;

/// Grid cell size (nm).
pub const GRID_CELL: Nm = 500_000;

/// Pseudo item id reported for the board outline.
pub const EDGE: ItemId = 0;

fn d_clear() -> Nm {
    mm(0.2)
}
fn d_width() -> Nm {
    mm(0.25)
}
fn d_via() -> Nm {
    mm(0.6)
}
fn d_drill() -> Nm {
    mm(0.3)
}
fn d_class() -> String {
    "default".into()
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Rules {
    /// Board minimum clearance (copper to copper, other nets).
    #[serde(with = "mm_serde", default = "d_clear")]
    pub clearance: Nm,
    /// Copper to outline.
    #[serde(with = "mm_serde", default = "d_clear")]
    pub edge_clearance: Nm,
    #[serde(with = "mm_serde", default = "d_width")]
    pub track_width: Nm,
    #[serde(with = "mm_serde", default = "d_via")]
    pub via_diameter: Nm,
    #[serde(with = "mm_serde", default = "d_drill")]
    pub via_drill: Nm,
}

impl Default for Rules {
    fn default() -> Self {
        Rules {
            clearance: d_clear(),
            edge_clearance: d_clear(),
            track_width: d_width(),
            via_diameter: d_via(),
            via_drill: d_drill(),
        }
    }
}

mod opt_mm {
    use super::{mm, to_mm};
    use serde::{Deserialize, Deserializer, Serializer};
    pub fn serialize<S: Serializer>(v: &Option<i64>, s: S) -> Result<S::Ok, S::Error> {
        match v {
            Some(x) => s.serialize_some(&to_mm(*x)),
            None => s.serialize_none(),
        }
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<i64>, D::Error> {
        Ok(Option::<f64>::deserialize(d)?.map(mm))
    }
}

/// Net class: clearance and widths by class name, as in `viaform-pcb`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct NetClass {
    pub name: String,
    #[serde(with = "mm_serde")]
    pub clearance: Nm,
    #[serde(with = "mm_serde")]
    pub track_width: Nm,
    #[serde(with = "opt_mm", default, skip_serializing_if = "Option::is_none")]
    pub via_diameter: Option<Nm>,
    #[serde(with = "opt_mm", default, skip_serializing_if = "Option::is_none")]
    pub via_drill: Option<Nm>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Net {
    pub id: NetId,
    pub name: String,
    #[serde(default = "d_class")]
    pub class: String,
}

/// A declared differential pair: the two nets and their edge-to-edge gap. Between the two
/// nets of a pair the required clearance is the gap (less 10 nm of rounding slack) when that
/// is smaller than the class clearance.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct DiffPair {
    pub p: NetId,
    pub n: NetId,
    #[serde(with = "mm_serde")]
    pub gap: Nm,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Segment {
    pub net: NetId,
    pub layer: u8,
    pub a: Pt,
    pub b: Pt,
    #[serde(with = "mm_serde")]
    pub width: Nm,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub locked: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ArcTrack {
    pub net: NetId,
    pub layer: u8,
    pub start: Pt,
    pub mid: Pt,
    pub end: Pt,
    #[serde(with = "mm_serde")]
    pub width: Nm,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub locked: bool,
}

/// Through via (all copper layers).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Via {
    pub net: NetId,
    pub at: Pt,
    #[serde(with = "mm_serde")]
    pub diameter: Nm,
    #[serde(with = "mm_serde")]
    pub drill: Nm,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub locked: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum PadShape {
    Circle {
        #[serde(with = "mm_serde")]
        diameter: Nm,
    },
    /// Axis-aligned rectangle.
    Rect {
        #[serde(with = "mm_serde")]
        w: Nm,
        #[serde(with = "mm_serde")]
        h: Nm,
    },
    /// Axis-aligned stadium.
    Oval {
        #[serde(with = "mm_serde")]
        w: Nm,
        #[serde(with = "mm_serde")]
        h: Nm,
    },
}

/// A pad never moves: the router walks around it or refuses.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Pad {
    pub net: NetId,
    pub at: Pt,
    pub shape: PadShape,
    pub layers: LayerSet,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
}

/// No copper inside `outline` on `layers`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Keepout {
    pub outline: Vec<Pt>,
    pub layers: LayerSet,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Item {
    Segment(Segment),
    Arc(ArcTrack),
    Via(Via),
    Pad(Pad),
    Keepout(Keepout),
}

impl Item {
    pub fn net(&self) -> NetId {
        match self {
            Item::Segment(s) => s.net,
            Item::Arc(a) => a.net,
            Item::Via(v) => v.net,
            Item::Pad(p) => p.net,
            Item::Keepout(_) => 0,
        }
    }

    pub fn layers(&self, all: LayerSet) -> LayerSet {
        match self {
            Item::Segment(s) => 1 << s.layer,
            Item::Arc(a) => 1 << a.layer,
            Item::Via(_) => all,
            Item::Pad(p) => p.layers & all,
            Item::Keepout(k) => k.layers & all,
        }
    }

    pub fn shape(&self) -> Shape {
        match self {
            Item::Segment(s) => Shape::Cap { a: s.a, b: s.b, r: s.width as f64 / 2.0 },
            Item::Arc(a) => match ArcGeom::new(a.start, a.mid, a.end) {
                Some(g) => Shape::Arc { g, r: a.width as f64 / 2.0 },
                None => Shape::Cap { a: a.start, b: a.end, r: a.width as f64 / 2.0 },
            },
            Item::Via(v) => Shape::Cap { a: v.at, b: v.at, r: v.diameter as f64 / 2.0 },
            Item::Pad(p) => match p.shape {
                PadShape::Circle { diameter } => Shape::Cap { a: p.at, b: p.at, r: diameter as f64 / 2.0 },
                PadShape::Rect { w, h } => {
                    let (hw, hh) = (w / 2, h / 2);
                    Shape::Poly {
                        pts: vec![
                            Pt::new(p.at.x - hw, p.at.y - hh),
                            Pt::new(p.at.x + hw, p.at.y - hh),
                            Pt::new(p.at.x + hw, p.at.y + hh),
                            Pt::new(p.at.x - hw, p.at.y + hh),
                        ],
                    }
                }
                PadShape::Oval { w, h } => {
                    let r = w.min(h) as f64 / 2.0;
                    let (dx, dy) = if w >= h { ((w - h) / 2, 0) } else { (0, (h - w) / 2) };
                    Shape::Cap { a: Pt::new(p.at.x - dx, p.at.y - dy), b: Pt::new(p.at.x + dx, p.at.y + dy), r }
                }
            },
            Item::Keepout(k) => Shape::Poly { pts: k.outline.clone() },
        }
    }

    /// Items the router may move: unlocked straight segments and vias.
    pub fn movable(&self) -> bool {
        match self {
            Item::Segment(s) => !s.locked,
            Item::Via(v) => !v.locked,
            _ => false,
        }
    }

    pub fn kind(&self) -> &'static str {
        match self {
            Item::Segment(_) => "segment",
            Item::Arc(_) => "arc",
            Item::Via(_) => "via",
            Item::Pad(_) => "pad",
            Item::Keepout(_) => "keepout",
        }
    }

    pub fn is_copper(&self) -> bool {
        !matches!(self, Item::Keepout(_))
    }
}

/// A small multiplicative hasher for grid keys (fixed, so runs are reproducible).
#[derive(Default, Clone, Copy)]
pub struct CellHasher(u64);

impl std::hash::Hasher for CellHasher {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.write_u64(*b as u64);
        }
    }
    fn write_u8(&mut self, i: u8) {
        self.write_u64(i as u64);
    }
    fn write_u32(&mut self, i: u32) {
        self.write_u64(i as u64);
    }
    fn write_i32(&mut self, i: i32) {
        self.write_u64(i as u32 as u64);
    }
    fn write_u64(&mut self, i: u64) {
        self.0 = (self.0.rotate_left(5) ^ i).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
    }
}

type CellMap = HashMap<(u8, i32, i32), Vec<ItemId>, std::hash::BuildHasherDefault<CellHasher>>;

/// Uniform grid over item footprints, one bucket per (layer, cell).
#[derive(Clone, Debug, Default)]
pub struct Grid {
    cell: Nm,
    map: CellMap,
}

impl Grid {
    pub fn new(cell: Nm) -> Grid {
        Grid { cell, map: CellMap::default() }
    }

    fn cells(&self, shape_bb: Bbox, skeleton: Option<(Pt, Pt, f64)>) -> Vec<(i32, i32)> {
        let c = self.cell;
        let (x0, x1) = (shape_bb.min.x.div_euclid(c) as i32, shape_bb.max.x.div_euclid(c) as i32);
        let (y0, y1) = (shape_bb.min.y.div_euclid(c) as i32, shape_bb.max.y.div_euclid(c) as i32);
        let mut out = Vec::new();
        let half_diag = c as f64 * std::f64::consts::FRAC_1_SQRT_2;
        let many = (x1 - x0 + 1) as i64 * (y1 - y0 + 1) as i64 > 4;
        for ix in x0..=x1 {
            for iy in y0..=y1 {
                if let (true, Some((a, b, r))) = (many, skeleton) {
                    let ctr = crate::geom::V::new((ix as f64 + 0.5) * c as f64, (iy as f64 + 0.5) * c as f64);
                    if crate::geom::point_seg(ctr, a.v(), b.v()).0 > r + half_diag + 1.0 {
                        continue;
                    }
                }
                out.push((ix, iy));
            }
        }
        out
    }

    fn footprint(shape: &Shape) -> (Bbox, Option<(Pt, Pt, f64)>) {
        let bb = shape.bbox();
        match shape {
            Shape::Cap { a, b, r } => (bb, Some((*a, *b, *r))),
            _ => (bb, None),
        }
    }

    pub fn insert(&mut self, id: ItemId, layers: LayerSet, shape: &Shape) {
        let (bb, sk) = Self::footprint(shape);
        let cells = self.cells(bb, sk);
        for l in 0..64u8 {
            if layers & (1 << l) == 0 {
                continue;
            }
            for &(x, y) in &cells {
                self.map.entry((l, x, y)).or_default().push(id);
            }
        }
    }

    pub fn remove(&mut self, id: ItemId, layers: LayerSet, shape: &Shape) {
        let (bb, sk) = Self::footprint(shape);
        let cells = self.cells(bb, sk);
        for l in 0..64u8 {
            if layers & (1 << l) == 0 {
                continue;
            }
            for &(x, y) in &cells {
                if let Some(v) = self.map.get_mut(&(l, x, y)) {
                    v.retain(|&i| i != id);
                    if v.is_empty() {
                        self.map.remove(&(l, x, y));
                    }
                }
            }
        }
    }

    /// Candidate ids whose cells meet the box (unsorted, may repeat).
    pub fn query(&self, layers: LayerSet, bb: Bbox, seg: Option<(Pt, Pt, f64)>, out: &mut Vec<ItemId>) {
        let cells = self.cells(bb, seg);
        for l in 0..64u8 {
            if layers & (1 << l) == 0 {
                continue;
            }
            for &(x, y) in &cells {
                if let Some(v) = self.map.get(&(l, x, y)) {
                    out.extend_from_slice(v);
                }
            }
        }
    }
}

/// The board: layers, rules, nets, items and the grid index.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(into = "BoardFile", try_from = "BoardFile")]
pub struct Board {
    pub layers: Vec<String>,
    pub rules: Rules,
    pub classes: Vec<NetClass>,
    pub nets: BTreeMap<NetId, Net>,
    pub pairs: Vec<DiffPair>,
    pub outline: Option<Vec<Pt>>,
    items: BTreeMap<ItemId, Item>,
    next_id: ItemId,
    grid: Grid,
    net_clear: HashMap<NetId, Nm>,
    pair_gap: HashMap<(NetId, NetId), Nm>,
    max_clear: Nm,
}

impl PartialEq for Board {
    fn eq(&self, o: &Board) -> bool {
        self.layers == o.layers
            && self.rules == o.rules
            && self.classes == o.classes
            && self.nets == o.nets
            && self.pairs == o.pairs
            && self.outline == o.outline
            && self.items == o.items
            && self.next_id == o.next_id
    }
}

/// JSON form of a board.
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct BoardFile {
    #[serde(default = "d_layers")]
    pub layers: Vec<String>,
    #[serde(default)]
    pub rules: Rules,
    #[serde(default)]
    pub classes: Vec<NetClass>,
    #[serde(default)]
    pub nets: Vec<Net>,
    #[serde(default)]
    pub pairs: Vec<DiffPair>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outline: Option<Vec<Pt>>,
    /// Items with their `id`; layers as names, `"layers": "all"` or a list.
    #[serde(default)]
    pub items: Vec<Value>,
    #[serde(default)]
    pub next_id: ItemId,
}

fn d_layers() -> Vec<String> {
    vec!["F.Cu".into(), "B.Cu".into()]
}

impl From<Board> for BoardFile {
    fn from(b: Board) -> BoardFile {
        let items = b.items.iter().map(|(id, it)| b.item_json(*id, it)).collect();
        BoardFile {
            layers: b.layers.clone(),
            rules: b.rules.clone(),
            classes: b.classes.clone(),
            nets: b.nets.values().cloned().collect(),
            pairs: b.pairs.clone(),
            outline: b.outline.clone(),
            items,
            next_id: b.next_id,
        }
    }
}

impl TryFrom<BoardFile> for Board {
    type Error = String;
    fn try_from(f: BoardFile) -> Result<Board, String> {
        if f.layers.is_empty() || f.layers.len() > 64 {
            return Err("a board needs 1 to 64 copper layers".into());
        }
        let mut b = Board::new(f.layers.clone());
        b.rules = f.rules;
        b.classes = f.classes;
        for n in f.nets {
            if n.id == 0 {
                return Err("net id 0 is reserved for \"no net\"".into());
            }
            b.nets.insert(n.id, n);
        }
        b.pairs = f.pairs;
        if let Some(o) = &f.outline
            && o.len() < 3
        {
            return Err("the outline needs at least three points".into());
        }
        b.outline = f.outline;
        b.refresh_rules();
        let mut max_id = 0;
        for v in f.items {
            let (id, it) = b.item_from_json(v)?;
            if id == EDGE || b.items.contains_key(&id) {
                return Err(format!("item id {id} is reserved or repeated"));
            }
            max_id = max_id.max(id);
            b.insert_with_id(id, it);
        }
        b.next_id = f.next_id.max(max_id + 1);
        Ok(b)
    }
}

impl Board {
    pub fn new(layers: Vec<String>) -> Board {
        let mut b = Board {
            layers,
            rules: Rules::default(),
            classes: Vec::new(),
            nets: BTreeMap::new(),
            pairs: Vec::new(),
            outline: None,
            items: BTreeMap::new(),
            next_id: 1,
            grid: Grid::new(GRID_CELL),
            net_clear: HashMap::new(),
            pair_gap: HashMap::new(),
            max_clear: 0,
        };
        b.refresh_rules();
        b
    }

    pub fn from_json(v: &Value) -> Result<Board, String> {
        serde_json::from_value(v.clone()).map_err(|e| e.to_string())
    }

    pub fn to_json(&self) -> Value {
        serde_json::to_value(self).expect("board serialises")
    }

    pub fn all_layers(&self) -> LayerSet {
        if self.layers.len() >= 64 { u64::MAX } else { (1u64 << self.layers.len()) - 1 }
    }

    pub fn layer_index(&self, name: &str) -> Option<u8> {
        self.layers.iter().position(|l| l == name).map(|i| i as u8)
    }

    pub fn layer_name(&self, i: u8) -> &str {
        self.layers.get(i as usize).map(String::as_str).unwrap_or("?")
    }

    /// Recompute the per-net clearance cache after editing classes, nets, pairs or rules.
    pub fn refresh_rules(&mut self) {
        self.net_clear.clear();
        let mut max = self.rules.clearance;
        for n in self.nets.values() {
            let c = self
                .classes
                .iter()
                .find(|c| c.name == n.class)
                .map(|c| c.clearance)
                .unwrap_or(0)
                .max(self.rules.clearance);
            max = max.max(c);
            self.net_clear.insert(n.id, c);
        }
        for c in &self.classes {
            max = max.max(c.clearance);
        }
        self.max_clear = max.max(self.rules.edge_clearance);
        self.pair_gap.clear();
        for p in &self.pairs {
            self.pair_gap.insert((p.p.min(p.n), p.p.max(p.n)), p.gap);
        }
    }

    pub fn class_of(&self, net: NetId) -> Option<&NetClass> {
        let n = self.nets.get(&net)?;
        self.classes.iter().find(|c| c.name == n.class)
    }

    pub fn net_clearance(&self, net: NetId) -> Nm {
        self.net_clear.get(&net).copied().unwrap_or(self.rules.clearance)
    }

    /// Required edge-to-edge distance between copper of two different nets.
    pub fn required(&self, a: NetId, b: NetId) -> Nm {
        let base = self.net_clearance(a).max(self.net_clearance(b));
        if a != 0
            && b != 0
            && let Some(g) = self.pair_gap.get(&(a.min(b), a.max(b)))
        {
            return base.min(g - 10);
        }
        base
    }

    pub fn max_clearance(&self) -> Nm {
        self.max_clear
    }

    pub fn track_width(&self, net: NetId) -> Nm {
        self.class_of(net).map(|c| c.track_width).unwrap_or(self.rules.track_width)
    }

    pub fn via_size(&self, net: NetId) -> (Nm, Nm) {
        let c = self.class_of(net);
        (
            c.and_then(|c| c.via_diameter).unwrap_or(self.rules.via_diameter),
            c.and_then(|c| c.via_drill).unwrap_or(self.rules.via_drill),
        )
    }

    pub fn pair_of(&self, net: NetId) -> Option<&DiffPair> {
        self.pairs.iter().find(|p| p.p == net || p.n == net)
    }

    pub fn net_by_name(&self, name: &str) -> Option<NetId> {
        self.nets.values().find(|n| n.name == name).map(|n| n.id)
    }

    pub fn add_class(&mut self, name: &str, clearance: Nm, track_width: Nm) {
        self.classes.retain(|c| c.name != name);
        self.classes.push(NetClass { name: name.into(), clearance, track_width, via_diameter: None, via_drill: None });
        self.refresh_rules();
    }

    pub fn add_net(&mut self, name: &str, class: &str) -> NetId {
        let id = self.nets.keys().next_back().copied().unwrap_or(0) + 1;
        self.nets.insert(id, Net { id, name: name.into(), class: class.into() });
        self.refresh_rules();
        id
    }

    pub fn add_pair(&mut self, p: NetId, n: NetId, gap: Nm) {
        self.pairs.retain(|q| !(q.p == p || q.n == n || q.p == n || q.n == p));
        self.pairs.push(DiffPair { p, n, gap });
        self.refresh_rules();
    }

    pub fn items(&self) -> &BTreeMap<ItemId, Item> {
        &self.items
    }

    pub fn item(&self, id: ItemId) -> Option<&Item> {
        self.items.get(&id)
    }

    pub fn next_id(&self) -> ItemId {
        self.next_id
    }

    pub fn add(&mut self, it: Item) -> ItemId {
        let id = self.next_id;
        self.insert_with_id(id, it);
        id
    }

    fn insert_with_id(&mut self, id: ItemId, it: Item) {
        let all = self.all_layers();
        self.grid.insert(id, it.layers(all), &it.shape());
        self.items.insert(id, it);
        self.next_id = self.next_id.max(id + 1);
    }

    pub fn remove(&mut self, id: ItemId) -> Option<Item> {
        let it = self.items.remove(&id)?;
        let all = self.all_layers();
        self.grid.remove(id, it.layers(all), &it.shape());
        Some(it)
    }

    /// Apply an overlay's changes (`None` removes) and advance the id counter.
    pub fn apply(&mut self, changes: &BTreeMap<ItemId, Option<Item>>, next_id: ItemId) {
        for (id, ch) in changes {
            self.remove(*id);
            if let Some(it) = ch {
                self.insert_with_id(*id, it.clone());
            }
        }
        self.next_id = self.next_id.max(next_id);
    }

    pub fn grid(&self) -> &Grid {
        &self.grid
    }

    fn layers_json(&self, m: LayerSet) -> Value {
        if m & self.all_layers() == self.all_layers() {
            return json!("all");
        }
        Value::Array(
            (0..self.layers.len())
                .filter(|i| m & (1 << i) != 0)
                .map(|i| json!(self.layers[i]))
                .collect(),
        )
    }

    pub fn item_json(&self, id: ItemId, it: &Item) -> Value {
        let mut v = serde_json::to_value(it).expect("item serialises");
        let o = v.as_object_mut().expect("item object");
        if let Some(l) = o.get("layer").and_then(Value::as_u64) {
            o.insert("layer".into(), json!(self.layer_name(l as u8)));
        }
        if let Some(m) = o.get("layers").and_then(Value::as_u64) {
            o.insert("layers".into(), self.layers_json(m));
        }
        let mut out = serde_json::Map::new();
        out.insert("id".into(), json!(id));
        out.extend(o.clone());
        Value::Object(out)
    }

    pub fn item_from_json(&self, mut v: Value) -> Result<(ItemId, Item), String> {
        let o = v.as_object_mut().ok_or("an item must be an object")?;
        let id = o.remove("id").and_then(|x| x.as_u64()).ok_or("an item needs a numeric id")?;
        if let Some(Value::String(l)) = o.get("layer") {
            let i = self.layer_index(l).ok_or_else(|| format!("unknown layer {l}"))?;
            o.insert("layer".into(), json!(i));
        }
        let all = self.all_layers();
        match o.get("layers") {
            Some(Value::String(s)) if s == "all" => {
                o.insert("layers".into(), json!(all));
            }
            Some(Value::Array(names)) => {
                let mut m: LayerSet = 0;
                for n in names {
                    let n = n.as_str().ok_or("layer names are strings")?;
                    m |= 1 << self.layer_index(n).ok_or_else(|| format!("unknown layer {n}"))?;
                }
                o.insert("layers".into(), json!(m));
            }
            Some(Value::String(s)) => return Err(format!("layers must be \"all\" or a list, not {s}")),
            _ => {}
        }
        let it: Item = serde_json::from_value(v).map_err(|e| format!("item {id}: {e}"))?;
        if let Item::Segment(s) = &it
            && (s.layer as usize >= self.layers.len() || s.width <= 0)
        {
            return Err(format!("item {id}: bad layer or width"));
        }
        Ok((id, it))
    }
}

/// Total length of a net's tracks (mm), vias not counted.
pub fn net_length_mm(items: &BTreeMap<ItemId, Item>, net: NetId) -> f64 {
    let mut l = 0.0;
    for it in items.values() {
        match it {
            Item::Segment(s) if s.net == net => l += s.a.dist(s.b),
            Item::Arc(a) if a.net == net => {
                l += ArcGeom::new(a.start, a.mid, a.end).map(|g| g.length()).unwrap_or(a.start.dist(a.end))
            }
            _ => {}
        }
    }
    l / crate::geom::NM_PER_MM
}
