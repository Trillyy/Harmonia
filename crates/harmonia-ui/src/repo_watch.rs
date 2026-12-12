//! Refresh automatico: osserva working tree e `.git`, classifica gli eventi e chiede il minimo lavoro utile.
//!
//! - `.git/objects`, `.git/logs`, file `*.lock`, hook: ignorati (cambiano insieme ad altro o non contano).
//! - ref, `HEAD`, `packed-refs`: ricarica completa (status, riferimenti e history).
//! - `index`, stato di merge/rebase, `config`: solo status e riferimenti.
//! - worktree collegato: ref e `config` stanno nella `.git` del repository principale, osservata anche lei.
//! - working tree: solo status, e solo se almeno un path non è escluso da `.gitignore` (così `target/`,
//!   `node_modules/` e simili non fanno mai partire uno status durante build e install).
//!
//! Limite noto: su Linux `notify` usa una watch inotify per cartella, comprese quelle ignorate; per alberi
//! enormi servirà aggiungere le watch a mano saltando le cartelle escluse (PLAN.md §4.5, "file watcher").

use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::Duration;

use harmonia_core::repo::RepoHandle;
use harmonia_git::GitBackend;
use harmonia_watch::DirWatcher;

/// Rileggere status e riferimenti.
pub const STATUS: u8 = 1;
/// Ricaricare anche la history (sono cambiati i ref).
pub const FULL: u8 = 2;

const DEBOUNCE: Duration = Duration::from_millis(300);
/// Path della working tree controllati insieme con `.gitignore`. Una raffica più grande si controlla a blocchi, fino al
/// primo con un path non escluso.
const CHECKED_TOGETHER: usize = 512;

#[derive(Debug)]
pub struct RepoWatch {
    _watchers: Vec<DirWatcher>,
    pending: Arc<AtomicU8>,
}

impl RepoWatch {
    pub fn start(backend: Arc<dyn GitBackend>, repo: RepoHandle, ctx: &egui::Context) -> Self {
        let pending = Arc::new(AtomicU8::new(0));
        let classifier = Arc::new(Classifier {
            backend,
            repo: repo.clone(),
        });
        let mut roots = Vec::new();
        if let Some(work_dir) = &repo.work_dir {
            roots.push(work_dir.clone());
        }
        if !repo
            .work_dir
            .as_ref()
            .is_some_and(|w| repo.git_dir.starts_with(w))
        {
            roots.push(repo.git_dir.clone()); // repo bare o `.git` esterna (worktree, submodule)
        }
        if repo.common_dir != repo.git_dir {
            roots.push(repo.common_dir.clone());
        }
        let watchers = roots
            .iter()
            .filter_map(|root| {
                let (classifier, pending, ctx) = (Arc::clone(&classifier), Arc::clone(&pending), ctx.clone());
                DirWatcher::new(root, true, DEBOUNCE, move |changes| {
                    // Eventi persi: non si sa cosa è cambiato, si rilegge tutto.
                    let flags = if changes.missed {
                        FULL | STATUS
                    } else {
                        classifier.classify(&changes.paths)
                    };
                    if flags != 0 {
                        tracing::debug!(flags, events = changes.paths.len(), missed = changes.missed, "repository modificato");
                        pending.fetch_or(flags, Ordering::AcqRel);
                        ctx.request_repaint();
                    }
                })
                .inspect_err(|error| tracing::warn!(%error, root = %root.display(), "refresh automatico non disponibile"))
                .ok()
            })
            .collect();
        Self {
            _watchers: watchers,
            pending,
        }
    }

    /// Richieste accumulate dall'ultima chiamata (`STATUS`, `FULL` o 0).
    pub fn take(&self) -> u8 {
        self.pending.swap(0, Ordering::AcqRel)
    }
}

#[derive(Debug)]
struct Classifier {
    backend: Arc<dyn GitBackend>,
    repo: RepoHandle,
}

