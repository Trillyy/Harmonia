//! Operazioni di massa: la stessa operazione su N repo, con stato per repo e report finale (PLAN.md §2.2).
//!
//! Non si ferma al primo errore: ogni repo finisce in `Ok`, `Skipped` (con motivo) o `Failed` (con dettaglio).
//! Annullare ferma i job in corso (tramite il loro `Cancel`) e marca come saltati quelli non ancora partiti.

use harmonia_i18n::tr;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use harmonia_core::repo::{Cancel, Progress};
use harmonia_core::sync::lock;
use harmonia_git::failures::{self, CommandFailure};

use crate::jobs::{JobRunner, RunnerHandle};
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
    /// Comandi `git` falliti durante l'operazione su questo repo (comando e output completo, a richiesta nella UI).
    pub failures: Vec<Arc<CommandFailure>>,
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

    /// Repo finiti e non ancora segnati in `taken` (uno per repo, nello stesso ordine), che li segna.
    pub fn take_done(&self, taken: &mut [bool]) -> impl Iterator<Item = (&RepoEntry, &Outcome<T>)> {
        self.items
            .iter()
            .zip(taken)
            .filter_map(|(item, taken)| match &item.state {
                ItemState::Done(outcome) if !*taken => {
                    *taken = true;
                    Some((&item.repo, outcome))
                }
                _ => None,
            })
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
        Self::start_limited(runner, label, repos, exclusive, op, notify, usize::MAX)
    }

    /// Come [`Self::start`], con al più `max_parallel` repo in lavorazione contemporaneamente. Non occupa thread
    /// del runner in attesa: ogni repo finito accoda il successivo (i repo partono nell'ordine dato).
    pub fn start_limited(
        runner: &JobRunner,
        label: impl Into<String>,
        repos: Vec<RepoEntry>,
        exclusive: bool,
        op: Arc<RepoOp<T>>,
        notify: Arc<dyn Fn() + Send + Sync>,
        max_parallel: usize,
    ) -> Self {
        let items = repos
            .iter()
            .map(|r| BulkItem {
                repo: r.clone(),
                state: ItemState::Queued,
                elapsed: None,
                failures: Vec::new(),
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
        let lane = Arc::new(Lane {
            runner: runner.handle(),
            pending: Mutex::new(repos.into_iter().enumerate().collect()),
            exclusive,
            state: Arc::clone(&state),
            cancel: cancel.clone(),
            op,
            notify,
        });
        for _ in 0..max_parallel.max(1) {
            if !Lane::next(&lane) {
                break;
            }
        }
        Self { state, cancel }
    }
}

/// Coda dei repo di un'operazione, condivisa tra le "corsie" che la eseguono.
struct Lane<T> {
    runner: RunnerHandle,
    pending: Mutex<VecDeque<(usize, RepoEntry)>>,
    exclusive: bool,
    state: Arc<Mutex<BulkState<T>>>,
    cancel: Cancel,
    op: Arc<RepoOp<T>>,
    notify: Arc<dyn Fn() + Send + Sync>,
}

impl<T: Send + 'static> Lane<T> {
    /// Accoda il prossimo repo; quando finisce, accoda quello dopo. `false` se non ne restano.
    fn next(lane: &Arc<Self>) -> bool {
        let item = lock(&lane.pending).pop_front();
        let Some((index, repo)) = item else {
            return false;
        };
        let this = Arc::clone(lane);
        lane.runner.submit(repo.path.clone(), lane.exclusive, move || {
            this.run(index, &repo);
            Self::next(&this);
        });
        true
    }

    fn run(&self, index: usize, repo: &RepoEntry) {
        let started = Instant::now();
        let (outcome, failures) = if self.cancel.is_cancelled() {
            (Outcome::Skipped(tr().out_cancelled().into()), Vec::new())
        } else {
            set(&self.state, index, ItemState::Running(None), None);
            (self.notify)();
            let mut last_notify = Instant::now();
            failures::capture(|| {
                (self.op)(repo, &self.cancel, &mut |p| {
                    set(&self.state, index, ItemState::Running(Some(p)), None);
                    // Il progresso arriva molto spesso: si limita il ritmo dei repaint.
                    if last_notify.elapsed() > Duration::from_millis(100) {
                        last_notify = Instant::now();
                        (self.notify)();
                    }
                })
            })
        };
        // Prima dell'esito: quando il repo risulta finito i dettagli devono essere già disponibili.
        if let Some(slot) = lock(&self.state).items.get_mut(index) {
            slot.failures = failures;
        }
        set(
            &self.state,
            index,
            ItemState::Done(outcome),
            Some(started.elapsed()),
        );
        (self.notify)();
    }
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
    /// Operazione su un repo già conclusa altrove (es. una scrittura dalla working copy), per mostrarne l'esito
    /// nello stesso report delle operazioni di massa.
    pub fn completed(
        label: impl Into<String>,
        repo: RepoEntry,
        outcome: Outcome<T>,
        failures: Vec<Arc<CommandFailure>>,
        elapsed: Duration,
    ) -> Self {
        let state = BulkState {
            label: label.into(),
            items: vec![BulkItem {
                repo,
                state: ItemState::Done(outcome),
                elapsed: Some(elapsed),
                failures,
            }],
            started: Instant::now(),
            finished: Some(elapsed),
        };
        Self {
            state: Arc::new(Mutex::new(state)),
            cancel: Cancel::default(),
        }
    }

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
