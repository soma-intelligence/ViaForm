//! The bundle's source: the saved project opened on a workspace of its own, and everything read
//! from the file (assembly, BOM, drawings, pipeline, Make settings, the hash of every entry).

use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};

use viaform_core::Workspace;
use viaform_core::asm::model::Assembly;
use viaform_core::flow::Flow;
use viaform_drawing::Drawing;

use crate::manifest::sha256_hex;
use crate::settings::{self, Settings};

pub struct Source {
    pub path: PathBuf,
    /// The file name without `.viaform`.
    pub stem: String,
    pub ws: Workspace,
    pub assembly: Option<Assembly>,
    pub bom: Option<viaform_bom::Bom>,
    pub drawings: Vec<Drawing>,
    pub flow: Option<Flow>,
    pub settings: Settings,
    /// Every zip entry of the file and the SHA-256 of its uncompressed bytes.
    pub entries: BTreeMap<String, String>,
    /// The folder holding the project's renders and their `index.json`, when there is one.
    pub renders: Option<PathBuf>,
}

/// Held around every `viaform_core::project::open` and `save` in this process. The core names its
/// scratch folder after the process and the clock, which on macOS ticks in microseconds, so two
/// threads opening or saving in the same microsecond share the folder and one removes the
/// other's design file. Taking this lock keeps them apart.
pub fn project_lock() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

impl Source {
    /// Opens the saved project at `path`. `renders` is the renders folder, else the project's
    /// `<path>-data/renders` (`/a/Foo.viaform` keeps them in `/a/Foo.viaform-data/renders`) when
    /// it exists.
    pub fn open(path: &Path, renders: Option<&Path>) -> Result<Source, String> {
        let mut ws = Workspace::default();
        {
            let _held = project_lock();
            viaform_core::project::open(&mut ws, path)?;
        }
        let assembly = viaform_core::asm::store::read_from(path)?;
        let bom = viaform_bom::project::read_from(path)?;
        let drawings = viaform_drawing::store::read_all(path).map_err(|e| e.message)?;
        let flow = viaform_core::flow::persist::read_from(path)?;
        let settings = settings::read_from(path)?.unwrap_or_default();
        let entries = entry_hashes(path)?;
        let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "project".into());
        let renders = match renders {
            Some(r) => Some(r.to_path_buf()),
            None => {
                let mut data = path.as_os_str().to_owned();
                data.push("-data");
                let dir = PathBuf::from(data).join("renders");
                dir.is_dir().then_some(dir)
            }
        };
        Ok(Source { path: path.to_path_buf(), stem, ws, assembly, bom, drawings, flow, settings, entries, renders })
    }
}

/// Every entry name of the zip at `path` and the SHA-256 of its uncompressed bytes.
pub fn entry_hashes(path: &Path) -> Result<BTreeMap<String, String>, String> {
    let file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| format!("not a ViaForm project: {e}"))?;
    let mut out = BTreeMap::new();
    for i in 0..zip.len() {
        let mut e = zip.by_index(i).map_err(|e| e.to_string())?;
        if e.is_dir() {
            continue;
        }
        let name = e.name().map_err(|err| err.to_string())?.to_string();
        let mut v = Vec::new();
        e.read_to_end(&mut v).map_err(|e| format!("{name}: {e}"))?;
        out.insert(name, sha256_hex(&v));
    }
    Ok(out)
}
