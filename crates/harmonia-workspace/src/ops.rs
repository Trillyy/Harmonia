//! Operazioni per repo usate dalle operazioni di massa e dalla dashboard: traducono il `GitBackend` in esiti
//! leggibili (ok / saltato con motivo / errore con dettaglio).

use harmonia_i18n::tr;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use harmonia_core::repo::{
    BranchPair, Cancel, CommitSummary, FetchSummary, Head, Progress, RepoHandle, RepoStatus,
};
use harmonia_git::{GitBackend, GitError};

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

fn open(
    backend: &dyn GitBackend,
    entry: &RepoEntry,
) -> Result<RepoHandle, Outcome<std::convert::Infallible>> {
    if !entry.path.exists() {
        let why = if entry.url.is_some() {
            tr().out_missing_to_clone()
        } else {
            tr().out_missing_folder()
        };
        return Err(Outcome::Skipped(why.into()));
    }
    backend
        .open(&entry.path)
        .map_err(|e| Outcome::Failed(e.to_string()))
}

fn retype<T>(o: Outcome<std::convert::Infallible>) -> Outcome<T> {
    match o {
        Outcome::Skipped(s) => Outcome::Skipped(s),
        Outcome::Failed(s) => Outcome::Failed(s),
        Outcome::Ok(never) => match never {},
    }
}

/// Fetch di tutti i remote di un repo.
pub fn fetch_op(backend: Arc<dyn GitBackend>) -> Arc<RepoOp<FetchSummary>> {
    Arc::new(
        move |entry: &RepoEntry, cancel: &Cancel, progress: &mut dyn FnMut(Progress)| {
            let handle = match open(backend.as_ref(), entry) {
                Ok(h) => h,
                Err(o) => return retype(o),
            };
            match backend.fetch(&handle, network_timeout(), cancel, progress) {
                Ok(summary) => Outcome::Ok(summary),
                Err(GitError::NoRemote) => Outcome::Skipped(tr().out_no_remote().into()),
                Err(GitError::Cancelled) => Outcome::Skipped(tr().out_cancelled().into()),
                Err(e) => Outcome::Failed(e.to_string()),
            }
        },
    )
}

/// Stato di un repo per una riga della dashboard.
#[derive(Debug, Clone)]
pub struct RepoSnapshot {
    pub handle: RepoHandle,
    pub status: RepoStatus,
    pub head_commit: Option<CommitSummary>,
    pub last_fetch: Option<SystemTime>,
    /// Nomi di branch, remote e tag (per le anteprime delle operazioni coordinate).
    pub names: harmonia_git::BranchNames,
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
    Arc::new(
        move |entry: &RepoEntry, _cancel: &Cancel, _progress: &mut dyn FnMut(Progress)| {
            let started = Instant::now();
            let handle = match open(backend.as_ref(), entry) {
                Ok(h) => h,
                Err(o) => return retype(o),
            };
            let status = match backend.status_sequential(&handle) {
                Ok(s) => s,
                Err(e) => return Outcome::Failed(e.to_string()),
            };
            let head_commit = match &status.head {
                Head::Branch { target, .. } | Head::Detached(target) => {
                    backend.commit_summary(&handle, target).ok()
                }
                Head::Unborn { .. } => None,
            };
            let last_fetch = backend.last_fetch(&handle);
            let names = backend.branch_names(&handle).unwrap_or_default();
            Outcome::Ok(RepoSnapshot {
                handle,
                status,
                head_commit,
                last_fetch,
                names,
                elapsed: started.elapsed(),
            })
        },
    )
}

/// Descrizione leggibile dell'esito di un fetch.
pub fn describe_fetch(s: &FetchSummary) -> String {
    if s.is_empty() {
        return tr().out_nothing_new().into();
    }
    tr().out_fetch_summary(s.new, s.updated, s.deleted)
}

/// Errore di un'operazione di rete come esito per il report (annullamento = saltato).
fn network_outcome(result: Result<String, GitError>) -> Outcome<String> {
    match result {
        Ok(text) => Outcome::Ok(text),
        Err(GitError::NoRemote) => Outcome::Skipped(tr().out_no_remote().into()),
        Err(GitError::Cancelled) => Outcome::Skipped(tr().out_cancelled().into()),
        Err(e) => Outcome::Failed(e.to_string()),
    }
}

/// Fetch con esito testuale (per il report generico delle operazioni di massa).
pub fn fetch_text_op(backend: Arc<dyn GitBackend>) -> Arc<RepoOp<String>> {
    let op = fetch_op(backend);
    Arc::new(
        move |entry: &RepoEntry, cancel: &Cancel, progress: &mut dyn FnMut(Progress)| match op(
            entry, cancel, progress,
        ) {
            Outcome::Ok(summary) => Outcome::Ok(describe_fetch(&summary)),
            Outcome::Skipped(s) => Outcome::Skipped(s),
            Outcome::Failed(s) => Outcome::Failed(s),
        },
    )
}

