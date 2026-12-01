//! Orchestration: loads the project, runs every check and generator, writes the sheets (PNG),
//! the PDF dossier, the photoreal set and index.json. Nothing here knows any project: every
//! sheet is driven by the project data and the optional config.

use crate::camera::{Camera, Projection};
use crate::canvas::{fit_text, Canvas, Rect, Rgba, Stroke, TextStyle};
use crate::chart::{self, BarChart, LineChart, Series};
use crate::checks::{self, CheckResult, Status};
use crate::config::Config;
use crate::image::Image;
use crate::math::{v3, Aabb, M4, V3};
use crate::model::{self, Episode, LoadOptions, PartClass, Project};
use crate::pdf::Pdf;
use crate::raster::{self, RenderOpts, Style};
use crate::sheet::{self, DimStyle, Format, TitleBlock};
use crate::{photo, plan, section};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::Instant;

pub const SCHEMA: &str = "viaform-report/1";

/// Exit codes of the CLI (also in index.json).
pub const EXIT_OK: i32 = 0;
pub const EXIT_CHECKS_FAILED: i32 = 1;
pub const EXIT_BAD_INPUT: i32 = 2;
pub const EXIT_BACKEND: i32 = 3;

#[derive(Clone, Debug, Default, Serialize)]
pub struct FileEntry {
    pub path: String,
    pub kind: String,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sheet: Option<usize>,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Report {
    pub schema: String,
    pub ok: bool,
    pub exit_code: i32,
    pub project: Value,
    pub out_dir: String,
    pub files: Vec<FileEntry>,
    pub checks: Vec<CheckResult>,
    pub warnings: Vec<String>,
    pub errors: Vec<String>,
    pub timings_s: BTreeMap<String, f64>,
}

struct Page {
    name: String,
    title: String,
    scale: String,
    content: Canvas,
}

struct Ctx<'a> {
    cfg: &'a Config,
    p: Project,
    out: PathBuf,
    vis: Vec<bool>,
    home: Vec<M4>,
    vpose: BTreeMap<String, f64>,
    vmats: Vec<M4>,
    accent: Rgba,
    fmt: Format,
    area: Rect,
    dpi: f64,
    pages: Vec<Page>,
    rep: Report,
    part_no: Vec<String>,
    design: Vec<String>,
    masses: Vec<checks::PartMass>,
    plan: Option<plan::Plan>,
    group_of: Vec<Option<usize>>,
    stills: Vec<(String, PathBuf)>,
    /// The orthographic sheet came from viaform-drawing (exact B-rep).
    exact_views: bool,
    /// Episode specs with folders expanded (see `EpisodeSpec::expand`).
    ep_specs: Vec<crate::config::EpisodeSpec>,
}

fn rgba_u8(c: Rgba) -> [f32; 4] {
    [c.0 as f32, c.1 as f32, c.2 as f32, c.3 as f32]
}

/// A design key: the part name without trailing instance numbers ("screw_3" -> "screw").
pub fn design_key(name: &str) -> String {
    let mut s = name.to_string();
    loop {
        let t = s.trim_end_matches(|c: char| c.is_ascii_digit());
        if t.len() < s.len() && (t.ends_with('_') || t.ends_with('.') || t.ends_with('-') || t.ends_with(' ')) && t.len() > 1 {
            s = t[..t.len() - 1].to_string();
        } else {
            break;
        }
    }
    s
}

fn class_tone(c: PartClass) -> Rgba {
    match c {
        PartClass::Printed => Rgba::grey(0.93),
        PartClass::Soft => Rgba::rgb(0.86, 0.86, 0.80),
        PartClass::Fastener | PartClass::Hardware => Rgba::grey(0.78),
        PartClass::Actuator => Rgba::grey(0.62),
        PartClass::Electronic => Rgba::rgb(0.70, 0.82, 0.72),
        PartClass::Other => Rgba::grey(0.88),
    }
}

fn fmt_mm(v: f64) -> String {
    if v.abs() >= 100.0 { format!("{v:.0}") } else { format!("{v:.1}") }
}

/// Paper scales: ISO series plus 1:1.5, 1:2.5, 1:3, 1:4 for a closer fit.
fn paper_scale(fit: f64) -> f64 {
    let mut c: Vec<f64> = Vec::new();
    for d in [1.0, 10.0, 100.0] {
        for k in [1.0, 1.5, 2.0, 2.5, 3.0, 4.0, 5.0, 7.5] {
            c.push(1.0 / (k * d));
        }
    }
    for k in [10.0, 5.0, 4.0, 3.0, 2.0] {
        c.push(k);
    }
    c.sort_by(|a, b| b.partial_cmp(a).unwrap());
    c.into_iter().find(|s| *s <= fit * (1.0 + 1e-9)).unwrap_or(0.001)
}

