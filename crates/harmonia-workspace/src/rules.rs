//! Regole delle operazioni coordinate: quali repo saltare, con il motivo, e cosa fare negli altri.
//!
//! Sono funzioni senza I/O sullo stato già letto, usate sia dalle operazioni ([`crate::coordinated`]) sia
//! dall'anteprima della UI: così non possono dire cose diverse.
//!
//! I nomi dei branch arrivano da una funzione, chiamata solo se servono: le operazioni li leggono dal repo,
//! l'anteprima li ha già.

use std::borrow::Borrow;

use harmonia_core::repo::{Head, RemoteTarget, RepoStatus, Upstream};
use harmonia_git::BranchNames;
use harmonia_i18n::tr;

use crate::bulk::Outcome;
use crate::model::RepoEntry;

/// Il repo non va toccato: il motivo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skip(pub String);

impl From<&str> for Skip {
    fn from(why: &str) -> Self {
        Self(why.to_owned())
    }
}

impl<T> From<Skip> for Outcome<T> {
    fn from(skip: Skip) -> Self {
        Self::Skipped(skip.0)
    }
}

/// Cosa fare nei repo dove il branch richiesto non esiste.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MissingBranch {
    #[default]
    Skip,
    /// Crea il branch dal commit corrente (HEAD) e passa su di esso.
    CreateFromHead,
}

/// Da dove arriva il branch su cui passare.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckoutFrom {
    Local,
    /// Esiste solo sul remote: git crea il branch locale che lo segue.
    Remote,
    /// Non esiste: va creato dal commit corrente.
    Head,
}

/// `present`: la cartella del repo c'è. Se manca, è da clonare quando il repo ha un URL.
pub fn folder(entry: &RepoEntry, present: bool) -> Result<(), Skip> {
    if present {
        Ok(())
    } else if entry.url.is_some() {
        Err(tr().out_missing_to_clone().into())
    } else {
        Err(tr().out_missing_folder().into())
    }
}

/// Niente operazioni in corso, conflitti o (con `skip_dirty`) modifiche locali.
fn ready(st: &RepoStatus, skip_dirty: bool) -> Result<(), Skip> {
    if st.in_progress.is_some() || st.conflicts() > 0 {
        return Err(tr().out_operation_or_conflicts().into());
    }
    if skip_dirty && st.is_dirty() {
        return Err(tr().out_local_changes().into());
    }
    Ok(())
}

fn has_remote(names: &BranchNames, remote: &str) -> Result<(), Skip> {
    if names.remotes.iter().any(|r| r == remote) {
        Ok(())
    } else {
        Err(Skip(tr().out_remote_missing(remote)))
    }
}

/// `from_head`: il branch parte dal commit corrente, che quindi deve esistere.
pub fn create_branch(names: &BranchNames, head: &Head, name: &str, from_head: bool) -> Result<(), Skip> {
    if names.has_local(name) {
        return Err(tr().out_branch_exists().into());
    }
    if from_head && matches!(head, Head::Unborn { .. }) {
        return Err(tr().out_no_commits_repo().into());
    }
    Ok(())
}

pub fn checkout<N: Borrow<BranchNames>, E: From<Skip>>(
    st: &RepoStatus,
    names: impl FnOnce() -> Result<N, E>,
    name: &str,
    missing: MissingBranch,
    skip_dirty: bool,
) -> Result<CheckoutFrom, E> {
    if st.head.branch_name() == Some(name) {
        return Err(Skip::from(tr().out_already_active()).into());
    }
    ready(st, skip_dirty)?;
    let names = names()?;
    let names = names.borrow();
    if names.has_local(name) {
        Ok(CheckoutFrom::Local)
    } else if names.has_remote(name) {
        Ok(CheckoutFrom::Remote)
    } else if missing == MissingBranch::CreateFromHead {
        Ok(CheckoutFrom::Head)
    } else {
        Err(Skip::from(tr().out_branch_missing()).into())
    }
}

/// Il branch corrente non si elimina mai.
pub fn delete_branch<N: Borrow<BranchNames>, E: From<Skip>>(
    head: &Head,
    names: impl FnOnce() -> Result<N, E>,
    name: &str,
) -> Result<(), E> {
    if head.branch_name() == Some(name) {
        return Err(Skip::from(tr().out_current_branch()).into());
    }
    if !names()?.borrow().has_local(name) {
        return Err(Skip::from(tr().out_branch_missing()).into());
    }
    Ok(())
}

