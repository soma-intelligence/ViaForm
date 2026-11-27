//! `Draw`: the document with undo and redo, and the dispatch of every command.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde_json::{Value, json};
use solidcraft_engine::Session;
use solidcraft_engine::geom::drawing_view::Scale;
use solidcraft_engine::geom::hlr::Prepared;
use solidcore_record::Vec2;

use crate::commands::commands;
use crate::error::{DrawError, Result};
use crate::model::{self, Drawing, Orientation, Orientation3, Projection, SheetSize, Standard, Units, View, ViewKind, ViewStyle};
use crate::scene::{Item, Owner, Scene, ViewBox};
use crate::source::BodySet;
use crate::views::{self, Dir4, ViewLines};

/// A view's computed lines, the design revision and the view settings they were made for.
#[derive(Clone)]
pub struct Cached {
    pub rev: u64,
    pub sig: String,
    pub lines: ViewLines,
}

/// The design read and prepared for hidden lines at one revision.
#[derive(Clone)]
pub struct Prep {
    pub rev: u64,
    pub also: Vec<String>,
    pub set: Arc<BodySet>,
    pub prepared: Arc<Vec<Prepared>>,
}

/// Undo keeps at most this many documents.
const UNDO_DEPTH: usize = 200;

/// The open drawing: its document, undo and redo stacks, and the views computed so far.
pub struct Draw {
    pub doc: Drawing,
    undo: Vec<Drawing>,
    redo: Vec<Drawing>,
    /// Lines of each view computed so far (by view id); kept when an update fails or is cancelled.
    pub cache: BTreeMap<String, Cached>,
    pub prep: Option<Prep>,
}

impl Default for Draw {
    fn default() -> Self {
        Draw::new()
    }
}

/// Ops that only read: they never touch the undo stack.
fn reads_only(op: &str) -> bool {
    matches!(op, "drawing.get" | "commands" | "orphans" | "sheet.scene" | "sheet.pick" | "export.pdf" | "export.dxf" | "save" | "list" | "undo" | "redo" | "update")
}

pub(crate) mod params {
    use serde::de::DeserializeOwned;
    use serde_json::Value;

    use crate::error::{DrawError, Result};

    pub fn get<'a>(p: &'a Value, k: &str) -> Option<&'a Value> {
        p.get(k).filter(|v| !v.is_null())
    }
    pub fn str_req<'a>(p: &'a Value, k: &str) -> Result<&'a str> {
        get(p, k).and_then(Value::as_str).ok_or_else(|| DrawError::params(format!("`{k}` is required (text)")))
    }
    pub fn str_opt<'a>(p: &'a Value, k: &str) -> Result<Option<&'a str>> {
        match get(p, k) {
            None => Ok(None),
            Some(v) => v.as_str().map(Some).ok_or_else(|| DrawError::params(format!("`{k}` must be text"))),
        }
    }
    pub fn f64_opt(p: &Value, k: &str) -> Result<Option<f64>> {
        match get(p, k) {
            None => Ok(None),
            Some(v) => v.as_f64().filter(|x| x.is_finite()).map(Some).ok_or_else(|| DrawError::params(format!("`{k}` must be a number"))),
        }
    }
    pub fn bool_opt(p: &Value, k: &str) -> Result<Option<bool>> {
        match get(p, k) {
            None => Ok(None),
            Some(v) => v.as_bool().map(Some).ok_or_else(|| DrawError::params(format!("`{k}` must be true or false"))),
        }
    }
    pub fn de<T: DeserializeOwned>(p: &Value, k: &str) -> Result<T> {
        let v = get(p, k).ok_or_else(|| DrawError::params(format!("`{k}` is required")))?;
        serde_json::from_value(v.clone()).map_err(|e| DrawError::params(format!("`{k}`: {e}")))
    }
    pub fn de_opt<T: DeserializeOwned>(p: &Value, k: &str) -> Result<Option<T>> {
        match get(p, k) {
            None => Ok(None),
            Some(v) => serde_json::from_value(v.clone()).map(Some).map_err(|e| DrawError::params(format!("`{k}`: {e}"))),
        }
    }
    /// A paper point `[x, y]`, finite and within 5000 mm.
    pub fn point(p: &Value, k: &str) -> Result<[f64; 2]> {
        let a: [f64; 2] = de(p, k)?;
        if a.iter().all(|x| x.is_finite() && x.abs() <= 5000.0) { Ok(a) } else { Err(DrawError::params(format!("`{k}` is a finite point within 5000 mm"))) }
    }
}

