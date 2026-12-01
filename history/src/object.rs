//! The three object kinds and their byte encoding.
//!
//! Every object is stored as `<kind> <payload length>\0<payload>` and addressed by the SHA-256 of
//! those bytes. A blob's payload is the file content as is. Trees and commits are compact JSON
//! with a fixed field order, so the same content always gives the same bytes and the same id.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{Error, ObjectId, Result};

/// What an object is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The content of one project file.
    Blob,
    /// A named list of blobs: one snapshot of the project's files.
    Tree,
    /// A tree plus its parents, author, date, message and engine revision.
    Commit,
}

impl Kind {
    fn tag(self) -> &'static str {
        match self {
            Kind::Blob => "blob",
            Kind::Tree => "tree",
            Kind::Commit => "commit",
        }
    }

    fn from_tag(tag: &str) -> Option<Kind> {
        match tag {
            "blob" => Some(Kind::Blob),
            "tree" => Some(Kind::Tree),
            "commit" => Some(Kind::Commit),
            _ => None,
        }
    }
}

/// One file of a tree: its path in the project and the blob holding its content.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TreeEntry {
    /// Project relative path with `/` separators, for example `design.solidcraft` or
    /// `drawings/bracket.json`.
    pub name: String,
    /// The blob with the file's content.
    pub blob: ObjectId,
}

/// A snapshot of the project's files. Entries are sorted by name and names are unique.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tree {
    /// The files, sorted by name.
    pub entries: Vec<TreeEntry>,
}

impl Tree {
    /// A tree from a path to blob map (already sorted and unique).
    pub fn from_map(map: &BTreeMap<String, ObjectId>) -> Result<Tree> {
        for name in map.keys() {
            check_path(name)?;
        }
        Ok(Tree { entries: map.iter().map(|(name, blob)| TreeEntry { name: name.clone(), blob: *blob }).collect() })
    }

    /// The path to blob map of this tree.
    pub fn to_map(&self) -> BTreeMap<String, ObjectId> {
        self.entries.iter().map(|e| (e.name.clone(), e.blob)).collect()
    }
}

/// Who made a commit and when.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Signature {
    /// Display name.
    pub name: String,
    /// E-mail address, empty when unknown.
    pub email: String,
    /// Seconds since the Unix epoch, UTC.
    pub time: i64,
}

impl Signature {
    /// A signature dated now.
    pub fn now(name: &str, email: &str) -> Signature {
        let time = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        Signature { name: name.to_owned(), email: email.to_owned(), time }
    }
}

/// One version of the project.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Commit {
    /// The project's files at this version.
    pub tree: ObjectId,
    /// No parent for the first commit, one for a plain commit, two for a merge.
    pub parents: Vec<ObjectId>,
    /// Who made it and when.
    pub author: Signature,
    /// What changed, in the author's words.
    pub message: String,
    /// The engine revision that wrote the files (for example `viaform 0.4.0, solidcraft-container/1`),
    /// so a later ViaForm knows what produced them.
    pub engine_revision: String,
}

/// A decoded object.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Object {
    /// File content.
    Blob(Vec<u8>),
    /// A snapshot of files.
    Tree(Tree),
    /// A version.
    Commit(Commit),
}

impl Object {
    /// The kind of this object.
    pub fn kind(&self) -> Kind {
        match self {
            Object::Blob(_) => Kind::Blob,
            Object::Tree(_) => Kind::Tree,
            Object::Commit(_) => Kind::Commit,
        }
    }

    /// The stored bytes: header then payload.
    pub fn encode(&self) -> Vec<u8> {
        let payload = match self {
            Object::Blob(bytes) => bytes.clone(),
            // Serializing these plain structs cannot fail: no maps with non string keys.
            Object::Tree(t) => serde_json::to_vec(t).unwrap_or_default(),
            Object::Commit(c) => serde_json::to_vec(c).unwrap_or_default(),
        };
        let mut out = format!("{} {}\0", self.kind().tag(), payload.len()).into_bytes();
        out.extend_from_slice(&payload);
        out
    }

    /// The id of this object.
    pub fn id(&self) -> ObjectId {
        ObjectId::of(&self.encode())
    }

    /// Decodes stored bytes, checking first that they hash to `id`.
    pub fn decode(id: &ObjectId, bytes: &[u8]) -> Result<Object> {
        let actual = ObjectId::of(bytes);
        if actual != *id {
            return Err(corrupt(id, format!("content hashes to {actual}")));
        }
        Object::parse(bytes).map_err(|reason| corrupt(id, reason))
    }

    /// Parses stored bytes without an expected id (the id is then the hash of `bytes`).
    pub fn parse(bytes: &[u8]) -> std::result::Result<Object, String> {
        let nul = bytes.iter().position(|b| *b == 0).ok_or("no header")?;
        let header = std::str::from_utf8(&bytes[..nul]).map_err(|_| "header is not text")?;
        let (tag, len) = header.split_once(' ').ok_or("malformed header")?;
        let kind = Kind::from_tag(tag).ok_or_else(|| format!("unknown kind {tag:?}"))?;
        let len: usize = len.parse().map_err(|_| "malformed length")?;
        let payload = &bytes[nul + 1..];
        if payload.len() != len {
            return Err(format!("length says {len} bytes, found {}", payload.len()));
        }
        match kind {
            Kind::Blob => Ok(Object::Blob(payload.to_vec())),
            Kind::Tree => {
                let tree: Tree = serde_json::from_slice(payload).map_err(|e| format!("bad tree: {e}"))?;
                for pair in tree.entries.windows(2) {
                    if pair[0].name >= pair[1].name {
                        return Err("tree entries are not sorted and unique".into());
                    }
                }
                for e in &tree.entries {
                    check_path(&e.name).map_err(|e| e.to_string())?;
                }
                Ok(Object::Tree(tree))
            }
            Kind::Commit => {
                let commit: Commit = serde_json::from_slice(payload).map_err(|e| format!("bad commit: {e}"))?;
                Ok(Object::Commit(commit))
            }
        }
    }
}

fn corrupt(id: &ObjectId, reason: String) -> Error {
    Error::Corrupt { id: id.to_hex(), reason }
}

/// Checks a project file path: relative, `/` separated, no empty, `.` or `..` part, no
/// backslash or NUL. Checkout hands contents back by name, so a bad name could otherwise escape
/// the project folder once a caller writes the files out.
pub fn check_path(name: &str) -> Result<()> {
    let bad = |why: &str| Err(Error::InvalidName(format!("file name {name:?}: {why}")));
    if name.is_empty() || name.len() > 1024 {
        return bad("empty or longer than 1024 bytes");
    }
    if name.contains('\\') || name.contains('\0') {
        return bad("backslash or NUL");
    }
    if name.split('/').any(|part| part.is_empty() || part == "." || part == "..") {
        return bad("absolute, or with an empty, `.` or `..` part");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encoding_is_stable_and_checked() {
        let blob = Object::Blob(b"abc".to_vec());
        let bytes = blob.encode();
        assert_eq!(&bytes[..7], b"blob 3\0");
        assert_eq!(Object::decode(&blob.id(), &bytes).unwrap(), blob);

        let mut flipped = bytes.clone();
        *flipped.last_mut().unwrap() ^= 1;
        assert!(matches!(Object::decode(&blob.id(), &flipped), Err(Error::Corrupt { .. })));
    }

    #[test]
    fn bad_paths_are_refused() {
        for name in ["", "/abs", "a/../b", "a//b", "./a", "a\\b"] {
            assert!(check_path(name).is_err(), "{name:?}");
        }
        assert!(check_path("drawings/bracket.json").is_ok());
    }
}
