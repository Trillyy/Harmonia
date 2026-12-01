//! Operazioni coordinate su più repo (PLAN.md §2.2, M4). Ognuna è un'operazione sul singolo repo che controlla
//! le precondizioni e, quando un repo non va toccato, restituisce `Skipped` con il motivo invece di un errore.
//!
//! Regole di sicurezza:
//! - checkout e pull possono saltare i repo con modifiche locali (`skip_dirty`, attivo di default nella UI);
//! - il push di massa non è mai forzato;
//! - il branch corrente non viene mai eliminato.

use std::sync::Arc;
use std::time::Duration;

use harmonia_core::repo::{
    Cancel, CommitOptions, Head, Progress, PullMode, PushOptions, RepoHandle, RepoStatus,
};
use harmonia_git::{GitBackend, GitError};

use crate::bulk::{Outcome, RepoOp};
use crate::command::{self, CommandError};
use crate::model::RepoEntry;
use crate::ops::FETCH_TIMEOUT;

/// Timeout dei comandi personalizzati (build e test possono essere lunghi).
pub const COMMAND_TIMEOUT: Duration = Duration::from_secs(30 * 60);

/// Cosa fare nei repo dove il branch richiesto non esiste.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MissingBranch {
    #[default]
    Skip,
    /// Crea il branch dal commit corrente (HEAD) e passa su di esso.
    CreateFromHead,
}

fn open(backend: &dyn GitBackend, entry: &RepoEntry) -> Result<RepoHandle, Outcome<String>> {
    if !entry.path.exists() {
        return Err(Outcome::Skipped("cartella mancante".into()));
    }
    backend
        .open(&entry.path)
        .map_err(|e| Outcome::Failed(e.to_string()))
}

fn status(backend: &dyn GitBackend, repo: &RepoHandle) -> Result<RepoStatus, Outcome<String>> {
    backend.status(repo).map_err(|e| Outcome::Failed(e.to_string()))
}

fn outcome(result: Result<String, GitError>) -> Outcome<String> {
    match result {
        Ok(text) => Outcome::Ok(text),
        Err(GitError::NoRemote) => Outcome::Skipped("nessun remote configurato".into()),
        Err(GitError::Cancelled) => Outcome::Skipped("annullato".into()),
        Err(e) => Outcome::Failed(e.to_string()),
    }
}

/// Esegue `f` dopo aver aperto il repo; gli `Err` intermedi diventano l'esito.
fn with_repo(
    backend: Arc<dyn GitBackend>,
    f: impl Fn(
        &dyn GitBackend,
        &RepoHandle,
        &RepoEntry,
        &Cancel,
        &mut dyn FnMut(Progress),
    ) -> Result<Outcome<String>, Outcome<String>>
    + Send
    + Sync
    + 'static,
) -> Arc<RepoOp<String>> {
    Arc::new(
        move |entry: &RepoEntry, cancel: &Cancel, progress: &mut dyn FnMut(Progress)| {
            if cancel.is_cancelled() {
                return Outcome::Skipped("annullato".into());
            }
            let repo = match open(backend.as_ref(), entry) {
                Ok(r) => r,
                Err(o) => return o,
            };
            f(backend.as_ref(), &repo, entry, cancel, progress).unwrap_or_else(|o| o)
        },
    )
}

fn names(backend: &dyn GitBackend, repo: &RepoHandle) -> Result<harmonia_git::BranchNames, Outcome<String>> {
    backend
        .branch_names(repo)
        .map_err(|e| Outcome::Failed(e.to_string()))
}

/// Crea `name` (da `start` o da HEAD) dove non esiste; eventualmente ci passa sopra.
pub fn create_branch_op(
    backend: Arc<dyn GitBackend>,
    name: String,
    start: Option<String>,
    checkout: bool,
) -> Arc<RepoOp<String>> {
    with_repo(backend, move |b, repo, _, _, _| {
        if names(b, repo)?.has_local(&name) {
            return Ok(Outcome::Skipped("il branch esiste già".into()));
        }
        if let Head::Unborn { .. } = b.head(repo).map_err(|e| Outcome::Failed(e.to_string()))?
            && start.is_none()
        {
            return Ok(Outcome::Skipped("repository senza commit".into()));
        }
        let text = if checkout { "creato e attivo" } else { "creato" };
        Ok(outcome(
            b.create_branch(repo, &name, start.as_deref(), checkout)
                .map(|()| text.into()),
        ))
    })
}

