//! Operazioni coordinate su più repo (PLAN.md §2.2, M4). Ognuna è un'operazione sul singolo repo che controlla
//! le precondizioni e, quando un repo non va toccato, restituisce `Skipped` con il motivo invece di un errore.
//!
//! Regole di sicurezza:
//! - checkout e pull possono saltare i repo con modifiche locali (`skip_dirty`, attivo di default nella UI);
//! - il push di massa non è mai forzato;
//! - il branch corrente non viene mai eliminato.

use harmonia_i18n::tr;
use std::sync::Arc;
use std::time::Duration;

use harmonia_core::repo::{
    Cancel, CommitOptions, Head, InProgress, Integration, Progress, PullMode, PullOptions, PushOptions,
    RemoteTarget, RepoHandle, RepoStatus, Sequence, Upstream,
};
use harmonia_git::{ConfigScope, GitBackend, GitError};

use crate::bulk::{Outcome, RepoOp};
use crate::command::{self, CommandError};
use crate::model::{Identity, RepoEntry};
use crate::ops::network_timeout;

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
        return Err(Outcome::Skipped(tr().out_missing_folder().into()));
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
        Err(GitError::NoRemote) => Outcome::Skipped(tr().out_no_remote().into()),
        Err(GitError::Cancelled) => Outcome::Skipped(tr().out_cancelled().into()),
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
                return Outcome::Skipped(tr().out_cancelled().into());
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
            return Ok(Outcome::Skipped(tr().out_branch_exists().into()));
        }
        if let Head::Unborn { .. } = b.head(repo).map_err(|e| Outcome::Failed(e.to_string()))?
            && start.is_none()
        {
            return Ok(Outcome::Skipped(tr().out_no_commits_repo().into()));
        }
        let text = if checkout {
            tr().out_created_active()
        } else {
            tr().out_created()
        };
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
            return Ok(Outcome::Skipped(tr().out_already_active().into()));
        }
        if st.in_progress.is_some() || st.conflicts() > 0 {
            return Ok(Outcome::Skipped(tr().out_operation_or_conflicts().into()));
        }
        if skip_dirty && st.is_dirty() {
            return Ok(Outcome::Skipped(tr().out_local_changes().into()));
        }
        let n = names(b, repo)?;
        if n.has_local(&name) {
            return Ok(outcome(
                b.checkout(repo, &name).map(|()| tr().out_checkout().into()),
            ));
        }
        if n.has_remote(&name) {
            return Ok(outcome(
                b.checkout(repo, &name)
                    .map(|()| tr().out_created_from_remote().into()),
            ));
        }
        Ok(match missing {
            MissingBranch::Skip => Outcome::Skipped(tr().out_branch_missing().into()),
            MissingBranch::CreateFromHead => outcome(
                b.create_branch(repo, &name, None, true)
                    .map(|()| tr().out_created_from_head().into()),
            ),
        })
    })
}

/// Elimina il branch locale `name`. Senza `force` git rifiuta i branch non uniti (esito: errore con il motivo).
pub fn delete_branch_op(backend: Arc<dyn GitBackend>, name: String, force: bool) -> Arc<RepoOp<String>> {
    with_repo(backend, move |b, repo, _, _, _| {
        let head = b.head(repo).map_err(|e| Outcome::Failed(e.to_string()))?;
        if head.branch_name() == Some(name.as_str()) {
            return Ok(Outcome::Skipped(tr().out_current_branch().into()));
        }
        if !names(b, repo)?.has_local(&name) {
            return Ok(Outcome::Skipped(tr().out_branch_missing().into()));
        }
        Ok(outcome(
            b.delete_branch(repo, &name, force)
                .map(|()| tr().out_deleted().into()),
        ))
    })
}