use params::*;

/// Writes `bytes` to `path` through a `.part` file renamed into place.
pub(crate) fn write_atomic(path: &str, bytes: &[u8]) -> Result<Value> {
    let p = std::path::Path::new(path);
    let part = std::path::PathBuf::from(format!("{path}.part"));
    std::fs::write(&part, bytes).map_err(|e| DrawError::io(format!("{}: {e}", p.display())))?;
    if let Err(e) = std::fs::rename(&part, p) {
        let _ = std::fs::remove_file(&part);
        return Err(DrawError::io(format!("{}: {e}", p.display())));
    }
    Ok(json!({"path": path, "bytes": bytes.len()}))
}

/// Standard base64 with padding.
pub(crate) fn base64(b: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::with_capacity(b.len().div_ceil(3) * 4);
    for c in b.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            if i <= c.len() {
                s.push(A[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                s.push('=');
            }
        }
    }
    s
}

fn need_design<'a>(cad: Option<&'a mut Session>, op: &str) -> Result<&'a mut Session> {
    cad.ok_or_else(|| DrawError::params(format!("`{op}` needs the open design")))
}

/// A view style from `style` (any of hidden, tangent, threads), on top of `base`.
fn style_of(p: &Value, base: ViewStyle) -> Result<ViewStyle> {
    let Some(st) = get(p, "style") else { return Ok(base) };
    let mut out = base;
    for (k, slot) in [("hidden", &mut out.hidden), ("tangent", &mut out.tangent), ("threads", &mut out.threads)] {
        if let Some(b) = bool_opt(st, k)? {
            *slot = b;
        }
    }
    Ok(out)
}

fn enum_opt<T: serde::de::DeserializeOwned>(p: &Value, k: &str, allowed: &str) -> Result<Option<T>> {
    match get(p, k) {
        None => Ok(None),
        Some(v) => serde_json::from_value(v.clone()).map(Some).map_err(|_| DrawError::params(format!("`{k}` must be one of {allowed}"))),
    }
}

impl Draw {
    pub fn new() -> Draw {
        Draw { doc: Drawing::default(), undo: Vec::new(), redo: Vec::new(), cache: BTreeMap::new(), prep: None }
    }

    /// Runs one command. An editing command that fails leaves the document as it was.
    pub fn call(&mut self, cad: Option<&mut Session>, op: &str, p: &Value) -> Result<Value> {
        let p = if p.is_null() { &json!({}) } else { p };
        if !p.is_object() {
            return Err(DrawError::params("params must be a JSON object"));
        }
        if reads_only(op) {
            return self.dispatch(cad, op, p);
        }
        let before = self.doc.clone();
        let r = self.dispatch(cad, op, p).and_then(|v| self.doc.validate().map(|_| v));
        match r {
            Ok(v) => {
                if self.doc != before {
                    self.undo.push(before);
                    if self.undo.len() > UNDO_DEPTH {
                        self.undo.remove(0);
                    }
                    self.redo.clear();
                }
                Ok(v)
            }
            Err(e) => {
                self.doc = before;
                Err(e)
            }
        }
    }

