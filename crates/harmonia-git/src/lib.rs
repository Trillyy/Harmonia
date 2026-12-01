//! Operazioni Git su **un singolo** repository, dietro il trait `GitBackend`.
//!
//! Lettura via `gix`, scritture locali via `git2` dove `gix` non arriva, rete e hook via CLI `git` (PLAN.md §3).
//! Per ora contiene solo il caricamento della history (spike del grafo, PLAN.md §10).

pub mod history;

#[derive(Debug, thiserror::Error)]
pub enum GitError {
    #[error("apertura del repository: {0}")]
    Open(String),
    #[error("lettura dei riferimenti: {0}")]
    Refs(String),
    #[error("visita della history: {0}")]
    Walk(String),
}