pub fn pull_all_op(
    backend: Arc<dyn GitBackend>,
    mode: PullMode,
    skip_dirty: bool,
    remote: Option<String>,
) -> Arc<RepoOp<String>> {
    with_repo(backend, move |b, repo, _, cancel, progress| {
        let st = status(b, repo)?;
        let Some(branch) = st.head.branch_name().map(str::to_owned) else {
            return Ok(Outcome::Skipped(tr().out_detached_head().into()));
        };
        let source = match &remote {
            Some(r) => {
                if !names(b, repo)?.remotes.contains(r) {
                    return Ok(Outcome::Skipped(tr().out_remote_missing(r)));
                }
                Some(RemoteTarget::new(r.as_str(), branch))
            }
            None if st.upstream.is_none() => {
                return Ok(Outcome::Skipped(tr().out_no_upstream().into()));
            }
            None => None,
        };
        if st.in_progress.is_some() || st.conflicts() > 0 {
            return Ok(Outcome::Skipped(tr().out_operation_or_conflicts().into()));
        }
        if skip_dirty && st.is_dirty() {
            return Ok(Outcome::Skipped(tr().out_local_changes().into()));
        }
        let text = match &source {
            Some(s) => tr().out_updated_from(&s.full_name()),
            None => tr().out_updated().into(),
        };
        let options = PullOptions {
            mode,
            source,
            set_upstream: false,
        };
        Ok(outcome(
            b.pull(repo, &options, network_timeout(), cancel, progress)
                .map(|()| text),
        ))
    })
}

/// Push del branch corrente; mai forzato.
/// - Senza `remote`: verso l'upstream; con `set_upstream` i branch che non ne hanno uno vengono pubblicati sul
///   remote preferito (`origin` o il primo).
/// - Con `remote`: sempre su `<remote>/<branch corrente>`; l'upstream cambia solo con `set_upstream`. I repo
///   senza quel remote vengono saltati.
pub fn push_all_op(
    backend: Arc<dyn GitBackend>,
    set_upstream: bool,
    remote: Option<String>,
) -> Arc<RepoOp<String>> {
    with_repo(backend, move |b, repo, _, cancel, progress| {
        let st = status(b, repo)?;
        let Some(branch) = st.head.branch_name().map(str::to_owned) else {
            return Ok(Outcome::Skipped(tr().out_detached_head().into()));
        };
        if let Head::Unborn { .. } = st.head {
            return Ok(Outcome::Skipped(tr().out_no_commit().into()));
        }
        let mut options = PushOptions::default();
        match &remote {
            Some(r) => {
                if !names(b, repo)?.remotes.contains(r) {
                    return Ok(Outcome::Skipped(tr().out_remote_missing(r)));
                }
                options.target = Some(RemoteTarget::new(r.as_str(), branch.as_str()));
                options.set_upstream = set_upstream;
            }
            None if st.upstream.is_none() => {
                if !set_upstream {
                    return Ok(Outcome::Skipped(tr().out_no_upstream().into()));
                }
                let n = names(b, repo)?;
                let Some(r) = n.preferred_remote() else {
                    return Ok(Outcome::Skipped(tr().out_no_remote().into()));
                };
                options.target = Some(RemoteTarget::new(r, branch.as_str()));
                options.set_upstream = true;
            }
            // Verso l'upstream, in modo esplicito: `git push` senza argomenti con `push.default=simple` (il default)
            // fallisce se l'upstream ha un nome diverso dal branch locale.
            None => options.target = st.upstream.as_ref().and_then(Upstream::target),
        }
        let text = match &options.target {
            Some(t) => tr().out_published_as(&t.remote, &t.branch),
            None => tr().out_published().into(),
        };
        Ok(outcome(
            b.push(repo, &options, network_timeout(), cancel, progress)
                .map(|()| text),
        ))
    })
}

/// Il branch da cui fare merge: quello locale `name`, il branch remoto con nome completo `name` (`origin/main`)
/// oppure, se `name` esiste solo sui remote, la sua copia sul remote preferito (`origin` o il primo).
pub fn merge_source(n: &harmonia_git::BranchNames, name: &str) -> Option<String> {
    if n.has_local(name) || n.remote.iter().any(|r| r == name) {
        return Some(name.to_owned());
    }
    let on = |remote: &str| format!("{remote}/{name}");
    n.preferred_remote()
        .map(on)
        .filter(|full| n.remote.contains(full))
        .or_else(|| {
            n.remotes
                .iter()
                .map(|r| on(r))
                .find(|full| n.remote.contains(full))
        })
}

