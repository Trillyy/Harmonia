//! Operazioni di massa: la stessa operazione su N repo, con stato per repo e report finale (PLAN.md §2.2).
//!
//! Non si ferma al primo errore: ogni repo finisce in `Ok`, `Skipped` (con motivo) o `Failed` (con dettaglio).
//! Annullare ferma i job in corso (tramite il loro `Cancel`) e marca come saltati quelli non ancora partiti.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use harmonia_core::repo::{Cancel, Progress};

use crate::jobs::JobRunner;
use crate::model::RepoEntry;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome<T> {
    Ok(T),
    Skipped(String),
    Failed(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ItemState<T> {
    Queued,
    Running(Option<Progress>),
    Done(Outcome<T>),
}

#[derive(Debug, Clone)]
pub struct BulkItem<T> {
    pub repo: RepoEntry,
    pub state: ItemState<T>,
    pub elapsed: Option<Duration>,
}

#[derive(Debug, Clone)]
pub struct BulkState<T> {
    pub label: String,
    pub items: Vec<BulkItem<T>>,
    pub started: Instant,
    /// Impostato quando tutti i repo hanno un esito.
    pub finished: Option<Duration>,
}

/// Conteggi per la status bar e il report.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Counts {
    pub total: usize,
    pub done: usize,
    pub ok: usize,
    pub skipped: usize,
    pub failed: usize,
}

impl<T> BulkState<T> {
    pub fn counts(&self) -> Counts {
        let mut c = Counts {
            total: self.items.len(),
            ..Counts::default()
        };
        for item in &self.items {
            if let ItemState::Done(o) = &item.state {
                c.done += 1;
                match o {
                    Outcome::Ok(_) => c.ok += 1,
                    Outcome::Skipped(_) => c.skipped += 1,
                    Outcome::Failed(_) => c.failed += 1,
                }
            }
        }
        c
    }
}

/// Operazione su un singolo repo: riceve il token di annullamento e una funzione per il progresso.
pub type RepoOp<T> = dyn Fn(&RepoEntry, &Cancel, &mut dyn FnMut(Progress)) -> Outcome<T> + Send + Sync;

#[derive(Debug)]
pub struct Bulk<T> {
    state: Arc<Mutex<BulkState<T>>>,
    cancel: Cancel,
}

impl<T: Send + 'static> Bulk<T> {
    /// Accoda l'operazione per ogni repo. `notify` viene chiamato a ogni cambio di stato (es. repaint).
    pub fn start(
        runner: &JobRunner,
        label: impl Into<String>,
        repos: Vec<RepoEntry>,
        exclusive: bool,
        op: Arc<RepoOp<T>>,
        notify: Arc<dyn Fn() + Send + Sync>,
    ) -> Self {
        let items = repos
            .iter()
            .map(|r| BulkItem {
                repo: r.clone(),
                state: ItemState::Queued,
                elapsed: None,
            })
            .collect();
        let finished = repos.is_empty().then_some(Duration::ZERO);
        let state = Arc::new(Mutex::new(BulkState {
            label: label.into(),
            items,
            started: Instant::now(),
            finished,
        }));
        let cancel = Cancel::default();
        for (index, repo) in repos.into_iter().enumerate() {
            let (state, cancel, op, notify) = (
                Arc::clone(&state),
                cancel.clone(),
                Arc::clone(&op),
                Arc::clone(&notify),
            );
            runner.submit(repo.path.clone(), exclusive, move || {
                let started = Instant::now();
                let outcome = if cancel.is_cancelled() {
                    Outcome::Skipped("annullato".into())
                } else {
                    set(&state, index, ItemState::Running(None), None);
                    notify();
                    let mut last_notify = Instant::now();
                    op(&repo, &cancel, &mut |p| {
                        set(&state, index, ItemState::Running(Some(p)), None);
                        // Il progresso arriva molto spesso: si limita il ritmo dei repaint.
                        if last_notify.elapsed() > Duration::from_millis(100) {
                            last_notify = Instant::now();
                            notify();
                        }
                    })
                };
                set(&state, index, ItemState::Done(outcome), Some(started.elapsed()));
                notify();
            });
        }
        Self { state, cancel }
    }
}

fn lock<T>(state: &Mutex<BulkState<T>>) -> MutexGuard<'_, BulkState<T>> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

fn set<T>(state: &Mutex<BulkState<T>>, index: usize, item: ItemState<T>, elapsed: Option<Duration>) {
    let mut s = lock(state);
    if let Some(slot) = s.items.get_mut(index) {
        slot.state = item;
        slot.elapsed = elapsed.or(slot.elapsed);
    }
    if s.finished.is_none() && s.items.iter().all(|i| matches!(i.state, ItemState::Done(_))) {
        s.finished = Some(s.started.elapsed());
    }
}

impl<T> Bulk<T> {
    /// Accesso allo stato corrente (il lock è tenuto solo durante `f`).
    pub fn with<R>(&self, f: impl FnOnce(&BulkState<T>) -> R) -> R {
        f(&lock(&self.state))
    }

    /// Tutti i repo hanno un esito.
    pub fn is_finished(&self) -> bool {
        lock(&self.state).finished.is_some()
    }

    pub fn cancel(&self) {
        self.cancel.cancel();
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancel.is_cancelled()
    }
}
