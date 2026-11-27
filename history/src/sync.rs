//! The exchange format the F4 cloud service carries: each side announces its refs, the
//! other computes what it lacks, and the objects travel in one pack.
//!
//! Pack bytes, the one format this crate and the cloud share (media type
//! `application/x-viaform-pack`, `cloud/internal/pack`, `cloud/API.md`):
//!
//! ```text
//! "viaform.history/1 pack\n"
//! u64 BE length, then the refs as JSON ({"refs/heads/main": "<id>", ...})
//! u64 BE object count, then for each object: u64 BE length, then its encoded bytes
//! 32 bytes: SHA-256 of everything above
//! ```
//!
//! The pack carries no object ids: an id is the SHA-256 of the object's bytes ([`ObjectId`]),
//! which both sides compute. The refs JSON is compact with sorted keys, so decoding and
//! re-encoding gives the same bytes on either side. The cloud does not apply a pushed pack's
//! refs (they move by compare-and-swap through its refs API) and sends fetched packs with no
//! refs; [`Store::receive_pack`] takes such a pack as objects only. `tests/cloud_interop.rs`
//! checks both directions against `cloud/testdata`.

use std::collections::{BTreeSet, VecDeque};

use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::object::Object;
use crate::store::{FORMAT, FORMAT_VERSION, HEADS, RefMap, TAGS, format_tag};
use crate::{Error, ObjectId, Result, Store};

/// Objects plus the refs that point into them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pack {
    /// The sender's refs (full names), applied by the receiver under [`Store::receive_pack`]'s rules.
    pub refs: RefMap,
    /// Encoded objects.
    pub objects: Vec<Vec<u8>>,
}

/// What happened to one ref on receipt.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum RefUpdate {
    /// The ref did not exist and was created.
    Created,
    /// The ref moved forward to the sender's commit.
    FastForwarded,
    /// The ref already pointed there.
    UpToDate,
    /// The local ref is ahead of the sender's: kept.
    Ahead,
    /// Both sides have commits the other lacks (or a tag differs): kept. The caller merges
    /// the sender's commit (now in the store) and sends the result back.
    Diverged,
}

/// The outcome of receiving a pack.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct ReceiveReport {
    /// Objects that were not in the store before.
    pub objects_added: usize,
    /// Each ref of the pack, with the sender's commit and what was done.
    pub refs: Vec<(String, ObjectId, RefUpdate)>,
}

impl Pack {
    /// Serializes the pack.
    pub fn encode(&self) -> Vec<u8> {
        let mut out = format!("{} pack\n", format_tag()).into_bytes();
        let refs = serde_json::to_vec(&self.refs).unwrap_or_default();
        out.extend_from_slice(&(refs.len() as u64).to_be_bytes());
        out.extend_from_slice(&refs);
        out.extend_from_slice(&(self.objects.len() as u64).to_be_bytes());
        for obj in &self.objects {
            out.extend_from_slice(&(obj.len() as u64).to_be_bytes());
            out.extend_from_slice(obj);
        }
        let sum = Sha256::digest(&out);
        out.extend_from_slice(&sum);
        out
    }

    /// Parses a pack, checking its format version and checksum. Objects are checked one by one
    /// when stored.
    pub fn decode(bytes: &[u8]) -> Result<Pack> {
        let not_pack = |why: &str| Error::NotAHistory(format!("not a history pack: {why}"));
        let nl = bytes.iter().position(|b| *b == b'\n').ok_or_else(|| not_pack("no header"))?;
        let header = std::str::from_utf8(&bytes[..nl]).map_err(|_| not_pack("header is not text"))?;
        let tag = header.strip_suffix(" pack").ok_or_else(|| not_pack("header"))?;
        let version = tag
            .strip_prefix(FORMAT)
            .and_then(|v| v.strip_prefix('/'))
            .and_then(|v| v.parse::<u64>().ok())
            .ok_or_else(|| not_pack("header"))?;
        if version > FORMAT_VERSION {
            return Err(Error::NewerFormat { found: tag.to_owned() });
        }
        if bytes.len() < nl + 1 + 32 {
            return Err(not_pack("truncated"));
        }
        let (body, sum) = bytes.split_at(bytes.len() - 32);
        if Sha256::digest(body).as_slice() != sum {
            return Err(not_pack("checksum mismatch (damaged in transit?)"));
        }
        let mut cursor = &body[nl + 1..];
        let mut take = |n: usize| -> Result<&[u8]> {
            if cursor.len() < n {
                return Err(not_pack("truncated"));
            }
            let (head, rest) = cursor.split_at(n);
            cursor = rest;
            Ok(head)
        };
        let len = u64::from_be_bytes(take(8)?.try_into().unwrap_or_default()) as usize;
        let refs: RefMap = serde_json::from_slice(take(len)?).map_err(|e| not_pack(&format!("refs: {e}")))?;
        let count = u64::from_be_bytes(take(8)?.try_into().unwrap_or_default());
        let mut objects = Vec::new();
        for _ in 0..count {
            let len = u64::from_be_bytes(take(8)?.try_into().unwrap_or_default()) as usize;
            objects.push(take(len)?.to_vec());
        }
        if !cursor.is_empty() {
            return Err(not_pack("trailing bytes"));
        }
        Ok(Pack { refs, objects })
    }
}