fn scale_label(s: f64) -> String {
    if s >= 1.0 { format!("{}:1", trim(s)) } else { format!("1:{}", trim(1.0 / s)) }
}
fn trim(v: f64) -> String {
    let s = format!("{v:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

impl<'a> Ctx<'a> {
    fn add_page(&mut self, name: &str, title: &str, scale: &str, content: Canvas) {
        self.pages.push(Page { name: name.into(), title: title.into(), scale: scale.into(), content });
    }
    fn new_content(&self) -> Canvas {
        let (w, h) = self.fmt.size();
        Canvas::new(w, h)
    }
    fn px(&self, mm: f64) -> u32 {
        ((mm * self.dpi / 25.4).round() as u32).max(16)
    }
    fn warn(&mut self, s: String) {
        eprintln!("warning: {s}");
        self.rep.warnings.push(s);
    }
    fn time(&mut self, k: &str, t: Instant) {
        let s = t.elapsed().as_secs_f64();
        eprintln!("{k}: {s:.1} s");
        self.rep.timings_s.insert(k.into(), (s * 10.0).round() / 10.0);
    }
    fn file(&mut self, path: &Path, kind: &str, title: &str) {
        let rel = path.strip_prefix(&self.out).unwrap_or(path).to_string_lossy().to_string();
        self.rep.files.push(FileEntry { path: rel, kind: kind.into(), title: title.into(), sheet: None });
    }
    fn styles_default(&self) -> Vec<Style> {
        (0..self.p.parts.len())
            .map(|i| {
                if !self.vis[i] {
                    return Style::HIDDEN;
                }
                let c = class_tone(self.p.parts[i].class);
                Style { fill: [c.0 as f32, c.1 as f32, c.2 as f32, 1.0], ..Style::default() }
            })
            .collect()
    }
    fn ropts(&self) -> RenderOpts {
        RenderOpts { supersample: if self.cfg.preview() { 2 } else { 3 }, ..RenderOpts::default() }
    }
    fn view_specs(&self) -> Vec<(String, V3, V3)> {
        if !self.cfg.views.is_empty() {
            return self.cfg.views.iter().map(|v| (v.name.clone(), V3::from_slice(&v.dir), V3::from_slice(&v.up))).collect();
        }
        ["front", "top", "right", "iso"].iter().map(|n| {
            let (d, u) = Camera::view_dir(n).unwrap();
            (n.to_string(), d, u)
        }).collect()
    }
}

/// Generates the whole dossier for `cfg` into `out`. `input` overrides cfg.input.
pub fn generate(input: Option<&Path>, cfg: &Config, out: &Path) -> Report {
    let t0 = Instant::now();
    let mut rep = Report { schema: SCHEMA.into(), out_dir: out.to_string_lossy().to_string(), ..Default::default() };
    let input = match input.map(|p| p.to_path_buf()).or_else(|| cfg.input.clone()) {
        Some(i) => i,
        None => {
            rep.errors.push("no input: pass a project path or set `input` in the config".into());
            rep.exit_code = EXIT_BAD_INPUT;
            return rep;
        }
    };
    if let Err(e) = std::fs::create_dir_all(out) {
        rep.errors.push(format!("{}: {e}", out.display()));
        rep.exit_code = EXIT_BAD_INPUT;
        return rep;
    }
    if let Err(e) = crate::canvas::font_available() {
        rep.errors.push(e);
        rep.exit_code = EXIT_BAD_INPUT;
        return rep;
    }
    let p = match model::load(&input, &LoadOptions { meshes: cfg.meshes.clone(), exclude: cfg.exclude.clone() }) {
        Ok(p) => p,
        Err(e) => {
            rep.errors.push(e);
            rep.exit_code = EXIT_BAD_INPUT;
            return rep;
        }
    };
    if p.parts.is_empty() {
        rep.errors.push(format!("{}: no parts", input.display()));
        rep.exit_code = EXIT_BAD_INPUT;
        return rep;
    }
    eprintln!("loaded {}: {} parts, {} triangles, {} joints in {:.1} s", p.name, p.parts.len(), p.triangle_count(), p.joints.len(), t0.elapsed().as_secs_f64());
    let n = p.parts.len();
    let home = p.part_matrices(&BTreeMap::new(), &M4::IDENTITY);
    let vpose = cfg.view_pose.as_deref().map(|n| p.pose(n)).unwrap_or_default();
    let vmats = p.part_matrices(&vpose, &M4::IDENTITY);
    let fmt = Format::A3;
    let (_, area) = sheet::sheet(fmt, &TitleBlock::default(), Rgba::BLACK);
    let accent = cfg.accent.as_deref().map(Rgba::hex).unwrap_or(Rgba::hex("#d9480f"));
    let mut group_of = vec![None; n];
    for (gi, g) in cfg.groups.iter().enumerate() {
        for (i, part) in p.parts.iter().enumerate() {
            if group_of[i].is_none() && g.match_names.iter().any(|m| !m.is_empty() && part.name.contains(m.as_str())) {
                group_of[i] = Some(gi);
            }
        }
    }
    let mut c = Ctx {
        cfg,
        vis: vec![true; n],
        home,
        vpose,
        vmats,
        accent,
        fmt,
        area,
        dpi: if cfg.preview() { 100.0 } else { 220.0 },
        pages: vec![],
        rep,
        part_no: vec![],
        design: p.parts.iter().map(|x| design_key(&x.name)).collect(),
        masses: vec![],
        plan: None,
        group_of,
        stills: vec![],
        exact_views: false,
        ep_specs: cfg.episodes.iter().flat_map(|e| e.expand()).collect(),
        out: out.to_path_buf(),
        p,
    };
    c.rep.project = json!({
        "name": c.p.name, "source": input.to_string_lossy(), "parts": n, "triangles": c.p.triangle_count(),
        "joints": c.p.joints.len(), "links": c.p.links.len(), "paths": c.p.paths.len(),
    });

    run_checks(&mut c);
    if cfg.wants("exploded") || cfg.wants("steps") || cfg.wants("bom") {
        let t = Instant::now();
        c.plan = Some(plan::plan(&c.p, &c.home, &c.vis));
        c.time("plan", t);
    }
    number_parts(&mut c);
    // Photoreal first, so the stills can go on a sheet.
    if cfg.wants("photo") && cfg.photo.enabled.unwrap_or(true) {
        let t = Instant::now();
        photo_set(&mut c);
        c.time("photo", t);
    }
    let gens: Vec<(&str, fn(&mut Ctx))> = vec![
        ("views", views_sheet),
        ("sections", sections_sheet),
        ("groups", groups_sheet),
        ("xray", paths_sheet),
        ("exploded", exploded_sheets),
        ("steps", steps_sheets),
        ("bom", bom_sheets),
        ("rom", rom_sheets),
        ("checks", checks_sheets),
        ("fea", fea_sheets),
        ("charts", charts_sheets),
        ("episodes", episodes_sheets),
        ("photo", photo_sheet),
    ];
    for (name, g) in gens {
        if cfg.wants(name) {
            let t = Instant::now();
            g(&mut c);
            c.time(name, t);
        }
    }
    let t = Instant::now();
    finish(&mut c);
    c.time("sheets_pdf", t);
    c.rep.timings_s.insert("total".into(), (t0.elapsed().as_secs_f64() * 10.0).round() / 10.0);
    let failed = c.rep.checks.iter().any(|k| k.status == Status::Fail);
    c.rep.exit_code = if !c.rep.errors.is_empty() {
        if c.rep.exit_code == 0 { EXIT_BACKEND } else { c.rep.exit_code }
    } else if failed {
        EXIT_CHECKS_FAILED
    } else {
        EXIT_OK
    };
    c.rep.ok = c.rep.exit_code == EXIT_OK;
    let idx = out.join("index.json");
    c.rep.files.push(FileEntry { path: "index.json".into(), kind: "index".into(), title: "this index".into(), sheet: None });
    let _ = std::fs::write(&idx, serde_json::to_string_pretty(&c.rep).unwrap_or_default());
    c.rep
}

// ---------------------------------------------------------------- checks

fn skip(c: &Ctx, id: &str) -> bool {
    c.cfg.checks.skip.iter().any(|s| s == id)
}

fn run_checks(c: &mut Ctx) {
    let ck = &c.cfg.checks;
    let allow: Vec<(String, String)> = ck.allow_overlap.iter().map(|a| (a[0].clone(), a[1].clone())).collect();
    if !skip(c, "interference") {
        let t = Instant::now();
        let r = checks::interference(&c.p, &c.home, ck.interference_tol_mm.unwrap_or(0.2), &allow);
        c.rep.checks.push(r);
        c.time("check interference", t);
    }
    if !skip(c, "mass") {
        let t = Instant::now();
        let (r, m) = checks::mass_properties(&c.p, &c.home);
        c.rep.checks.push(r);
        c.masses = m;
        c.time("check mass", t);
    }
    if !skip(c, "rom") && !c.p.joints.is_empty() {
        let t = Instant::now();
        let r = checks::rom_sweep(&c.p, ck.rom_steps.unwrap_or(24), ck.interference_tol_mm.unwrap_or(0.2));
        c.rep.checks.push(r);
        c.time("check rom", t);
    }
    if !skip(c, "dfm") {
        let t = Instant::now();
        let mut rules = checks::DfmRules::default();
        if let Some(v) = ck.min_wall_mm {
            rules.min_wall_mm = v;
        }
        if let Some(v) = ck.max_overhang_deg {
            rules.max_overhang_deg = v;
        }
        if let Some(v) = ck.min_hole_mm {
            rules.min_hole_mm = v;
        }
        let r = checks::dfm(&c.p, rules);
        c.rep.checks.push(r);
        c.time("check dfm", t);
    }
    // Contact truth runs per episode in episodes_sheets (it also gates the films).
}

fn number_parts(c: &mut Ctx) {
    // Designs numbered in assembly order (plan) else in file order; part numbers from the
    // source when given, else prefix + item number.
    let order: Vec<usize> = c.plan.as_ref().map(|p| p.order.clone()).unwrap_or_else(|| (0..c.p.parts.len()).collect());
    let mut item: BTreeMap<String, usize> = BTreeMap::new();
    for &i in &order {
        let k = c.design[i].clone();
        let n = item.len() + 1;
        item.entry(k).or_insert(n);
    }
    let prefix = c.cfg.part_prefix.clone().unwrap_or_else(|| "P-".into());
    c.part_no = (0..c.p.parts.len())
        .map(|i| c.p.parts[i].part_no.clone().unwrap_or_else(|| format!("{prefix}{:03}", item.get(&c.design[i]).copied().unwrap_or(0))))
        .collect();
}

fn item_numbers(c: &Ctx) -> BTreeMap<String, usize> {
    let order: Vec<usize> = c.plan.as_ref().map(|p| p.order.clone()).unwrap_or_else(|| (0..c.p.parts.len()).collect());
    let mut item: BTreeMap<String, usize> = BTreeMap::new();
    for &i in &order {
        let n = item.len() + 1;
        item.entry(c.design[i].clone()).or_insert(n);
    }
    item
}

// ---------------------------------------------------------------- views

/// Camera for a view direction whose image is `w_mm` x `h_mm` of model at paper scale s.
fn view_camera(dir: V3, up: V3, centre: V3, model_w: f64) -> Camera {
    Camera::ortho(dir, up, centre, model_w)
}

struct Laid {
    name: String,
    dir: V3,
    up: V3,
    ext: [f64; 6],
    rect: Rect,
}

/// The orthographic drawing from viaform-drawing when an exact source exists (see exact.rs).
fn exact_views(c: &mut Ctx) {
    let src = c.cfg.exact_source.clone().or_else(|| c.cfg.input.clone().filter(|p| crate::exact::is_exact_source(p)));
    let Some(src) = src else { return };
    let mb = std::fs::metadata(&src).map(|m| m.len() as f64 / 1e6).unwrap_or(0.0);
    let max = c.cfg.exact_max_mb.unwrap_or(300.0);
    if !src.exists() {
        c.warn(format!("exact source {} not found: mesh views drawn instead", src.display()));
        return;
    }
    if mb > max {
        c.warn(format!("exact source {} is {mb:.0} MB (over {max:.0} MB, likely tessellated): mesh views drawn instead", src.display()));
        return;
    }
    let title = c.cfg.title.clone().unwrap_or_else(|| c.p.name.clone());
    let number = c.cfg.drawing_no.clone().unwrap_or_else(|| format!("{}-DOSSIER", c.p.name.to_uppercase()));
    let mass = c.masses.iter().map(|m| m.mass_used_g).sum::<f64>();
    let t = crate::exact::Title {
        title: &title,
        number: &number,
        revision: c.cfg.revision.as_deref().unwrap_or("A"),
        date: c.cfg.date.as_deref().unwrap_or(""),
        company: c.cfg.organisation.as_deref().unwrap_or(""),
        mass: if mass > 0.0 { Some(format!("{mass:.0} g")) } else { None },
    };
    let stem: String = title.chars().map(|ch| if ch.is_ascii_alphanumeric() || ch == '-' { ch } else { '-' }).collect();
    match crate::exact::exact_drawing(&src, &t, &c.out, &stem) {
        Ok(r) => {
            for w in r.warnings {
                c.warn(w);
            }
            if let Some(p) = r.pdf {
                c.file(&p, "drawing", &format!("exact orthographic drawing by viaform-drawing ({} views, {} bodies)", r.views, r.bodies));
                c.exact_views = true;
            }
            if let Some(p) = r.dxf {
                c.file(&p, "drawing", "exact orthographic drawing, DXF");
            }
        }
        Err(e) => c.warn(format!("exact drawing from {} failed ({e}): mesh views drawn instead", src.display())),
    }
}

fn views_sheet(c: &mut Ctx) {
    exact_views(c);
    if c.exact_views {
        if !c.cfg.targets.is_empty() {
            targets_sheet(c);
        }
        return;
    }
    let specs = c.view_specs();
    let mut laid: Vec<Laid> = Vec::new();
    for (name, dir, up) in &specs {
        let cam = Camera::ortho(*dir, *up, V3::ZERO, 100.0);
        let (r, u, f) = cam.basis();
        if let Some(ext) = raster::view_extents(&c.p, &c.vmats, &c.vis, r, u, f) {
            laid.push(Laid { name: name.clone(), dir: *dir, up: *up, ext, rect: Rect::new(0.0, 0.0, 0.0, 0.0) });
        }
    }
    if laid.is_empty() {
        return;
    }
    // Shelf packing at a common scale; the largest paper scale that fits.
    let area = c.area.inset(4.0);
    let pad = (18.0, 16.0);
    let pack = |s: f64, laid: &mut Vec<Laid>, commit: bool| -> bool {
        let (mut x, mut y, mut row_h) = (area.x, area.y, 0.0f64);
        for l in laid.iter_mut() {
            let w = (l.ext[1] - l.ext[0]) * s + 2.0 * pad.0;
            let h = (l.ext[3] - l.ext[2]) * s + 2.0 * pad.1;
            if x + w > area.right() + 1e-6 && x > area.x {
                x = area.x;
                y += row_h;
                row_h = 0.0;
            }
            if x + w > area.right() + 1e-6 || y + h > area.bottom() + 1e-6 {
                return false;
            }
            if commit {
                l.rect = Rect::new(x, y, w, h);
            }
            x += w;
            row_h = row_h.max(h);
        }
        true
    };
    let (mut lo, mut hi) = (1e-4f64, 10.0f64);
    for _ in 0..40 {
        let m = (lo * hi).sqrt();
        if pack(m, &mut laid, false) { lo = m } else { hi = m }
    }
    let s = paper_scale(lo);
    pack(s, &mut laid, true);
    let mut cv = c.new_content();
    let ds = DimStyle::default();
    let styles = c.styles_default();
    for l in &laid {
        let mw = (l.ext[1] - l.ext[0]) * 1.04 + 2.0;
        let mh = (l.ext[3] - l.ext[2]) * 1.04 + 2.0;
        let cam0 = Camera::ortho(l.dir, l.up, V3::ZERO, 100.0);
        let (r, u, f) = cam0.basis();
        let centre = r * ((l.ext[0] + l.ext[1]) / 2.0) + u * ((l.ext[2] + l.ext[3]) / 2.0) + f * ((l.ext[4] + l.ext[5]) / 2.0);
        let cam = view_camera(l.dir, l.up, centre, mw);
        let (wp, hp) = (c.px(mw * s), c.px(mh * s));
        let out = raster::render(&c.p, &c.vmats, &styles, &cam, wp, hp, &c.ropts());
        let (iw, ih) = (mw * s, mh * s);
        let ix = l.rect.x + (l.rect.w - iw) / 2.0;
        let iy = l.rect.y + (l.rect.h - ih) / 2.0 - 2.0;
        cv.image(ix, iy, iw, ih, &out.image);
        // Model point to paper.
        let to_paper = |p: V3| {
            let (x, y, _) = cam.project(p, wp, hp);
            (ix + x / wp as f64 * iw, iy + y / hp as f64 * ih)
        };
        let corner = |a: f64, b: f64| to_paper(r * a + u * b + f * ((l.ext[4] + l.ext[5]) / 2.0));
        // Overall dimensions: width below, height right.
        let (x0, x1, y0, y1) = (l.ext[0], l.ext[1], l.ext[2], l.ext[3]);
        sheet::dim_linear(&mut cv, corner(x1, y0), corner(x0, y0), 7.0, &fmt_mm(x1 - x0), &ds);
        sheet::dim_linear(&mut cv, corner(x1, y1), corner(x1, y0), 7.0, &fmt_mm(y1 - y0), &ds);
        // Feature dimensions along the horizontal: extent of each child subtree of the root.
        let root = c.p.root_link();
        let mut k = 0.0;
        for j in c.p.joints.iter().filter(|j| j.parent == root) {
            let links = c.p.subtree(&j.child);
            let sel: Vec<bool> = c.p.parts.iter().map(|p| links.contains(&p.link)).collect();
            if let Some(e) = raster::view_extents(&c.p, &c.vmats, &sel, r, u, f) {
                if e[1] - e[0] > 0.1 * (x1 - x0) && e[1] - e[0] < 0.98 * (x1 - x0) {
                    sheet::dim_linear(&mut cv, corner(e[0], y1), corner(e[1], y1), 6.0 + k, &fmt_mm(e[1] - e[0]), &ds);
                    k += 5.0;
                }
            }
            let rsel: Vec<bool> = c.p.parts.iter().map(|p| p.link == root).collect();
            if let Some(e) = raster::view_extents(&c.p, &c.vmats, &rsel, r, u, f) {
                if e[1] - e[0] > 0.1 * (x1 - x0) && e[1] - e[0] < 0.98 * (x1 - x0) && k < 6.0 {
                    sheet::dim_linear(&mut cv, corner(e[0], y1), corner(e[1], y1), 6.0 + k, &fmt_mm(e[1] - e[0]), &ds);
                }
            }
            break;
        }
        // Centre marks on joint axes seen end-on.
        let t = c.p.fk(&c.vpose);
        for j in &c.p.joints {
            let pm = t.get(&j.parent).copied().unwrap_or(M4::IDENTITY).mul(&j.origin);
            let ax = pm.dir(j.axis).norm();
            if ax.dot(f).abs() > 0.97 {
                sheet::centre_mark(&mut cv, to_paper(pm.trans()), 1.2);
            }
        }
        sheet::view_label(&mut cv, l.rect.x + l.rect.w / 2.0, l.rect.bottom() - 2.5, &l.name.to_uppercase(), Some(&scale_label(s)), c.accent);
    }
    let sl = scale_label(s);
    c.add_page("views", "Orthographic views", &sl, cv);
    if !c.cfg.targets.is_empty() {
        targets_sheet(c);
    }
}

fn targets_sheet(c: &mut Ctx) {
    let mut rows = Vec::new();
    let mut results = Vec::new();
    for t in &c.cfg.targets {
        let axis = V3::from_slice(&t.axis).norm();
        let (lo, hi) = crate::views::measure_extent(&c.p, &c.vmats, |part| {
            (t.parts.is_empty() || t.parts.iter().any(|s| part.name.contains(s.as_str()))) && (t.links.is_empty() || t.links.contains(&part.link))
        }, axis);
        let m = hi - lo;
        let tol = t.tolerance.unwrap_or(0.1 * t.value);
        let ok = (m - t.value).abs() <= tol;
        rows.push(vec![
            t.name.clone(),
            fmt_mm(t.value),
            fmt_mm(m),
            format!("{:+.1}", m - t.value),
            format!("{:+.0} %", (m - t.value) / t.value.max(1e-9) * 100.0),
            format!("+/- {}", fmt_mm(tol)),
            if ok { "within".into() } else { "outside".into() },
            t.source.clone().unwrap_or_default(),
        ]);
        results.push(json!({"name": t.name, "reference_mm": t.value, "measured_mm": m, "tolerance_mm": tol, "within": ok}));
    }
    let n_out = results.iter().filter(|r| r["within"] == json!(false)).count();
    c.rep.checks.push(CheckResult {
        id: "targets".into(),
        name: "Reference dimensions".into(),
        status: if n_out == 0 { Status::Pass } else { Status::Warn },
        summary: format!("{} reference dimensions, {} outside their tolerance", results.len(), n_out),
        metrics: json!({"count": results.len(), "outside": n_out}),
        items: results,
    });
    let mut cv = c.new_content();
    let a = c.area.inset(6.0);
    cv.text(a.x, a.y + 4.0, "Reference dimensions: measured on the model (extent of the named parts along the axis) against the reference", &TextStyle::new(3.0).bold());
    sheet::table(&mut cv, a.x, a.y + 9.0, a.w, &["Dimension", "Reference mm", "Measured mm", "Delta mm", "Delta", "Tolerance", "Status", "Source"], &rows, &[3.0, 1.2, 1.2, 1.0, 0.9, 1.1, 0.9, 4.0], 2.6, c.accent);
    c.add_page("targets", "Reference dimensions", "NTS", cv);
}

// ---------------------------------------------------------------- sections

fn sections_sheet(c: &mut Ctx) {
    let spec = &c.cfg.sections;
    let vis: Vec<bool> = c.p.parts.iter().map(|p| spec.links.is_empty() || spec.links.contains(&p.link)).collect();
    let axis = spec.axis.map(|a| V3::from_slice(&a).norm()).unwrap_or_else(|| section::longest_axis(&c.p, &c.vmats, &vis));
    let stations = if !spec.stations.is_empty() { spec.stations.clone() } else { section::auto_stations(&c.p, &c.vmats, &vis, axis, spec.count.unwrap_or(3)) };
    if stations.is_empty() {
        return;
    }
    let secs: Vec<section::Section> = stations.iter().map(|&s| section::slice(&c.p, &c.vmats, &vis, axis * s, axis)).collect();
    // Key view: looking along the axis most perpendicular to the section axis (prefer Y, X, Z).
    let dir = [V3::Y, V3::X, V3::Z].into_iter().min_by(|a, b| a.dot(axis).abs().partial_cmp(&b.dot(axis).abs()).unwrap()).unwrap();
    let up = dir.cross(axis).norm();
    let cam0 = Camera::ortho(dir, up, V3::ZERO, 100.0);
    let (r, u, f) = cam0.basis();
    let Some(ext) = raster::view_extents(&c.p, &c.vmats, &c.vis, r, u, f) else { return };
    let a = c.area.inset(5.0);
    let key_h = (a.h * 0.30).min(80.0);
    let mw = (ext[1] - ext[0]) * 1.04;
    let mh = (ext[3] - ext[2]) * 1.04;
    let ks = paper_scale(((a.w - 30.0) / mw).min((key_h - 12.0) / mh));
    let (iw, ih) = (mw * ks, mh * ks);
    let centre = r * ((ext[0] + ext[1]) / 2.0) + u * ((ext[2] + ext[3]) / 2.0) + f * ((ext[4] + ext[5]) / 2.0);
    let cam = Camera::ortho(dir, up, centre, mw);
    let (wp, hp) = (c.px(iw), c.px(ih));
    let styles = c.styles_default();
    let img = raster::render(&c.p, &c.vmats, &styles, &cam, wp, hp, &c.ropts()).image;
    let mut cv = c.new_content();
    let ix = a.x + (a.w - iw) / 2.0;
    let iy = a.y + 2.0;
    cv.image(ix, iy, iw, ih, &img);
    let letters: Vec<String> = (0..stations.len()).map(|i| spec.labels.get(i).cloned().unwrap_or_else(|| ((b'A' + i as u8) as char).to_string())).collect();
    for (i, &s) in stations.iter().enumerate() {
        let to_paper = |p: V3| {
            let (x, y, _) = cam.project(p, wp, hp);
            (ix + x / wp as f64 * iw, iy + y / hp as f64 * ih)
        };
        let pa = to_paper(axis * s + u * (ext[3] + 4.0) + f * centre.dot(f) + r * 0.0 - axis * axis.dot(u * (ext[3] + 4.0)));
        let pb = to_paper(axis * s + u * (ext[2] - 4.0) + f * centre.dot(f));
        let pa = (to_paper(axis * s).0, pa.1.min(iy));
        let pb = (to_paper(axis * s).0, pb.1.max(iy + ih));
        sheet::section_line(&mut cv, pa, pb, &letters[i], c.accent);
    }
    sheet::view_label(&mut cv, ix + iw / 2.0, iy + ih + 9.0, "KEY VIEW", Some(&scale_label(ks)), c.accent);
    // Sections at one scale in a row.
    let top = iy + ih + 14.0;
    let legend_h = 52.0;
    let row = Rect::new(a.x, top, a.w, a.bottom() - top - legend_h);
    let bounds: Vec<((f64, f64), (f64, f64))> = secs.iter().map(section::bounds).collect();
    let n = secs.len() as f64;
    let cell_w = row.w / n;
    let mut fit = f64::INFINITY;
    for b in &bounds {
        let (w, h) = ((b.1 .0 - b.0 .0).max(1.0), (b.1 .1 - b.0 .1).max(1.0));
        fit = fit.min((cell_w - 26.0) / w).min((row.h - 22.0) / h);
    }
    let ss = paper_scale(fit.max(1e-4));
    // Shared numbering of labelled parts.
    let mut numbered: Vec<usize> = Vec::new();
    for sec in &secs {
        let tot = sec.total_area().max(1e-9);
        for sp in &sec.parts {
            if sp.area_mm2.abs() > 0.004 * tot && !numbered.contains(&sp.part) {
                numbered.push(sp.part);
            }
        }
    }
    numbered.sort_by_key(|&i| (c.part_no[i].clone(), i));
    let hatch = Stroke::new(0.08, Rgba::grey(0.35));
    let edge = Stroke::new(0.25, Rgba::BLACK);
    let ds = DimStyle::default();
    let mut sec_items = Vec::new();
    for (k, sec) in secs.iter().enumerate() {
        let b = bounds[k];
        let cx = row.x + cell_w * (k as f64 + 0.5);
        let cy = row.y + (row.h - 12.0) / 2.0;
        let mx = (b.0 .0 + b.1 .0) / 2.0;
        let my = (b.0 .1 + b.1 .1) / 2.0;
        // Plane coords to paper: u right, v up.
        let tp = |q: (f64, f64)| (cx + (q.0 - mx) * ss, cy - (q.1 - my) * ss);
        for sp in &sec.parts {
            let part = &c.p.parts[sp.part];
            let rings: Vec<Vec<(f64, f64)>> = sp.loops.iter().map(|l| l.iter().map(|q| tp(*q)).collect()).collect();
            let fill = match c.group_of[sp.part] {
                Some(g) => c.cfg.groups[g].color.as_deref().map(Rgba::hex).unwrap_or_else(|| chart::palette(g)).tint(0.45),
                None => class_tone(part.class),
            };
            cv.fill_polygon(&rings, fill, Some(&edge));
            if matches!(part.class, PartClass::Printed | PartClass::Soft | PartClass::Other) {
                let ang = if part.class == PartClass::Soft { -45.0 } else { 45.0 };
                cv.hatch(&rings, ang, if part.class == PartClass::Soft { 0.9 } else { 1.6 }, &hatch);
            }
        }
        for sp in &sec.parts {
            if let Some(no) = numbered.iter().position(|&x| x == sp.part) {
                if sp.loops.is_empty() {
                    continue;
                }
                let l = &sp.loops[0];
                let (sx, sy) = l.iter().fold((0.0, 0.0), |a, q| (a.0 + q.0, a.1 + q.1));
                let cen = tp((sx / l.len() as f64, sy / l.len() as f64));
                let dirv = (cen.0 - cx, cen.1 - cy);
                let dl = (dirv.0 * dirv.0 + dirv.1 * dirv.1).sqrt().max(1e-6);
                let rad = ((b.1 .0 - b.0 .0).max(b.1 .1 - b.0 .1) * ss) / 2.0 + 6.0 + (no % 3) as f64 * 3.0;
                let bp = (cx + dirv.0 / dl * rad, cy + dirv.1 / dl * rad);
                sheet::balloon(&mut cv, bp, &(no + 1).to_string(), Some(cen), &ds);
            }
        }
        let st = stations[k];
        let label = format!("SECTION {0}-{0}", letters[k]);
        sheet::view_label(&mut cv, cx, row.bottom() - 2.0, &label, Some(&format!("{} at {} mm, area {:.0} mm2", scale_label(ss), fmt_mm(st), sec.total_area())), c.accent);
        sec_items.push(json!({"label": letters[k], "station_mm": st, "area_mm2": sec.total_area(), "parts": sec.parts.len(), "open_chains": sec.open_chains}));
    }
    // Legend table: number, part, part no, class, material, group.
    let rows: Vec<Vec<String>> = numbered
        .iter()
        .enumerate()
        .map(|(k, &i)| {
            let p = &c.p.parts[i];
            vec![
                (k + 1).to_string(),
                c.part_no[i].clone(),
                p.name.clone(),
                p.class.label().into(),
                p.material.clone(),
                c.group_of[i].map(|g| format!("{} ({})", c.cfg.groups[g].name, c.cfg.groups[g].reference)).unwrap_or_default(),
            ]
        })
        .collect();
    let half = rows.len().div_ceil(2);
    let tw = (a.w - 6.0) / 2.0;
    let ly = a.bottom() - legend_h + 2.0;
    let size = if rows.len() > 24 { 1.8 } else { 2.2 };
    let hdr = ["No", "Part no", "Part", "Class", "Material", "Group"];
    let wts = [0.5, 1.2, 3.2, 1.2, 1.4, 2.6];
    sheet::table(&mut cv, a.x, ly, tw, &hdr, &rows[..half.min(rows.len())], &wts, size, c.accent);
    if half < rows.len() {
        sheet::table(&mut cv, a.x + tw + 6.0, ly, tw, &hdr, &rows[half..], &wts, size, c.accent);
    }
    let _ = sec_items;
    c.add_page("sections", "Section views", &scale_label(ss), cv);
}

// ---------------------------------------------------------------- groups (mapping)

fn group_color(c: &Ctx, g: usize) -> Rgba {
    c.cfg.groups[g].color.as_deref().map(Rgba::hex).unwrap_or_else(|| chart::palette(g))
}

fn xray_styles(c: &Ctx, highlight: &dyn Fn(usize) -> Option<Rgba>) -> Vec<Style> {
    (0..c.p.parts.len())
        .map(|i| {
            if !c.vis[i] {
                return Style::HIDDEN;
            }
            match highlight(i) {
                Some(col) => Style { fill: rgba_u8(col), ..Style::default() },
                None => {
                    let mut s = Style::ghost(0.16);
                    s.line = [0.35, 0.35, 0.35, 0.5];
                    s
                }
            }
        })
        .collect()
}

/// Two views side by side (the first two configured views), returns paper scale.
fn two_views(c: &Ctx, cv: &mut Canvas, rect: Rect, styles: &[Style], mats: &[M4], extra: &dyn Fn(&mut Image, &Camera)) -> f64 {
    let specs = c.view_specs();
    let specs: Vec<_> = specs.into_iter().take(2).collect();
    let mut exts = vec![];
    for (_, d, u) in &specs {
        let cam = Camera::ortho(*d, *u, V3::ZERO, 100.0);
        let (r, uu, f) = cam.basis();
        exts.push(raster::view_extents(&c.p, mats, &c.vis, r, uu, f).unwrap_or([0.0, 1.0, 0.0, 1.0, 0.0, 1.0]));
    }
    let n = specs.len().max(1) as f64;
    let cell_h = (rect.h - 6.0) / n;
    let fit = exts.iter().map(|e| ((rect.w - 8.0) / ((e[1] - e[0]) * 1.04)).min((cell_h - 10.0) / ((e[3] - e[2]) * 1.04))).fold(f64::INFINITY, f64::min);
    let s = paper_scale(fit);
    for (k, ((name, d, u), e)) in specs.iter().zip(&exts).enumerate() {
        let cam0 = Camera::ortho(*d, *u, V3::ZERO, 100.0);
        let (r, uu, f) = cam0.basis();
        let centre = r * ((e[0] + e[1]) / 2.0) + uu * ((e[2] + e[3]) / 2.0) + f * ((e[4] + e[5]) / 2.0);
        let mw = (e[1] - e[0]) * 1.04;
        let mh = (e[3] - e[2]) * 1.04;
        let cam = Camera::ortho(*d, *u, centre, mw);
        let (wp, hp) = (c.px(mw * s), c.px(mh * s));
        let mut img = raster::render(&c.p, mats, styles, &cam, wp, hp, &c.ropts()).image;
        extra(&mut img, &cam);
        let x = rect.x + (rect.w - mw * s) / 2.0;
        let y = rect.y + cell_h * k as f64 + (cell_h - 8.0 - mh * s) / 2.0;
        cv.image(x, y, mw * s, mh * s, &img);
        sheet::view_label(cv, rect.x + rect.w / 2.0, rect.y + cell_h * (k + 1) as f64 - 2.0, &name.to_uppercase(), Some(&scale_label(s)), c.accent);
    }
    s
}

fn groups_sheet(c: &mut Ctx) {
    if c.cfg.groups.is_empty() || c.group_of.iter().all(|g| g.is_none()) {
        return;
    }
    let styles = xray_styles(c, &|i| c.group_of[i].map(|g| group_color(c, g)));
    let mut cv = c.new_content();
    let a = c.area.inset(5.0);
    let (left, right) = a.split_x(0.62, 6.0);
    let s = two_views(c, &mut cv, left, &styles, &c.vmats.clone(), &|_, _| {});
    let mut y = right.y + 4.0;
    cv.text(right.x, y, "Group mapping (coloured parts, the rest drawn as x-ray)", &TextStyle::new(3.0).bold());
    y += 5.0;
    let rows: Vec<Vec<String>> = c
        .cfg
        .groups
        .iter()
        .enumerate()
        .map(|(g, gr)| {
            let n = c.group_of.iter().filter(|x| **x == Some(g)).count();
            vec![String::new(), gr.name.clone(), gr.label.clone(), gr.reference.clone(), n.to_string()]
        })
        .collect();
    let th = sheet::table(&mut cv, right.x, y, right.w, &["", "Group", "Label", "Stands for", "Parts"], &rows, &[0.4, 1.0, 2.2, 3.2, 0.6], 2.2, c.accent);
    // Colour chips in the first column.
    let rh = sheet::table_row_height(2.2);
    for g in 0..c.cfg.groups.len() {
        cv.rect(right.x + 1.2, y + rh * (g as f64 + 1.0) + rh * 0.2, rh * 0.9, rh * 0.6, Some(group_color(c, g)), Some(&Stroke::new(0.1, Rgba::BLACK)));
    }
    let unmatched: Vec<String> = c.cfg.groups.iter().enumerate().filter(|(g, _)| !c.group_of.contains(&Some(*g))).map(|(_, gr)| gr.name.clone()).collect();
    if !unmatched.is_empty() {
        sheet::note(&mut cv, right.x, y + th + 4.0, right.w, &format!("No part matched: {}. The group is listed but not drawn.", unmatched.join(", ")), 2.2);
        c.warn(format!("groups with no matching part: {}", unmatched.join(", ")));
    }
    c.add_page("groups", "Group mapping", &scale_label(s), cv);
}

// ---------------------------------------------------------------- routed paths (x-ray)

fn path_points(c: &Ctx, path: &model::RoutedPath, q: &BTreeMap<String, f64>) -> Vec<V3> {
    let t = c.p.fk(q);
    let t0 = c.p.fk(&BTreeMap::new());
    path.points
        .iter()
        .map(|(l, pt)| {
            let a = t.get(l).copied().unwrap_or(M4::IDENTITY);
            let b = t0.get(l).copied().unwrap_or(M4::IDENTITY);
            a.mul(&b.inverse()).pt(*pt)
        })
        .collect()
}

fn paths_sheet(c: &mut Ctx) {
    if c.p.paths.is_empty() {
        return;
    }
    let groups: Vec<String> = c.p.paths.iter().map(|p| if p.group.is_empty() { p.name.clone() } else { p.group.clone() }).collect::<BTreeSet<_>>().into_iter().collect();
    let col = |p: &model::RoutedPath| {
        let g = if p.group.is_empty() { &p.name } else { &p.group };
        chart::palette(groups.iter().position(|x| x == g).unwrap_or(0))
    };
    let styles = xray_styles(c, &|i| match c.p.parts[i].class {
        PartClass::Actuator => Some(Rgba::grey(0.55)),
        _ => None,
    });
    let pts: Vec<(Vec<V3>, Rgba)> = c.p.paths.iter().map(|p| (path_points(c, p, &c.vpose), col(p))).collect();
    let mut cv = c.new_content();
    let a = c.area.inset(5.0);
    let (left, right) = a.split_x(0.7, 6.0);
    let dpi = c.dpi;
    let s = two_views(c, &mut cv, left, &styles, &c.vmats.clone(), &|img, cam| {
        let wpx = (0.7 * dpi / 25.4).max(2.0);
        for (p, cc) in &pts {
            raster::draw_polyline3d(img, cam, p, wpx, cc.to_u8(), None);
        }
    });
    let items: Vec<(Rgba, String)> = groups.iter().enumerate().map(|(i, g)| (chart::palette(i), g.clone())).collect();
    cv.text(right.x, right.y + 4.0, "Routed elements (x-ray)", &TextStyle::new(3.0).bold());
    sheet::legend(&mut cv, right.x, right.y + 9.0, &items, 2.4);
    c.add_page("xray", "Routing, x-ray", &scale_label(s), cv);
}

// ---------------------------------------------------------------- exploded view, parts list

fn exploded_dir(c: &Ctx) -> (V3, V3) {
    let d = c.cfg.exploded_view.map(|a| V3::from_slice(&a).norm()).unwrap_or(v3(1.0, -1.0, 0.8).norm());
    let up = if d.dot(V3::Z).abs() > 0.95 { V3::Y } else { V3::Z };
    (d, up)
}

fn exploded_sheets(c: &mut Ctx) {
    let Some(plan) = c.plan.clone() else { return };
    let mats: Vec<M4> = c.home.iter().zip(&plan.explode).map(|(m, o)| M4::translation(*o).mul(m)).collect();
    let (d, up) = exploded_dir(c);
    let mut cv = c.new_content();
    let a = c.area.inset(5.0);
    let aspect = a.w / a.h;
    let cam = raster::fit_ortho(&c.p, &mats, &c.vis, d, up, aspect, 0.03);
    let Projection::Ortho { width_mm } = cam.projection else { return };
    let s = paper_scale(a.w / width_mm);
    let (iw, ih) = (width_mm * s, width_mm * s / aspect);
    let cam = Camera { projection: Projection::Ortho { width_mm }, ..cam };
    let (wp, hp) = (c.px(iw), c.px(ih));
    let styles = c.styles_default();
    let out = raster::render(&c.p, &mats, &styles, &cam, wp, hp, &c.ropts());
    let ix = a.x + (a.w - iw) / 2.0;
    let iy = a.y + (a.h - ih) / 2.0;
    cv.image(ix, iy, iw, ih, &out.image);
    // Balloons: one per design, at the visible pixel centroid of its biggest instance.
    let items = item_numbers(c);
    let mut acc: BTreeMap<usize, (f64, f64, f64)> = BTreeMap::new();
    for (k, &id) in out.ids.iter().enumerate() {
        if id >= 0 {
            let e = acc.entry(id as usize).or_insert((0.0, 0.0, 0.0));
            e.0 += (k as u32 % out.image.w) as f64;
            e.1 += (k as u32 / out.image.w) as f64;
            e.2 += 1.0;
        }
    }
    let mut best: BTreeMap<String, (usize, f64)> = BTreeMap::new();
    for (&i, &(_, _, n)) in &acc {
        let e = best.entry(c.design[i].clone()).or_insert((i, 0.0));
        if n > e.1 {
            *e = (i, n);
        }
    }
    let mut anchors: Vec<(usize, (f64, f64), f64)> = best
        .values()
        .map(|&(i, n)| {
            let (sx, sy, _) = acc[&i];
            (i, (ix + sx / n / out.image.w as f64 * iw, iy + sy / n / out.image.h as f64 * ih), n)
        })
        .collect();
    anchors.sort_by(|x, y| y.2.partial_cmp(&x.2).unwrap());
    anchors.truncate(70);
    let (cx, cy) = (ix + iw / 2.0, iy + ih / 2.0);
    anchors.sort_by(|x, y| {
        let ax = (x.1 .1 - cy).atan2(x.1 .0 - cx);
        let ay = (y.1 .1 - cy).atan2(y.1 .0 - cx);
        ax.partial_cmp(&ay).unwrap()
    });
    let ds = DimStyle::default();
    // Balloons on an ellipse around the drawing, spread evenly in angle order.
    let m = anchors.len().max(1) as f64;
    for (k, (i, p, _)) in anchors.iter().enumerate() {
        let ang0 = (p.1 - cy).atan2(p.0 - cx);
        let ang = 0.5 * ang0 + 0.5 * (-std::f64::consts::PI + std::f64::consts::TAU * (k as f64 + 0.5) / m);
        let bp = (cx + (a.w / 2.0 - 5.0) * ang.cos(), cy + (a.h / 2.0 - 5.0) * ang.sin());
        let no = items.get(&c.design[*i]).copied().unwrap_or(0);
        sheet::balloon(&mut cv, bp, &no.to_string(), Some(*p), &ds);
    }
    c.add_page("exploded", "Exploded view", &scale_label(s), cv);
    parts_list(c);
}

struct DesignRow {
    item: usize,
    key: String,
    part_no: String,
    qty: usize,
    class: PartClass,
    material: String,
    mass_g: f64,
}

fn design_rows(c: &Ctx) -> Vec<DesignRow> {
    let items = item_numbers(c);
    let mut rows: BTreeMap<usize, DesignRow> = BTreeMap::new();
    for (i, p) in c.p.parts.iter().enumerate() {
        let item = items.get(&c.design[i]).copied().unwrap_or(0);
        let m = c.masses.iter().find(|m| m.part == i).map(|m| m.mass_used_g).unwrap_or(0.0);
        let r = rows.entry(item).or_insert(DesignRow { item, key: c.design[i].clone(), part_no: c.part_no[i].clone(), qty: 0, class: p.class, material: p.material.clone(), mass_g: m });
        r.qty += 1;
    }
    rows.into_values().collect()
}

fn paged_table(c: &mut Ctx, name: &str, title: &str, intro: &str, headers: &[&str], rows: &[Vec<String>], weights: &[f64]) {
    let size = 2.3;
    let a = c.area.inset(6.0);
    let rh = sheet::table_row_height(size);
    let per = (((a.h - 14.0) / rh).floor() as usize).saturating_sub(1).max(1) * 2;
    let chunks: Vec<&[Vec<String>]> = if rows.is_empty() { vec![&[]] } else { rows.chunks(per).collect() };
    let np = chunks.len();
    for (k, ch) in chunks.into_iter().enumerate() {
        let mut cv = c.new_content();
        cv.text(a.x, a.y + 3.5, intro, &TextStyle::new(2.8).bold());
        let half = ch.len().div_ceil(2);
        let tw = (a.w - 6.0) / 2.0;
        sheet::table(&mut cv, a.x, a.y + 8.0, tw, headers, &ch[..half.min(ch.len())], weights, size, c.accent);
        if half < ch.len() {
            sheet::table(&mut cv, a.x + tw + 6.0, a.y + 8.0, tw, headers, &ch[half..], weights, size, c.accent);
        }
        let t = if np > 1 { format!("{title} ({} of {np})", k + 1) } else { title.to_string() };
        c.add_page(name, &t, "NTS", cv);
    }
}

fn parts_list(c: &mut Ctx) {
    let rows: Vec<Vec<String>> = design_rows(c)
        .iter()
        .map(|r| vec![r.item.to_string(), r.part_no.clone(), r.key.clone(), r.qty.to_string(), r.class.label().into(), r.material.clone(), format!("{:.1}", r.mass_g)])
        .collect();
    paged_table(c, "parts", "Parts list", "Parts list (item numbers as in the balloons, one row per design)", &["Item", "Part no", "Part", "Qty", "Class", "Material", "Mass g"], &rows, &[0.5, 1.1, 3.4, 0.4, 1.1, 1.3, 0.8]);
}

// ---------------------------------------------------------------- assembly steps

fn steps_sheets(c: &mut Ctx) {
    let Some(plan) = c.plan.clone() else { return };
    if plan.steps.is_empty() {
        return;
    }
    let (d, up) = exploded_dir(c);
    let a = c.area.inset(4.0);
    let (cols, rws) = (3usize, 2usize);
    let cw = (a.w - 6.0 * (cols as f64 - 1.0)) / cols as f64;
    let chh = (a.h - 6.0 * (rws as f64 - 1.0)) / rws as f64;
    let img_h = chh - 26.0;
    let img_w = (img_h * 1.4).min(cw);
    let mut placed = vec![false; c.p.parts.len()];
    let per = cols * rws;
    let pages = plan.steps.len().div_ceil(per);
    let mut cv = c.new_content();
    let mut step_rows = Vec::new();
    for (k, st) in plan.steps.iter().enumerate() {
        let slot = k % per;
        if slot == 0 && k > 0 {
            let pg = k / per;
            c.add_page("steps", &format!("Assembly steps ({pg} of {pages})"), "NTS", std::mem::replace(&mut cv, c.new_content()));
        }
        let now: BTreeSet<usize> = st.parts.iter().chain(st.fasteners.iter()).copied().collect();
        let styles: Vec<Style> = (0..c.p.parts.len())
            .map(|i| {
                if now.contains(&i) {
                    Style { fill: rgba_u8(c.accent.tint(0.35)), ..Style::default() }
                } else if placed[i] {
                    Style { fill: [0.96, 0.96, 0.96, 1.0], line: [0.45, 0.45, 0.45, 1.0], ..Style::default() }
                } else {
                    Style::HIDDEN
                }
            })
            .collect();
        // Parts of this step drawn a little out along their assembly direction.
        let mats: Vec<M4> = c.home.iter().enumerate().map(|(i, m)| if now.contains(&i) { M4::translation(-st.direction * 18.0).mul(m) } else { *m }).collect();
        // Camera on the step's parts and the placed parts of their link and its parent link.
        let links: BTreeSet<String> = now.iter().map(|&i| c.p.parts[i].link.clone()).collect();
        let parents: BTreeSet<String> = c.p.joints.iter().filter(|j| links.contains(&j.child)).map(|j| j.parent.clone()).collect();
        let sel: Vec<bool> = (0..c.p.parts.len()).map(|i| now.contains(&i) || (placed[i] && (links.contains(&c.p.parts[i].link) || parents.contains(&c.p.parts[i].link)))).collect();
        let cam = raster::fit_ortho(&c.p, &mats, &sel, d, up, 1.4, 0.12);
        let (wp, hp) = (c.px(img_w), c.px(img_w / 1.4));
        let img = raster::render(&c.p, &mats, &styles, &cam, wp, hp, &c.ropts()).image;
        let col = slot % cols;
        let rw = slot / cols;
        let x = a.x + (cw + 6.0) * col as f64;
        let y = a.y + (chh + 6.0) * rw as f64;
        cv.rect(x, y, cw, chh, None, Some(&Stroke::new(0.18, Rgba::grey(0.6))));
        cv.circle(x + 6.0, y + 6.0, 4.0, Some(c.accent), None);
        cv.text(x + 6.0, y + 6.0, &st.n.to_string(), &TextStyle::new(3.6).bold().centre().middle().color(Rgba::WHITE));
        cv.text(x + 12.0, y + 7.2, &fit_text(2.8, &st.title, cw - 14.0, crate::canvas::Weight::Bold), &TextStyle::new(2.8).bold());
        cv.image(x + (cw - img_w) / 2.0, y + 11.0, img_w, img_w / 1.4, &img);
        // Assembly direction arrow (projected).
        let (r, u, _) = cam.basis();
        let dv = (st.direction.dot(r), -st.direction.dot(u));
        let dl = (dv.0 * dv.0 + dv.1 * dv.1).sqrt();
        if dl > 0.2 {
            let o = (x + cw - 14.0, y + 18.0);
            cv.arrow((o.0 - dv.0 / dl * 6.0, o.1 - dv.1 / dl * 6.0), (o.0 + dv.0 / dl * 6.0, o.1 + dv.1 / dl * 6.0), &Stroke::new(0.5, c.accent));
        }
        let names: Vec<String> = st.parts.iter().map(|&i| c.design[i].clone()).collect::<BTreeSet<_>>().into_iter().collect();
        let fas: BTreeMap<String, usize> = st.fasteners.iter().fold(BTreeMap::new(), |mut m, &i| {
            *m.entry(c.design[i].clone()).or_insert(0) += 1;
            m
        });
        let mut ty = y + 11.0 + img_w / 1.4 + 3.5;
        let lines = crate::canvas::wrap_text(2.2, &format!("Parts: {}", names.join(", ")), cw - 6.0, crate::canvas::Weight::Regular);
        for l in lines.iter().take(3) {
            cv.text(x + 3.0, ty, l, &TextStyle::new(2.2));
            ty += 2.9;
        }
        if !fas.is_empty() {
            let f = fas.iter().map(|(k, n)| format!("{n} x {k}")).collect::<Vec<_>>().join(", ");
            cv.text(x + 3.0, ty, &fit_text(2.2, &format!("Fasteners: {f}"), cw - 6.0, crate::canvas::Weight::Regular), &TextStyle::new(2.2));
            ty += 2.9;
        }
        cv.text(x + 3.0, ty, &format!("Tool: {}", st.tool), &TextStyle::new(2.2).color(c.accent));
        for i in now {
            placed[i] = true;
        }
        step_rows.push(json!({"n": st.n, "title": st.title, "tool": st.tool, "parts": names, "fasteners": fas}));
    }
    c.add_page("steps", &format!("Assembly steps ({pages} of {pages})"), "NTS", cv);
    let path = c.out.join("assembly_steps.json");
    let _ = std::fs::write(&path, serde_json::to_string_pretty(&json!({"steps": step_rows, "notes": plan.notes})).unwrap_or_default());
    c.file(&path, "data", "assembly steps (from the disassembly planner)");
}

// ---------------------------------------------------------------- BOM, plates, mass

fn bom_sheets(c: &mut Ctx) {
    let rows = design_rows(c);
    let mut csv = String::from("item,part_no,part,qty,class,material,mass_g_each\n");
    for r in &rows {
        csv.push_str(&format!("{},{},{},{},{},{},{:.2}\n", r.item, r.part_no, r.key, r.qty, r.class.label(), r.material, r.mass_g));
    }
    let path = c.out.join("bom.csv");
    let _ = std::fs::write(&path, csv);
    c.file(&path, "data", "bill of materials (one row per design)");
    // Summary per class and material.
    let mut by: BTreeMap<(String, String), (usize, f64)> = BTreeMap::new();
    for r in &rows {
        let e = by.entry((r.class.label().to_string(), r.material.clone())).or_insert((0, 0.0));
        e.0 += r.qty;
        e.1 += r.mass_g * r.qty as f64;
    }
    let mut cv = c.new_content();
    let a = c.area.inset(6.0);
    let (left, right) = a.split_x(0.5, 8.0);
    cv.text(left.x, left.y + 3.5, "Bill of materials by class and material", &TextStyle::new(2.8).bold());
    let srows: Vec<Vec<String>> = by.iter().map(|((cl, m), (n, g))| vec![cl.clone(), m.clone(), n.to_string(), format!("{g:.1}")]).collect();
    let th = sheet::table(&mut cv, left.x, left.y + 8.0, left.w, &["Class", "Material", "Qty", "Mass g"], &srows, &[1.2, 1.6, 0.6, 0.8], 2.4, c.accent);
    let tot: f64 = rows.iter().map(|r| r.mass_g * r.qty as f64).sum();
    let nq: usize = rows.iter().map(|r| r.qty).sum();
    cv.text(left.x, left.y + 12.0 + th, &format!("{} designs, {} parts, {:.0} g in all (masses: declared where the source gives one, else solid volume x density)", rows.len(), nq, tot), &TextStyle::new(2.3));
    // Mass properties per link.
    let mut per_link: BTreeMap<String, (f64, V3)> = BTreeMap::new();
    for m in &c.masses {
        let e = per_link.entry(m.link.clone()).or_insert((0.0, V3::ZERO));
        e.0 += m.mass_used_g;
        e.1 += V3::from_slice(&m.centroid) * m.mass_used_g;
    }
    let mrows: Vec<Vec<String>> = per_link
        .iter()
        .map(|(l, (g, s))| {
            let cm = *s / g.max(1e-9);
            vec![l.clone(), format!("{g:.1}"), format!("{:.1}", cm.x), format!("{:.1}", cm.y), format!("{:.1}", cm.z)]
        })
        .collect();
    let my = left.y + 22.0 + th;
    cv.text(left.x, my, "Mass and centre of mass per link (project frame, mm)", &TextStyle::new(2.8).bold());
    sheet::table(&mut cv, left.x, my + 4.5, left.w, &["Link", "Mass g", "x", "y", "z"], &mrows, &[2.0, 0.9, 0.8, 0.8, 0.8], 2.1, c.accent);
    // Print plates (when the source lists them) or printed parts per material.
    cv.text(right.x, right.y + 3.5, "Print plates", &TextStyle::new(2.8).bold());
    let plates = c.p.raw.get("plates").and_then(|p| p.as_array()).cloned().unwrap_or_default();
    let prows: Vec<Vec<String>> = if !plates.is_empty() {
        plates
            .iter()
            .map(|pl| {
                let objs = pl.get("objects").and_then(|o| o.as_array()).map(|o| o.len()).unwrap_or(0);
                vec![
                    pl.get("file").and_then(|x| x.as_str()).unwrap_or("").rsplit('/').next().unwrap_or("").to_string(),
                    pl.get("material").and_then(|x| x.as_str()).unwrap_or("").into(),
                    objs.to_string(),
                    pl.get("solid_mass_g").and_then(|x| x.as_f64()).map(|g| format!("{g:.0}")).unwrap_or_default(),
                ]
            })
            .collect()
    } else {
        let mut m: BTreeMap<String, (usize, f64)> = BTreeMap::new();
        for r in rows.iter().filter(|r| matches!(r.class, PartClass::Printed | PartClass::Soft)) {
            let e = m.entry(r.material.clone()).or_insert((0, 0.0));
            e.0 += r.qty;
            e.1 += r.mass_g * r.qty as f64;
        }
        m.into_iter().map(|(k, (n, g))| vec![format!("{k} (no plate list in the source)"), k, n.to_string(), format!("{g:.0}")]).collect()
    };
    sheet::table(&mut cv, right.x, right.y + 8.0, right.w, &["Plate", "Material", "Objects", "Solid mass g"], &prows, &[2.4, 1.0, 0.7, 1.0], 2.4, c.accent);
    c.add_page("bom", "Bill of materials, plates, mass", "NTS", cv);
}

// ---------------------------------------------------------------- ROM sweeps

fn rom_specs(c: &Ctx) -> Vec<config_rom::Rom> {
    config_rom::specs(c)
}

mod config_rom {
    use super::*;
    pub struct Rom {
        pub name: String,
        pub joints: Vec<String>,
        pub range: Option<[f64; 2]>,
        pub steps: usize,
        pub view: Option<V3>,
        pub up: Option<V3>,
        pub pose: BTreeMap<String, f64>,
        pub links: Vec<String>,
    }
    pub fn specs(c: &Ctx) -> Vec<Rom> {
        if !c.cfg.rom.is_empty() {
            return c
                .cfg
                .rom
                .iter()
                .map(|r| Rom {
                    name: r.name.clone(),
                    joints: r.joints.clone(),
                    range: r.range,
                    steps: r.steps.unwrap_or(7),
                    view: r.view.map(|v| V3::from_slice(&v).norm()),
                    up: r.up.map(|v| V3::from_slice(&v).norm()),
                    pose: r.pose.as_deref().map(|p| c.p.pose(p)).unwrap_or_default(),
                    links: r.links.clone(),
                })
                .collect();
        }
        // Automatic: one sweep per driven joint with a range, at most 12.
        c.p.joints
            .iter()
            .filter(|j| j.coupled.is_none() && j.limits.1 - j.limits.0 > 1.0)
            .take(12)
            .map(|j| Rom { name: j.name.clone(), joints: vec![j.name.clone()], range: None, steps: 7, view: None, up: None, pose: BTreeMap::new(), links: vec![] })
            .collect()
    }
}

fn rom_sheets(c: &mut Ctx) {
    if c.p.joints.is_empty() {
        return;
    }
    let specs = rom_specs(c);
    let a = c.area.inset(4.0);
    let (cols, rws) = (2usize, 2usize);
    let cw = (a.w - 6.0) / cols as f64;
    let chh = (a.h - 6.0) / rws as f64;
    let per = cols * rws;
    let pages = specs.len().div_ceil(per);
    let mut cv = c.new_content();
    for (k, rs) in specs.iter().enumerate() {
        let slot = k % per;
        if slot == 0 && k > 0 {
            c.add_page("rom", &format!("Range of motion ({} of {pages})", k / per), "NTS", std::mem::replace(&mut cv, c.new_content()));
        }
        let js: Vec<&model::Joint> = rs.joints.iter().filter_map(|n| c.p.joint(n)).collect();
        if js.is_empty() {
            c.warn(format!("rom sweep {}: no such joint", rs.name));
            continue;
        }
        // Default view: along the first joint's axis at its pose (looking at the plane of motion).
        let t = c.p.fk(&rs.pose);
        let j0 = js[0];
        let jm = t.get(&j0.parent).copied().unwrap_or(M4::IDENTITY).mul(&j0.origin);
        let axis_w = jm.dir(j0.axis).norm();
        let view = rs.view.unwrap_or(axis_w);
        let up = rs.up.unwrap_or(if view.dot(V3::Z).abs() > 0.9 { V3::Y } else { V3::Z });
        let n = rs.steps.max(2);
        let poses: Vec<BTreeMap<String, f64>> = (0..n)
            .map(|s| {
                let u = s as f64 / (n - 1) as f64;
                let mut q = rs.pose.clone();
                for j in &js {
                    let (lo, hi) = rs.range.map(|r| (r[0], r[1])).unwrap_or(j.limits);
                    q.insert(j.name.clone(), lo + (hi - lo) * u);
                }
                q
            })
            .collect();
        let vis: Vec<bool> = c.p.parts.iter().map(|p| rs.links.is_empty() || rs.links.contains(&p.link)).collect();
        let all_mats: Vec<Vec<M4>> = poses.iter().map(|q| c.p.part_matrices(q, &M4::IDENTITY)).collect();
        // One camera fitting every pose.
        let mut big_mats = Vec::new();
        let mut big_vis = Vec::new();
        for m in &all_mats {
            big_mats.extend(m.iter().copied());
            big_vis.extend(vis.iter().copied());
        }
        let col = slot % cols;
        let rw = slot / cols;
        let x = a.x + (cw + 6.0) * col as f64;
        let y = a.y + (chh + 6.0) * rw as f64;
        let ih = chh - 20.0;
        let iw = cw - 6.0;
        let mut ext = Aabb::EMPTY;
        let cam0 = Camera::ortho(view, up, V3::ZERO, 100.0);
        let (r, u, f) = cam0.basis();
        for m in &all_mats {
            if let Some(e) = raster::view_extents(&c.p, m, &vis, r, u, f) {
                ext.add(v3(e[0], e[2], e[4]));
                ext.add(v3(e[1], e[3], e[5]));
            }
        }
        if ext.is_empty() {
            continue;
        }
        let mw = ((ext.hi.x - ext.lo.x) * 1.06).max((ext.hi.y - ext.lo.y) * 1.06 * iw / ih);
        let centre = r * ((ext.lo.x + ext.hi.x) / 2.0) + u * ((ext.lo.y + ext.hi.y) / 2.0) + f * ((ext.lo.z + ext.hi.z) / 2.0);
        let cam = Camera::ortho(view, up, centre, mw);
        let (wp, hp) = (c.px(iw), c.px(ih));
        let moving: BTreeSet<String> = js.iter().flat_map(|j| c.p.subtree(&j.child)).collect();
        let mut frames = Vec::new();
        let mut opac = Vec::new();
        for (s, m) in all_mats.iter().enumerate() {
            let last = s == n - 1 || s == 0;
            let styles: Vec<Style> = (0..c.p.parts.len())
                .map(|i| {
                    if !vis[i] {
                        Style::HIDDEN
                    } else if !moving.contains(&c.p.parts[i].link) {
                        if s == 0 { Style { fill: [0.93, 0.93, 0.93, 1.0], ..Style::default() } } else { Style::HIDDEN }
                    } else if last {
                        let cc = if s == 0 { Rgba::grey(0.93) } else { c.accent.tint(0.55) };
                        Style { fill: rgba_u8(cc), ..Style::default() }
                    } else {
                        Style { fill: [0.97, 0.97, 0.97, 1.0], line: [0.5, 0.5, 0.5, 1.0], ..Style::default() }
                    }
                })
                .collect();
            frames.push(raster::render(&c.p, m, &styles, &cam, wp, hp, &c.ropts()).image);
            opac.push(if last { 1.0 } else { 0.35 });
        }
        // Order: in-between ghosts first, then the two limits on top.
        let mut order: Vec<usize> = (1..n - 1).collect();
        order.push(0);
        order.push(n - 1);
        let fr: Vec<Image> = order.iter().map(|&i| frames[i].clone()).collect();
        let op: Vec<f32> = order.iter().map(|&i| opac[i]).collect();
        let img = raster::ghost_stack(&fr, &op);
        cv.rect(x, y, cw, chh, None, Some(&Stroke::new(0.18, Rgba::grey(0.6))));
        cv.image(x + 3.0, y + 3.0, iw, ih, &img);
        let ranges: Vec<String> = js.iter().map(|j| {
            let (lo, hi) = rs.range.map(|r| (r[0], r[1])).unwrap_or(j.limits);
            format!("{} {:.0} to {:.0} deg", j.name, lo, hi)
        }).collect();
        cv.text(x + 3.0, y + chh - 13.0, &rs.name.to_uppercase(), &TextStyle::new(3.0).bold().color(c.accent));
        cv.text(x + 3.0, y + chh - 8.5, &fit_text(2.2, &ranges.join(", "), cw - 6.0, crate::canvas::Weight::Regular), &TextStyle::new(2.2));
        let coll = c.rep.checks.iter().find(|k| k.id == "rom").and_then(|k| {
            k.items.iter().find(|it| js.iter().any(|j| it.get("joint").and_then(|x| x.as_str()) == Some(&j.name))).cloned()
        });
        if let Some(it) = coll {
            let f = |k: &str| it.get(k).and_then(|x| x.as_array()).map(|a| a.iter().filter_map(|v| v.as_f64()).collect::<Vec<_>>()).unwrap_or_default();
            let fr = f("free_deg");
            let mut txt = if fr.len() == 2 { format!("{}: free {:.1} to {:.1} deg", it.get("joint").and_then(|x| x.as_str()).unwrap_or(""), fr[0], fr[1]) } else { String::new() };
            for key in ["first_collision_down", "first_collision_up"] {
                if let Some(o) = it.get(key).filter(|v| v.is_object()) {
                    txt.push_str(&format!("; {} stops at {:.1} deg on {} / {}", if key.ends_with("down") { "down" } else { "up" }, o.get("angle_deg").and_then(|x| x.as_f64()).unwrap_or(0.0), o.get("a").and_then(|x| x.as_str()).unwrap_or(""), o.get("b").and_then(|x| x.as_str()).unwrap_or("")));
                }
            }
            cv.text(x + 3.0, y + chh - 4.5, &fit_text(2.0, &format!("ROM check: {txt}"), cw - 6.0, crate::canvas::Weight::Regular), &TextStyle::new(2.0).color(Rgba::grey(0.35)));
        }
        cv.text(x + cw - 3.0, y + chh - 13.0, &format!("{} exposures, limits solid", n), &TextStyle::new(2.0).right().color(Rgba::grey(0.4)));
    }
    c.add_page("rom", &format!("Range of motion ({pages} of {pages})"), "NTS", cv);
}

// ---------------------------------------------------------------- checks detail

fn checks_sheets(c: &mut Ctx) {
    let list = c.rep.checks.clone();
    for k in &list {
        if k.items.is_empty() {
            continue;
        }
        // Generic table from the items' scalar keys (first 7).
        let mut keys: Vec<String> = Vec::new();
        for it in k.items.iter().take(40) {
            if let Some(o) = it.as_object() {
                for (kk, v) in o {
                    if !v.is_object() && !v.is_array() && !keys.contains(kk) {
                        keys.push(kk.clone());
                    }
                }
            }
        }
        keys.truncate(7);
        let rows: Vec<Vec<String>> = k
            .items
            .iter()
            .take(400)
            .map(|it| {
                keys.iter()
                    .map(|kk| match it.get(kk) {
                        Some(Value::Number(n)) => {
                            let f = n.as_f64().unwrap_or(0.0);
                            if f.fract() == 0.0 && f.abs() < 1e9 { format!("{f:.0}") } else { format!("{f:.2}") }
                        }
                        Some(Value::String(s)) => s.clone(),
                        Some(Value::Bool(b)) => b.to_string(),
                        _ => String::new(),
                    })
                    .collect()
            })
            .collect();
        let hdr: Vec<&str> = keys.iter().map(|s| s.as_str()).collect();
        let w: Vec<f64> = keys.iter().map(|k| if k.contains("name") || k.contains("part") || k.contains("pair") || k == "summary" { 2.6 } else { 1.0 }).collect();
        let intro = format!("{} [{}]: {}", k.name, status_word(k.status), k.summary);
        let intro = fit_text(2.8, &intro, c.area.w - 12.0, crate::canvas::Weight::Bold);
        paged_table(c, &format!("check_{}", k.id), &format!("Check: {}", k.name), &intro, &hdr, &rows, &w);
    }
}

fn status_word(s: Status) -> &'static str {
    match s {
        Status::Pass => "PASS",
        Status::Warn => "WARN",
        Status::Fail => "FAIL",
        Status::Skipped => "SKIPPED",
    }
}

// ---------------------------------------------------------------- FEA

/// Normalises FEA results into rows {part, load_case, material, max_von_mises_MPa, yield_MPa,
/// safety_factor, image (absolute)}. Accepts an array, {results: [...]}, {parts: [...]}, or a
/// ViaForm stress report ({name, material, cases: [{name, max_von_mises, safety_factor}],
/// safety_target}) with its <name>.png safety map next to it.
fn fea_case_name(c: &Value) -> &str {
    c.get("case").or_else(|| c.get("name")).and_then(|x| x.as_str()).unwrap_or("")
}

fn fea_case_ill(c: &Value) -> Option<String> {
    match c.get("ill_posed") {
        None | Some(Value::Null) | Some(Value::Bool(false)) => None,
        Some(Value::String(s)) => Some(s.clone()),
        Some(x) => Some(x.to_string()),
    }
}

fn fea_worst<'a>(cs: &[&'a Value]) -> Option<&'a Value> {
    let f = |c: &Value| c.get("safety_factor").and_then(|x| x.as_f64()).unwrap_or(f64::MAX);
    cs.iter().copied().min_by(|a, b| f(a).total_cmp(&f(b)))
}

