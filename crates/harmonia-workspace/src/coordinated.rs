//! Operazioni coordinate su più repo (PLAN.md §2.2, M4). Ognuna è un'operazione sul singolo repo che controlla
//! le precondizioni e, quando un repo non va toccato, restituisce `Skipped` con il motivo invece di un errore.
//!
//! Le precondizioni stanno in [`crate::rules`], condivise con l'anteprima. Regole di sicurezza:
//! - checkout e pull possono saltare i repo con modifiche locali (`skip_dirty`, attivo di default nella UI);
//! - il push di massa non è mai forzato;
//! - il branch corrente non viene mai eliminato.

use harmonia_i18n::tr;
use std::sync::Arc;
use std::time::Duration;

use harmonia_core::repo::{
    Cancel, CommitOptions, Head, InProgress, Integration, Progress, PullMode, PullOptions, PushOptions,
    RepoHandle, RepoStatus, Sequence,
};
use harmonia_git::{ConfigScope, GitBackend, GitError, Net};

use crate::bulk::{Outcome, RepoOp};
use crate::command::{self, CommandError};
use crate::model::{Identity, RepoEntry, same_path};
use crate::ops::{Stop, names, network_timeout, outcome, with_repo};
use crate::rules::{self, CheckoutFrom, MissingBranch, PushTo};

/// Timeout dei comandi personalizzati (build e test possono essere lunghi).
pub const COMMAND_TIMEOUT: Duration = Duration::from_secs(30 * 60);

fn status(backend: &dyn GitBackend, repo: &RepoHandle) -> Result<RepoStatus, Stop> {
    backend.status(repo).map_err(|e| Outcome::Failed(e.to_string()))
}

fn head(backend: &dyn GitBackend, repo: &RepoHandle) -> Result<Head, Stop> {
    backend.head(repo).map_err(|e| Outcome::Failed(e.to_string()))
}

