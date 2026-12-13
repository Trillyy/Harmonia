//! Operazioni per repo usate dalle operazioni di massa e dalla dashboard: traducono il `GitBackend` in esiti
//! leggibili (ok / saltato con motivo / errore con dettaglio).

use harmonia_i18n::tr;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use harmonia_core::repo::{
    BranchPair, Cancel, CommitSummary, FetchSummary, Head, Progress, RepoHandle, RepoStatus,
};
use harmonia_git::{BranchNames, GitBackend, GitError};

use crate::bulk::{Outcome, RepoOp};
use crate::model::RepoEntry;

/// Timeout predefinito delle operazioni di rete (fetch, pull, push, clone) per repo.
pub const FETCH_TIMEOUT: Duration = Duration::from_secs(300);

static NETWORK_TIMEOUT_SECS: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(FETCH_TIMEOUT.as_secs());

/// Timeout delle operazioni di rete scelto nelle impostazioni (vale per tutte le operazioni successive).
pub fn set_network_timeout(timeout: Duration) {
    NETWORK_TIMEOUT_SECS.store(timeout.as_secs().max(10), std::sync::atomic::Ordering::Relaxed);
}

pub fn network_timeout() -> Duration {
    Duration::from_secs(NETWORK_TIMEOUT_SECS.load(std::sync::atomic::Ordering::Relaxed))
}

/// Perché un repo senza cartella viene saltato: da clonare, se ha un URL.
pub fn missing_folder(entry: &RepoEntry) -> &'static str {
    if entry.url.is_some() {
        tr().out_missing_to_clone()
    } else {
        tr().out_missing_folder()
    }
}

/// Esito che interrompe un'operazione prima del risultato: saltato o fallito.
pub(crate) type Stop = Outcome<std::convert::Infallible>;

/// Esegue `f` dopo aver aperto il repo; gli `Err` intermedi diventano l'esito.
pub(crate) fn with_repo<T: 'static>(
    backend: Arc<dyn GitBackend>,
    f: impl Fn(
        &dyn GitBackend,
        &RepoHandle,
        &RepoEntry,
        &Cancel,
        &mut dyn FnMut(Progress),
    ) -> Result<Outcome<T>, Stop>
    + Send
    + Sync
    + 'static,
) -> Arc<RepoOp<T>> {
    Arc::new(
        move |entry: &RepoEntry, cancel: &Cancel, progress: &mut dyn FnMut(Progress)| {
            if cancel.is_cancelled() {
                return Outcome::Skipped(tr().out_cancelled().into());
            }
            if !entry.path.exists() {
                return Outcome::Skipped(missing_folder(entry).into());
            }
            match backend.open(&entry.path) {
                Ok(repo) => match f(backend.as_ref(), &repo, entry, cancel, progress) {
                    Ok(done) => done,
                    Err(Outcome::Skipped(why)) => Outcome::Skipped(why),
                    Err(Outcome::Failed(error)) => Outcome::Failed(error),
                    Err(Outcome::Ok(never)) => match never {},
                },
                Err(e) => Outcome::Failed(e.to_string()),
            }
        },
    )
}

/// Risultato di git come esito per il report (annullamento e remote mancante = saltato).
pub(crate) fn outcome<T>(result: Result<T, GitError>) -> Outcome<T> {
    match result {
        Ok(value) => Outcome::Ok(value),
        Err(GitError::NoRemote) => Outcome::Skipped(tr().out_no_remote().into()),
        Err(GitError::Cancelled) => Outcome::Skipped(tr().out_cancelled().into()),
        Err(e) => Outcome::Failed(e.to_string()),
    }
}

pub(crate) fn names(backend: &dyn GitBackend, repo: &RepoHandle) -> Result<BranchNames, Stop> {
    backend
        .branch_names(repo)
        .map_err(|e| Outcome::Failed(e.to_string()))
}

/// Stato di un repo per una riga della dashboard.
#[derive(Debug, Clone)]
pub struct RepoSnapshot {
    pub handle: RepoHandle,
    pub status: RepoStatus,
    pub head_commit: Option<CommitSummary>,
    pub last_fetch: Option<SystemTime>,
    /// Nomi di branch, remote e tag (per le anteprime delle operazioni coordinate).
    pub names: BranchNames,
    /// Tempo impiegato a leggere lo stato.
    pub elapsed: Duration,
}

impl RepoSnapshot {
    pub fn branch(&self) -> String {
        match &self.status.head {
            Head::Branch { name, .. } | Head::Unborn { name } => name.clone(),
            Head::Detached(id) => format!("({})", id.short(8)),
        }
    }
}