/// Unisce `name` nel branch corrente di ogni repo. Se il merge si ferma sui conflitti, con `keep_conflicts` resta
/// in corso da risolvere nel repo, altrimenti viene annullato e il repo torna com'era.
pub fn merge_op(
    backend: Arc<dyn GitBackend>,
    name: String,
    no_ff: bool,
    skip_dirty: bool,
    keep_conflicts: bool,
) -> Arc<RepoOp<String>> {
    with_repo(backend, move |b, repo, _, _, _| {
        let st = status(b, repo)?;
        let current = match &st.head {
            Head::Detached(_) => return Ok(Outcome::Skipped(tr().out_detached_head().into())),
            Head::Unborn { .. } => return Ok(Outcome::Skipped(tr().out_no_commits_repo().into())),
            head => head.branch_name().unwrap_or_default().to_owned(),
        };
        let Some(source) = merge_source(&names(b, repo)?, &name) else {
            return Ok(Outcome::Skipped(tr().out_branch_missing().into()));
        };
        if source == current {
            return Ok(Outcome::Skipped(tr().out_current_branch().into()));
        }
        if st.in_progress.is_some() || st.conflicts() > 0 {
            return Ok(Outcome::Skipped(tr().out_operation_or_conflicts().into()));
        }
        if skip_dirty && st.is_dirty() {
            return Ok(Outcome::Skipped(tr().out_local_changes().into()));
        }
        if b.divergence_between(repo, "HEAD", &source)
            .is_some_and(|d| d.behind == 0)
        {
            return Ok(Outcome::Ok(tr().out_already_up_to_date().into()));
        }
        Ok(match b.merge(repo, &source, no_ff) {
            Ok(Integration::Done) => Outcome::Ok(tr().out_merged_into(&source, &current)),
            Ok(Integration::Conflicts) if keep_conflicts => {
                Outcome::Failed(tr().out_merge_conflicts_kept().into())
            }
            Ok(Integration::Conflicts) => match b.sequence(repo, InProgress::Merge, Sequence::Abort) {
                Ok(_) => Outcome::Failed(tr().out_merge_conflicts_aborted().into()),
                Err(e) => Outcome::Failed(tr().out_merge_abort_failed(&e.to_string())),
            },
            Err(e) => outcome(Err(e)),
        })
    })
}

/// Mette in stage tutte le modifiche della working tree (anche i file nuovi e quelli eliminati), come «Stage
/// tutto» nella working copy. Salta i repo con un merge, un rebase o dei conflitti in corso: lì lo stage
/// segnerebbe i conflitti come risolti.
pub fn stage_all_op(backend: Arc<dyn GitBackend>) -> Arc<RepoOp<String>> {
    with_repo(backend, move |b, repo, _, _, _| {
        let st = status(b, repo)?;
        if st.in_progress.is_some() || st.conflicts() > 0 {
            return Ok(Outcome::Skipped(tr().out_operation_or_conflicts().into()));
        }
        let paths: Vec<_> = st
            .files
            .into_iter()
            .filter(|f| f.unstaged.is_some())
            .map(|f| f.path)
            .collect();
        if paths.is_empty() {
            return Ok(Outcome::Skipped(tr().out_nothing_to_stage().into()));
        }
        let text = tr().out_staged_files(paths.len());
        Ok(outcome(b.stage(repo, &paths).map(|()| text)))
    })
}

