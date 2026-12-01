//! Ricerca dei repository dentro una cartella (import "da cartella").
//!
//! Visita in ampiezza con profondità massima, senza entrare nei repository trovati (i submodule arriveranno
//! dopo) né in cartelle che non contengono mai repo da gestire (`node_modules`, `target`, cartelle nascoste…).
//! Trova solo copie di lavoro: i repository *bare* (tipicamente remote locali o mirror) si saltano e non si
//! visitano; si possono comunque aggiungere a mano.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};

use harmonia_core::repo::Cancel;

/// Profondità massima predefinita (la cartella di partenza è 0).
pub const DEFAULT_DEPTH: usize = 4;

const SKIPPED_DIRS: &[&str] = &[
    "node_modules",
    "target",
    "build",
    "dist",
    "out",
    "vendor",
    "bin",
    "obj",
    "__pycache__",
    "venv",
    ".venv",
];

fn is_repo(dir: &Path) -> bool {
    // `.git` può essere una cartella o un file (worktree, submodule).
    dir.join(".git").exists()
}

fn is_bare_repo(dir: &Path) -> bool {
    dir.join("HEAD").is_file() && dir.join("objects").is_dir() && dir.join("refs").is_dir()
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScanResult {
    pub repos: Vec<PathBuf>,
    /// Cartelle che non è stato possibile leggere (permessi, link rotti).
    pub unreadable: Vec<PathBuf>,
    pub cancelled: bool,
}

/// Cerca repository sotto `root` fino a `max_depth` livelli. Ordinati per percorso.
pub fn find_repos(root: &Path, max_depth: usize, cancel: &Cancel) -> ScanResult {
    let mut result = ScanResult::default();
    let mut queue = VecDeque::from([(root.to_path_buf(), 0usize)]);
    while let Some((dir, depth)) = queue.pop_front() {
        if cancel.is_cancelled() {
            result.cancelled = true;
            break;
        }
        if is_repo(&dir) {
            result.repos.push(dir);
            continue;
        }
        if is_bare_repo(&dir) {
            continue;
        }
        if depth >= max_depth {
            continue;
        }
        let entries = match std::fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(_) => {
                result.unreadable.push(dir);
                continue;
            }
        };
        let mut children: Vec<PathBuf> = entries
            .filter_map(Result::ok)
            // `file_type` non segue i link simbolici: niente cicli.
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .filter(|e| {
                let name = e.file_name();
                let name = name.to_string_lossy();
                !name.starts_with('.') && !SKIPPED_DIRS.contains(&name.as_ref())
            })
            .map(|e| e.path())
            .collect();
        children.sort();
        queue.extend(children.into_iter().map(|c| (c, depth + 1)));
    }
    result.repos.sort();
    result
}
