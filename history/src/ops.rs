//! Day to day operations: commit, log, checkout, branches, tags, diff, common ancestor, merge.

use std::collections::{BTreeMap, BTreeSet, BinaryHeap, VecDeque};

use serde::Serialize;

use crate::merge::{Conflict, Resolution, three_way};
use crate::object::{Commit, Object, Signature, Tree};
use crate::store::{HEADS, Head, TAGS, check_ref_name};
use crate::{Error, ObjectId, Result, Store};

/// Project files by path: what goes into a commit and what a checkout gives back.
pub type Snapshot = BTreeMap<String, Vec<u8>>;

/// The metadata of a commit about to be made.
#[derive(Clone, Debug)]
pub struct NewCommit {
    /// Who and when.
    pub author: Signature,
    /// What changed.
    pub message: String,
    /// The engine revision that wrote the files.
    pub engine_revision: String,
}

/// One commit of a log.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct LogEntry {
    /// Its id.
    pub id: ObjectId,
    /// Its content.
    pub commit: Commit,
}

/// What a checkout gives back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checkout {
    /// The commit checked out.
    pub commit: ObjectId,
    /// Where HEAD now points.
    pub head: Head,
    /// The project files at that commit.
    pub files: Snapshot,
}

/// A branch as listed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct BranchInfo {
    /// Short name (`main`, `feature/lid`).
    pub name: String,
    /// The commit it points at.
    pub commit: ObjectId,
    /// Whether HEAD is on it.
    pub current: bool,
}

/// How a file differs between two commits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum ChangeKind {
    /// Only in the newer commit.
    Added,
    /// Only in the older commit.
    Removed,
    /// In both, with different content.
    Modified,
}

/// One file of a diff, with the content hashes on each side.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Change {
    /// The file.
    pub path: String,
    /// What happened to it.
    pub kind: ChangeKind,
    /// Its blob in the older commit.
    pub old: Option<ObjectId>,
    /// Its blob in the newer commit.
    pub new: Option<ObjectId>,
}

/// The result of a merge.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MergeOutcome {
    /// Their commit is already part of mine: nothing to do.
    UpToDate,
    /// Mine was behind: HEAD moved forward to their commit, no merge commit made.
    FastForward(ObjectId),
    /// A merge commit was made (with two parents).
    Merged(ObjectId),
    /// Some files need a decision. Nothing was written: call [`Store::merge`] again with a
    /// resolution for each listed path.
    Conflicts(Vec<Conflict>),
}

impl Store {
    /// The commit HEAD points at, `None` on a branch with no commit yet.
    pub fn head_commit(&self) -> Result<Option<ObjectId>> {
        match self.head()? {
            Head::Branch(b) => self.read_ref(&format!("{HEADS}{b}")),
            Head::Detached(id) => Ok(Some(id)),
        }
    }

    /// Moves what HEAD points at (the current branch, or HEAD itself when detached) to `id`.
    fn advance_head(&self, id: &ObjectId) -> Result<()> {
        match self.head()? {
            Head::Branch(b) => self.write_ref(&format!("{HEADS}{b}"), id),
            Head::Detached(_) => self.write_head(&Head::Detached(*id)),
        }
    }