/// One table row for a part of a viaform-fea summary.
fn fea_part_row(r: &Value, cases: &[Value], name: &str, v: &Value, dir: &Path) -> Value {
    let sf_of = |c: &Value| c.get("safety_factor").and_then(|x| x.as_f64());
    let well: Vec<&Value> = cases.iter().filter(|c| fea_case_ill(c).is_none() && sf_of(c).is_some()).collect();
    let ill: Vec<String> = cases.iter().filter(|c| fea_case_ill(c).is_some()).map(|c| fea_case_name(c).to_string()).collect();
    // The declared governing case, unless it is ill posed: then the worst well-posed case.
    let gov_name = r.get("governing_case").and_then(|x| x.as_str()).unwrap_or("");
    let worst = well.iter().copied().find(|c| fea_case_name(c) == gov_name).or_else(|| fea_worst(&well));
    let primary: Vec<&Value> = well.iter().copied().filter(|c| c.get("kind").and_then(|x| x.as_str()).map(|k| k == "primary").unwrap_or(false)).collect();
    let pgov = r.get("governing_primary_case").and_then(|x| x.as_str()).unwrap_or("");
    let pworst = primary.iter().copied().find(|c| fea_case_name(c) == pgov).or_else(|| fea_worst(&primary));
    let skipped = r.get("status").and_then(|x| x.as_str()) == Some("skipped");
    let sf = if skipped { None } else { worst.and_then(|w| sf_of(w)).or_else(|| r.get("min_safety_factor").and_then(|x| x.as_f64())) };
    let psf = if skipped { None } else { pworst.and_then(|w| sf_of(w)).or_else(|| r.get("min_primary_safety_factor").and_then(|x| x.as_f64())) };
    let vm = worst.and_then(|w| w.get("max_von_mises_mpa").or_else(|| w.get("max_von_mises")).and_then(|x| x.as_f64()));
    let rigid = worst.and_then(|w| w.get("rigid_share").and_then(|x| x.as_f64()));
    let mut cands: Vec<PathBuf> = Vec::new();
    if let Some(im) = r.get("images").and_then(|x| x.as_array()).and_then(|a| a.first()).and_then(|x| x.as_str()) {
        cands.push(dir.join(im));
    }
    if let Some(rep) = r.get("report").and_then(|x| x.as_str()) {
        cands.push(dir.join(rep).with_extension("png"));
    }
    if let Some(run) = v.get("run").and_then(|x| x.as_str()) {
        cands.push(dir.join(run).join(format!("{name}.png")));
    }
    cands.push(dir.join(format!("{name}.png")));
    let image = cands.into_iter().find(|c| c.exists()).map(|c| c.to_string_lossy().to_string());
    let mut row = json!({
        "part": name,
        "load_case": worst.map(fea_case_name).unwrap_or(gov_name),
        "material": r.get("material").cloned().unwrap_or(json!("")),
        "max_von_mises_MPa": vm,
        "safety_factor": sf,
        "primary_safety_factor": psf,
        "primary_case": pworst.map(fea_case_name).unwrap_or(pgov),
        "rigid_share": rigid,
        "ill_posed_cases": ill,
        "joint": name.starts_with("joint_"),
        "status": r.get("status").cloned().unwrap_or(Value::Null),
    });
    if let Some(i) = image {
        row["image"] = json!(i);
    }
    row
}