    fn dispatch(&mut self, cad: Option<&mut Session>, op: &str, p: &Value) -> Result<Value> {
        match op {
            "commands" => Ok(commands()),
            "drawing.new" => self.drawing_new(p),
            "drawing.get" => Ok(json!({"drawing": self.doc.to_json()})),
            "drawing.settings" => self.drawing_settings(p),
            "undo" => {
                let prev = self.undo.pop().ok_or_else(|| DrawError::params("nothing to undo"))?;
                self.redo.push(std::mem::replace(&mut self.doc, prev));
                Ok(json!({"drawing": self.doc.to_json()}))
            }
            "redo" => {
                let next = self.redo.pop().ok_or_else(|| DrawError::params("nothing to redo"))?;
                self.undo.push(std::mem::replace(&mut self.doc, next));
                Ok(json!({"drawing": self.doc.to_json()}))
            }
            "sheet.add" => self.sheet_add(p),
            "sheet.edit" => self.sheet_edit(p),
            "sheet.delete" => self.sheet_delete(p),
            "sheet.title" => self.sheet_title(p),
            "sheet.scene" => {
                let id = str_req(p, "sheet")?.to_string();
                if let Some(cad) = cad {
                    self.refresh(cad, Some(&id), false)?;
                }
                let sc = self.scene(&id)?;
                serde_json::to_value(sc).map_err(|e| DrawError::format(e.to_string()))
            }
            "update" => {
                let cad = need_design(cad, op)?;
                let n = self.refresh(cad, None, true)?;
                Ok(json!({"updated": n, "revision": cad.revision}))
            }
            "export.pdf" => {
                if let Some(cad) = cad {
                    self.refresh(cad, None, false)?;
                }
                let ids: Vec<String> = de_opt(p, "sheets")?.unwrap_or_else(|| self.doc.sheets.iter().map(|s| s.id.clone()).collect());
                let mut scenes = Vec::new();
                for id in &ids {
                    scenes.push((self.doc.sheet(id)?.name.clone(), self.scene(id)?));
                }
                let bytes = crate::pdf::write_pdf(&scenes)?;
                match str_opt(p, "path")? {
                    Some(path) => write_atomic(path, &bytes),
                    None => Ok(json!({"pdf_base64": base64(&bytes)})),
                }
            }
            "export.dxf" => {
                let id = str_req(p, "sheet")?.to_string();
                if let Some(cad) = cad {
                    self.refresh(cad, Some(&id), false)?;
                }
                let text = crate::dxf::write_dxf(&self.scene(&id)?)?;
                match str_opt(p, "path")? {
                    Some(path) => write_atomic(path, text.as_bytes()),
                    None => Ok(json!({"dxf": text})),
                }
            }
            "view.base" => self.view_base(need_design(cad, op)?, p),
            "view.projected" => self.view_projected(need_design(cad, op)?, p),
            "view.move" => self.view_move(p),
            "view.edit" => self.view_edit(cad, p),
            "view.delete" => self.view_delete(p),
            "save" => {
                let path = str_req(p, "path")?;
                crate::store::write_into(std::path::Path::new(path), &self.doc)?;
                Ok(json!({"saved": self.doc.id, "path": path}))
            }
            "list" => {
                let all = crate::store::read_all(std::path::Path::new(str_req(p, "path")?))?;
                Ok(Value::Array(all.iter().map(|d| json!({"id": d.id, "name": d.name, "sheets": d.sheets.len()})).collect()))
            }
            "open" => {
                let path = str_req(p, "path")?;
                let all = crate::store::read_all(std::path::Path::new(path))?;
                let d = match str_opt(p, "id")? {
                    Some(id) => all.into_iter().find(|d| d.id == id).ok_or_else(|| DrawError::not_found(format!("no drawing \"{id}\" in {path}")))?,
                    None => {
                        let mut all = all;
                        if all.len() != 1 {
                            return Err(DrawError::params(format!("{path} holds {} drawings: give `id`", all.len())));
                        }
                        all.remove(0)
                    }
                };
                self.doc = d;
                self.cache.clear();
                Ok(json!({"drawing": self.doc.to_json()}))
            }
            _ if crate::commands::COMMANDS.iter().any(|(id, _, _)| *id == op) => {
                Err(DrawError::params(format!("`{op}` is not available yet")))
            }
            _ => Err(DrawError::params(format!("unknown command `{op}`"))),
        }
    }

