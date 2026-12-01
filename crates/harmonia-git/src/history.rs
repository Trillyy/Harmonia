//! Caricamento in streaming della history di un repo con `gix`, su un thread dedicato.
//!
//! Il thread decodifica i commit fuori da ogni lock e li pubblica a batch nella [`History`] condivisa
//! (il write lock dura solo il tempo di accodare un batch). La prima pagina è piccola, così la UI mostra
//! subito qualcosa; i batch successivi sono più grandi per ridurre i lock e i repaint.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use gix::revision::walk::Sorting;
use gix::traverse::commit::simple::CommitTimeOrder;
use harmonia_core::graph::Parent;
use harmonia_core::history::{CommitInput, CommitOrder, History, LoadState};
use harmonia_core::{Oid, RefKind, RefLabel};

use crate::GitError;

const FIRST_PAGE: usize = 200;
const BATCH: usize = 1024;
/// Pubblica comunque un batch parziale dopo questo intervallo (repo lenti / cold cache).
const MAX_BATCH_DELAY: Duration = Duration::from_millis(50);

pub type SharedHistory = Arc<RwLock<History>>;

/// Sotto questo numero di commit il topo-order senza commit-graph resta nel budget della prima pagina
/// (misura spike: ~10 µs/commit di preparazione → 10.000 commit ≈ 100 ms, più la sonda).
const SMALL_REPO_COMMITS: usize = 10_000;

fn sorting(order: CommitOrder) -> Sorting {
    match order {
        CommitOrder::Date | CommitOrder::Auto => Sorting::ByCommitTime(CommitTimeOrder::NewestFirst),
        CommitOrder::GitDate => Sorting::DateOrder,
        CommitOrder::Topo => Sorting::TopoOrder,
    }
}

/// Risolve [`CommitOrder::Auto`]: topo-order se il repo ha il commit-graph (preparazione incrementale) o è
/// piccolo; altrimenti ordine per data in streaming, che dà subito la prima pagina anche su repo enormi.
/// "Piccolo" si verifica con una sonda che conta i commit fino a [`SMALL_REPO_COMMITS`] senza decodificare
/// messaggi e autori; la sonda riscalda anche la cache degli oggetti usata subito dopo.
fn resolve_order(
    repo: &gix::Repository,
    tips: &[gix::ObjectId],
    requested: CommitOrder,
) -> (CommitOrder, String) {
    if requested != CommitOrder::Auto {
        return (requested, "scelto esplicitamente".into());
    }
    if let Ok(Some(graph)) = repo.commit_graph_if_enabled() {
        return (
            CommitOrder::Topo,
            format!("commit-graph presente ({} commit)", graph.num_commits()),
        );
    }
    let probe_started = Instant::now();
    let count = repo
        .rev_walk(tips.iter().copied())
        .sorting(Sorting::BreadthFirst)
        .all()
        .map(|walk| walk.take(SMALL_REPO_COMMITS).take_while(Result::is_ok).count())
        .unwrap_or(SMALL_REPO_COMMITS);
    let probe = probe_started.elapsed();
    if count < SMALL_REPO_COMMITS {
        (
            CommitOrder::Topo,
            format!("repo piccolo ({count} commit, sonda {probe:?})"),
        )
    } else {
        (
            CommitOrder::Date,
            format!("repo grande senza commit-graph (≥ {SMALL_REPO_COMMITS} commit, sonda {probe:?})"),
        )
    }
}