impl Store {
    /// Every object reachable from `tips` (commits, their trees and blobs, their parents).
    /// With `strict`, a missing object is an error; otherwise the walk skips it (used for the
    /// other side's tips, which this store may only partly know).
    pub fn reachable(&self, tips: impl IntoIterator<Item = ObjectId>, strict: bool) -> Result<BTreeSet<ObjectId>> {
        let mut seen = BTreeSet::new();
        let mut queue: VecDeque<ObjectId> = tips.into_iter().collect();
        while let Some(id) = queue.pop_front() {
            if seen.contains(&id) {
                continue;
            }
            let obj = match self.get(&id) {
                Ok(o) => o,
                Err(Error::MissingObject(_)) if !strict => continue,
                Err(e) => return Err(e),
            };
            seen.insert(id);
            match obj {
                Object::Blob(_) => {}
                Object::Tree(t) => queue.extend(t.entries.iter().map(|e| e.blob)),
                Object::Commit(c) => {
                    queue.push_back(c.tree);
                    queue.extend(c.parents);
                }
            }
        }
        Ok(seen)
    }

    /// The objects this store has that the other side lacks, given the other side's refs:
    /// everything reachable from my refs minus everything reachable from theirs (as far as I
    /// know their commits). Sorted by id.
    pub fn missing_for(&self, their_refs: &RefMap) -> Result<Vec<ObjectId>> {
        let mine = self.reachable(self.refs()?.into_values(), true)?;
        let theirs = self.reachable(their_refs.values().copied(), false)?;
        Ok(mine.difference(&theirs).copied().collect())
    }

    /// Builds the pack the other side needs: my refs and the objects it lacks.
    pub fn pack_for(&self, their_refs: &RefMap) -> Result<Pack> {
        let objects = self.missing_for(their_refs)?.iter().map(|id| self.get_raw(id)).collect::<Result<_>>()?;
        Ok(Pack { refs: self.refs()?, objects })
    }

    /// Stores a pack's objects (each checked) and applies its refs: a missing ref is created,
    /// a branch behind the sender's moves forward, anything else is kept and reported. Every
    /// ref's history must be complete in the store afterwards, or the refs are left untouched
    /// and an error names the missing object (already stored objects stay, harmlessly).
    pub fn receive_pack(&self, pack: &Pack) -> Result<ReceiveReport> {
        let mut report = ReceiveReport::default();
        for bytes in &pack.objects {
            let id = ObjectId::of(bytes);
            Object::parse(bytes).map_err(|reason| Error::Corrupt { id: id.to_hex(), reason })?;
            if !self.has(&id) {
                self.put_raw(bytes)?;
                report.objects_added += 1;
            }
        }
        for (name, id) in &pack.refs {
            if !(name.starts_with(HEADS) || name.starts_with(TAGS)) {
                return Err(Error::InvalidName(format!("{name:?} in pack")));
            }
            self.commit_object(id)?;
        }
        self.reachable(pack.refs.values().copied(), true)?;
        for (name, id) in &pack.refs {
            let update = match self.read_ref(name)? {
                None => {
                    self.write_ref(name, id)?;
                    RefUpdate::Created
                }
                Some(local) if local == *id => RefUpdate::UpToDate,
                Some(_) if name.starts_with(TAGS) => RefUpdate::Diverged,
                Some(local) if self.is_ancestor(&local, id)? => {
                    self.write_ref(name, id)?;
                    RefUpdate::FastForwarded
                }
                Some(local) if self.is_ancestor(id, &local)? => RefUpdate::Ahead,
                Some(_) => RefUpdate::Diverged,
            };
            report.refs.push((name.clone(), *id, update));
        }
        Ok(report)
    }
}