/// Passa su `name` in ogni repo. Se esiste solo come branch remoto, git crea il branch locale che lo segue.
pub fn checkout_op(
    backend: Arc<dyn GitBackend>,
    name: String,
    missing: MissingBranch,
    skip_dirty: bool,
) -> Arc<RepoOp<String>> {
    with_repo(backend, move |b, repo, _, _, _| {
        let st = status(b, repo)?;
        if st.head.branch_name() == Some(name.as_str()) {
            return Ok(Outcome::Ok("già attivo".into()));
        }
        if st.in_progress.is_some() || st.conflicts() > 0 {
            return Ok(Outcome::Skipped("operazione in corso o conflitti".into()));
        }
        if skip_dirty && st.is_dirty() {
            return Ok(Outcome::Skipped("modifiche locali".into()));
        }
        let n = names(b, repo)?;
        if n.has_local(&name) {
            return Ok(outcome(b.checkout(repo, &name).map(|()| "checkout".into())));
        }
        if n.has_remote(&name) {
            return Ok(outcome(
                b.checkout(repo, &name)
                    .map(|()| "creato dal branch remoto".into()),
            ));
        }
        Ok(match missing {
            MissingBranch::Skip => Outcome::Skipped("branch assente".into()),
            MissingBranch::CreateFromHead => outcome(
                b.create_branch(repo, &name, None, true)
                    .map(|()| "creato da HEAD".into()),
            ),
        })
    })
}

/// Elimina il branch locale `name`. Senza `force` git rifiuta i branch non uniti (esito: errore con il motivo).
pub fn delete_branch_op(backend: Arc<dyn GitBackend>, name: String, force: bool) -> Arc<RepoOp<String>> {
    with_repo(backend, move |b, repo, _, _, _| {
        let head = b.head(repo).map_err(|e| Outcome::Failed(e.to_string()))?;
        if head.branch_name() == Some(name.as_str()) {
            return Ok(Outcome::Skipped("è il branch corrente".into()));
        }
        if !names(b, repo)?.has_local(&name) {
            return Ok(Outcome::Skipped("branch assente".into()));
        }
        Ok(outcome(
            b.delete_branch(repo, &name, force).map(|()| "eliminato".into()),
        ))
    })
}

pub fn pull_all_op(backend: Arc<dyn GitBackend>, mode: PullMode, skip_dirty: bool) -> Arc<RepoOp<String>> {
    with_repo(backend, move |b, repo, _, cancel, progress| {
        let st = status(b, repo)?;
        if matches!(st.head, Head::Detached(_)) {
            return Ok(Outcome::Skipped("HEAD staccato".into()));
        }
        if st.upstream.is_none() {
            return Ok(Outcome::Skipped("nessun upstream".into()));
        }
        if st.in_progress.is_some() || st.conflicts() > 0 {
            return Ok(Outcome::Skipped("operazione in corso o conflitti".into()));
        }
        if skip_dirty && st.is_dirty() {
            return Ok(Outcome::Skipped("modifiche locali".into()));
        }
        Ok(outcome(
            b.pull(repo, mode, FETCH_TIMEOUT, cancel, progress)
                .map(|()| "aggiornato".into()),
        ))
    })
}

/// Push del branch corrente; mai forzato. Con `set_upstream` i branch senza upstream vengono pubblicati sul
/// remote preferito (`origin` o il primo).
pub fn push_all_op(backend: Arc<dyn GitBackend>, set_upstream: bool) -> Arc<RepoOp<String>> {
    with_repo(backend, move |b, repo, _, cancel, progress| {
        let st = status(b, repo)?;
        let Some(branch) = st.head.branch_name().map(str::to_owned) else {
            return Ok(Outcome::Skipped("HEAD staccato".into()));
        };
        if let Head::Unborn { .. } = st.head {
            return Ok(Outcome::Skipped("nessun commit".into()));
        }
        let mut options = PushOptions::default();
        if st.upstream.is_none() {
            if !set_upstream {
                return Ok(Outcome::Skipped("nessun upstream".into()));
            }
            let n = names(b, repo)?;
            let Some(remote) = n.preferred_remote() else {
                return Ok(Outcome::Skipped("nessun remote configurato".into()));
            };
            options.set_upstream = Some(remote.to_owned());
        }
        let text = match &options.set_upstream {
            Some(remote) => format!("pubblicato come {remote}/{branch}"),
            None => "pubblicato".into(),
        };
        Ok(outcome(
            b.push(repo, &options, FETCH_TIMEOUT, cancel, progress)
                .map(|()| text),
        ))
    })
}