/// Caricamento in corso. Rilasciarlo annulla il caricamento.
#[derive(Debug)]
pub struct HistoryLoader {
    pub history: SharedHistory,
    cancel: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl HistoryLoader {
    /// Avvia il caricamento di tutta la history di `path` (tutti i ref), dal commit più recente.
    /// `notify` viene chiamato dopo ogni batch pubblicato (es. per richiedere un repaint).
    pub fn spawn(path: &Path, order: CommitOrder, notify: impl Fn() + Send + 'static) -> Self {
        let history = SharedHistory::default();
        let cancel = Arc::new(AtomicBool::new(false));
        let thread = {
            let (history, cancel, path) = (Arc::clone(&history), Arc::clone(&cancel), path.to_path_buf());
            std::thread::Builder::new()
                .name("history-loader".into())
                .spawn(move || run(&path, order, &history, &cancel, &notify))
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
        self.cancel.store(true, Ordering::Relaxed);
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

fn run(path: &Path, order: CommitOrder, history: &SharedHistory, cancel: &AtomicBool, notify: &dyn Fn()) {
    let started = Instant::now();
    let state = match load(path, order, history, cancel, notify, started) {
        Ok(true) => LoadState::Done {
            elapsed: started.elapsed(),
        },
        Ok(false) => LoadState::Cancelled,
        Err(e) => LoadState::Failed(e.to_string()),
    };
    {
        let mut h = write(history);
        tracing::info!(
            repo = %path.display(),
            ?order,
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

fn oid(id: &gix::oid) -> Oid {
    // Gli id di gix sono sempre a 20 o 32 byte.
    Oid::from_bytes(id.as_bytes()).unwrap_or_else(|| unreachable!("hash di lunghezza inattesa"))
}

/// Restituisce `Ok(false)` se annullato.
fn load(
    path: &Path,
    order: CommitOrder,
    history: &SharedHistory,
    cancel: &AtomicBool,
    notify: &dyn Fn(),
    started: Instant,
) -> Result<bool, GitError> {
    let mut repo = gix::open(path).map_err(|e| GitError::Open(e.to_string()))?;
    // Il walk legge ogni commit e poi lo rileggiamo per autore e messaggio: la cache evita il doppio accesso al pack.
    repo.object_cache_size_if_unset(16 * 1024 * 1024);

    let (tips, refs) = collect_refs(&repo)?;
    write(history).refs = refs;
    if tips.is_empty() {
        return Ok(true);
    }

    let (order, reason) = resolve_order(&repo, &tips, order);
    tracing::info!(?order, %reason, "ordine dei commit");
    write(history).order = Some(order);

    let walk = repo
        .rev_walk(tips)
        .sorting(sorting(order))
        .all()
        .map_err(|e| GitError::Walk(e.to_string()))?;

    let mut batch: Vec<CommitInput> = Vec::with_capacity(FIRST_PAGE);
    let mut limit = FIRST_PAGE;
    // Commit già emessi: serve al layout per i genitori fuori ordine. Sta nel thread del loader, così
    // la sua crescita (rehash di centinaia di migliaia di voci) non avviene mai sotto il lock letto dalla UI.
    let mut shown: HashSet<Oid> = HashSet::new();
    let mut last_flush = Instant::now();
    let flush = |batch: &mut Vec<CommitInput>| {
        let mut h = write(history);
        if h.first_page.is_none() {
            h.first_page = Some(started.elapsed());
        }
        for c in batch.drain(..) {
            h.push(c);
        }
        drop(h);
        notify();
    };

    for info in walk {
        if cancel.load(Ordering::Relaxed) {
            return Ok(false);
        }
        let info = info.map_err(|e| GitError::Walk(e.to_string()))?;
        let commit = info.object().map_err(|e| GitError::Walk(e.to_string()))?;
        let decoded = commit.decode().map_err(|e| GitError::Walk(e.to_string()))?;
        let author = decoded.author().map(|s| s.name.to_string()).unwrap_or_default();
        let id = oid(&info.id);
        let parents = info
            .parent_ids
            .iter()
            .map(|p| {
                let id = oid(p);
                Parent {
                    id,
                    already_shown: shown.contains(&id),
                }
            })
            .collect();
        shown.insert(id);
        batch.push(CommitInput {
            id,
            parents,
            author,
            time: info.commit_time.unwrap_or_default(),
            summary: decoded.message_summary().to_string(),
        });
        if batch.len() >= limit || last_flush.elapsed() >= MAX_BATCH_DELAY {
            flush(&mut batch);
            limit = BATCH;
            last_flush = Instant::now();
        }
    }
    if !batch.is_empty() {
        flush(&mut batch);
    }
    Ok(true)
}

type Refs = HashMap<Oid, Vec<RefLabel>>;

/// Punte del walk (tutti i ref che puntano a commit) ed etichette per commit.
fn collect_refs(repo: &gix::Repository) -> Result<(Vec<gix::ObjectId>, Refs), GitError> {
    let err = |e: &dyn std::fmt::Display| GitError::Refs(e.to_string());
    let head_name = repo.head_name().map_err(|e| err(&e))?;
    let mut tips = Vec::new();
    let mut refs: Refs = HashMap::new();

    let platform = repo.references().map_err(|e| err(&e))?;
    for reference in platform.all().map_err(|e| err(&e))? {
        let Ok(mut reference) = reference else { continue };
        let full = reference.name().as_bstr().to_string();
        let (kind, name) = if let Some(n) = full.strip_prefix("refs/heads/") {
            (RefKind::LocalBranch, n)
        } else if let Some(n) = full.strip_prefix("refs/remotes/") {
            if n.ends_with("/HEAD") {
                continue;
            }
            (RefKind::RemoteBranch, n)
        } else if let Some(n) = full.strip_prefix("refs/tags/") {
            (RefKind::Tag, n)
        } else if full == "refs/stash" {
            (RefKind::Stash, "stash")
        } else {
            continue;
        };
        // I tag annotati vanno sbucciati fino al commit; ref verso oggetti non-commit vengono ignorati.
        let Ok(id) = reference.peel_to_id() else { continue };
        let Ok(object) = id.object() else { continue };
        if object.kind != gix::object::Kind::Commit {
            continue;
        }
        let is_head = head_name.as_ref().is_some_and(|h| h.as_bstr() == full.as_bytes());
        let id = id.detach();
        if kind != RefKind::Stash {
            tips.push(id);
        }
        refs.entry(oid(&id)).or_default().push(RefLabel {
            name: name.to_owned(),
            kind,
            is_head,
        });
    }

    // HEAD staccato (detached): non è un branch ma va mostrato e visitato.
    if head_name.is_none()
        && let Ok(id) = repo.head_id()
    {
        let id = id.detach();
        tips.push(id);
        refs.entry(oid(&id)).or_default().push(RefLabel {
            name: "HEAD".into(),
            kind: RefKind::Head,
            is_head: true,
        });
    }

    for labels in refs.values_mut() {
        // HEAD prima, poi locali, remoti, tag.
        labels.sort_by_key(|l| (!l.is_head, l.kind as u8, l.name.clone()));
    }
    tips.sort();
    tips.dedup();
    Ok((tips, refs))
}