    /// The paper scene of sheet `id`: the sheet, then each view's last computed lines.
    pub fn scene(&self, id: &str) -> Result<Scene> {
        let sheet = self.doc.sheet(id)?;
        let mut sc = crate::sheet::sheet_scene(&self.doc, sheet)?;
        for v in &sheet.views {
            let at = v.at;
            let mut bbox = [at[0] - 5.0, at[1] - 5.0, at[0] + 5.0, at[1] + 5.0];
            if let Some(c) = self.cache.get(&v.id) {
                if let Some(b) = c.lines.bbox() {
                    bbox = [b[0] + at[0], b[1] + at[1], b[2] + at[0], b[3] + at[1]];
                }
                for l in &c.lines.lines {
                    let segs = l.segs.iter().map(|g| g.moved(at)).collect();
                    sc.items.push(Item::Path { layer: l.layer, segs, closed: false, owner: Owner::View(v.id.clone()) });
                }
            }
            sc.views.push(ViewBox { id: v.id.clone(), bbox });
        }
        Ok(sc)
    }

    /// The scale a view is drawn at: its own, its parent's (projected and section views) or the
    /// sheet's.
    pub fn view_scale(&self, id: &str) -> Result<Scale> {
        let (si, vi) = self.doc.find_view(id)?;
        let sheet = &self.doc.sheets[si];
        let mut v = &sheet.views[vi];
        for _ in 0..64 {
            if let Some(s) = &v.scale {
                return views::parse_scale(s);
            }
            match (&v.parent, v.kind) {
                (Some(p), ViewKind::Projected | ViewKind::Section) => match sheet.view(p) {
                    Some(pv) => v = pv,
                    None => break,
                },
                _ => break,
            }
        }
        views::parse_scale(&sheet.scale)
    }

    /// What a view's lines depend on besides the design.
    fn sig(&self, v: &View) -> String {
        let scale = self.view_scale(&v.id).map(|s| s.to_string()).unwrap_or_default();
        let parent_at = v.parent.as_ref().and_then(|p| self.doc.view(p).ok()).map(|p| p.at);
        let rel = |q: [f64; 2]| parent_at.map_or(q, |a| [q[0] - a[0], q[1] - a[1]]);
        let section = v.section.as_ref().map(|s| (s.line.iter().map(|q| rel(*q)).collect::<Vec<_>>(), s.flip, s.pitch_mm, &s.label));
        let detail = v.detail.as_ref().map(|d| (rel(d.centre), d.radius_mm));
        let partial = v.partial.as_ref().map(|b| b.iter().map(|q| [q[0] - v.at[0], q[1] - v.at[1]]).collect::<Vec<_>>());
        let parent_sig = match v.kind {
            ViewKind::Section | ViewKind::Detail => v.parent.as_ref().and_then(|p| self.doc.view(p).ok()).map(|p| serde_json::to_string(&(p.orientation, &p.bodies)).unwrap_or_default()),
            _ => None,
        };
        serde_json::to_string(&(v.orientation, scale, v.style, &v.bodies, v.kind, section, detail, partial, parent_sig, self.doc.projection)).unwrap_or_default()
    }

    /// Reads and prepares the design when its revision or the bodies the views name moved.
    pub fn ensure_prep(&mut self, cad: &Session) -> Result<Prep> {
        let rev = cad.revision;
        let mut also: Vec<String> = self.doc.sheets.iter().flat_map(|s| s.views.iter().flat_map(|v| v.bodies.iter().cloned())).collect();
        also.sort();
        also.dedup();
        if let Some(p) = &self.prep
            && p.rev == rev
            && p.also == also
        {
            return Ok(p.clone());
        }
        let set = crate::source::read_views(cad, &also, rev)?;
        let prepared = crate::hidden::prepare(&set, &|| false)?;
        let p = Prep { rev, also, set: Arc::new(set), prepared: Arc::new(prepared) };
        self.prep = Some(p.clone());
        Ok(p)
    }

