//! Operazioni Git su **un singolo** repository, dietro il trait [`GitBackend`].
//!
//! Lettura via `gix`, scritture locali via `git2` dove `gix` non arriva, rete e hook via CLI `git` (PLAN.md §3).
//! Il trait è **sincrono**: concorrenza, code e annullamento dei job stanno sopra (JobRunner, M2). Le
//! operazioni lunghe ricevono un [`Cancel`] e consegnano i risultati a blocchi.

mod cli;
mod gix_backend;
pub mod history;

use std::path::{Path, PathBuf};

use harmonia_core::Oid;
use harmonia_core::diff::{CommitDetail, FileChange, FileDiff};
use harmonia_core::history::{CommitInput, CommitOrder};
use harmonia_core::repo::{
    Cancel, CommitSummary, FetchSummary, Head, Progress, Refs, RepoHandle, RepoStatus,
};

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
    /// Un comando `git` esterno è fallito: messaggio d'errore di git (ultime righe di stderr).
    #[error("{0}")]
    Command(String),
    #[error("CLI `git` non trovata: installala e assicurati che sia nel PATH ({0})")]
    GitNotFound(String),
    #[error("nessun remote configurato")]
    NoRemote,
    #[error("operazione annullata")]
    Cancelled,
    #[error("tempo scaduto dopo {0} s")]
    Timeout(u64),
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

    /// Intestazione di un commit (oggetto, autore, data) senza calcolare il diff.
    fn commit_summary(&self, repo: &RepoHandle, id: &Oid) -> Result<CommitSummary, GitError>;

    /// Momento dell'ultimo fetch (modifica di `FETCH_HEAD`), se mai eseguito.
    fn last_fetch(&self, repo: &RepoHandle) -> Option<std::time::SystemTime>;

    /// `git fetch --all` con la CLI (autenticazione, proxy e hook dell'utente). Termina il processo se
    /// `cancel` scatta o dopo `timeout`. Senza remote configurati: [`GitError::NoRemote`].
    fn fetch(
        &self,
        repo: &RepoHandle,
        timeout: std::time::Duration,
        cancel: &Cancel,
        progress: &mut dyn FnMut(Progress),
    ) -> Result<FetchSummary, GitError>;

    /// Per ogni path (relativo alla working tree) dice se è escluso da `.gitignore`, `info/exclude` o
    /// `core.excludesFile`, anche quando è dentro una cartella esclusa. Serve a filtrare gli eventi del file watcher.
    fn ignored(&self, repo: &RepoHandle, paths: &[PathBuf]) -> Result<Vec<bool>, GitError>;

    /// Metadati di un commit e file cambiati rispetto al primo genitore (rename riconosciuti).
    fn commit(&self, repo: &RepoHandle, id: &Oid) -> Result<CommitDetail, GitError>;

    /// Diff di un file di un commit (vedi [`GitBackend::commit`]).
    fn file_diff(&self, repo: &RepoHandle, change: &FileChange) -> Result<FileDiff, GitError>;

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
