//! ViaForm generative learning store (roadmap foundation F2, decisions P-D7, P-D8, P-D9).
//!
//! Generate, smooth, judge, store, learn:
//! - [`mirror`]: serialisable copies of the generative engine's brief, settings and result;
//! - [`judge`]: physical, manufacturing and aesthetic judges, composed so the aesthetic note
//!   weighs little and never rescues a part that fails physics or manufacturing;
//! - [`record`]: one generation as a versioned `viaform.learn/1` record, with its consent;
//! - [`notice`]: the collection notices, text on the client, id and hash on the wire;
//! - [`store`]: an append-only JSONL folder, with near-brief lookup and best generations;
//! - [`tune`]: the settings to try next, from the records, deterministic for a seed;
//! - [`export`]: the shareable fields of pooled records, for the shared model (cloud F4).

#![forbid(unsafe_code)]

pub mod export;
pub mod judge;
pub mod mirror;
pub mod notice;
pub mod record;
pub mod store;
pub mod tune;

pub use export::{ExportBatch, MAX_BATCH_RECORDS, SharedConsent, SharedRecord, batch, batches};
pub use judge::{Aesthetic, Category, Judge, JudgeNote, Panel, Verdict, Weights, compose};
pub use mirror::{Brief, MmaSettings, ResultSummary, Settings};
pub use notice::{MAX_NOTICE_ID_LEN, Notice};
pub use record::{Consent, Draft, GenerationRecord, Geometry, MeasureLink, SCHEMA, Smoothing};
pub use store::Store;
pub use tune::{Proposal, TuneOptions, propose};