    /// Computes the lines of view `id` now.
    fn compute(&mut self, cad: &Session, id: &str) -> Result<()> {
        let prep = self.ensure_prep(cad)?;
        let v = self.doc.view(id)?.clone();
        let scale = self.view_scale(id)?;
        let lines = self.lines_of(&v, &prep, &scale, &|| false)?;
        let sig = self.sig(&v);
        self.cache.insert(id.to_string(), Cached { rev: prep.rev, sig, lines });
        Ok(())
    }

    /// The lines of view `v` (every kind) from the prepared design.
    pub fn lines_of(&self, v: &View, prep: &Prep, scale: &Scale, cancel: &dyn Fn() -> bool) -> Result<ViewLines> {
        views::compute_view(v, &prep.set, &prep.prepared, scale, cancel)
    }

    /// Computes the views whose settings changed (and, with `rev_too`, whose design revision
    /// moved), on one sheet or all. Answers how many were computed.
    pub fn refresh(&mut self, cad: &Session, sheet: Option<&str>, rev_too: bool) -> Result<usize> {
        let mut stale = Vec::new();
        for s in &self.doc.sheets {
            if sheet.is_some_and(|id| id != s.id) {
                continue;
            }
            for v in &s.views {
                let sig = self.sig(v);
                match self.cache.get(&v.id) {
                    Some(c) if c.sig == sig && (!rev_too || c.rev == cad.revision) => {}
                    _ => stale.push(v.id.clone()),
                }
            }
        }
        for id in &stale {
            self.compute(cad, id)?;
        }
        Ok(stale.len())
    }

    fn view_base(&mut self, cad: &mut Session, p: &Value) -> Result<Value> {
        let sheet_id = str_req(p, "sheet")?.to_string();
        self.doc.sheet(&sheet_id)?;
        let orientation: Orientation3 = de(p, "orientation")?;
        views::view_basis(&orientation)?;
        let at = point(p, "at")?;
        let scale = str_opt(p, "scale")?.map(str::to_string);
        if let Some(s) = &scale {
            views::parse_scale(s)?;
        }
        let bodies: Vec<String> = de_opt(p, "bodies")?.unwrap_or_default();
        let style = style_of(p, ViewStyle::default())?;
        let id = self.doc.new_id("v");
        let first = self.doc.sheet(&sheet_id)?.views.is_empty();
        let v = View {
            id: id.clone(),
            kind: ViewKind::Base,
            parent: None,
            bodies,
            orientation,
            scale: scale.clone(),
            at,
            style,
            label: None,
            section: None,
            detail: None,
            partial: None,
        };
        self.doc.sheet_mut(&sheet_id)?.views.push(v.clone());
        if first && scale.is_none() {
            let prep = self.ensure_prep(cad)?;
            let hv = views::view_basis(&orientation)?;
            let bodies = views::view_bodies(&v, &prep.set)?;
            if let Some(b) = views::screen_box(&prep.set, &bodies, &hv) {
                let area = crate::sheet::drawing_area(self.doc.sheet(&sheet_id)?)?;
                let room = Vec2::new(0.6 * (area[2] - area[0]), 0.6 * (area[3] - area[1]));
                if let Some(fit) = Scale::fit(Vec2::new(b[2] - b[0], b[3] - b[1]), room) {
                    self.doc.sheet_mut(&sheet_id)?.scale = fit.to_string();
                }
            }
        }
        self.compute(cad, &id)?;
        Ok(json!({"view": id}))
    }

