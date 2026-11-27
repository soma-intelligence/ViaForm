//! Three-way merge at the level of files: a file changed on one side only takes that side, a
//! file changed the same way on both sides is kept, and a file changed differently on both
//! sides is a conflict the person settles with "keep mine" or "keep theirs".

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

use crate::ObjectId;

/// Which side of a merge.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum Side {
    /// The branch being merged into (HEAD): "mine".
    Ours,
    /// The branch being merged in: "theirs".
    Theirs,
}

/// How a conflicting file is settled.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum Resolution {
    /// Keep my version (which may be "deleted").
    KeepMine,
    /// Keep their version (which may be "deleted").
    KeepTheirs,
}

/// What kind of conflict a file is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum ConflictKind {
    /// Both sides changed the file, differently.
    BothModified,
    /// The file did not exist at the base and both sides added it, differently.
    BothAdded,
    /// One side changed the file, the other deleted it. The field names the side that deleted.
    ModifiedAndDeleted {
        /// The side that deleted the file.
        deleted_by: Side,
    },
}

/// One file both sides changed differently.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Conflict {
    /// The file.
    pub path: String,
    /// What happened to it.
    pub kind: ConflictKind,
    /// Its blob at the common ancestor, if it existed there.
    pub base: Option<ObjectId>,
    /// My blob, `None` when I deleted it.
    pub ours: Option<ObjectId>,
    /// Their blob, `None` when they deleted it.
    pub theirs: Option<ObjectId>,
}

impl Conflict {
    /// The blob kept by `resolution` (`None` keeps the file deleted).
    pub fn pick(&self, resolution: Resolution) -> Option<ObjectId> {
        match resolution {
            Resolution::KeepMine => self.ours,
            Resolution::KeepTheirs => self.theirs,
        }
    }
}

/// The result of merging three file maps.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MergePlan {
    /// The files merged without conflict.
    pub merged: BTreeMap<String, ObjectId>,
    /// The files that need a decision.
    pub conflicts: Vec<Conflict>,
}

/// Merges `ours` and `theirs` against their common ancestor `base`.
pub fn three_way(
    base: &BTreeMap<String, ObjectId>,
    ours: &BTreeMap<String, ObjectId>,
    theirs: &BTreeMap<String, ObjectId>,
) -> MergePlan {
    let paths: BTreeSet<&String> = base.keys().chain(ours.keys()).chain(theirs.keys()).collect();
    let mut plan = MergePlan::default();
    for path in paths {
        let (b, o, t) = (base.get(path).copied(), ours.get(path).copied(), theirs.get(path).copied());
        let kept = if o == t {
            o
        } else if o == b {
            t
        } else if t == b {
            o
        } else {
            let kind = match (b, o, t) {
                (None, _, _) => ConflictKind::BothAdded,
                (Some(_), None, _) => ConflictKind::ModifiedAndDeleted { deleted_by: Side::Ours },
                (Some(_), _, None) => ConflictKind::ModifiedAndDeleted { deleted_by: Side::Theirs },
                _ => ConflictKind::BothModified,
            };
            plan.conflicts.push(Conflict { path: path.clone(), kind, base: b, ours: o, theirs: t });
            continue;
        };
        if let Some(blob) = kept {
            plan.merged.insert(path.clone(), blob);
        }
    }
    plan
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(s: &str) -> ObjectId {
        ObjectId::of(s.as_bytes())
    }

    fn map(pairs: &[(&str, &str)]) -> BTreeMap<String, ObjectId> {
        pairs.iter().map(|(k, v)| (k.to_string(), id(v))).collect()
    }

    #[test]
    fn one_sided_changes_merge_cleanly() {
        let base = map(&[("a", "1"), ("b", "1"), ("c", "1")]);
        let ours = map(&[("a", "2"), ("b", "1"), ("c", "1"), ("new", "x")]);
        let theirs = map(&[("a", "1"), ("b", "3")]);
        let plan = three_way(&base, &ours, &theirs);
        assert!(plan.conflicts.is_empty());
        assert_eq!(plan.merged, map(&[("a", "2"), ("b", "3"), ("new", "x")]));
    }

    #[test]
    fn two_sided_changes_conflict() {
        let base = map(&[("a", "1"), ("d", "1")]);
        let ours = map(&[("a", "2"), ("n", "x")]);
        let theirs = map(&[("a", "3"), ("d", "2"), ("n", "y")]);
        let plan = three_way(&base, &ours, &theirs);
        let kinds: Vec<_> = plan.conflicts.iter().map(|c| (c.path.as_str(), c.kind)).collect();
        assert_eq!(
            kinds,
            vec![
                ("a", ConflictKind::BothModified),
                ("d", ConflictKind::ModifiedAndDeleted { deleted_by: Side::Ours }),
                ("n", ConflictKind::BothAdded),
            ]
        );
        assert!(plan.merged.is_empty());
    }
}
