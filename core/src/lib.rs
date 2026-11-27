//! ViaForm's shared core, used by every front end (the Swift apps through the C bridge, the
//! Electron app through the Node addon).
//!
//! A [`Workspace`] holds the two engines side by side: a SolidCraft design (3D CAD) and a
//! viaform-pcb project (schematic and board). Everything that crosses between them lives here, so
//! both front ends behave as one product: the PCB file commands, the scene the 3D view draws,
//! the board to 3D link ([`link`]), generative design ([`generative`]) and the single `.viaform`
//! project file ([`project`]).

use serde_json::{Value, json};

pub mod asm;
pub mod commands;
pub mod flow;
pub mod generative;
pub mod link;
#[cfg(feature = "pcbcraft-migration")]
pub mod migrate;
pub mod project;
pub mod scene;

pub use solidcraft_engine;
pub use viaform_pcb;
pub use viaform_generative;

/// One open ViaForm project: the 3D design and the electronics, edited together.
#[derive(Default)]
pub struct Workspace {
    pub cad: solidcraft_engine::Session,
    pub pcb: viaform_pcb::Session,
    /// The bytes of an old `board.pcbcraft` the migration could not read, kept so a save writes
    /// them back and a later build can try again (only while the board stays empty).
    pub legacy_board: Option<Vec<u8>>,
}

impl Workspace {
    /// A workspace with an empty design and the PCB engine's sample board (the drone flight
    /// controller) when `sample` is set.
    pub fn new(sample: bool) -> Self {
        let pcb = if sample { viaform_pcb::Session::sample() } else { viaform_pcb::Session::default() };
        Self { cad: solidcraft_engine::Session::default(), pcb, legacy_board: None }
    }

    /// Runs one design command.
    pub fn cad_execute(&mut self, id: &str, params: &Value) -> Result<Value, String> {
        self.cad.execute(id, params).map_err(|e| e.to_string())
    }

    /// Runs one PCB command (the engine handles undo, redo and its file commands).
    pub fn pcb_execute(&mut self, id: &str, params: Value) -> Result<Value, String> {
        pcb_execute(&mut self.pcb, id, params)
    }

    /// Builds candidate `candidate` (else the study's best) of the generative study `spec` into
    /// the design, as one undo step ([`generative::build`]).
    pub fn generate(&mut self, spec: &Value, candidate: Option<usize>) -> Result<Value, String> {
        generative::build(&mut self.cad, spec, candidate)
    }

    /// The PCB project's revision: it moves on every change, undo and redo.
    pub fn pcb_revision(&self) -> u64 {
        self.pcb.revision
    }

    /// What a front end shows about the link: the revision the 3D board was built from, and
    /// whether the board changed since.
    pub fn link_state(&mut self) -> Value {
        let rev = self.pcb_revision();
        let linked = link::linked_revision(&mut self.cad, &self.pcb);
        json!({"linked_revision": linked, "revision": rev, "out_of_date": linked.is_some_and(|l| l != rev)})
    }
}

/// One viaform-pcb command on a session: the engine handles `undo`, `redo` and the file
/// commands (`file.open`, `file.save` as `.vfpcb`, `file.export_kicad`) itself.
pub fn pcb_execute(s: &mut viaform_pcb::Session, id: &str, p: Value) -> Result<Value, String> {
    s.call(id, &p).map_err(|e| e.message)
}