    fn view_projected(&mut self, cad: &mut Session, p: &Value) -> Result<Value> {
        let parent_id = str_req(p, "parent")?.to_string();
        let (si, _) = self.doc.find_view(&parent_id)?;
        let parent = self.doc.view(&parent_id)?.clone();
        let at = point(p, "at")?;
        let dir = views::placement_dir(parent.at, at)?;
        let orientation = views::projected_orientation(&parent.orientation, dir, self.doc.projection)?;
        let (at, hidden) = match dir {
            Dir4::Left | Dir4::Right => ([at[0], parent.at[1]], parent.style.hidden),
            Dir4::Above | Dir4::Below => ([parent.at[0], at[1]], parent.style.hidden),
            Dir4::Diagonal(..) => (at, false),
        };
        let id = self.doc.new_id("v");
        self.doc.sheets[si].views.push(View {
            id: id.clone(),
            kind: ViewKind::Projected,
            parent: Some(parent_id),
            bodies: parent.bodies.clone(),
            orientation,
            scale: None,
            at,
            style: ViewStyle { hidden, ..parent.style },
            label: None,
            section: None,
            detail: None,
            partial: None,
        });
        self.compute(cad, &id)?;
        Ok(json!({"view": id, "orientation": orientation}))
    }

    /// How a child view stays aligned with its parent: along a row, a column, or not at all.
    fn alignment(&self, v: &View) -> Option<bool /* horizontal */> {
        let parent = self.doc.view(v.parent.as_ref()?).ok()?;
        let aligned = match v.kind {
            ViewKind::Projected => !matches!(v.orientation, Orientation3::Named(n) if n.is_iso()) && matches!(v.orientation, Orientation3::Named(_)),
            ViewKind::Section => true,
            _ => false,
        };
        if !aligned {
            return None;
        }
        let (dx, dy) = (v.at[0] - parent.at[0], v.at[1] - parent.at[1]);
        if dy.abs() < 1e-9 && dx.abs() > 1e-9 {
            Some(true)
        } else if dx.abs() < 1e-9 && dy.abs() > 1e-9 {
            Some(false)
        } else {
            None
        }
    }

    /// Moves view `id` by `d` with what is placed on it, and its aligned children along their axis.
    fn shift_view(&mut self, id: &str, d: [f64; 2]) -> Result<()> {
        if d == [0.0, 0.0] {
            return Ok(());
        }
        let (si, _) = self.doc.find_view(id)?;
        let children: Vec<(String, Option<bool>)> =
            self.doc.sheets[si].views.iter().filter(|c| c.parent.as_deref() == Some(id)).map(|c| (c.id.clone(), self.alignment(c))).collect();
        let sheet = &mut self.doc.sheets[si];
        let mv = |q: &mut [f64; 2]| {
            q[0] += d[0];
            q[1] += d[1];
        };
        for v in sheet.views.iter_mut() {
            if v.id == id {
                mv(&mut v.at);
                if let Some(b) = &mut v.partial {
                    b.iter_mut().for_each(mv);
                }
            }
            if v.parent.as_deref() == Some(id) {
                if let Some(s) = &mut v.section {
                    s.line.iter_mut().for_each(mv);
                }
                if let Some(dd) = &mut v.detail {
                    mv(&mut dd.centre);
                }
            }
        }
        for dim in sheet.dims.iter_mut().filter(|x| x.view == id) {
            mv(&mut dim.at);
        }
        for a in sheet.annots.iter_mut() {
            if let model::Annot::HoleCallout { view, at, .. } = a
                && view == id
            {
                mv(at);
            }
        }
        for b in sheet.balloons.iter_mut().filter(|x| x.view == id) {
            mv(&mut b.at);
        }
        for (c, align) in children {
            match align {
                Some(true) => self.shift_view(&c, [0.0, d[1]])?,
                Some(false) => self.shift_view(&c, [d[0], 0.0])?,
                None => {}
            }
        }
        Ok(())
    }

    fn view_move(&mut self, p: &Value) -> Result<Value> {
        let id = str_req(p, "view")?.to_string();
        let mut at = point(p, "at")?;
        let v = self.doc.view(&id)?.clone();
        if let (Some(h), Some(parent)) = (self.alignment(&v), v.parent.as_ref().and_then(|x| self.doc.view(x).ok())) {
            if h {
                at[1] = parent.at[1];
            } else {
                at[0] = parent.at[0];
            }
        }
        self.shift_view(&id, [at[0] - v.at[0], at[1] - v.at[1]])?;
        Ok(json!({"view": id, "at": self.doc.view(&id)?.at}))
    }