fn fea_rows(v: &Value, dir: &Path) -> (Vec<Value>, Option<f64>) {
    let abs = |r: &mut Value| {
        if let Some(im) = r.get("image").and_then(|x| x.as_str()) {
            let p = dir.join(im);
            r["image"] = json!(p.to_string_lossy());
        }
    };
    if let (Some(cases), Some(name)) = (v.get("cases").and_then(|x| x.as_array()), v.get("name").and_then(|x| x.as_str())) {
        let mat = v.get("material").map(|m| m.as_str().map(|s| s.to_string()).or_else(|| m.get("name").and_then(|x| x.as_str()).map(|s| s.to_string())).unwrap_or_default()).unwrap_or_default();
        let png = dir.join(format!("{name}.png"));
        let rows = cases
            .iter()
            .enumerate()
            .map(|(k, cs)| {
                let mut r = json!({
                    "part": name,
                    "load_case": cs.get("name").cloned().unwrap_or(json!("")),
                    "material": mat,
                    "max_von_mises_MPa": cs.get("max_von_mises").cloned().unwrap_or(Value::Null),
                    "safety_factor": cs.get("safety_factor").cloned().unwrap_or(Value::Null),
                });
                if k == 0 && png.exists() {
                    r["image"] = json!(png.to_string_lossy());
                }
                r
            })
            .collect();
        return (rows, v.get("safety_target").and_then(|x| x.as_f64()));
    }
    let mut rows: Vec<Value> = v.as_array().cloned().or_else(|| v.get("results").and_then(|r| r.as_array()).cloned()).or_else(|| v.get("parts").and_then(|r| r.as_array()).cloned()).unwrap_or_default();
    // viaform-fea summary ({run, safety_target, parts: [{name, status, material,
    // min_safety_factor, governing_case, min_primary_safety_factor, governing_primary_case,
    // ill_posed_cases, cases: [{case, kind, max_von_mises_mpa, safety_factor, rigid_share,
    // ill_posed}], images, report}]}): one row per part at its governing case. Cases flagged
    // ill_posed (a near-singular solve) are left out of the worst case and counted apart.
    for r in rows.iter_mut() {
        if let (Some(cases), Some(name)) = (r.get("cases").and_then(|x| x.as_array()).cloned(), r.get("name").and_then(|x| x.as_str()).map(|s| s.to_string())) {
            *r = fea_part_row(r, &cases, &name, v, dir);
        } else {
            abs(r);
        }
    }
    (rows, v.get("required_safety_factor").or_else(|| v.get("safety_target")).and_then(|x| x.as_f64()))
}