/// Il branch da cui fare merge: quello locale `name`, il branch remoto con nome completo `name` (`origin/main`)
/// oppure, se `name` esiste solo sui remote, la sua copia sul remote preferito (`origin` o il primo).
fn merge_source(n: &BranchNames, name: &str) -> Option<String> {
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

/// Il branch da unire in quello corrente (può essere la copia remota di `name`).
pub fn merge<N: Borrow<BranchNames>, E: From<Skip>>(
    st: &RepoStatus,
    names: impl FnOnce() -> Result<N, E>,
    name: &str,
    skip_dirty: bool,
) -> Result<String, E> {
    match &st.head {
        Head::Detached(_) => return Err(Skip::from(tr().out_detached_head()).into()),
        Head::Unborn { .. } => return Err(Skip::from(tr().out_no_commits_repo()).into()),
        Head::Branch { .. } => {}
    }
    let source =
        merge_source(names()?.borrow(), name).ok_or_else(|| Skip::from(tr().out_branch_missing()))?;
    if st.head.branch_name() == Some(source.as_str()) {
        return Err(Skip::from(tr().out_current_branch()).into());
    }
    ready(st, skip_dirty)?;
    Ok(source)
}

/// Da dove fare pull: il branch con lo stesso nome su `remote`, o l'upstream (`None`).
pub fn pull<N: Borrow<BranchNames>, E: From<Skip>>(
    st: &RepoStatus,
    names: impl FnOnce() -> Result<N, E>,
    remote: Option<&str>,
    skip_dirty: bool,
) -> Result<Option<RemoteTarget>, E> {
    let branch = st
        .head
        .branch_name()
        .ok_or_else(|| Skip::from(tr().out_detached_head()))?;
    let source = match remote {
        Some(r) => {
            has_remote(names()?.borrow(), r)?;
            Some(RemoteTarget::new(r, branch))
        }
        None if st.upstream.is_none() => return Err(Skip::from(tr().out_no_upstream()).into()),
        None => None,
    };
    ready(st, skip_dirty)?;
    Ok(source)
}

/// Dove pubblicare il branch corrente.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PushTo {
    /// L'upstream; `None` se non se ne ricava un branch (decide git).
    Upstream(Option<RemoteTarget>),
    /// Il remote scelto.
    Remote(RemoteTarget),
    /// Il branch non ha un upstream: lo diventa il branch sul remote preferito.
    NewUpstream(RemoteTarget),
}

pub fn push<N: Borrow<BranchNames>, E: From<Skip>>(
    st: &RepoStatus,
    names: impl FnOnce() -> Result<N, E>,
    remote: Option<&str>,
    set_upstream: bool,
) -> Result<PushTo, E> {
    let branch = match &st.head {
        Head::Detached(_) => return Err(Skip::from(tr().out_detached_head()).into()),
        Head::Unborn { .. } => return Err(Skip::from(tr().out_no_commit()).into()),
        Head::Branch { name, .. } => name.as_str(),
    };
    if let Some(r) = remote {
        has_remote(names()?.borrow(), r)?;
        return Ok(PushTo::Remote(RemoteTarget::new(r, branch)));
    }
    if let Some(upstream) = &st.upstream {
        return Ok(PushTo::Upstream(Upstream::target(upstream)));
    }
    if !set_upstream {
        return Err(Skip::from(tr().out_no_upstream()).into());
    }
    let names = names()?;
    let r = names
        .borrow()
        .preferred_remote()
        .ok_or_else(|| Skip::from(tr().out_no_remote()))?;
    Ok(PushTo::NewUpstream(RemoteTarget::new(r, branch)))
}

/// Quanti file mettere in stage. Con un merge, un rebase o dei conflitti in corso lo stage segnerebbe i conflitti
/// come risolti.
pub fn stage_all(st: &RepoStatus) -> Result<usize, Skip> {
    ready(st, false)?;
    match st.files.iter().filter(|f| f.unstaged.is_some()).count() {
        0 => Err(tr().out_nothing_to_stage().into()),
        n => Ok(n),
    }
}

/// Quanti file in stage finiscono nel commit.
pub fn commit(st: &RepoStatus) -> Result<usize, Skip> {
    if st.conflicts() > 0 {
        return Err(tr().out_conflicts_to_resolve().into());
    }
    match st.files.iter().filter(|f| f.staged.is_some()).count() {
        0 => Err(tr().out_nothing_staged().into()),
        n => Ok(n),
    }
}

/// Il tag va sul commit corrente, che quindi deve esistere.
pub fn tag(names: &BranchNames, head: &Head, name: &str) -> Result<(), Skip> {
    if names.has_tag(name) {
        return Err(tr().out_tag_exists().into());
    }
    if matches!(head, Head::Unborn { .. }) {
        return Err(tr().out_no_commits_repo().into());
    }
    Ok(())
}

pub fn delete_tag(names: &BranchNames, name: &str) -> Result<(), Skip> {
    if names.has_tag(name) {
        Ok(())
    } else {
        Err(tr().out_tag_missing().into())
    }
}

pub fn add_remote(names: &BranchNames, name: &str) -> Result<(), Skip> {
    if names.remotes.iter().any(|r| r == name) {
        Err(tr().out_remote_exists().into())
    } else {
        Ok(())
    }
}

/// L'URL da clonare. `free`: nella cartella si può clonare ([`crate::coordinated::can_clone_into`]).
pub fn clone_url(entry: &RepoEntry, free: impl FnOnce() -> bool) -> Result<&str, Skip> {
    let url = entry
        .url
        .as_deref()
        .ok_or_else(|| Skip::from(tr().out_no_url()))?;
    if free() {
        Ok(url)
    } else {
        Err(tr().out_folder_exists().into())
    }
}