impl Classifier {
    fn classify(&self, paths: &[PathBuf]) -> u8 {
        let mut flags = 0;
        let mut worktree = Vec::new();
        for path in paths {
            if let Ok(rel) = path.strip_prefix(&self.repo.git_dir) {
                flags |= classify_git_dir(rel);
            } else if let Ok(rel) = path.strip_prefix(&self.repo.common_dir) {
                flags |= classify_common_dir(rel);
            } else if let Some(rel) = self
                .repo
                .work_dir
                .as_ref()
                .and_then(|w| path.strip_prefix(w).ok())
                && !rel.as_os_str().is_empty()
            {
                worktree.push(rel.to_path_buf());
            }
        }
        if flags & STATUS == 0 && worktree.chunks(CHECKED_TOGETHER).any(|c| self.relevant(c)) {
            flags |= STATUS;
        }
        flags
    }

    /// Almeno un path non è escluso da `.gitignore`.
    fn relevant(&self, worktree: &[PathBuf]) -> bool {
        match self.backend.ignored(&self.repo, worktree) {
            Ok(ignored) => ignored.iter().any(|i| !i),
            Err(error) => {
                tracing::debug!(%error, "controllo .gitignore fallito, aggiorno comunque");
                true
            }
        }
    }
}

fn classify_git_dir(rel: &Path) -> u8 {
    if rel.extension().is_some_and(|e| e == "lock") {
        return 0;
    }
    let Some(Component::Normal(first)) = rel.components().next() else {
        return 0;
    };
    match first.to_str().unwrap_or_default() {
        "refs" | "HEAD" | "packed-refs" => FULL | STATUS,
        "index" | "MERGE_HEAD" | "CHERRY_PICK_HEAD" | "REVERT_HEAD" | "BISECT_LOG" | "rebase-merge"
        | "rebase-apply" | "config" => STATUS,
        _ => 0, // objects, logs, hooks, FETCH_HEAD, COMMIT_EDITMSG, …
    }
}

/// Eventi nella `.git` del repository principale visti da un suo worktree collegato: contano solo i dati comuni, non
/// `HEAD`, indice e operazioni in corso degli altri worktree.
fn classify_common_dir(rel: &Path) -> u8 {
    match rel.components().next() {
        Some(Component::Normal(first)) if ["refs", "packed-refs", "config"].iter().any(|n| first == *n) => {
            classify_git_dir(rel)
        }
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{FULL, STATUS, classify_common_dir, classify_git_dir};

    #[test]
    fn git_dir_events_are_classified() {
        let cases = [
            ("refs/heads/main", FULL | STATUS),
            ("refs/remotes/origin/main", FULL | STATUS),
            ("HEAD", FULL | STATUS),
            ("packed-refs", FULL | STATUS),
            ("index", STATUS),
            ("MERGE_HEAD", STATUS),
            ("rebase-merge/done", STATUS),
            ("config", STATUS),
            ("index.lock", 0),
            ("refs/heads/main.lock", 0),
            ("objects/ab/cdef", 0),
            ("logs/HEAD", 0),
            ("FETCH_HEAD", 0),
            ("COMMIT_EDITMSG", 0),
            ("hooks/pre-commit", 0),
        ];
        for (path, expected) in cases {
            assert_eq!(classify_git_dir(Path::new(path)), expected, "{path}");
        }
    }

    #[test]
    fn linked_worktrees_follow_only_shared_data() {
        let cases = [
            ("refs/heads/main", FULL | STATUS),
            ("packed-refs", FULL | STATUS),
            ("config", STATUS),
            ("refs/heads/main.lock", 0),
            ("HEAD", 0),
            ("index", 0),
            ("MERGE_HEAD", 0),
            ("worktrees/altro/HEAD", 0),
        ];
        for (path, expected) in cases {
            assert_eq!(classify_common_dir(Path::new(path)), expected, "{path}");
        }
    }
}