/// Stesso messaggio in ogni repo, con ciò che ognuno ha in stage.
pub fn commit_op(backend: Arc<dyn GitBackend>, message: String, signoff: bool) -> Arc<RepoOp<String>> {
    with_repo(backend, move |b, repo, _, _, _| {
        let st = status(b, repo)?;
        if st.conflicts() > 0 {
            return Ok(Outcome::Skipped(tr().out_conflicts_to_resolve().into()));
        }
        let staged = st.files.iter().filter(|f| f.staged.is_some()).count();
        if staged == 0 {
            return Ok(Outcome::Skipped(tr().out_nothing_staged().into()));
        }
        let options = CommitOptions {
            amend: false,
            signoff,
        };
        let text = tr().out_committed_files(staged);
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
            return Ok(Outcome::Skipped(tr().out_tag_exists().into()));
        }
        if let Head::Unborn { .. } = b.head(repo).map_err(|e| Outcome::Failed(e.to_string()))? {
            return Ok(Outcome::Skipped(tr().out_no_commits_repo().into()));
        }
        if let Err(e) = b.create_tag(repo, &name, message.as_deref(), None) {
            return Ok(Outcome::Failed(e.to_string()));
        }
        if !push {
            return Ok(Outcome::Ok(tr().out_created().into()));
        }
        let Some(remote) = n.preferred_remote() else {
            return Ok(Outcome::Ok(tr().out_created_no_remote().into()));
        };
        Ok(
            match b.push_tag(repo, remote, &name, network_timeout(), cancel, progress) {
                Ok(()) => Outcome::Ok(tr().out_tag_pushed(remote)),
                Err(e) => Outcome::Failed(tr().out_tag_push_failed(e)),
            },
        )
    })
}

/// Elimina il tag in ogni repo che lo ha; con `remote` anche sul remote preferito.
pub fn delete_tag_op(backend: Arc<dyn GitBackend>, name: String, remote: bool) -> Arc<RepoOp<String>> {
    with_repo(backend, move |b, repo, _, cancel, progress| {
        let n = names(b, repo)?;
        if !n.has_tag(&name) {
            return Ok(Outcome::Skipped(tr().out_tag_missing().into()));
        }
        if let Err(e) = b.delete_tag(repo, &name) {
            return Ok(Outcome::Failed(e.to_string()));
        }
        if !remote {
            return Ok(Outcome::Ok(tr().out_deleted().into()));
        }
        let Some(r) = n.preferred_remote() else {
            return Ok(Outcome::Ok(tr().out_deleted_no_remote().into()));
        };
        Ok(
            match b.delete_remote_tag(repo, r, &name, network_timeout(), cancel, progress) {
                Ok(()) => Outcome::Ok(tr().out_tag_deleted_remote(r)),
                Err(e) => Outcome::Failed(tr().out_tag_remote_delete_failed(e)),
            },
        )
    })
}

/// Scrive l'identità nella configurazione locale di ogni repo; salta quelli che ce l'hanno già.
pub fn identity_op(backend: Arc<dyn GitBackend>, identity: Identity) -> Arc<RepoOp<String>> {
    with_repo(backend, move |b, repo, _, _, _| {
        let get = |key: &str| b.config_get(Some(repo), ConfigScope::Local, key).ok().flatten();
        let (name, email) = (get("user.name"), get("user.email"));
        if name.as_deref() == Some(identity.name.as_str())
            && email.as_deref() == Some(identity.email.as_str())
        {
            return Ok(Outcome::Skipped(tr().out_identity_same().into()));
        }
        if let Err(e) = set_identity(b, repo, &identity) {
            return Ok(Outcome::Failed(e.to_string()));
        }
        Ok(Outcome::Ok(match (name, email) {
            (None, None) => tr().out_identity_set(&identity.to_string()),
            (n, e) => {
                tr().out_identity_replaced(&format!("{} <{}>", n.unwrap_or_default(), e.unwrap_or_default()))
            }
        }))
    })
}

fn set_identity(b: &dyn GitBackend, repo: &RepoHandle, identity: &Identity) -> Result<(), GitError> {
    b.config_set(Some(repo), ConfigScope::Local, "user.name", identity.name.trim())?;
    b.config_set(
        Some(repo),
        ConfigScope::Local,
        "user.email",
        identity.email.trim(),
    )
}

/// La cartella manca o è vuota: ci si può clonare dentro.
pub fn can_clone_into(path: &std::path::Path) -> bool {
    match std::fs::read_dir(path) {
        Ok(mut dir) => dir.next().is_none(),
        Err(e) => e.kind() == std::io::ErrorKind::NotFound,
    }
}

