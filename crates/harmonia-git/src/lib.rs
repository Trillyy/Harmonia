//! Operazioni Git su **un singolo** repository, dietro il trait [`GitBackend`].
//!
//! Lettura via `gix`, scritture locali via `git2` dove `gix` non arriva, rete e hook via CLI `git` (PLAN.md §3).
//! Il trait è **sincrono**: concorrenza, code e annullamento dei job stanno sopra (JobRunner, M2). Le
//! operazioni lunghe ricevono un [`Cancel`] e consegnano i risultati a blocchi.

mod gix_backend;
pub mod history;

use std::path::{Path, PathBuf};

use harmonia_core::history::{CommitInput, CommitOrder};
use harmonia_core::repo::{Cancel, Head, Refs, RepoHandle, RepoStatus};

pub use gix_backend::{DIVERGENCE_CAP, GixBackend};

#[derive(Debug, thiserror::Error)]
pub enum GitError {
    #[error("nessun repository Git in {0}")]
    NotARepository(PathBuf),
    #[error("apertura del repository: {0}")]
    Open(String),
    #[error("lettura dei riferimenti: {0}")]
    Refs(String),
    #[error("stato della working copy: {0}")]
    Status(String),
    #[error("visita della history: {0}")]
    Walk(String),
}

/// Parametri di una visita della history.
#[derive(Debug, Clone)]
pub struct LogQuery {
    pub order: CommitOrder,
    /// Dimensione del primo blocco: piccola, perché la UI mostri subito qualcosa.
    pub first_batch: usize,
    pub batch: usize,
}

impl Default for LogQuery {
    fn default() -> Self {
        Self {
            order: CommitOrder::Auto,
            first_batch: 200,
            batch: 1024,
        }
    }
}

/// Esito di una visita completata o annullata.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LogOutcome {
    /// Ordine effettivamente usato (risolto se era `Auto`).
    pub order: CommitOrder,
    pub cancelled: bool,
}

/// Operazioni Git su un repository. Implementazioni: [`GixBackend`]; in futuro `git2` e CLI per le scritture
/// e la rete, dietro la stessa interfaccia.
pub trait GitBackend: Send + Sync + std::fmt::Debug {
    /// Trova il repository che contiene `path` (anche una sottocartella della working tree).
    fn open(&self, path: &Path) -> Result<RepoHandle, GitError>;

    /// HEAD corrente. Economico: non legge la working tree.
    fn head(&self, repo: &RepoHandle) -> Result<Head, GitError>;

    /// HEAD, upstream con ahead/behind, operazione in corso e file modificati (staged, non staged, untracked).
    fn status(&self, repo: &RepoHandle) -> Result<RepoStatus, GitError>;

    /// Branch locali (con upstream e ahead/behind), remoti, tag, stash e remote configurati.
    fn refs(&self, repo: &RepoHandle) -> Result<Refs, GitError>;

    /// Visita la history di tutti i ref, dal più recente, consegnando i commit a blocchi a `sink`.
    fn log(
        &self,
        repo: &RepoHandle,
        query: &LogQuery,
        cancel: &Cancel,
        sink: &mut dyn FnMut(LogEvent),
    ) -> Result<LogOutcome, GitError>;
}

/// Eventi prodotti da [`GitBackend::log`], in quest'ordine: `Started`, poi zero o più `Batch`.
#[derive(Debug)]
pub enum LogEvent {
    /// L'ordine è stato deciso; i commit stanno per arrivare.
    Started {
        order: CommitOrder,
    },
    Batch(Vec<CommitInput>),
}
