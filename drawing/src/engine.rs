//! `Draw`: the document with undo and redo, and the dispatch of every command.

use serde_json::{Value, json};
use solidcraft_engine::Session;

use crate::commands::commands;
use crate::error::{DrawError, Result};
use crate::model::{self, Drawing, Orientation, Projection, SheetSize, Standard, Units};

/// Undo keeps at most this many documents.
const UNDO_DEPTH: usize = 200;

/// The open drawing: its document, undo and redo stacks, and the views computed so far.
pub struct Draw {
    pub doc: Drawing,
    undo: Vec<Drawing>,
    redo: Vec<Drawing>,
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

fn enum_opt<T: serde::de::DeserializeOwned>(p: &Value, k: &str, allowed: &str) -> Result<Option<T>> {
    match get(p, k) {
        None => Ok(None),
        Some(v) => serde_json::from_value(v.clone()).map(Some).map_err(|_| DrawError::params(format!("`{k}` must be one of {allowed}"))),
    }
}

impl Draw {
    pub fn new() -> Draw {
        Draw { doc: Drawing::default(), undo: Vec::new(), redo: Vec::new() }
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

    fn dispatch(&mut self, _cad: Option<&mut Session>, op: &str, p: &Value) -> Result<Value> {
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
                let id = str_req(p, "sheet")?;
                let sc = self.scene(id)?;
                serde_json::to_value(sc).map_err(|e| DrawError::format(e.to_string()))
            }
            _ if crate::commands::COMMANDS.iter().any(|(id, _, _)| *id == op) => {
                Err(DrawError::params(format!("`{op}` is not available yet")))
            }
            _ => Err(DrawError::params(format!("unknown command `{op}`"))),
        }
    }

    /// The paper scene of sheet `id`.
    pub fn scene(&self, id: &str) -> Result<crate::scene::Scene> {
        let sheet = self.doc.sheet(id)?;
        crate::sheet::sheet_scene(&self.doc, sheet)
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
        d.id = d.new_id("drawing");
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