/// Clona i repo che hanno un URL e una cartella mancante (o vuota). Con `identity` (quella del workspace) la
/// scrive nella configurazione del repo appena clonato.
pub fn clone_op(backend: Arc<dyn GitBackend>, identity: Option<Identity>) -> Arc<RepoOp<String>> {
    Arc::new(
        move |entry: &RepoEntry, cancel: &Cancel, progress: &mut dyn FnMut(Progress)| {
            let Some(url) = &entry.url else {
                return Outcome::Skipped(tr().out_no_url().into());
            };
            if !can_clone_into(&entry.path) {
                return Outcome::Skipped(tr().out_folder_exists().into());
            }
            let cloned = backend.clone_repo(
                url,
                &entry.path,
                entry.branch.as_deref(),
                network_timeout(),
                cancel,
                progress,
            );
            if let Err(e) = cloned {
                return outcome(Err(e));
            }
            let Some(identity) = &identity else {
                return Outcome::Ok(tr().out_cloned().into());
            };
            // Il clone è riuscito comunque: un'identità non scritta è solo una nota.
            match backend
                .open(&entry.path)
                .and_then(|repo| set_identity(backend.as_ref(), &repo, identity))
            {
                Ok(()) => Outcome::Ok(tr().out_cloned_identity(&identity.to_string())),
                Err(e) => Outcome::Ok(tr().out_cloned_identity_failed(e)),
            }
        },
    )
}

/// URL di un remote da un modello: `{repo}` = nome della cartella del repo, `{name}` = nome nel workspace.
pub fn remote_url(template: &str, entry: &RepoEntry) -> String {
    let folder = entry
        .path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    template
        .trim()
        .replace("{repo}", &folder)
        .replace("{name}", &entry.name())
}

/// Aggiunge lo stesso remote (URL dal modello) dove non esiste; eventualmente ne fa il fetch.
pub fn add_remote_op(
    backend: Arc<dyn GitBackend>,
    name: String,
    url_template: String,
    fetch: bool,
) -> Arc<RepoOp<String>> {
    with_repo(backend, move |b, repo, entry, cancel, progress| {
        if names(b, repo)?.remotes.contains(&name) {
            return Ok(Outcome::Skipped(tr().out_remote_exists().into()));
        }
        let url = remote_url(&url_template, entry);
        if let Err(e) = b.add_remote(repo, &name, &url) {
            return Ok(Outcome::Failed(e.to_string()));
        }
        if !fetch {
            return Ok(Outcome::Ok(tr().out_remote_added(&url)));
        }
        Ok(
            match b.fetch_remote(repo, &name, network_timeout(), cancel, progress) {
                Ok(_) => Outcome::Ok(tr().out_remote_added_fetched(&url)),
                Err(GitError::Cancelled) => Outcome::Skipped(tr().out_cancelled().into()),
                Err(e) => Outcome::Failed(tr().out_remote_fetch_failed(&url, e)),
            },
        )
    })
}

/// Comando personalizzato: esito `Ok` con l'output se termina con codice 0, altrimenti `Failed` con l'output.
pub fn command_op(command_line: String) -> Arc<RepoOp<String>> {
    Arc::new(
        move |entry: &RepoEntry, cancel: &Cancel, _: &mut dyn FnMut(Progress)| {
            if !entry.path.is_dir() {
                return Outcome::Skipped(tr().out_missing_folder().into());
            }
            match command::run(&command_line, &entry.path, COMMAND_TIMEOUT, cancel) {
                Ok(r) => {
                    let mut out = r.output;
                    if r.truncated {
                        out.insert_str(0, &format!("{}\n", tr().out_output_truncated()));
                    }
                    match r.exit_code {
                        Some(0) => Outcome::Ok(out),
                        Some(code) => Outcome::Failed(format!("{out}\n{}", tr().out_exit_code(code))),
                        None => Outcome::Failed(format!("{out}\n{}", tr().out_killed_by_signal())),
                    }
                }
                Err(CommandError::Cancelled) => Outcome::Skipped(tr().out_cancelled().into()),
                Err(CommandError::Timeout(s)) => Outcome::Failed(tr().out_timeout(s)),
                Err(CommandError::Spawn(e)) => Outcome::Failed(tr().out_shell_failed(e)),
            }
        },
    )
}
