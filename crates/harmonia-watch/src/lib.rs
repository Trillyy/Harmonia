//! Osservazione del filesystem con debounce.
//!
//! In M0 serve per il hot-reload dei temi utente; da M1 osserverà `.git` e la working tree dei repo
//! (con esclusione dei path ignorati, vedi PLAN.md §4.5).

use std::path::{Path, PathBuf};
use std::time::Duration;

use notify_debouncer_full::notify::{self, RecommendedWatcher, RecursiveMode};
use notify_debouncer_full::{Config, DebounceEventResult, Debouncer, NoCache, new_debouncer_opt};

pub use notify::Error;

/// Cambiamenti di una raffica di eventi.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Changes {
    pub paths: Vec<PathBuf>,
    /// Il sistema ha perso degli eventi (troppi insieme): `paths` è incompleto, può essere cambiato qualsiasi file.
    pub missed: bool,
}

/// Osserva una directory e chiama `on_change` (su un thread del watcher) con i path modificati,
/// raggruppando le raffiche di eventi entro `debounce`.
///
/// Il watcher resta attivo finché il valore non viene rilasciato.
pub struct DirWatcher {
    _debouncer: Debouncer<RecommendedWatcher, NoCache>,
    root: PathBuf,
}

impl std::fmt::Debug for DirWatcher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DirWatcher")
            .field("root", &self.root)
            .finish_non_exhaustive()
    }
}

impl DirWatcher {
    pub fn new(
        root: &Path,
        recursive: bool,
        debounce: Duration,
        mut on_change: impl FnMut(Changes) + Send + 'static,
    ) -> Result<Self, Error> {
        // `NoCache`: la cache dei file-id (default su Windows/macOS) scansiona l'intero albero all'avvio,
        // `node_modules` compreso, e serve solo a riconoscere i rename, che qui non usiamo.
        let config = Config::default().with_timeout(debounce);
        let mut debouncer = new_debouncer_opt::<_, RecommendedWatcher, NoCache>(
            config,
            move |result: DebounceEventResult| match result {
                Ok(events) => {
                    let missed = events.iter().any(|e| e.need_rescan());
                    let mut paths: Vec<PathBuf> = events
                        .into_iter()
                        .filter(|e| !e.kind.is_access())
                        .flat_map(|e| e.event.paths)
                        .collect();
                    paths.sort();
                    paths.dedup();
                    if missed || !paths.is_empty() {
                        on_change(Changes { paths, missed });
                    }
                }
                Err(errors) => {
                    for error in errors {
                        tracing::warn!(%error, "errore del file watcher");
                    }
                }
            },
            NoCache,
        )?;
        let mode = if recursive {
            RecursiveMode::Recursive
        } else {
            RecursiveMode::NonRecursive
        };
        debouncer.watch(root, mode)?;
        Ok(Self {
            _debouncer: debouncer,
            root: root.to_path_buf(),
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }
}
