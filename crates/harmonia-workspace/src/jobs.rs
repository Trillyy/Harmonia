//! JobRunner: pool di thread con coda e concorrenza limitata (PLAN.md §4.2).
//!
//! - Al massimo `workers` job in esecuzione (default: numero di core), per non saturare disco e rete.
//! - **Un lock per repository**: due job *esclusivi* (scritture: fetch, pull, commit…) sullo stesso repo non
//!   girano mai insieme; quelli non esclusivi (letture) non aspettano. Repo diversi lavorano in parallelo.
//! - Un job che va in panic non uccide il worker: viene registrato e il pool continua.
//! - Thread nativi invece di un runtime async: il trait `GitBackend` è sincrono e il lavoro di rete gira in
//!   processi `git` separati, quindi un pool di thread basta e non aggiunge dipendenze.

use std::collections::{HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;

type Work = Box<dyn FnOnce() + Send>;

struct Job {
    repo: PathBuf,
    exclusive: bool,
    work: Work,
}

#[derive(Default)]
struct State {
    queue: VecDeque<Job>,
    /// Repo con un job esclusivo in esecuzione.
    busy: HashSet<PathBuf>,
    running: usize,
    shutdown: bool,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    cv: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

pub struct JobRunner {
    shared: Arc<Shared>,
    workers: Vec<JoinHandle<()>>,
}

impl std::fmt::Debug for JobRunner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let s = self.shared.lock();
        f.debug_struct("JobRunner")
            .field("workers", &self.workers.len())
            .field("queued", &s.queue.len())
            .field("running", &s.running)
            .finish()
    }
}

/// Concorrenza predefinita: numero di core disponibili.
pub fn default_workers() -> usize {
    std::thread::available_parallelism().map_or(4, std::num::NonZero::get)
}

impl JobRunner {
    pub fn new(workers: usize) -> Self {
        let shared = Arc::new(Shared::default());
        let workers = (0..workers.max(1))
            .filter_map(|i| {
                let shared = Arc::clone(&shared);
                std::thread::Builder::new()
                    .name(format!("job-{i}"))
                    .spawn(move || worker(&shared))
                    .inspect_err(|error| tracing::error!(%error, "avvio di un worker fallito"))
                    .ok()
            })
            .collect();
        Self { shared, workers }
    }

    /// Accoda un lavoro per `repo`. `exclusive`: non può girare insieme ad altri job esclusivi sullo stesso repo.
    pub fn submit(&self, repo: PathBuf, exclusive: bool, work: impl FnOnce() + Send + 'static) {
        self.handle().submit(repo, exclusive, work);
    }

    /// Handle clonabile per accodare lavoro da dentro un job (es. il repo successivo di un'operazione).
    pub fn handle(&self) -> RunnerHandle {
        RunnerHandle {
            shared: Arc::clone(&self.shared),
        }
    }
}

/// Accoda lavoro sul [`JobRunner`] che l'ha creato.
#[derive(Clone)]
pub struct RunnerHandle {
    shared: Arc<Shared>,
}

impl std::fmt::Debug for RunnerHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("RunnerHandle")
    }
}

impl RunnerHandle {
    pub fn submit(&self, repo: PathBuf, exclusive: bool, work: impl FnOnce() + Send + 'static) {
        let mut s = self.shared.lock();
        s.queue.push_back(Job {
            repo,
            exclusive,
            work: Box::new(work),
        });
        drop(s);
        self.shared.cv.notify_one();
    }

    /// Job in coda e in esecuzione.
    pub fn load(&self) -> (usize, usize) {
        let s = self.shared.lock();
        (s.queue.len(), s.running)
    }
}

impl Drop for JobRunner {
    fn drop(&mut self) {
        // I worker escono appena finito il job corrente; non si attendono (un fetch può durare minuti e
        // viene comunque annullato dal suo token).
        self.shared.lock().shutdown = true;
        self.shared.cv.notify_all();
    }
}

fn worker(shared: &Shared) {
    loop {
        let job = {
            let mut s = shared.lock();
            loop {
                if s.shutdown {
                    return;
                }
                let runnable = s
                    .queue
                    .iter()
                    .position(|j| !j.exclusive || !s.busy.contains(&j.repo));
                if let Some(i) = runnable {
                    let Some(job) = s.queue.remove(i) else { continue };
                    if job.exclusive {
                        s.busy.insert(job.repo.clone());
                    }
                    s.running += 1;
                    break job;
                }
                s = shared.cv.wait(s).unwrap_or_else(PoisonError::into_inner);
            }
        };
        let Job {
            repo,
            exclusive,
            work,
        } = job;
        if std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)).is_err() {
            tracing::error!(repo = %repo.display(), "un job è andato in panic");
        }
        let mut s = shared.lock();
        s.running -= 1;
        if exclusive {
            s.busy.remove(&repo);
        }
        drop(s);
        // Un repo si è liberato: altri worker possono prendere job prima bloccati.
        shared.cv.notify_all();
    }
}