/// Crea `name` (da `start` o da HEAD) dove non esiste; eventualmente ci passa sopra.
pub fn create_branch_op(
    backend: Arc<dyn GitBackend>,
    name: String,
    start: Option<String>,
    checkout: bool,
) -> Arc<RepoOp<String>> {
    with_repo(backend, move |b, repo, _, _| {
        rules::create_branch(&names(b, repo)?, &head(b, repo)?, &name, start.is_none())?;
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
    with_repo(backend, move |b, repo, _, _| {
        let st = status(b, repo)?;
        let result = match rules::checkout(&st, || names(b, repo), &name, missing, skip_dirty)? {
            CheckoutFrom::Local => b.checkout(repo, &name).map(|()| tr().out_checkout().into()),
            CheckoutFrom::Remote => b
                .checkout(repo, &name)
                .map(|()| tr().out_created_from_remote().into()),
            CheckoutFrom::Head => b
                .create_branch(repo, &name, None, true)
                .map(|()| tr().out_created_from_head().into()),
        };
        Ok(outcome(result))
    })
}

/// Elimina il branch locale `name`. Senza `force` git rifiuta i branch non uniti (esito: errore con il motivo).
pub fn delete_branch_op(backend: Arc<dyn GitBackend>, name: String, force: bool) -> Arc<RepoOp<String>> {
    with_repo(backend, move |b, repo, _, _| {
        rules::delete_branch(&head(b, repo)?, || names(b, repo), &name)?;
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
    with_repo(backend, move |b, repo, _, net| {
        let st = status(b, repo)?;
        let source = rules::pull(&st, || names(b, repo), remote.as_deref(), skip_dirty)?;
        let text = match &source {
            Some(s) => tr().out_updated_from(&s.full_name()),
            None => tr().out_updated().into(),
        };
        let options = PullOptions {
            mode,
            source,
            set_upstream: false,
        };
        Ok(outcome(b.pull(repo, &options, net).map(|()| text)))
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
    with_repo(backend, move |b, repo, _, net| {
        let st = status(b, repo)?;
        let (target, set_upstream) =
            match rules::push(&st, || names(b, repo), remote.as_deref(), set_upstream)? {
                PushTo::Remote(target) => (Some(target), set_upstream),
                PushTo::NewUpstream(target) => (Some(target), true),
                // Verso l'upstream, in modo esplicito: `git push` senza argomenti con `push.default=simple` (il
                // default) fallisce se l'upstream ha un nome diverso dal branch locale.
                PushTo::Upstream(target) => (target, false),
            };
        let options = PushOptions {
            target,
            set_upstream,
            ..PushOptions::default()
        };
        let text = match &options.target {
            Some(t) => tr().out_published_as(&t.remote, &t.branch),
            None => tr().out_published().into(),
        };
        Ok(outcome(b.push(repo, &options, net).map(|()| text)))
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
    with_repo(backend, move |b, repo, _, _| {
        let st = status(b, repo)?;
        let source = rules::merge(&st, || names(b, repo), &name, skip_dirty)?;
        let current = st.head.branch_name().unwrap_or_default();
        if b.divergence_between(repo, "HEAD", &source)
            .is_some_and(|d| d.behind == 0)
        {
            return Ok(Outcome::Ok(tr().out_already_up_to_date().into()));
        }
        Ok(match b.merge(repo, &source, no_ff) {
            Ok(Integration::Done) => Outcome::Ok(tr().out_merged_into(&source, current)),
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
    with_repo(backend, move |b, repo, _, _| {
        let st = status(b, repo)?;
        let count = rules::stage_all(&st)?;
        let paths: Vec<_> = st
            .files
            .into_iter()
            .filter(|f| f.unstaged.is_some())
            .map(|f| f.path)
            .collect();
        let text = tr().out_staged_files(count);
        Ok(outcome(b.stage(repo, &paths).map(|()| text)))
    })
}

/// Stesso messaggio in ogni repo, con ciò che ognuno ha in stage.
pub fn commit_op(backend: Arc<dyn GitBackend>, message: String, signoff: bool) -> Arc<RepoOp<String>> {
    with_repo(backend, move |b, repo, _, _| {
        let staged = rules::commit(&status(b, repo)?)?;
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
    with_repo(backend, move |b, repo, _, net| {
        let n = names(b, repo)?;
        rules::tag(&n, &head(b, repo)?, &name)?;
        if let Err(e) = b.create_tag(repo, &name, message.as_deref(), None) {
            return Ok(Outcome::Failed(e.to_string()));
        }
        if !push {
            return Ok(Outcome::Ok(tr().out_created().into()));
        }
        let Some(remote) = n.preferred_remote() else {
            return Ok(Outcome::Ok(tr().out_created_no_remote().into()));
        };
        Ok(match b.push_tag(repo, remote, &name, net) {
            Ok(()) => Outcome::Ok(tr().out_tag_pushed(remote)),
            Err(e) => Outcome::Failed(tr().out_tag_push_failed(e)),
        })
    })
}

/// Elimina il tag in ogni repo che lo ha; con `remote` anche sul remote preferito.
pub fn delete_tag_op(backend: Arc<dyn GitBackend>, name: String, remote: bool) -> Arc<RepoOp<String>> {
    with_repo(backend, move |b, repo, _, net| {
        let n = names(b, repo)?;
        rules::delete_tag(&n, &name)?;
        if let Err(e) = b.delete_tag(repo, &name) {
            return Ok(Outcome::Failed(e.to_string()));
        }
        if !remote {
            return Ok(Outcome::Ok(tr().out_deleted().into()));
        }
        let Some(r) = n.preferred_remote() else {
            return Ok(Outcome::Ok(tr().out_deleted_no_remote().into()));
        };
        Ok(match b.delete_remote_tag(repo, r, &name, net) {
            Ok(()) => Outcome::Ok(tr().out_tag_deleted_remote(r)),
            Err(e) => Outcome::Failed(tr().out_tag_remote_delete_failed(e)),
        })
    })
}

/// Scrive l'identità nella configurazione locale di ogni repo; salta quelli che ce l'hanno già.
pub fn identity_op(backend: Arc<dyn GitBackend>, identity: Identity) -> Arc<RepoOp<String>> {
    with_repo(backend, move |b, repo, _, _| {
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
            let url = match rules::clone_url(entry, || can_clone_into(&entry.path)) {
                Ok(url) => url,
                Err(skip) => return skip.into(),
            };
            let cloned = backend.clone_repo(
                url,
                &entry.path,
                entry.branch.as_deref(),
                &mut Net::new(network_timeout(), cancel, progress),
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
    with_repo(backend, move |b, repo, entry, net| {
        rules::add_remote(&names(b, repo)?, &name)?;
        let url = remote_url(&url_template, entry);
        if let Err(e) = b.add_remote(repo, &name, &url) {
            return Ok(Outcome::Failed(e.to_string()));
        }
        if !fetch {
            return Ok(Outcome::Ok(tr().out_remote_added(&url)));
        }
        Ok(match b.fetch_remote(repo, &name, net) {
            Ok(_) => Outcome::Ok(tr().out_remote_added_fetched(&url)),
            Err(GitError::Cancelled) => Outcome::Skipped(tr().out_cancelled().into()),
            Err(e) => Outcome::Failed(tr().out_remote_fetch_failed(&url, e)),
        })
    })
}

/// Dati di un repository per [`command_op`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RepoSetup {
    /// Variabili d'ambiente già risolte con [`crate::tools::resolve_env`].
    pub env: Vec<(String, String)>,
    /// Comandi propri del repository: sostituiscono quello del workspace con lo stesso nome.
    pub commands: Vec<crate::CustomCommand>,
}

/// [`RepoSetup`] di ogni repository, per percorso.
pub type SetupByRepo = Vec<(std::path::PathBuf, RepoSetup)>;

/// Comando personalizzato: esito `Ok` con l'output se termina con codice 0, altrimenti `Failed` con l'output.
/// Ogni repo riceve le proprie variabili da `setup` (nessuna se il suo percorso non c'è). Se il comando è uno di
/// quelli con nome del workspace (`name`), un repo che ha un comando proprio con lo stesso nome esegue il suo.
pub fn command_op(
    command_line: String,
    name: Option<String>,
    setup: Arc<SetupByRepo>,
) -> Arc<RepoOp<String>> {
    Arc::new(
        move |entry: &RepoEntry, cancel: &Cancel, _: &mut dyn FnMut(Progress)| {
            if let Err(skip) = rules::folder(entry, entry.path.is_dir()) {
                return skip.into();
            }
            let own = setup
                .iter()
                .find(|(path, _)| same_path(path, &entry.path))
                .map(|(_, s)| s);
            let line = name
                .as_deref()
                .and_then(|n| own?.commands.iter().find(|c| c.name == n))
                .map_or(command_line.as_str(), |c| c.command.as_str());
            let spec = command::Spec {
                command: line,
                dir: &entry.path,
                env: own.map_or(&[][..], |s| s.env.as_slice()),
                // L'esito si mostra come testo semplice: i colori non servono.
                force_color: false,
            };
            match command::run(&spec, Some(COMMAND_TIMEOUT), cancel, &command::Output::default()) {
                Ok(r) => {
                    // Alcuni programmi colorano comunque: le sequenze nel testo semplice sarebbero rumore.
                    let out = harmonia_core::ansi::strip(&r.output);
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