/// Lettura dello stato per la dashboard (non esclusiva: non modifica il repo).
pub fn snapshot_op(backend: Arc<dyn GitBackend>) -> Arc<RepoOp<RepoSnapshot>> {
    with_repo(backend, |b, repo, _, _, _| {
        let started = Instant::now();
        let status = b
            .status_sequential(repo)
            .map_err(|e| Outcome::Failed(e.to_string()))?;
        let head_commit = match &status.head {
            Head::Branch { target, .. } | Head::Detached(target) => b.commit_summary(repo, target).ok(),
            Head::Unborn { .. } => None,
        };
        Ok(Outcome::Ok(RepoSnapshot {
            handle: repo.clone(),
            status,
            head_commit,
            last_fetch: b.last_fetch(repo),
            names: b.branch_names(repo).unwrap_or_default(),
            elapsed: started.elapsed(),
        }))
    })
}

/// Descrizione leggibile dell'esito di un fetch.
pub fn describe_fetch(s: &FetchSummary) -> String {
    if s.is_empty() {
        return tr().out_nothing_new().into();
    }
    tr().out_fetch_summary(s.new, s.updated, s.deleted)
}

/// Fetch di tutti i remote di un repo.
pub fn fetch_text_op(backend: Arc<dyn GitBackend>) -> Arc<RepoOp<String>> {
    with_repo(backend, |b, repo, _, cancel, progress| {
        Ok(outcome(
            b.fetch(repo, network_timeout(), cancel, progress)
                .map(|s| describe_fetch(&s)),
        ))
    })
}

/// Pull del branch corrente (dall'upstream o dalla sorgente scelta).
pub fn pull_op(
    backend: Arc<dyn GitBackend>,
    options: harmonia_core::repo::PullOptions,
) -> Arc<RepoOp<String>> {
    with_repo(backend, move |b, repo, _, cancel, progress| {
        let text = match &options.source {
            Some(s) => tr().out_updated_from(&s.full_name()),
            None => tr().out_updated().into(),
        };
        Ok(outcome(
            b.pull(repo, &options, network_timeout(), cancel, progress)
                .map(|()| text),
        ))
    })
}

pub fn fetch_remote_text_op(backend: Arc<dyn GitBackend>, remote: String) -> Arc<RepoOp<String>> {
    with_repo(backend, move |b, repo, _, cancel, progress| {
        if !names(b, repo)?.remotes.contains(&remote) {
            return Ok(Outcome::Skipped(tr().out_remote_missing(&remote)));
        }
        Ok(outcome(
            b.fetch_remote(repo, &remote, network_timeout(), cancel, progress)
                .map(|s| describe_fetch(&s)),
        ))
    })
}

/// Push del branch corrente.
pub fn push_op(
    backend: Arc<dyn GitBackend>,
    options: harmonia_core::repo::PushOptions,
) -> Arc<RepoOp<String>> {
    with_repo(backend, move |b, repo, _, cancel, progress| {
        Ok(outcome(
            b.push(repo, &options, network_timeout(), cancel, progress)
                .map(|()| tr().out_published().into()),
        ))
    })
}

/// Push di più branch locali sullo stesso remote, in un solo `git push`.
pub fn push_branches_op(
    backend: Arc<dyn GitBackend>,
    remote: String,
    branches: Vec<BranchPair>,
    force_with_lease: bool,
) -> Arc<RepoOp<String>> {
    with_repo(backend, move |b, repo, _, cancel, progress| {
        let pushed = b.push_branches(
            repo,
            &remote,
            &branches,
            force_with_lease,
            network_timeout(),
            cancel,
            progress,
        );
        Ok(outcome(
            pushed.map(|()| tr().out_branches_published(&branch_list(&branches))),
        ))
    })
}

/// Pull del branch corrente (se `current`) e avanzamento in fast-forward degli altri branch `others` dal
/// `remote`. Si ferma al primo errore.
pub fn pull_branches_op(
    backend: Arc<dyn GitBackend>,
    current: Option<(String, harmonia_core::repo::PullOptions)>,
    remote: String,
    others: Vec<BranchPair>,
) -> Arc<RepoOp<String>> {
    with_repo(backend, move |b, repo, _, cancel, progress| {
        let mut updated: Vec<&str> = Vec::new();
        if let Some((name, options)) = &current {
            if let Err(e) = b.pull(repo, options, network_timeout(), cancel, progress) {
                return Ok(outcome(Err(e)));
            }
            updated.push(name);
        }
        if !others.is_empty() {
            if let Err(e) =
                b.fast_forward_branches(repo, &remote, &others, network_timeout(), cancel, progress)
            {
                return Ok(match outcome(Err(e)) {
                    Outcome::Failed(msg) if !updated.is_empty() => Outcome::Failed(format!(
                        "{}\n{msg}",
                        tr().out_branches_updated(&updated.join(", "))
                    )),
                    other => other,
                });
            }
            updated.extend(others.iter().map(|b| b.local.as_str()));
        }
        Ok(Outcome::Ok(tr().out_branches_updated(&updated.join(", "))))
    })
}

fn branch_list(branches: &[BranchPair]) -> String {
    branches
        .iter()
        .map(|b| b.local.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}