    /// Resolves `HEAD`, a branch, a tag, a full commit id or a unique id prefix of at least 6
    /// hex digits to a commit.
    pub fn resolve(&self, rev: &str) -> Result<ObjectId> {
        let not_found = || Error::NotFound(format!("revision {rev:?}"));
        if rev == "HEAD" {
            return self.head_commit()?.ok_or_else(|| Error::NotFound("a commit on HEAD (no commit yet)".into()));
        }
        if check_ref_name(rev).is_ok() {
            for prefix in [HEADS, TAGS] {
                if let Some(id) = self.read_ref(&format!("{prefix}{rev}"))? {
                    return Ok(id);
                }
            }
        }
        let id = if ObjectId::is_hex_id(rev) {
            rev.parse()?
        } else if rev.len() >= 6 && rev.bytes().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()) {
            let mut hits = self.object_ids()?.into_iter().filter(|id| id.to_hex().starts_with(rev));
            let first = hits.next().ok_or_else(not_found)?;
            if hits.next().is_some() {
                return Err(Error::Invalid(format!("revision {rev:?} is ambiguous")));
            }
            first
        } else {
            return Err(not_found());
        };
        self.commit_object(&id).map_err(|e| match e {
            Error::MissingObject(_) => not_found(),
            other => other,
        })?;
        Ok(id)
    }

    /// Stores blobs and a tree for `files` and returns the tree id.
    pub fn write_snapshot(&self, files: &Snapshot) -> Result<ObjectId> {
        let mut map = BTreeMap::new();
        for (path, bytes) in files {
            crate::object::check_path(path)?;
            map.insert(path.clone(), self.put(&Object::Blob(bytes.clone()))?);
        }
        self.write_tree(&map)
    }

    fn write_tree(&self, map: &BTreeMap<String, ObjectId>) -> Result<ObjectId> {
        self.put(&Object::Tree(Tree::from_map(map)?))
    }

    /// Commits `files` (the whole project, not a change list) on top of HEAD and moves the
    /// current branch to it. The first commit of a branch has no parent.
    pub fn commit(&self, files: &Snapshot, new: &NewCommit) -> Result<ObjectId> {
        let tree = self.write_snapshot(files)?;
        let parents = self.head_commit()?.into_iter().collect();
        self.write_commit(tree, parents, new)
    }

    fn write_commit(&self, tree: ObjectId, parents: Vec<ObjectId>, new: &NewCommit) -> Result<ObjectId> {
        let commit = Commit {
            tree,
            parents,
            author: new.author.clone(),
            message: new.message.clone(),
            engine_revision: new.engine_revision.clone(),
        };
        let id = self.put(&Object::Commit(commit))?;
        self.advance_head(&id)?;
        Ok(id)
    }

    /// The path to blob map of a commit.
    pub fn commit_tree(&self, commit: &ObjectId) -> Result<BTreeMap<String, ObjectId>> {
        let c = self.commit_object(commit)?;
        Ok(self.tree_object(&c.tree)?.to_map())
    }

    /// The project files of a revision, without moving HEAD.
    pub fn files(&self, rev: &str) -> Result<Snapshot> {
        let id = self.resolve(rev)?;
        self.files_of(&id)
    }

    fn files_of(&self, commit: &ObjectId) -> Result<Snapshot> {
        self.commit_tree(commit)?.into_iter().map(|(path, blob)| Ok((path, self.blob(&blob)?))).collect()
    }

    /// The history reachable from `rev`, newest first (by date, then id), at most `limit`
    /// commits when given.
    pub fn log(&self, rev: &str, limit: Option<usize>) -> Result<Vec<LogEntry>> {
        let start = self.resolve(rev)?;
        let mut out = Vec::new();
        let mut seen = BTreeSet::from([start]);
        let mut queue = BinaryHeap::new();
        queue.push((self.commit_object(&start)?.author.time, start));
        while let Some((_, id)) = queue.pop() {
            if limit.is_some_and(|n| out.len() >= n) {
                break;
            }
            let commit = self.commit_object(&id)?;
            for p in &commit.parents {
                if seen.insert(*p) {
                    queue.push((self.commit_object(p)?.author.time, *p));
                }
            }
            out.push(LogEntry { id, commit });
        }
        Ok(out)
    }

    /// Checks out a branch (HEAD follows it) or a tag or commit (HEAD detached) and returns
    /// the project files there. Writing them back into the `.viaform` is the caller's job.
    pub fn checkout(&self, target: &str) -> Result<Checkout> {
        let branch = check_ref_name(target).ok().and_then(|_| self.read_ref(&format!("{HEADS}{target}")).transpose());
        let (commit, head) = match branch {
            Some(id) => (id?, Head::Branch(target.to_owned())),
            None => {
                let id = self.resolve(target)?;
                (id, Head::Detached(id))
            }
        };
        let files = self.files_of(&commit)?;
        self.write_head(&head)?;
        Ok(Checkout { commit, head, files })
    }

    // ---- branches ------------------------------------------------------------------------

    /// Creates a branch at `at` (a revision, HEAD when `None`). Does not move HEAD.
    pub fn create_branch(&self, name: &str, at: Option<&str>) -> Result<ObjectId> {
        check_ref_name(name)?;
        let full = format!("{HEADS}{name}");
        if self.read_ref(&full)?.is_some() {
            return Err(Error::AlreadyExists(format!("branch {name:?}")));
        }
        let id = self.resolve(at.unwrap_or("HEAD"))?;
        self.write_ref(&full, &id)?;
        Ok(id)
    }

    /// Every branch, sorted by name.
    pub fn branches(&self) -> Result<Vec<BranchInfo>> {
        let current = match self.head()? {
            Head::Branch(b) => Some(b),
            Head::Detached(_) => None,
        };
        Ok(self
            .refs()?
            .into_iter()
            .filter_map(|(full, commit)| {
                let name = full.strip_prefix(HEADS)?.to_owned();
                Some(BranchInfo { current: current.as_deref() == Some(name.as_str()), name, commit })
            })
            .collect())
    }

    /// Deletes a branch. The branch HEAD is on cannot be deleted. Its commits stay in the store.
    pub fn delete_branch(&self, name: &str) -> Result<()> {
        check_ref_name(name)?;
        if self.head()? == Head::Branch(name.to_owned()) {
            return Err(Error::Invalid(format!("branch {name:?} is checked out; switch first")));
        }
        if !self.delete_ref(&format!("{HEADS}{name}"))? {
            return Err(Error::NotFound(format!("branch {name:?}")));
        }
        Ok(())
    }

    /// Renames a branch, keeping HEAD on it if it was.
    pub fn rename_branch(&self, old: &str, new: &str) -> Result<()> {
        check_ref_name(old)?;
        check_ref_name(new)?;
        let id = self.read_ref(&format!("{HEADS}{old}"))?.ok_or_else(|| Error::NotFound(format!("branch {old:?}")))?;
        if old == new {
            return Ok(());
        }
        if self.read_ref(&format!("{HEADS}{new}"))?.is_some() {
            return Err(Error::AlreadyExists(format!("branch {new:?}")));
        }
        let was_current = self.head()? == Head::Branch(old.to_owned());
        self.delete_ref(&format!("{HEADS}{old}"))?;
        if let Err(e) = self.write_ref(&format!("{HEADS}{new}"), &id) {
            self.write_ref(&format!("{HEADS}{old}"), &id)?;
            return Err(e);
        }
        if was_current {
            self.write_head(&Head::Branch(new.to_owned()))?;
        }
        Ok(())
    }

    // ---- tags ----------------------------------------------------------------------------

    /// Tags a revision as a version (`v1.0`). A tag never moves: an existing name is refused.
    pub fn create_tag(&self, name: &str, rev: &str) -> Result<ObjectId> {
        check_ref_name(name)?;
        let full = format!("{TAGS}{name}");
        if self.read_ref(&full)?.is_some() {
            return Err(Error::AlreadyExists(format!("tag {name:?}")));
        }
        let id = self.resolve(rev)?;
        self.write_ref(&full, &id)?;
        Ok(id)
    }

    /// Every tag with its commit, sorted by name.
    pub fn tags(&self) -> Result<BTreeMap<String, ObjectId>> {
        Ok(self.refs()?.into_iter().filter_map(|(full, id)| Some((full.strip_prefix(TAGS)?.to_owned(), id))).collect())
    }

    /// Deletes a tag.
    pub fn delete_tag(&self, name: &str) -> Result<()> {
        check_ref_name(name)?;
        if !self.delete_ref(&format!("{TAGS}{name}"))? {
            return Err(Error::NotFound(format!("tag {name:?}")));
        }
        Ok(())
    }

    // ---- diff, ancestry, merge -----------------------------------------------------------

    /// The files that differ from `old` to `new`, sorted by path.
    pub fn diff(&self, old: &str, new: &str) -> Result<Vec<Change>> {
        let a = self.commit_tree(&self.resolve(old)?)?;
        let b = self.commit_tree(&self.resolve(new)?)?;
        Ok(diff_maps(&a, &b))
    }

    /// Every commit reachable from `start`, itself included.
    pub(crate) fn ancestors(&self, start: &ObjectId) -> Result<BTreeSet<ObjectId>> {
        let mut seen = BTreeSet::from([*start]);
        let mut queue = VecDeque::from([*start]);
        while let Some(id) = queue.pop_front() {
            for p in self.commit_object(&id)?.parents {
                if seen.insert(p) {
                    queue.push_back(p);
                }
            }
        }
        Ok(seen)
    }

    /// Whether `ancestor` is `descendant` or one of its ancestors.
    pub fn is_ancestor(&self, ancestor: &ObjectId, descendant: &ObjectId) -> Result<bool> {
        Ok(self.ancestors(descendant)?.contains(ancestor))
    }

    /// The best common ancestor of two revisions: a commit both reach that no other common
    /// commit descends from. When there are several (criss-cross merges) the newest is taken.
    /// `None` for unrelated histories.
    pub fn merge_base(&self, a: &str, b: &str) -> Result<Option<ObjectId>> {
        let (a, b) = (self.resolve(a)?, self.resolve(b)?);
        self.merge_base_of(&a, &b)
    }

    fn merge_base_of(&self, a: &ObjectId, b: &ObjectId) -> Result<Option<ObjectId>> {
        let anc_a = self.ancestors(a)?;
        let common: BTreeSet<ObjectId> = self.ancestors(b)?.intersection(&anc_a).copied().collect();
        // Remove every strict ancestor of a common commit: one walk from all their parents.
        let mut below = BTreeSet::new();
        let mut queue: VecDeque<ObjectId> = VecDeque::new();
        for c in &common {
            queue.extend(self.commit_object(c)?.parents);
        }
        while let Some(id) = queue.pop_front() {
            if below.insert(id) {
                queue.extend(self.commit_object(&id)?.parents);
            }
        }
        let mut best = None;
        for c in common.difference(&below) {
            let key = (self.commit_object(c)?.author.time, *c);
            if best.is_none_or(|b| key > b) {
                best = Some(key);
            }
        }
        Ok(best.map(|(_, id)| id))
    }

    /// Merges `theirs` (a revision) into HEAD.
    ///
    /// Files changed on one side only merge on their own. Files changed differently on both
    /// sides come back as [`MergeOutcome::Conflicts`] and nothing is written, unless
    /// `resolutions` settles every one of them ("keep mine" or "keep theirs"); then the merge
    /// commit is made. A resolution for a path that is not in conflict is an error.
    pub fn merge(
        &self,
        theirs: &str,
        new: &NewCommit,
        resolutions: &BTreeMap<String, Resolution>,
    ) -> Result<MergeOutcome> {
        let theirs = self.resolve(theirs)?;
        let Some(ours) = self.head_commit()? else {
            self.advance_head(&theirs)?;
            return Ok(MergeOutcome::FastForward(theirs));
        };
        if self.is_ancestor(&theirs, &ours)? {
            return Ok(MergeOutcome::UpToDate);
        }
        if self.is_ancestor(&ours, &theirs)? {
            self.advance_head(&theirs)?;
            return Ok(MergeOutcome::FastForward(theirs));
        }
        let base = match self.merge_base_of(&ours, &theirs)? {
            Some(b) => self.commit_tree(&b)?,
            None => BTreeMap::new(),
        };
        let mut plan = three_way(&base, &self.commit_tree(&ours)?, &self.commit_tree(&theirs)?);
        let in_conflict: BTreeSet<&str> = plan.conflicts.iter().map(|c| c.path.as_str()).collect();
        if let Some(stray) = resolutions.keys().find(|p| !in_conflict.contains(p.as_str())) {
            return Err(Error::Invalid(format!("{stray:?} is not in conflict in this merge")));
        }
        let open: Vec<Conflict> = plan.conflicts.iter().filter(|c| !resolutions.contains_key(&c.path)).cloned().collect();
        if !open.is_empty() {
            return Ok(MergeOutcome::Conflicts(open));
        }
        for c in std::mem::take(&mut plan.conflicts) {
            if let Some(blob) = c.pick(resolutions[&c.path]) {
                plan.merged.insert(c.path, blob);
            }
        }
        let tree = self.write_tree(&plan.merged)?;
        Ok(MergeOutcome::Merged(self.write_commit(tree, vec![ours, theirs], new)?))
    }
}

/// The files that differ from map `a` to map `b`, sorted by path.
pub fn diff_maps(a: &BTreeMap<String, ObjectId>, b: &BTreeMap<String, ObjectId>) -> Vec<Change> {
    let paths: BTreeSet<&String> = a.keys().chain(b.keys()).collect();
    paths
        .into_iter()
        .filter_map(|path| {
            let (old, new) = (a.get(path).copied(), b.get(path).copied());
            let kind = match (old, new) {
                (None, Some(_)) => ChangeKind::Added,
                (Some(_), None) => ChangeKind::Removed,
                (Some(x), Some(y)) if x != y => ChangeKind::Modified,
                _ => return None,
            };
            Some(Change { path: path.clone(), kind, old, new })
        })
        .collect()
}