/// Stesso messaggio in ogni repo, con ciò che ognuno ha in stage.
pub fn commit_op(backend: Arc<dyn GitBackend>, message: String, signoff: bool) -> Arc<RepoOp<String>> {
    with_repo(backend, move |b, repo, _, _, _| {
        let st = status(b, repo)?;
        if st.conflicts() > 0 {
            return Ok(Outcome::Skipped("conflitti da risolvere".into()));
        }
        let staged = st.files.iter().filter(|f| f.staged.is_some()).count();
        if staged == 0 {
            return Ok(Outcome::Skipped("niente in stage".into()));
        }
        let options = CommitOptions {
            amend: false,
            signoff,
        };
        let text = format!("commit di {staged} file");
        Ok(outcome(b.create_commit(repo, &message, options).map(|()| text)))
    })
}

/// Tag su HEAD in ogni repo; eventualmente pubblicato sul remote preferito.
pub fn tag_op(
    backend: Arc<dyn GitBackend>,
    name: String,
    message: Option<String>,
    push: bool,
) -> Arc<RepoOp<String>> {
    with_repo(backend, move |b, repo, _, cancel, progress| {
        let n = names(b, repo)?;
        if n.has_tag(&name) {
            return Ok(Outcome::Skipped("tag già presente".into()));
        }
        if let Head::Unborn { .. } = b.head(repo).map_err(|e| Outcome::Failed(e.to_string()))? {
            return Ok(Outcome::Skipped("repository senza commit".into()));
        }
        if let Err(e) = b.create_tag(repo, &name, message.as_deref()) {
            return Ok(Outcome::Failed(e.to_string()));
        }
        if !push {
            return Ok(Outcome::Ok("creato".into()));
        }
        let Some(remote) = n.preferred_remote() else {
            return Ok(Outcome::Ok("creato (nessun remote: non pubblicato)".into()));
        };
        Ok(
            match b.push_tag(repo, remote, &name, FETCH_TIMEOUT, cancel, progress) {
                Ok(()) => Outcome::Ok(format!("creato e pubblicato su {remote}")),
                Err(e) => Outcome::Failed(format!("creato in locale, push non riuscito: {e}")),
            },
        )
    })
}

/// Clona i repo che hanno un URL e una cartella mancante (o vuota).
pub fn clone_op(backend: Arc<dyn GitBackend>) -> Arc<RepoOp<String>> {
    Arc::new(
        move |entry: &RepoEntry, cancel: &Cancel, progress: &mut dyn FnMut(Progress)| {
            let Some(url) = &entry.url else {
                return Outcome::Skipped("nessun URL".into());
            };
            let non_empty = std::fs::read_dir(&entry.path).is_ok_and(|mut d| d.next().is_some());
            if non_empty {
                return Outcome::Skipped("cartella già presente".into());
            }
            outcome(
                backend
                    .clone_repo(
                        url,
                        &entry.path,
                        entry.branch.as_deref(),
                        FETCH_TIMEOUT,
                        cancel,
                        progress,
                    )
                    .map(|()| "clonato".into()),
            )
        },
    )
}

/// Comando personalizzato: esito `Ok` con l'output se termina con codice 0, altrimenti `Failed` con l'output.
pub fn command_op(command_line: String) -> Arc<RepoOp<String>> {
    Arc::new(
        move |entry: &RepoEntry, cancel: &Cancel, _: &mut dyn FnMut(Progress)| {
            if !entry.path.is_dir() {
                return Outcome::Skipped("cartella mancante".into());
            }
            match command::run(&command_line, &entry.path, COMMAND_TIMEOUT, cancel) {
                Ok(r) => {
                    let mut out = r.output;
                    if r.truncated {
                        out.insert_str(0, "[…output troncato, ultime righe]\n");
                    }
                    match r.exit_code {
                        Some(0) => Outcome::Ok(out),
                        Some(code) => Outcome::Failed(format!("{out}\n[codice di uscita {code}]")),
                        None => Outcome::Failed(format!("{out}\n[terminato da un segnale]")),
                    }
                }
                Err(CommandError::Cancelled) => Outcome::Skipped("annullato".into()),
                Err(CommandError::Timeout(s)) => Outcome::Failed(format!("tempo scaduto dopo {s} s")),
                Err(CommandError::Spawn(e)) => Outcome::Failed(format!("impossibile avviare la shell: {e}")),
            }
        },
    )
}
