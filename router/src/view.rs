//! A copy-on-write view of a board: the base board plus a small set of changes. Every
//! interactive step works on a fresh view, so a refused step is dropped without touching the
//! board, and the base grid answers collision queries while the changed items are scanned.

use crate::geom::{Bbox, Pt, in_polygon};
use crate::model::{Board, EDGE, GRID_CELL, Grid, Item, ItemId, LayerSet, NetId};
use crate::shape::{Shape, distance};
use std::collections::BTreeMap;

/// Rounding slack (nm) when a distance is compared with a rule.
pub const SLACK: f64 = 0.5;

/// What is tested for collisions: a shape on layers, belonging to a net.
#[derive(Clone, Debug)]
pub struct Probe {
    pub shape: Shape,
    pub net: NetId,
    pub layers: LayerSet,
}

pub type Changes = BTreeMap<ItemId, Option<Item>>;

#[derive(Clone)]
pub struct View<'a> {
    pub base: &'a Board,
    pub changes: Changes,
    pub next_id: ItemId,
    /// Grid over the changed items.
    cgrid: Grid,
}

impl<'a> View<'a> {
    pub fn new(base: &'a Board) -> View<'a> {
        View { base, changes: BTreeMap::new(), next_id: base.next_id(), cgrid: Grid::new(GRID_CELL) }
    }

    pub fn with(base: &'a Board, changes: Changes, next_id: ItemId) -> View<'a> {
        let mut v = View::new(base);
        v.next_id = next_id.max(base.next_id());
        for (id, ch) in changes {
            match ch {
                Some(it) => v.replace(id, it),
                None => v.remove(id),
            }
        }
        v
    }

    fn unindex(&mut self, id: ItemId) {
        if let Some(Some(old)) = self.changes.get(&id) {
            let (l, s) = (old.layers(self.base.all_layers()), old.shape());
            self.cgrid.remove(id, l, &s);
        }
    }

    fn index(&mut self, id: ItemId, it: &Item) {
        self.cgrid.insert(id, it.layers(self.base.all_layers()), &it.shape());
    }

    pub fn item(&self, id: ItemId) -> Option<&Item> {
        match self.changes.get(&id) {
            Some(c) => c.as_ref(),
            None => self.base.item(id),
        }
    }

    pub fn add(&mut self, it: Item) -> ItemId {
        let id = self.next_id;
        self.next_id += 1;
        self.index(id, &it);
        self.changes.insert(id, Some(it));
        id
    }

    pub fn remove(&mut self, id: ItemId) {
        self.unindex(id);
        self.changes.insert(id, None);
    }

    pub fn replace(&mut self, id: ItemId, it: Item) {
        self.unindex(id);
        self.index(id, &it);
        self.changes.insert(id, Some(it));
    }

    /// Ids of the items added or changed (not removed).
    pub fn changed_ids(&self) -> Vec<ItemId> {
        self.changes.iter().filter(|(_, c)| c.is_some()).map(|(id, _)| *id).collect()
    }

    /// Candidate ids near a box, sorted and unique.
    pub fn query(&self, layers: LayerSet, bb: Bbox, seg: Option<(Pt, Pt, f64)>) -> Vec<ItemId> {
        let mut out = Vec::new();
        self.base.grid().query(layers, bb, seg, &mut out);
        out.sort_unstable();
        out.dedup();
        if !self.changes.is_empty() {
            out.retain(|id| !self.changes.contains_key(id));
            let n = out.len();
            self.cgrid.query(layers, bb, seg, &mut out);
            if out.len() > n {
                out.sort_unstable();
                out.dedup();
            }
        }
        out
    }

    pub fn probe_of(&self, it: &Item) -> Probe {
        Probe { shape: it.shape(), net: it.net(), layers: it.layers(self.base.all_layers()) }
    }

    /// Whether the probe breaks the outline rule.
    pub fn hits_edge(&self, p: &Probe) -> bool {
        let Some(outline) = &self.base.outline else { return false };
        let rep = match &p.shape {
            Shape::Cap { a, .. } => *a,
            Shape::Arc { g, .. } => g.start,
            Shape::Poly { pts } => pts[0],
        };
        if !in_polygon(rep, outline) {
            return true;
        }
        let need = self.base.rules.edge_clearance as f64;
        let n = outline.len();
        (0..n).any(|i| {
            let e = Shape::Cap { a: outline[i], b: outline[(i + 1) % n], r: 0.0 };
            distance(&p.shape, &e) < need - SLACK
        })
    }

    /// Whether two items' shapes break the clearance rule (or a keep-out).
    pub fn conflict(&self, p: &Probe, id: ItemId, it: &Item) -> bool {
        let _ = id;
        let all = self.base.all_layers();
        if it.layers(all) & p.layers == 0 {
            return false;
        }
        let net = it.net();
        let keepout = !it.is_copper();
        if !keepout && p.net != 0 && net == p.net {
            return false;
        }
        let need = if keepout { 0.0 } else { self.base.required(p.net, net) as f64 };
        distance(&p.shape, &it.shape()) < need - SLACK
    }

    /// Every item (and [`EDGE`]) the probe collides with, sorted, except those `skip` names.
    pub fn colliders(&self, p: &Probe, skip: &dyn Fn(ItemId) -> bool) -> Vec<ItemId> {
        let bb = p.shape.bbox().grow(self.base.max_clearance() + 1);
        let seg = match &p.shape {
            Shape::Cap { a, b, r } => Some((*a, *b, r + self.base.max_clearance() as f64 + 1.0)),
            _ => None,
        };
        let mut out = Vec::new();
        if self.hits_edge(p) {
            out.push(EDGE);
        }
        for id in self.query(p.layers, bb, seg) {
            if skip(id) {
                continue;
            }
            if let Some(it) = self.item(id)
                && self.conflict(p, id, it)
            {
                out.push(id);
            }
        }
        out
    }

    /// The first collider, if any (same order as [`View::colliders`]).
    pub fn collides(&self, p: &Probe, skip: &dyn Fn(ItemId) -> bool) -> bool {
        if self.hits_edge(p) {
            return true;
        }
        let bb = p.shape.bbox().grow(self.base.max_clearance() + 1);
        let seg = match &p.shape {
            Shape::Cap { a, b, r } => Some((*a, *b, r + self.base.max_clearance() as f64 + 1.0)),
            _ => None,
        };
        self.query(p.layers, bb, seg)
            .into_iter()
            .any(|id| !skip(id) && self.item(id).is_some_and(|it| self.conflict(p, id, it)))
    }

    /// Colliders of an existing item (itself excluded).
    pub fn item_colliders(&self, id: ItemId) -> Vec<ItemId> {
        match self.item(id) {
            Some(it) => {
                let p = self.probe_of(it);
                self.colliders(&p, &|o| o == id)
            }
            None => Vec::new(),
        }
    }

    /// Whether a track polyline of `width` on `layer` for `net` is clear of everything.
    pub fn polyline_clear(&self, pts: &[Pt], width: i64, layer: u8, net: NetId) -> bool {
        pts.windows(2).all(|w| {
            let p = Probe { shape: Shape::Cap { a: w[0], b: w[1], r: width as f64 / 2.0 }, net, layers: 1 << layer };
            !self.collides(&p, &|_| false)
        })
    }
}