/// Pull del branch corrente (dall'upstream o dalla sorgente scelta).
pub fn pull_op(
    backend: Arc<dyn GitBackend>,
    options: harmonia_core::repo::PullOptions,
) -> Arc<RepoOp<String>> {
    Arc::new(
        move |entry: &RepoEntry, cancel: &Cancel, progress: &mut dyn FnMut(Progress)| {
            let handle = match open(backend.as_ref(), entry) {
                Ok(h) => h,
                Err(o) => return retype(o),
            };
            let text = match &options.source {
                Some(s) => tr().out_updated_from(&s.full_name()),
                None => tr().out_updated().into(),
            };
            network_outcome(
                backend
                    .pull(&handle, &options, network_timeout(), cancel, progress)
                    .map(|()| text),
            )
        },
    )
}

pub fn fetch_remote_text_op(backend: Arc<dyn GitBackend>, remote: String) -> Arc<RepoOp<String>> {
    Arc::new(
        move |entry: &RepoEntry, cancel: &Cancel, progress: &mut dyn FnMut(Progress)| {
            let handle = match open(backend.as_ref(), entry) {
                Ok(h) => h,
                Err(o) => return retype(o),
            };
            match backend.branch_names(&handle) {
                Ok(n) if !n.remotes.contains(&remote) => {
                    return Outcome::Skipped(tr().out_remote_missing(&remote));
                }
                Ok(_) => {}
                Err(e) => return Outcome::Failed(e.to_string()),
            }
            network_outcome(
                backend
                    .fetch_remote(&handle, &remote, network_timeout(), cancel, progress)
                    .map(|s| describe_fetch(&s)),
            )
        },
    )
}

/// Push del branch corrente.
pub fn push_op(
    backend: Arc<dyn GitBackend>,
    options: harmonia_core::repo::PushOptions,
) -> Arc<RepoOp<String>> {
    Arc::new(
        move |entry: &RepoEntry, cancel: &Cancel, progress: &mut dyn FnMut(Progress)| {
            let handle = match open(backend.as_ref(), entry) {
                Ok(h) => h,
                Err(o) => return retype(o),
            };
            network_outcome(
                backend
                    .push(&handle, &options, network_timeout(), cancel, progress)
                    .map(|()| tr().out_published().into()),
            )
        },
    )
}

/// Push di più branch locali sullo stesso remote, in un solo `git push`.
pub fn push_branches_op(
    backend: Arc<dyn GitBackend>,
    remote: String,
    branches: Vec<BranchPair>,
    force_with_lease: bool,
) -> Arc<RepoOp<String>> {
    Arc::new(
        move |entry: &RepoEntry, cancel: &Cancel, progress: &mut dyn FnMut(Progress)| {
            let handle = match open(backend.as_ref(), entry) {
                Ok(h) => h,
                Err(o) => return retype(o),
            };
            let names = branch_list(&branches);
            network_outcome(
                backend
                    .push_branches(
                        &handle,
                        &remote,
                        &branches,
                        force_with_lease,
                        network_timeout(),
                        cancel,
                        progress,
                    )
                    .map(|()| tr().out_branches_published(&names)),
            )
        },
    )
}

/// Pull del branch corrente (se `current`) e avanzamento in fast-forward degli altri branch `others` dal
/// `remote`. Si ferma al primo errore.
pub fn pull_branches_op(
    backend: Arc<dyn GitBackend>,
    current: Option<(String, harmonia_core::repo::PullOptions)>,
    remote: String,
    others: Vec<BranchPair>,
) -> Arc<RepoOp<String>> {
    Arc::new(
        move |entry: &RepoEntry, cancel: &Cancel, progress: &mut dyn FnMut(Progress)| {
            let handle = match open(backend.as_ref(), entry) {
                Ok(h) => h,
                Err(o) => return retype(o),
            };
            let mut updated: Vec<&str> = Vec::new();
            if let Some((name, options)) = &current {
                if let Err(e) = backend.pull(&handle, options, network_timeout(), cancel, progress) {
                    return network_outcome(Err(e));
                }
                updated.push(name);
            }
            if !others.is_empty() {
                if let Err(e) = backend.fast_forward_branches(
                    &handle,
                    &remote,
                    &others,
                    network_timeout(),
                    cancel,
                    progress,
                ) {
                    return match network_outcome(Err(e)) {
                        Outcome::Failed(msg) if !updated.is_empty() => Outcome::Failed(format!(
                            "{}
{msg}",
                            tr().out_branches_updated(&updated.join(", "))
                        )),
                        other => other,
                    };
                }
                updated.extend(others.iter().map(|b| b.local.as_str()));
            }
            Outcome::Ok(tr().out_branches_updated(&updated.join(", ")))
        },
    )
}

fn branch_list(branches: &[BranchPair]) -> String {
    branches
        .iter()
        .map(|b| b.local.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}
