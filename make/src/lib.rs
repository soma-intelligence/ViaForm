//! The manufacturing bundle of a ViaForm project: one folder (and optionally a zip) with STEP and
//! 3MF parts, board files, drawings, the bill of materials, the assembly guide, the checks that
//! ran first and a manifest that lets anyone rebuild the same bytes from the project copy inside.
//!
//! Nothing here places an order, opens a supplier cart or uploads anything.

pub mod board;
pub mod build;
pub mod bomout;
pub mod check;
pub mod drawings;
pub mod guide;
pub mod job;
pub mod manifest;
pub mod names;
pub mod parts;
pub mod print;
pub mod revisions;
pub mod settings;
pub mod source;
pub mod zipout;

pub use bomout::Coverage;
pub use build::{CANCELLED, Progress, Report, Request, Verify, build, check, default_out, verify};
pub use check::{Area, Check, Severity, Target, sort_checks};
pub use guide::Step;
pub use job::{JobPoll, MakeJob, MakeWorker, Mode};
pub use manifest::{FileEntry, Manifest, SourceRev, hash_tree, read_manifest, sha256_hex, write_manifest};
pub use names::{Names, safe_name};
pub use parts::{Orientation, Part, Process};
pub use settings::{Outputs, PartSettings, Settings};
pub use source::Source;
pub use zipout::zip_folder;