fn fea_sheets(c: &mut Ctx) {
    let Some(path) = c.cfg.fea.clone() else { return };
    // A results file, or a folder of them (for example one ViaForm stress report per part).
    let files: Vec<PathBuf> = if path.is_dir() {
        let mut v: Vec<PathBuf> = std::fs::read_dir(&path).map(|d| d.flatten().map(|e| e.path()).filter(|p| p.extension().map(|e| e == "json").unwrap_or(false)).collect()).unwrap_or_default();
        v.sort();
        v
    } else {
        vec![path.clone()]
    };
    let mut rows_v: Vec<Value> = Vec::new();
    let mut min_sf: Option<f64> = None;
    for f in &files {
        let Ok(text) = std::fs::read_to_string(f) else {
            c.warn(format!("FEA results {} not found; no stress sheet", f.display()));
            continue;
        };
        let Ok(v) = serde_json::from_str::<Value>(&text) else {
            c.warn(format!("FEA results {} is not JSON", f.display()));
            continue;
        };
        let dir = f.parent().unwrap_or(Path::new("."));
        let (rows, sf) = fea_rows(&v, dir);
        rows_v.extend(rows);
        min_sf = min_sf.or(sf);
    }
    if rows_v.is_empty() && files.iter().all(|f| !f.exists()) {
        return;
    }
    let min_sf = min_sf.unwrap_or(2.0);
    // Worst first: the table, the bars and the stress maps then show the parts to fix.
    rows_v.sort_by(|a, b| {
        let f = |r: &Value| r.get("safety_factor").and_then(|x| x.as_f64()).unwrap_or(f64::MAX);
        f(a).total_cmp(&f(b))
    });
    let g = |r: &Value, ks: &[&str]| ks.iter().find_map(|k| r.get(*k).and_then(|x| x.as_f64()));
    let gs = |r: &Value, ks: &[&str]| ks.iter().find_map(|k| r.get(*k).and_then(|x| x.as_str()).map(|s| s.to_string())).unwrap_or_default();
    let mut rows = Vec::new();
    let mut items = Vec::new();
    let (mut bad, mut bad_primary, mut unsolved, mut ill_total, mut with_primary) = (0, 0, 0, 0usize, 0);
    let mut sfs = Vec::new();
    for r in &rows_v {
        let sf = g(r, &["safety_factor", "sf"]);
        let psf = g(r, &["primary_safety_factor"]);
        let vm = g(r, &["max_von_mises_MPa", "max_stress_MPa", "von_mises_MPa"]);
        let ill: Vec<String> = r.get("ill_posed_cases").and_then(|x| x.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect()).unwrap_or_default();
        ill_total += ill.len();
        // No safety factor: the part was not solved (no data), not a failure.
        if sf.is_none() {
            unsolved += 1;
            continue;
        }
        let ok = sf.map(|s| s >= min_sf).unwrap_or(true);
        let pok = psf.map(|s| s >= min_sf).unwrap_or(true);
        if !ok {
            bad += 1;
        }
        if psf.is_some() {
            with_primary += 1;
        }
        if !pok {
            bad_primary += 1;
        }
        let part = gs(r, &["part", "name"]);
        sfs.push((part.clone(), sf.unwrap_or(0.0)));
        let f2 = |x: Option<f64>| x.map(|x| format!("{x:.2}")).unwrap_or_default();
        rows.push(vec![
            part.clone(),
            gs(r, &["load_case", "case"]),
            gs(r, &["material"]),
            vm.map(|x| format!("{x:.1}")).unwrap_or_default(),
            f2(sf),
            f2(psf),
            g(r, &["rigid_share"]).map(|x| format!("{:.0} %", x * 100.0)).unwrap_or_default(),
            if ill.is_empty() { String::new() } else { ill.len().to_string() },
            if !pok { "LOW".into() } else if !ok { "low".into() } else { "ok".into() },
        ]);
        items.push(json!({"part": part, "safety_factor": sf, "primary_safety_factor": psf, "governing_case": gs(r, &["load_case"]), "primary_case": gs(r, &["primary_case"]), "max_von_mises_MPa": vm, "rigid_share": g(r, &["rigid_share"]), "ill_posed_cases": ill, "ok": ok, "primary_ok": pok}));
    }
    let solved = rows_v.len() - unsolved;
    let mut summary = format!("{solved} parts with results: {bad} under safety factor {min_sf} on some case");
    if with_primary > 0 {
        summary.push_str(&format!(", {bad_primary} on primary cases (real actuator and fastener loads)"));
    }
    if ill_total > 0 {
        summary.push_str(&format!("; {ill_total} ill-posed cases left out"));
    }
    if unsolved > 0 {
        summary.push_str(&format!("; {unsolved} without results"));
    }
    c.rep.checks.push(CheckResult {
        id: "fea".into(),
        name: "Strength (FEA results)".into(),
        status: if solved == 0 { Status::Skipped } else if bad == 0 { Status::Pass } else { Status::Fail },
        summary,
        metrics: json!({"required_safety_factor": min_sf, "parts": solved, "low": bad, "low_primary": bad_primary, "ill_posed_cases": ill_total, "without_results": unsolved}),
        items,
    });
    // Summary sheet: the worst parts as bars and their stress maps; then every part in a table.
    let mut cv = c.new_content();
    let a = c.area.inset(6.0);
    cv.text(a.x, a.y + 3.5, &format!("Strength results, worst parts first (required safety factor {min_sf} on yield)"), &TextStyle::new(2.8).bold());
    sheet::note(&mut cv, a.x, a.y + 8.0, a.w, &c.rep.checks.last().map(|k| k.summary.clone()).unwrap_or_default(), 2.2);
    let body = Rect::new(a.x, a.y + 14.0, a.w, a.h - 14.0);
    let (bl, br) = body.split_x(0.45, 6.0);
    let worst: Vec<&(String, f64)> = sfs.iter().take(16).collect();
    let bc = BarChart { title: "Safety factor, worst 16 parts".into(), labels: worst.iter().map(|s| s.0.clone()).collect(), values: vec![worst.iter().map(|s| s.1).collect()], series: vec!["safety factor".into()], y_label: "safety factor".into(), ref_line: Some((min_sf, format!("required {min_sf}"))) };
    bc.draw(&mut cv, bl);
    let imgs: Vec<(String, Image)> = rows_v
        .iter()
        .filter(|r| r.get("safety_factor").and_then(|x| x.as_f64()).is_some())
        .filter_map(|r| {
            let im = r.get("image").and_then(|x| x.as_str())?;
            Image::read_png(Path::new(im)).ok().map(|i| (gs(r, &["part", "name"]), i))
        })
        .take(6)
        .collect();
    let n = imgs.len().max(1);
    let cwid = br.w / n.min(3) as f64;
    for (k, (name, im)) in imgs.iter().enumerate() {
        let r = Rect::new(br.x + cwid * (k % 3) as f64, br.y + (br.h / 2.0) * (k / 3) as f64, cwid - 3.0, br.h / 2.0 - 6.0);
        let got = cv.image_fit(r, im);
        cv.text(got.x + got.w / 2.0, got.bottom() + 3.5, name, &TextStyle::new(2.2).centre());
    }
    c.add_page("fea", "Strength: stress results", "NTS", cv);
    paged_table(
        c,
        "fea_table",
        "Strength: every part",
        "Governing case = worst well-posed case. Primary = what the actuators and fasteners really put on the part. Rigid share = part of the load taken by the rigid fixture. LOW: under target on a primary case; low: only on a bending or impact case.",
        &["Part", "Governing case", "Material", "Max von Mises MPa", "Safety factor", "Primary SF", "Rigid share", "Ill-posed", ""],
        &rows,
        &[2.4, 2.6, 0.9, 1.1, 0.9, 0.9, 0.8, 0.7, 0.5],
    );
}

