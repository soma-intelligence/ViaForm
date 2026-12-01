//! Where a project's compat data lives, and recording a save as one history commit.

use std::path::{Path, PathBuf};

use viaform_history::{NewCommit, Signature, Store};

use super::zipio::read_entries;

/// `<Name>.viaform-data`, the folder the renders already use, next to the project.
pub fn data_folder(project: &Path) -> PathBuf {
    let mut name = project.file_name().map(|n| n.to_os_string()).unwrap_or_default();
    name.push("-data");
    project.with_file_name(name)
}

/// The history store of a project.
pub fn history_dir(project: &Path) -> PathBuf {
    data_folder(project).join("history")
}

/// The graph cache of a project.
pub fn cache_dir(project: &Path) -> PathBuf {
    data_folder(project).join("compat-cache")
}

/// Commits the entries of the saved project as one version. A project identical to HEAD
/// commits nothing. Answers the new commit id, or `None` when nothing changed.
pub fn record(project: &Path, history: &Path, message: &str, author: &str) -> Result<Option<String>, String> {
    let files = read_entries(project)?;
    // Only a missing folder starts a history; one that exists but cannot be opened is an
    // error, never replaced.
    let store = if history.exists() { Store::open(history) } else { Store::init(history) }.map_err(|e| e.to_string())?;
    if let Some(head) = store.head_commit().map_err(|e| e.to_string())? {
        let same_as = store.commit_object(&head).map_err(|e| e.to_string())?.tree;
        if store.write_snapshot(&files).map_err(|e| e.to_string())? == same_as {
            return Ok(None);
        }
    }
    let author = if author.trim().is_empty() { "ViaForm" } else { author };
    let new = NewCommit {
        author: Signature::now(author, ""),
        message: message.to_string(),
        engine_revision: format!("viaform-core {}", env!("CARGO_PKG_VERSION")),
    };
    let id = store.commit(&files, &new).map_err(|e| e.to_string())?;
    Ok(Some(id.to_hex()))
}

/// What Save As did with the history of the destination project.
#[derive(Debug, Default, PartialEq)]
pub struct Adopted {
    /// The source's history was copied to the destination.
    pub copied: bool,
    /// The destination's own history, moved aside because it was replaced; `settle_history`
    /// deletes it once the save is in place, or puts it back when the save failed.
    pub backup: Option<PathBuf>,
}

fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let (src, dst) = (entry.path(), to.join(entry.file_name()));
        if entry.file_type()?.is_dir() {
            copy_dir(&src, &dst)?;
        } else {
            std::fs::copy(&src, &dst)?;
        }
    }
    Ok(())
}

/// Save As from `source` to `dest`: the source's history comes along when the destination has
/// none. When the destination has its own, `replace` false keeps it (the save is recorded on top
/// of it) and `replace` true moves it aside and copies the source's in its place.
pub fn adopt_history(source: &Path, dest: &Path, replace: bool) -> Result<Adopted, String> {
    let (from, to) = (history_dir(source), history_dir(dest));
    if source == dest || !from.exists() || (to.exists() && !replace) {
        return Ok(Adopted::default());
    }
    let mut backup = None;
    if to.exists() {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        let aside = to.with_file_name(format!("history.replaced-{nanos}"));
        std::fs::rename(&to, &aside).map_err(|e| e.to_string())?;
        backup = Some(aside);
    }
    let copied = to.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|_| copy_dir(&from, &to));
    if let Err(e) = copied {
        let _ = std::fs::remove_dir_all(&to);
        if let Some(b) = &backup {
            let _ = std::fs::rename(b, &to);
        }
        return Err(e.to_string());
    }
    Ok(Adopted { copied: true, backup })
}

/// Closes `adopt_history` once the save is known: `ok` deletes the backup; otherwise the copy is
/// removed and the destination's own history comes back.
pub fn settle_history(dest: &Path, adopted: &Adopted, ok: bool) -> Result<(), String> {
    let to = history_dir(dest);
    if ok {
        if let Some(b) = &adopted.backup {
            std::fs::remove_dir_all(b).map_err(|e| e.to_string())?;
        }
        return Ok(());
    }
    if adopted.copied {
        let _ = std::fs::remove_dir_all(&to);
    }
    if let Some(b) = &adopted.backup {
        std::fs::rename(b, &to).map_err(|e| e.to_string())?;
    }
    Ok(())
}
