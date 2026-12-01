//! Caricamento della history in un thread dedicato, sopra [`GitBackend::log`].
//!
//! I commit arrivano a blocchi dal backend e vengono pubblicati nella [`History`] condivisa: il write lock dura
//! solo il tempo di accodare un blocco, così la UI (che legge sotto read lock) non resta mai ferma.
//! Verrà assorbito dal JobRunner in M2.

use std::sync::{Arc, RwLock};
use std::thread::JoinHandle;
use std::time::Instant;

use harmonia_core::history::{History, LoadState, ref_labels};
use harmonia_core::repo::{Cancel, RepoHandle};

use crate::{GitBackend, GitError, LogEvent, LogQuery};

pub type SharedHistory = Arc<RwLock<History>>;

/// Caricamento in corso. Rilasciarlo annulla il caricamento.
#[derive(Debug)]
pub struct HistoryLoader {
    pub history: SharedHistory,
    cancel: Cancel,
    thread: Option<JoinHandle<()>>,
}

impl HistoryLoader {
    /// Avvia il caricamento di tutta la history del repository. `notify` viene chiamato dopo ogni blocco
    /// pubblicato (es. per richiedere un repaint).
    pub fn spawn(
        backend: Arc<dyn GitBackend>,
        repo: RepoHandle,
        query: LogQuery,
        notify: impl Fn() + Send + 'static,
    ) -> Self {
        let history = SharedHistory::default();
        let cancel = Cancel::default();
        let thread = {
            let (history, cancel) = (Arc::clone(&history), cancel.clone());
            std::thread::Builder::new()
                .name("history-loader".into())
                .spawn(move || run(backend.as_ref(), &repo, &query, &history, &cancel, &notify))
                .inspect_err(|error| tracing::error!(%error, "avvio del thread di caricamento"))
                .ok()
        };
        Self {
            history,
            cancel,
            thread,
        }
    }

    pub fn cancel(&self) {
        self.cancel.cancel();
    }
}

impl Drop for HistoryLoader {
    fn drop(&mut self) {
        self.cancel();
        // Non si attende il thread: si ferma al prossimo commit e il risultato viene scartato.
        drop(self.thread.take());
    }
}

fn write(history: &SharedHistory) -> std::sync::RwLockWriteGuard<'_, History> {
    history.write().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn run(
    backend: &dyn GitBackend,
    repo: &RepoHandle,
    query: &LogQuery,
    history: &SharedHistory,
    cancel: &Cancel,
    notify: &dyn Fn(),
) {
    let started = Instant::now();
    let state = match load(backend, repo, query, history, cancel, notify, started) {
        Ok(true) => LoadState::Done {
            elapsed: started.elapsed(),
        },
        Ok(false) => LoadState::Cancelled,
        Err(e) => LoadState::Failed(e.to_string()),
    };
    {
        let mut h = write(history);
        tracing::info!(
            repo = %repo.display_name(),
            order = ?h.order,
            commits = h.len(),
            elapsed = ?started.elapsed(),
            first_page = ?h.first_page,
            max_cols = h.graph.max_cols(),
            heap_mb = h.heap_bytes() / (1024 * 1024),
            ?state,
            "history caricata"
        );
        h.state = state;
    }
    notify();
}

/// Restituisce `Ok(false)` se annullato.
fn load(
    backend: &dyn GitBackend,
    repo: &RepoHandle,
    query: &LogQuery,
    history: &SharedHistory,
    cancel: &Cancel,
    notify: &dyn Fn(),
    started: Instant,
) -> Result<bool, GitError> {
    let labels = ref_labels(&backend.refs(repo)?, &backend.head(repo)?);
    write(history).refs = labels;

    let outcome = backend.log(repo, query, cancel, &mut |event| match event {
        LogEvent::Started { order } => write(history).order = Some(order),
        LogEvent::Batch(batch) => {
            let mut h = write(history);
            if h.first_page.is_none() {
                h.first_page = Some(started.elapsed());
            }
            for c in batch {
                h.push(c);
            }
            drop(h);
            notify();
        }
    })?;
    Ok(!outcome.cancelled)
}