// ---------------------------------------------------------------- charts from JSON files

fn pointer_rows(v: &Value, ptr: &str) -> Vec<Value> {
    let p = if ptr.is_empty() || ptr.starts_with('/') { ptr.to_string() } else { format!("/{ptr}") };
    v.pointer(&p).and_then(|x| x.as_array()).cloned().unwrap_or_default()
}

fn xy(rows: &[Value], x: Option<&str>, y: &str, xs: f64, ys: f64) -> Vec<(f64, f64)> {
    rows.iter()
        .enumerate()
        .filter_map(|(i, r)| {
            let (px, py) = if let Some(a) = r.as_array() {
                (a.first()?.as_f64()?, a.get(1)?.as_f64()?)
            } else {
                let px = match x {
                    Some(k) => r.get(k)?.as_f64()?,
                    None => i as f64,
                };
                (px, r.get(y)?.as_f64()?)
            };
            Some((px * xs, py * ys))
        })
        .collect()
}

fn charts_sheets(c: &mut Ctx) {
    let mut charts: Vec<(String, LineChart, Option<String>)> = Vec::new();
    let mut bars: Vec<(String, BarChart)> = Vec::new();
    for ch in &c.cfg.charts {
        let Ok(text) = std::fs::read_to_string(&ch.file) else {
            c.warn(format!("chart {}: {} not found", ch.title, ch.file.display()));
            continue;
        };
        let Ok(v) = serde_json::from_str::<Value>(&text) else { continue };
        let mut series = Vec::new();
        if !ch.series.is_empty() {
            for (k, s) in ch.series.iter().enumerate() {
                let rows = pointer_rows(&v, &s.pointer);
                let pts = xy(&rows, s.x.as_deref(), &s.y, s.x_scale.unwrap_or(1.0), s.y_scale.unwrap_or(1.0));
                let mut se = Series::new(&s.name, pts).color(chart::palette(k));
                if s.dashed {
                    se = se.dashed();
                }
                series.push(se);
            }
        } else {
            let rows = pointer_rows(&v, &ch.pointer);
            for (k, y) in ch.y.iter().enumerate() {
                series.push(Series::new(y, xy(&rows, ch.x.as_deref(), y, 1.0, 1.0)).color(chart::palette(k)));
            }
        }
        if ch.kind.as_deref() == Some("bar") {
            let labels: Vec<String> = series.first().map(|s| s.points.iter().map(|p| format!("{}", p.0)).collect()).unwrap_or_default();
            bars.push((ch.title.clone(), BarChart { title: ch.title.clone(), labels, values: series.iter().map(|s| s.points.iter().map(|p| p.1).collect()).collect(), series: series.iter().map(|s| s.name.clone()).collect(), y_label: ch.y_label.clone().unwrap_or_default(), ref_line: None }));
            continue;
        }
        charts.push((ch.title.clone(), LineChart { title: ch.title.clone(), x_label: ch.x_label.clone().unwrap_or_default(), y_label: ch.y_label.clone().unwrap_or_default(), series, legend: true, ..Default::default() }, ch.note.clone()));
    }
    if charts.is_empty() && bars.is_empty() {
        return;
    }
    let a = c.area.inset(4.0);
    let total = charts.len() + bars.len();
    let per = 4;
    let mut k = 0;
    let mut cv = c.new_content();
    let pages = total.div_ceil(per);
    let cell = |slot: usize| {
        let (cw, chh) = ((a.w - 8.0) / 2.0, (a.h - 8.0) / 2.0);
        Rect::new(a.x + (cw + 8.0) * (slot % 2) as f64, a.y + (chh + 8.0) * (slot / 2) as f64, cw, chh)
    };
    for (_, lc, note) in &charts {
        if k > 0 && k % per == 0 {
            c.add_page("charts", &format!("Charts ({} of {pages})", k / per), "NTS", std::mem::replace(&mut cv, c.new_content()));
        }
        let r = cell(k % per);
        let (top, bot) = if note.is_some() { r.split_y(0.88, 2.0) } else { (r, Rect::new(0.0, 0.0, 0.0, 0.0)) };
        lc.draw(&mut cv, top);
        if let Some(n) = note {
            sheet::note(&mut cv, bot.x, bot.y + 2.0, bot.w, n, 2.0);
        }
        k += 1;
    }
    for (_, bc) in &bars {
        if k > 0 && k % per == 0 {
            c.add_page("charts", &format!("Charts ({} of {pages})", k / per), "NTS", std::mem::replace(&mut cv, c.new_content()));
        }
        bc.draw(&mut cv, cell(k % per));
        k += 1;
    }
    c.add_page("charts", &format!("Charts ({pages} of {pages})"), "NTS", cv);
}

// ---------------------------------------------------------------- episodes

fn soft_list(c: &Ctx) -> Vec<(String, f64)> {
    c.cfg.soft.iter().map(|s| (s.matches.clone(), if s.ignore { f64::INFINITY } else { s.compression_mm })).collect()
}

struct EpData {
    /// Index into `Ctx::ep_specs`.
    ci: usize,
    ep: Episode,
    label: String,
    frames: Vec<checks::FrameContact>,
    ok: bool,
}

fn load_episodes(c: &mut Ctx) -> Vec<EpData> {
    let mut out = Vec::new();
    let cad_sha = if c.p.source.is_file() { crate::sha256::file_hex(&c.p.source).ok() } else { None };
    for (ci, es) in c.ep_specs.clone().into_iter().enumerate() {
        let ep = match model::load_episode_mapped(&es.file, &c.p, &es.link_map) {
            Ok(e) => e,
            Err(e) => {
                c.warn(format!("episode {}: {e}", es.file.display()));
                continue;
            }
        };
        let label = es.label.clone().unwrap_or_else(|| if ep.label.is_empty() { es.file.file_stem().unwrap().to_string_lossy().to_string() } else { ep.label.clone() });
        let stem = es.file.file_stem().unwrap().to_string_lossy().to_string();
        // The episode must have been recorded on this CAD: refuse it otherwise.
        if c.cfg.check_episode_cad.unwrap_or(true) {
            let (status, summary) = match (&ep.cad_sha, &cad_sha) {
                (Some(d), Some(a)) if crate::sha256::matches(d, a) => (Status::Pass, format!("recorded on {} = {}", d, &a[..12])),
                (Some(d), Some(a)) => (Status::Fail, format!("recorded on CAD {d}, project file {} is {a}: episode refused", c.p.source.display())),
                (Some(d), None) => (Status::Fail, format!("recorded on CAD {d}, project source {} is not a file to hash: episode refused", c.p.source.display())),
                (None, _) => (Status::Warn, "the episode does not say which CAD it was recorded on".to_string()),
            };
            let refused = status == Status::Fail;
            c.rep.checks.push(CheckResult {
                id: format!("episode_cad:{stem}"),
                name: format!("Episode CAD, {label}"),
                status,
                summary: summary.clone(),
                metrics: json!({"declared": ep.cad_sha, "actual": cad_sha}),
                items: vec![],
            });
            if refused {
                c.warn(format!("episode {stem} refused: {summary}"));
                continue;
            }
        }
        let (mut r, frames) = checks::contact_truth(&c.p, &ep, &soft_list(c), es.gap_tol_mm.unwrap_or(0.5));
        r.id = format!("contact_truth:{}", es.file.file_stem().unwrap().to_string_lossy());
        r.name = format!("Contact truth, {label}");
        let ok = r.status != Status::Fail;
        c.rep.checks.push(r);
        out.push(EpData { ci, ep, label, frames, ok });
    }
    out
}

