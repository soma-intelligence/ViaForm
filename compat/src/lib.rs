//! Versions and compatibility graph: the item model, the interface contracts and the
//! canonical fingerprints every later stage (extractors, comparators, timelines) builds on.

pub mod canon;
pub mod compare;
pub mod entries;
pub mod fw;
pub mod graph;
pub mod manual;
pub mod model;

pub use entries::Entries;
pub use model::{Contract, Evidence, Interface, Item, ItemKind, ItemState, Outcome, Role, Use};