    fn view_edit(&mut self, cad: Option<&mut Session>, p: &Value) -> Result<Value> {
        let id = str_req(p, "view")?.to_string();
        let (si, vi) = self.doc.find_view(&id)?;
        let mut v = self.doc.sheets[si].views[vi].clone();
        if let Some(s) = get(p, "scale") {
            v.scale = match s {
                Value::Null => None,
                Value::String(t) => {
                    views::parse_scale(t)?;
                    Some(t.clone())
                }
                _ => return Err(DrawError::params("`scale` is text such as \"1:2\"")),
            };
        }
        v.style = style_of(p, v.style)?;
        if let Some(o) = de_opt::<Orientation3>(p, "orientation")? {
            views::view_basis(&o)?;
            v.orientation = o;
        }
        if let Some(l) = str_opt(p, "label")? {
            v.label = Some(l.to_string());
        }
        self.doc.sheets[si].views[vi] = v;
        if let Some(cad) = cad {
            self.refresh(cad, None, false)?;
        }
        Ok(json!({"view": id}))
    }

    fn view_delete(&mut self, p: &Value) -> Result<Value> {
        let id = str_req(p, "view")?.to_string();
        let (si, _) = self.doc.find_view(&id)?;
        let with = bool_opt(p, "with_children")?.unwrap_or(false);
        let mut gone = vec![id.clone()];
        let mut i = 0;
        while i < gone.len() {
            let kids: Vec<String> = self.doc.sheets[si].views.iter().filter(|v| v.parent.as_deref() == Some(gone[i].as_str())).map(|v| v.id.clone()).collect();
            gone.extend(kids);
            i += 1;
        }
        if gone.len() > 1 && !with {
            return Err(DrawError::params(format!("view {id} has child views ({}); delete them too with with_children: true", gone[1..].join(", "))));
        }
        let s = &mut self.doc.sheets[si];
        s.views.retain(|v| !gone.contains(&v.id));
        s.dims.retain(|d| !gone.contains(&d.view));
        s.annots.retain(|a| a.view().is_none_or(|v| !gone.iter().any(|g| g == v)));
        s.balloons.retain(|b| !gone.contains(&b.view));
        for g in &gone {
            self.cache.remove(g);
        }
        Ok(json!({"deleted": gone}))
    }

    fn drawing_new(&mut self, p: &Value) -> Result<Value> {
        let size = match str_opt(p, "size")? {
            Some(s) => SheetSize::parse(s)?,
            None => SheetSize::A3,
        };
        let orientation: Orientation = enum_opt(p, "orientation", "landscape, portrait")?.unwrap_or_default();
        let mut d = Drawing { sheets: Vec::new(), ..Drawing::default() };
        d.next_id = 1;
        if let Some(name) = str_opt(p, "name")? {
            model::check_name("drawing", name)?;
            d.name = name.to_string();
        }
        d.standard = enum_opt::<Standard>(p, "standard", "iso, ansi")?.unwrap_or_default();
        d.projection = enum_opt::<Projection>(p, "projection", "first, third")?.unwrap_or(match d.standard {
            Standard::Iso => Projection::First,
            Standard::Ansi => Projection::Third,
        });
        d.units = enum_opt::<Units>(p, "units", "mm, in")?.unwrap_or_default();
        d.id = model::fresh_drawing_id();
        d.push_sheet(size, orientation);
        let title = d.name.clone();
        d.sheets[0].title.insert("title".into(), title);
        self.doc = d;
        Ok(json!({"drawing": self.doc.to_json()}))
    }