fn episodes_sheets(c: &mut Ctx) {
    if c.ep_specs.is_empty() {
        return;
    }
    let eps = if c.rep.checks.iter().any(|k| k.id.starts_with("contact_truth:")) { reload_episodes_no_check(c) } else { load_episodes(c) };
    for (ei, ed) in eps.iter().enumerate() {
        let es = &c.ep_specs[ed.ci];
        let ep = &ed.ep;
        let tc = ep.t_contact.or_else(|| ep.frames.iter().find(|f| f.contact).map(|f| f.t));
        let vl: Vec<(f64, String)> = tc.map(|t| vec![(t * 1000.0, "first contact".to_string())]).unwrap_or_default();
        let ms = |t: f64| t * 1000.0;
        // Joint angles: the 6 joints with the widest travel.
        let mut travel: Vec<(String, f64)> = c.p.joints.iter().filter(|j| j.coupled.is_none()).map(|j| {
            let v: Vec<f64> = ep.frames.iter().map(|f| f.q.get(&j.name).copied().unwrap_or(0.0)).collect();
            let (lo, hi) = v.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |a, x| (a.0.min(*x), a.1.max(*x)));
            (j.name.clone(), hi - lo)
        }).collect();
        travel.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap());
        let jser: Vec<Series> = travel.iter().take(6).enumerate().map(|(k, (n, _))| Series::new(n, ep.frames.iter().map(|f| (ms(f.t), f.q.get(n).copied().unwrap_or(0.0))).collect()).color(chart::palette(k))).collect();
        let jc = LineChart { title: "Joint angles (widest travel)".into(), x_label: "time ms".into(), y_label: "deg".into(), series: jser, vlines: vl.clone(), legend: true, ..Default::default() };
        // Contact truth: gap per frame, with the allowed band.
        let gap = Series::new("prop gap to nearest surface", ed.frames.iter().map(|f| (ms(f.t), f.gap_mm)).collect()).color(c.accent);
        let allow = Series::new("allowed penetration", ed.frames.iter().map(|f| (ms(f.t), -f.allowed_pen_mm)).collect()).color(Rgba::grey(0.4)).dashed();
        let gy = {
            let lo = ed.frames.iter().map(|f| f.gap_mm).fold(0.0, f64::min).min(-2.0);
            Some((lo, 10.0f64.max(lo + 4.0)))
        };
        let gc = LineChart { title: "Contact truth: prop surface to nearest part surface".into(), x_label: "time ms".into(), y_label: "gap mm (negative = penetration)".into(), series: vec![gap, allow], vlines: vl.clone(), y_range: gy, legend: true, ..Default::default() };
        // Aperture between two links (when configured) and prop speed.
        let mut ac_series = Vec::new();
        if es.aperture_links.len() == 2 {
            let (la, lb) = (&es.aperture_links[0], &es.aperture_links[1]);
            let pts: Vec<(f64, f64)> = ep.frames.iter().map(|f| {
                let t = c.p.fk(&f.q);
                let at = |l: &String| f.links.get(l).copied().or_else(|| t.get(l).copied()).map(|m| m.trans()).unwrap_or(V3::ZERO);
                let (pa, pb) = (at(la), at(lb));
                (ms(f.t), (pa - pb).len())
            }).collect();
            ac_series.push(Series::new(&format!("aperture {la} to {lb} frames"), pts).color(chart::palette(0)));
            if ep.prop_radius_mm > 0.0 {
                ac_series.push(Series::new("prop diameter", ep.frames.iter().map(|f| (ms(f.t), 2.0 * ep.prop_radius_mm)).collect()).color(Rgba::grey(0.4)).dashed());
            }
        }
        let mut speed = Vec::new();
        for w in ep.frames.windows(2) {
            if let (Some(a), Some(b)) = (w[0].prop, w[1].prop) {
                let dt = (w[1].t - w[0].t).max(1e-9);
                speed.push((ms(w[1].t), (b.trans() - a.trans()).len() / dt / 1000.0));
            }
        }
        let sc = LineChart { title: "Prop speed".into(), x_label: "time ms".into(), y_label: "m/s".into(), series: vec![Series::new("speed", speed).color(chart::palette(1))], vlines: vl.clone(), ..Default::default() };
        let ac = LineChart { title: "Grip aperture".into(), x_label: "time ms".into(), y_label: "mm".into(), series: ac_series, vlines: vl.clone(), legend: true, ..Default::default() };
        // Named series recorded per frame (tendon tensions, forces...).
        let keys: BTreeSet<String> = ep.frames.iter().flat_map(|f| f.series.keys().cloned()).collect();
        let want: Vec<String> = if es.series.is_empty() { keys.into_iter().filter(|k| k.contains('.')).take(12).collect() } else { es.series.clone() };
        let nser: Vec<Series> = want.iter().enumerate().map(|(k, key)| Series::new(key, ep.frames.iter().filter_map(|f| f.series.get(key).map(|v| (ms(f.t), *v))).collect()).color(chart::palette(k))).filter(|s| !s.points.is_empty()).collect();
        let forces: Vec<(f64, f64)> = ep.frames.iter().map(|f| (ms(f.t), f.contacts.iter().map(|k| k.force).sum::<f64>())).collect();
        let has_forces = ep.frames.iter().any(|f| !f.contacts.is_empty());
        let mut cv = c.new_content();
        let a = c.area.inset(4.0);
        let cw = (a.w - 8.0) / 3.0;
        let chh = (a.h - 8.0 - 30.0) / 2.0;
        let cell = |i: usize| Rect::new(a.x + (cw + 4.0) * (i % 3) as f64, a.y + (chh + 4.0) * (i / 3) as f64, cw, chh);
        jc.draw(&mut cv, cell(0));
        gc.draw(&mut cv, cell(1));
        sc.draw(&mut cv, cell(2));
        if !ac.series.is_empty() {
            ac.draw(&mut cv, cell(3));
        } else {
            sheet::note(&mut cv, cell(3).x, cell(3).y + 5.0, cw, "Grip aperture: set episodes[].aperture_links to two link names to plot it.", 2.2);
        }
        if !nser.is_empty() {
            LineChart { title: "Recorded series".into(), x_label: "time ms".into(), y_label: "value".into(), series: nser, vlines: vl.clone(), legend: true, ..Default::default() }.draw(&mut cv, cell(4));
        } else {
            sheet::note(&mut cv, cell(4).x, cell(4).y + 5.0, cw, "No named series recorded per frame in this episode (for example tendon tensions).", 2.2);
        }
        if has_forces {
            LineChart { title: "Total contact force".into(), x_label: "time ms".into(), y_label: "N".into(), series: vec![Series::new("sum of contact forces", forces).color(c.accent)], vlines: vl.clone(), ..Default::default() }.draw(&mut cv, cell(5));
        } else {
            sheet::note(&mut cv, cell(5).x, cell(5).y + 5.0, cw, "No per-contact forces recorded in this episode.", 2.2);
        }
        // Outcome numbers (flattened scalars).
        let mut orow = Vec::new();
        if let Some(o) = ep.raw.get("outcome") {
            flatten("", o, &mut orow);
        }
        let ty = a.y + 2.0 * (chh + 4.0);
        let bad = ed.frames.iter().filter(|f| !f.ok).count();
        cv.text(a.x, ty + 3.0, &format!("{}: {} frames, dt {:.1} ms, prop {} r {:.1} mm. Contact truth {}: {} frames out of bounds.", ed.label, ep.frames.len(), ep.dt * 1000.0, ep.prop_kind, ep.prop_radius_mm, if ed.ok { "PASS" } else { "FAIL" }, bad), &TextStyle::new(2.6).bold());
        let mut txt = orow.iter().take(24).map(|(k, v)| format!("{k} {v}")).collect::<Vec<_>>().join("; ");
        if let Some(fl) = outcome_failure(ep) {
            txt = format!("{fl}. {txt}");
        }
        if let Some(b) = &c.cfg.film_banner {
            txt = format!("{b}. {txt}");
        }
        sheet::note(&mut cv, a.x, ty + 6.0, a.w, &txt, 2.0);
        c.add_page(&format!("episode_{ei}"), &format!("Episode: {}", ed.label), "NTS", cv);
        let path = c.out.join(format!("episode_{ei}_contact.json"));
        let _ = std::fs::write(&path, serde_json::to_string_pretty(&ed.frames).unwrap_or_default());
        c.file(&path, "data", &format!("per-frame contact truth, {}", ed.label));
    }
}

fn reload_episodes_no_check(c: &mut Ctx) -> Vec<EpData> {
    // Episodes were loaded and checked by the photo stage; reload with the stored results,
    // leaving out the ones refused there.
    let mut out = Vec::new();
    for (ci, es) in c.ep_specs.clone().into_iter().enumerate() {
        let stem = es.file.file_stem().unwrap().to_string_lossy().to_string();
        if c.rep.checks.iter().any(|k| k.id == format!("episode_cad:{stem}") && k.status == Status::Fail) {
            continue;
        }
        let Ok(ep) = model::load_episode_mapped(&es.file, &c.p, &es.link_map) else { continue };
        let (_, frames) = checks::contact_truth(&c.p, &ep, &soft_list(c), es.gap_tol_mm.unwrap_or(0.5));
        let id = format!("contact_truth:{stem}");
        let ok = c.rep.checks.iter().find(|k| k.id == id).map(|k| k.status != Status::Fail).unwrap_or(true);
        let label = es.label.clone().unwrap_or_else(|| ep.label.clone());
        out.push(EpData { ci, ep, label, frames, ok });
    }
    out
}

fn flatten(prefix: &str, v: &Value, out: &mut Vec<(String, String)>) {
    match v {
        Value::Object(o) => {
            for (k, x) in o {
                flatten(&if prefix.is_empty() { k.clone() } else { format!("{prefix}.{k}") }, x, out);
            }
        }
        Value::Number(n) => out.push((prefix.into(), format!("{:.3}", n.as_f64().unwrap_or(0.0)).trim_end_matches('0').trim_end_matches('.').to_string())),
        Value::Bool(b) => out.push((prefix.into(), b.to_string())),
        Value::String(s) if s.len() < 40 => out.push((prefix.into(), s.clone())),
        _ => {}
    }
}

// ---------------------------------------------------------------- photoreal

fn photo_set(c: &mut Ctx) {
    let pdir = c.out.join("photo");
    let _ = std::fs::create_dir_all(&pdir);
    let spec = c.cfg.photo.clone();
    if photo::find_blender(&spec).is_none() {
        c.warn("photoreal set skipped: Blender not found (set $BLENDER or photo.blender)".into());
        return;
    }
    let job = photo::PhotoJob { project: &c.p, spec: &spec, out_dir: pdir.clone(), preview: c.cfg.preview() };
    // Stills.
    let mut reqs: Vec<photo::StillRequest> = Vec::new();
    let stills = if spec.stills.is_empty() {
        vec![crate::config::StillSpec { name: "hero".into(), dir: [0.8, -1.0, 0.6], ..Default::default() }]
    } else {
        spec.stills.clone()
    };
    let (dw, dh) = if c.cfg.preview() { (960, 540) } else { (spec.width.unwrap_or(3840), spec.height.unwrap_or(2160)) };
    for s in &stills {
        let pose = s.pose.as_deref().map(|n| c.p.pose(n)).unwrap_or_default();
        let mats = c.p.part_matrices(&pose, &M4::IDENTITY);
        let (w, h) = if c.cfg.preview() { (s.width.unwrap_or(dw) / 4 * 1, s.height.unwrap_or(dh) / 4) } else { (s.width.unwrap_or(dw), s.height.unwrap_or(dh)) };
        let (w, h) = if c.cfg.preview() { (w.max(480), h.max(270)) } else { (w, h) };
        let frame = s.frame.clone();
        let up = s.up.map(|u| V3::from_slice(&u)).unwrap_or(V3::Z);
        let cam = photo::auto_camera(&c.p, &mats, &c.vis, &frame, V3::from_slice(&s.dir).norm(), up, s.lens_mm.unwrap_or(85.0), w as f64 / h as f64, s.margin.unwrap_or(1.12));
        reqs.push((s.name.clone(), pose, cam, (w, h), s.fstop));
    }
    match photo::render_stills(&job, &reqs) {
        Ok(files) => {
            for (f, r) in files.iter().zip(&reqs) {
                c.stills.push((r.0.clone(), f.clone()));
            }
        }
        Err(e) => c.rep.errors.push(format!("photoreal stills: {e}")),
    }
    for (n, f) in c.stills.clone() {
        c.file(&f, "photo", &n);
    }
    // Episodes: contact truth gates every film and freeze-frame.
    let eps = load_episodes(c);
    let job = photo::PhotoJob { project: &c.p, spec: &spec, out_dir: pdir.clone(), preview: c.cfg.preview() };
    let mut new_files: Vec<(PathBuf, String, String)> = Vec::new();
    let mut errors = Vec::new();
    for ed in eps.iter() {
        let es = &c.ep_specs[ed.ci];
        if !es.film {
            continue;
        }
        let stem = es.file.file_stem().unwrap().to_string_lossy().to_string();
        let ep = &ed.ep;
        let tc = ep.t_contact.or_else(|| ep.frames.iter().find(|f| f.contact).map(|f| f.t)).unwrap_or(ep.frames.last().map(|f| f.t).unwrap_or(0.0) * 0.5);
        let t_end = es.after_contact_s.map(|d| (tc + d).min(ep.frames.last().unwrap().t)).unwrap_or(ep.frames.last().unwrap().t);
        let slow = es.slow.unwrap_or(1.0);
        let fps = 30.0;
        let t0 = (tc - 0.35).max(ep.frames[0].t);
        let samples = photo::resample_range(ep, fps, slow, t0, t_end);
        let frames = photo::film_frames(&c.p, ep, &samples);
        let (fw, fh) = if c.cfg.preview() { (640.0, 360.0) } else { (spec.width.unwrap_or(1920) as f64, spec.height.unwrap_or(1080) as f64) };
        // Contact truth gates the film on the frames it shows (interpolated states): any shown
        // frame with the prop sunk past an allowance blocks the film and its freeze-frame.
        let recorded_bad = ed.frames.iter().filter(|f| !f.ok).count();
        let shown: Vec<(&[M4], Option<M4>)> = frames.iter().map(|f| (f.mats.as_slice(), f.prop)).collect();
        let shown_bad: Vec<(f64, String, f64)> = checks::prop_frames_truth(&c.p, &shown, ep.prop_radius_mm, &soft_list(c))
            .into_iter()
            .zip(&frames)
            .filter_map(|(b, f)| b.map(|(p, d)| (f.t, p, d)))
            .collect();
        if let Some(w) = shown_bad.iter().max_by(|a, b| a.2.partial_cmp(&b.2).unwrap()) {
            c.rep.warnings.push(format!(
                "film {stem} not rendered: contact truth fails on {} of its {} frames (worst {} sunk {:.2} mm at {:.0} ms); {} recorded frames out of bounds in all",
                shown_bad.len(), frames.len(), w.1, w.2, w.0 * 1000.0, recorded_bad
            ));
            continue;
        }
        let truth_line = if recorded_bad == 0 {
            "Contact truth: every recorded frame within bounds".to_string()
        } else {
            format!("Contact truth: {recorded_bad} of {} recorded frames out of bounds, none of them shown", ep.frames.len())
        };
        if recorded_bad > 0 {
            c.rep.warnings.push(format!("film {stem}: {recorded_bad} recorded frames out of contact truth bounds fall between the frames the film shows; none shown"));
        }
        let cams = photo::film_cameras(&c.p, ep, &frames, fps, 50.0, fw / fh, &spec.frame_parts);
        // Freeze-frame still near the hold.
        let ts = es.still_t.unwrap_or(tc + 0.15);
        let fi = frames.iter().enumerate().min_by(|a, b| (a.1.t - ts).abs().partial_cmp(&(b.1.t - ts).abs()).unwrap()).map(|x| x.0).unwrap_or(0);
        let mats_f = &frames[fi].mats;
        let pts_cam = photo::auto_camera(&c.p, mats_f, &c.vis, &spec.frame_parts, (cams[fi].eye() - cams[fi].target()).norm(), V3::Z, 85.0, 16.0 / 9.0, 1.25);
        match photo::render_episode_stills(&job, ep, &[(format!("{stem}_freeze"), frames[fi].clone(), pts_cam, Some(4.0))]) {
            Ok(f) => {
                for x in f {
                    new_files.push((x, "photo".into(), format!("{} freeze-frame at {:.0} ms", ed.label, frames[fi].t * 1000.0)));
                }
            }
            Err(e) => errors.push(format!("freeze-frame {stem}: {e}")),
        }
        let mp4 = pdir.join(format!("{stem}.mp4"));
        let overlay = film_overlay(c, ed, &frames, &cams, tc, slow, (fw as u32, fh as u32));
        let card = if c.cfg.title_card.is_empty() { None } else { Some(title_card_image(c, ed, slow, &truth_line, (fw as u32, fh as u32))) };
        let card_n = (c.cfg.title_card_s.unwrap_or(2.5) * fps).round() as usize;
        match photo::render_episode_film(&job, ep, &frames, &cams, fps, &overlay, card.as_ref().map(|i| (i, card_n)), &mp4) {
            Ok(f) => new_files.push((f, "film".into(), format!("{} ({}x slow motion, overlays)", ed.label, slow))),
            Err(e) => errors.push(format!("film {stem}: {e}")),
        }
    }
    if c.ep_specs.iter().all(|e| !e.film) && spec.turntable.unwrap_or(false) {
        let mp4 = pdir.join("turntable.mp4");
        match photo::render_turntable(&job, &c.vpose, if c.cfg.preview() { 48 } else { 240 }, &mp4) {
            Ok(f) => new_files.push((f, "film".into(), "turntable".into())),
            Err(e) => errors.push(format!("turntable: {e}")),
        }
    }
    for (f, k, t) in new_files {
        if k == "photo" {
            c.stills.push((t.clone(), f.clone()));
        }
        c.file(&f, &k, &t);
    }
    c.rep.errors.extend(errors);
}

/// "FAILURE: <cause>" when the episode says it failed.
fn outcome_failure(ep: &Episode) -> Option<String> {
    match ep.success {
        Some(false) => Some(match &ep.cause {
            Some(c) if !c.is_empty() => format!("FAILURE: {c}"),
            _ => "FAILURE".to_string(),
        }),
        _ => None,
    }
}

