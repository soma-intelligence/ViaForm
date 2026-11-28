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