    fn drawing_settings(&mut self, p: &Value) -> Result<Value> {
        if let Some(name) = str_opt(p, "name")? {
            model::check_name("drawing", name)?;
            self.doc.name = name.to_string();
        }
        if let Some(s) = enum_opt(p, "standard", "iso, ansi")? {
            self.doc.standard = s;
        }
        if let Some(s) = enum_opt(p, "projection", "first, third")? {
            self.doc.projection = s;
        }
        if let Some(s) = enum_opt(p, "units", "mm, in")? {
            self.doc.units = s;
        }
        Ok(json!({"drawing": self.doc.to_json()}))
    }

    fn sheet_add(&mut self, p: &Value) -> Result<Value> {
        if self.doc.sheets.len() >= model::MAX_SHEETS {
            return Err(DrawError::params(format!("a drawing has at most {} sheets", model::MAX_SHEETS)));
        }
        let last = self.doc.sheets.last().map(|s| (s.size, s.orientation)).unwrap_or_default();
        let size = match str_opt(p, "size")? {
            Some(s) => SheetSize::parse(s)?,
            None => last.0,
        };
        let orientation = enum_opt(p, "orientation", "landscape, portrait")?.unwrap_or(last.1);
        let id = self.doc.push_sheet(size, orientation);
        if let Some(name) = str_opt(p, "name")? {
            model::check_name("sheet", name)?;
            self.doc.sheet_mut(&id)?.name = name.to_string();
        }
        if let Some(first) = self.doc.sheets.first().map(|s| s.title.clone()) {
            self.doc.sheet_mut(&id)?.title = first;
        }
        Ok(json!({"sheet": id}))
    }

    fn sheet_edit(&mut self, p: &Value) -> Result<Value> {
        let id = str_req(p, "sheet")?.to_string();
        let size = str_opt(p, "size")?.map(SheetSize::parse).transpose()?;
        let orientation: Option<Orientation> = enum_opt(p, "orientation", "landscape, portrait")?;
        let name = str_opt(p, "name")?;
        let scale = str_opt(p, "scale")?;
        if let Some(n) = name {
            model::check_name("sheet", n)?;
        }
        if let Some(s) = scale {
            crate::views::parse_scale(s)?;
        }
        let s = self.doc.sheet_mut(&id)?;
        if let Some(v) = size {
            s.size = v;
        }
        if let Some(v) = orientation {
            s.orientation = v;
        }
        if let Some(v) = name {
            s.name = v.to_string();
        }
        if let Some(v) = scale {
            s.scale = v.to_string();
        }
        Ok(json!({"sheet": id}))
    }

    fn sheet_delete(&mut self, p: &Value) -> Result<Value> {
        let id = str_req(p, "sheet")?;
        self.doc.sheet(id)?;
        if self.doc.sheets.len() == 1 {
            return Err(DrawError::params("a drawing keeps at least one sheet"));
        }
        self.doc.sheets.retain(|s| s.id != id);
        Ok(json!({"sheets": self.doc.sheets.len()}))
    }

    fn sheet_title(&mut self, p: &Value) -> Result<Value> {
        const KEYS: [&str; 9] = ["title", "number", "revision", "drawn_by", "date", "checked_by", "material", "mass", "company"];
        let id = str_req(p, "sheet")?.to_string();
        let fields = get(p, "fields").and_then(Value::as_object).ok_or_else(|| DrawError::params("`fields` is required (an object)"))?;
        let mut set = Vec::new();
        for (k, v) in fields {
            if !KEYS.contains(&k.as_str()) {
                return Err(DrawError::params(format!("unknown title field \"{k}\": use one of {}", KEYS.join(", "))));
            }
            let text = match v {
                Value::Null => None,
                Value::String(s) if s.len() <= model::MAX_NAME_BYTES => Some(s.clone()),
                _ => return Err(DrawError::params(format!("title field \"{k}\" is text of at most 256 bytes"))),
            };
            set.push((k.clone(), text));
        }
        let s = self.doc.sheet_mut(&id)?;
        for (k, v) in set {
            match v {
                Some(t) if !t.is_empty() => {
                    s.title.insert(k, t);
                }
                _ => {
                    s.title.remove(&k);
                }
            }
        }
        Ok(json!({"title": s.title}))
    }
}
