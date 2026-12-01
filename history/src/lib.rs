//! ViaForm's local project history (foundation F3, decision P-D5: local first, like Git, works
//! offline; the F4 cloud service syncs these objects later).
//!
//! A [`Store`] is a folder of content-addressed objects: blobs (file contents), trees (a named
//! list of blobs, one project snapshot) and commits (tree, parents, author, date, message,
//! engine revision), plus refs (branches, tags) and HEAD. On top: commit, log, checkout,
//! branches, tags, file level diff, common ancestor, three-way file merge with "keep mine /
//! keep theirs", and a [`Pack`] format with [`Store::missing_for`] for sync.
//!
//! The on-disk format is `viaform.history/1`; a newer one is refused with a clear message.

#![forbid(unsafe_code)]

mod error;
mod id;
pub mod merge;
pub mod object;
mod ops;
mod store;
pub mod sync;

pub use error::{Error, Result};
pub use id::ObjectId;
pub use merge::{Conflict, ConflictKind, MergePlan, Resolution, Side, three_way};
pub use object::{Commit, Kind, Object, Signature, Tree, TreeEntry};
pub use ops::{BranchInfo, Change, ChangeKind, Checkout, LogEntry, MergeOutcome, NewCommit, Snapshot, diff_maps};
pub use store::{FORMAT, FORMAT_VERSION, HEADS, Head, Problem, RefMap, Store, TAGS, check_ref_name, format_tag};
pub use sync::{Pack, ReceiveReport, RefUpdate};