/// The title card before an episode film: the config's lines, the episode label and outcome.
fn title_card_image(c: &Ctx, ed: &EpData, slow: f64, truth: &str, size: (u32, u32)) -> Image {
    let dpi = 96.0 * size.0 as f64 / 1920.0;
    let mm = 25.4 / dpi;
    let (w, h) = (size.0 as f64 * mm, size.1 as f64 * mm);
    let mut cv = Canvas::new(w, h);
    cv.rect(0.0, 0.0, w, h, Some(Rgba::grey(0.06)), None);
    let s = 7.0;
    let mut y = h * 0.32;
    let title = c.cfg.title.clone().unwrap_or_else(|| c.p.name.clone());
    cv.text(w / 2.0, y, &title, &TextStyle::new(s * 1.6).bold().centre().color(Rgba::grey(0.95)));
    y += s * 2.6;
    cv.text(w / 2.0, y, &format!("{}   {}x slow motion", ed.label, slow), &TextStyle::new(s).centre().color(Rgba::grey(0.8)));
    y += s * 1.8;
    let (txt, col) = match outcome_failure(&ed.ep) {
        Some(f) => (f, Rgba::rgb(0.95, 0.3, 0.25)),
        None if ed.ep.success == Some(true) => ("CATCH HELD".to_string(), c.accent),
        None => (String::new(), Rgba::grey(0.8)),
    };
    if !txt.is_empty() {
        cv.text(w / 2.0, y, &txt, &TextStyle::new(s).bold().centre().color(col));
        y += s * 2.2;
    }
    for l in &c.cfg.title_card {
        cv.text(w / 2.0, y, l, &TextStyle::new(s * 0.8).centre().color(Rgba::rgb(1.0, 0.78, 0.2)));
        y += s * 1.4;
    }
    if !truth.is_empty() {
        y += s * 0.6;
        cv.text(w / 2.0, y, truth, &TextStyle::new(s * 0.75).centre().color(Rgba::grey(0.75)));
    }
    match cv.render(dpi, false) {
        Ok(img) => {
            if img.w == size.0 && img.h == size.1 {
                img.flatten([15, 15, 15])
            } else {
                let mut out = Image::new(size.0, size.1, [15, 15, 15, 255]);
                out.over(&img, 0, 0, 1.0);
                out
            }
        }
        Err(_) => Image::new(size.0, size.1, [15, 15, 15, 255]),
    }
}

/// The film overlay: time, phase, contact truth bar, recorded series with a cursor, contact
/// force arrows. Drawn with the canvas on each Blender frame.
fn film_overlay<'b>(c: &'b Ctx, ed: &'b EpData, frames: &'b [photo::FilmFrame], cams: &'b [Camera], tc: f64, slow: f64, size: (u32, u32)) -> impl Fn(usize, &mut Image) + Sync + 'b {
    let accent = c.accent;
    let label = ed.label.clone();
    let ep = &ed.ep;
    let truth = &ed.frames;
    let banner = c.cfg.film_banner.clone();
    let fail = outcome_failure(ep);
    let keys: Vec<String> = {
        let ks: BTreeSet<String> = ep.frames.iter().flat_map(|f| f.series.keys().cloned()).collect();
        let want = &c.ep_specs[ed.ci].series;
        if want.is_empty() { ks.into_iter().filter(|k| k.contains('.')).take(8).collect() } else { want.iter().filter(|k| ks.contains(*k)).take(12).cloned().collect() }
    };
    move |i: usize, img: &mut Image| {
        let dpi = 96.0 * img.w as f64 / 1920.0;
        let mm = 25.4 / dpi;
        let (w, h) = (img.w as f64 * mm, img.h as f64 * mm);
        let mut cv = Canvas::new(w, h);
        let fr = &frames[i];
        let white = Rgba::grey(0.92);
        let dim = Rgba::grey(0.62);
        let t_ms = (fr.t - tc) * 1000.0;
        let s = 4.2 * 1920.0 / img.w as f64 * (img.w as f64 / 1920.0);
        cv.text(8.0, 10.0, &label.to_uppercase(), &TextStyle::new(s).bold().color(white));
        cv.text(8.0, 10.0 + s * 1.5, &format!("t {:+.0} ms from first contact   {}x slow motion", t_ms, slow), &TextStyle::new(s * 0.8).color(dim));
        if let Some(fl) = &fail {
            cv.text(8.0, 10.0 + s * 3.0, fl, &TextStyle::new(s * 0.9).bold().color(Rgba::rgb(0.95, 0.3, 0.25)));
        }
        if let Some(b) = &banner {
            cv.text(w - 8.0, h - 8.0, b, &TextStyle::new(s * 0.7).bold().right().color(Rgba::rgb(1.0, 0.78, 0.2)));
        }
        // Contact truth for the nearest recorded frame.
        let k = truth.iter().enumerate().min_by(|a, b| (a.1.t - fr.t).abs().partial_cmp(&(b.1.t - fr.t).abs()).unwrap()).map(|x| x.0);
        if let Some(k) = k {
            let f = &truth[k];
            let txt = format!("gap {:+.2} mm to {} (allowed {:.1} mm)  {}", f.gap_mm, f.nearest_part, f.allowed_pen_mm, if f.contact { "CONTACT" } else { "free flight" });
            cv.text(8.0, h - 8.0, &txt, &TextStyle::new(s * 0.75).color(if f.contact { accent } else { dim }));
        }
        // Recorded series as bars at the right.
        let ef = ep.frames.iter().enumerate().min_by(|a, b| (a.1.t - fr.t).abs().partial_cmp(&(b.1.t - fr.t).abs()).unwrap()).map(|x| x.0).unwrap_or(0);
        let maxv: f64 = keys.iter().map(|kk| ep.frames.iter().filter_map(|f| f.series.get(kk)).fold(0.0f64, |a, v| a.max(v.abs()))).fold(1e-9, f64::max);
        for (j, kk) in keys.iter().enumerate() {
            let v = ep.frames[ef].series.get(kk).copied().unwrap_or(0.0);
            let y = 12.0 + j as f64 * s * 1.4;
            let bw = 40.0 * mm / mm;
            cv.text(w - bw - 12.0, y, kk, &TextStyle::new(s * 0.65).right().color(dim));
            cv.rect(w - bw - 10.0, y - s * 0.6, bw, s * 0.7, Some(Rgba::grey(0.2).alpha(0.6)), None);
            cv.rect(w - bw - 10.0, y - s * 0.6, bw * (v.abs() / maxv).min(1.0), s * 0.7, Some(chart::palette(j)), None);
            cv.text(w - 8.0, y, &format!("{v:.1}"), &TextStyle::new(s * 0.65).right().color(white));
        }
        // Contact force arrows (projected), 2 mm of screen per newton.
        for ck in &ep.frames[ef].contacts {
            let (x0, y0, _) = cams[i].project(ck.p, size.0, size.1);
            let (x1, y1, _) = cams[i].project(ck.p + ck.n * (ck.force * 4.0), size.0, size.1);
            let sx = img.w as f64 / size.0 as f64 * mm;
            cv.arrow((x0 * sx, y0 * sx), (x1 * sx, y1 * sx), &Stroke::new(0.5 * s / 4.2, accent));
        }
        if let Ok(o) = cv.render(dpi, true) {
            img.over(&o, 0, 0, 1.0);
        }
    }
}

fn photo_sheet(c: &mut Ctx) {
    if c.stills.is_empty() {
        return;
    }
    let mut cv = c.new_content();
    let a = c.area.inset(4.0);
    let n = c.stills.len();
    let cols = if n <= 2 { n } else { 2 };
    let rws = n.div_ceil(cols.max(1));
    let cw = (a.w - 6.0 * (cols as f64 - 1.0)) / cols as f64;
    let chh = (a.h - 6.0 * (rws as f64 - 1.0)) / rws as f64;
    for (k, (name, path)) in c.stills.clone().iter().enumerate() {
        let Ok(img) = Image::read_png(path) else { continue };
        let r = Rect::new(a.x + (cw + 6.0) * (k % cols) as f64, a.y + (chh + 6.0) * (k / cols) as f64, cw, chh - 6.0);
        // Keep the sheet light: photos downsampled to the sheet resolution.
        let scale = ((img.w as f64) / (r.w * c.dpi / 25.4)).floor().max(1.0) as u32;
        let img = img.downsample(scale);
        let got = cv.image_fit(r, &img);
        cv.text(got.x, got.bottom() + 4.0, name, &TextStyle::new(2.4));
    }
    c.add_page("photo", "Photoreal set", "NTS", cv);
}

// ---------------------------------------------------------------- cover, PDF, PNGs

fn cover(c: &Ctx, n_pages: usize) -> Canvas {
    let mut cv = c.new_content();
    let a = c.area.inset(8.0);
    let title = c.cfg.title.clone().unwrap_or_else(|| c.p.name.clone());
    cv.text(a.x, a.y + 12.0, &title, &TextStyle::new(9.0).bold());
    if let Some(s) = &c.cfg.subtitle {
        cv.text(a.x, a.y + 20.0, s, &TextStyle::new(4.0).color(Rgba::grey(0.35)));
    }
    let mass: f64 = c.masses.iter().map(|m| m.mass_used_g).sum();
    let counts: BTreeMap<&str, usize> = c.p.parts.iter().fold(BTreeMap::new(), |mut m, p| {
        *m.entry(p.class.label()).or_insert(0) += 1;
        m
    });
    let designs: BTreeSet<&String> = c.design.iter().collect();
    let facts = format!(
        "{} parts ({} designs): {}. {} links, {} joints, {} routed elements. Mass {:.0} g. {} triangles. Generated by viaform-report from {}.",
        c.p.parts.len(),
        designs.len(),
        counts.iter().map(|(k, v)| format!("{v} {k}")).collect::<Vec<_>>().join(", "),
        c.p.links.len(),
        c.p.joints.len(),
        c.p.paths.len(),
        mass,
        c.p.triangle_count(),
        c.p.source.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default()
    );
    let (left, right) = a.inset4(0.0, 28.0, 0.0, 0.0).split_x(0.5, 10.0);
    let mut y = left.y + sheet::note(&mut cv, left.x, left.y, left.w, &facts, 2.8) + 4.0;
    for n in &c.cfg.notes {
        y += sheet::note(&mut cv, left.x, y, left.w, n, 2.5) + 2.0;
    }
    cv.text(left.x, y + 4.0, "Checks", &TextStyle::new(3.4).bold());
    let rows: Vec<Vec<String>> = c.rep.checks.iter().map(|k| vec![k.name.clone(), status_word(k.status).into(), k.summary.clone()]).collect();
    let th = sheet::table(&mut cv, left.x, y + 7.0, left.w, &["Check", "Status", "Summary"], &rows, &[1.6, 0.6, 4.0], 2.2, c.accent);
    if !c.rep.errors.is_empty() {
        sheet::note(&mut cv, left.x, y + 10.0 + th, left.w, &format!("Errors: {}", c.rep.errors.join(" | ")), 2.2);
    }
    cv.text(right.x, right.y + 4.0, "Sheets", &TextStyle::new(3.4).bold());
    let srows: Vec<Vec<String>> = std::iter::once(vec!["1".to_string(), "Cover, checks, index".to_string(), "".into()])
        .chain(c.pages.iter().enumerate().map(|(i, p)| vec![(i + 2).to_string(), p.title.clone(), p.scale.clone()]))
        .collect();
    let _ = n_pages;
    sheet::table(&mut cv, right.x, right.y + 7.0, right.w, &["Sheet", "Title", "Scale"], &srows, &[0.5, 4.0, 0.7], if srows.len() > 40 { 1.8 } else { 2.2 }, c.accent);
    cv
}

fn finish(c: &mut Ctx) {
    let n = c.pages.len() + 1;
    let title = c.cfg.title.clone().unwrap_or_else(|| c.p.name.clone());
    let base = TitleBlock {
        title: title.clone(),
        subtitle: String::new(),
        drawing_no: c.cfg.drawing_no.clone().unwrap_or_else(|| format!("{}-DOSSIER", c.p.name.to_uppercase())),
        sheet: (1, n),
        scale: "NTS".into(),
        units: "mm".into(),
        project: c.cfg.subtitle.clone().map(|_| c.p.name.clone()).filter(|n| n != "cad").unwrap_or_else(|| title.clone()),
        revision: c.cfg.revision.clone().unwrap_or_else(|| "A".into()),
        date: c.cfg.date.clone().unwrap_or_default(),
        organisation: c.cfg.organisation.clone().unwrap_or_default(),
        part_numbers: vec![],
        notes: vec![],
    };
    let cov = cover(c, n);
    let mut all = vec![Page { name: "cover".into(), title: "Cover, checks, index".into(), scale: "NTS".into(), content: cov }];
    all.append(&mut c.pages);
    let sdir = c.out.join("sheets");
    let _ = std::fs::remove_dir_all(&sdir);
    let _ = std::fs::create_dir_all(&sdir);
    let mut pdf = Pdf::new(&title);
    let mut entries = Vec::new();
    let mut errors = Vec::new();
    let rendered: Vec<(Canvas, PathBuf, String, usize)> = all
        .into_iter()
        .enumerate()
        .map(|(i, pg)| {
            let tb = TitleBlock { subtitle: pg.title.clone(), sheet: (i + 1, n), scale: pg.scale.clone(), ..base.clone() };
            let (mut sh, _) = sheet::sheet(c.fmt, &tb, c.accent);
            sh.place(&pg.content, 0.0, 0.0, 1.0);
            let safe: String = pg.name.chars().map(|ch| if ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' { ch } else { '_' }).collect();
            let path = sdir.join(format!("{:02}_{}.png", i + 1, safe));
            (sh, path, pg.title, i + 1)
        })
        .collect();
    {
        use rayon::prelude::*;
        let dpi = if c.cfg.preview() { 110.0 } else { 220.0 };
        let res: Vec<Result<(), String>> = rendered.par_iter().map(|(sh, path, _, _)| sh.to_png(path, dpi)).collect();
        for r in res {
            if let Err(e) = r {
                errors.push(format!("sheet PNG: {e}"));
            }
        }
    }
    for (sh, path, t, i) in rendered {
        entries.push(FileEntry { path: path.strip_prefix(&c.out).unwrap_or(&path).to_string_lossy().to_string(), kind: "sheet".into(), title: t.clone(), sheet: Some(i) });
        pdf.add_page_titled(sh, &t);
    }
    let pdf_name = format!("{}-dossier.pdf", sanitize(&title));
    let pdf_path = c.out.join(&pdf_name);
    if let Err(e) = pdf.write(&pdf_path) {
        errors.push(format!("PDF: {e}"));
    }
    c.rep.files.push(FileEntry { path: pdf_name, kind: "pdf".into(), title: format!("{title} dossier ({n} sheets)"), sheet: None });
    c.rep.files.extend(entries);
    let cj = c.out.join("checks.json");
    let _ = std::fs::write(&cj, serde_json::to_string_pretty(&c.rep.checks).unwrap_or_default());
    c.file(&cj, "data", "every check with its items");
    if !c.masses.is_empty() {
        let mj = c.out.join("mass_properties.json");
        let _ = std::fs::write(&mj, serde_json::to_string_pretty(&c.masses).unwrap_or_default());
        c.file(&mj, "data", "mass properties per part");
    }
    c.rep.errors.extend(errors);
}

fn sanitize(s: &str) -> String {
    let t: String = s.chars().map(|ch| if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' { ch } else { '-' }).collect();
    let t = t.split('-').filter(|x| !x.is_empty()).collect::<Vec<_>>().join("-");
    if t.is_empty() { "project".into() } else { t }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn design_keys() {
        assert_eq!(design_key("screw_m3_12"), "screw_m3");
        assert_eq!(design_key("knot_pin_index_proximal_0"), "knot_pin_index_proximal");
        assert_eq!(design_key("palm"), "palm");
        assert_eq!(design_key("fan_1"), "fan");
    }
    #[test]
    fn scales() {
        assert_eq!(paper_scale(0.45), 0.4);
        assert_eq!(scale_label(0.4), "1:2.5");
        assert_eq!(paper_scale(1.2), 1.0);
    }
}
