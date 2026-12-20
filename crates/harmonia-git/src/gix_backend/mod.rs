//! [`GitBackend`] in sola lettura con `gix`.

mod diff;
mod log;
mod refs;
mod status;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use harmonia_core::Oid;
use harmonia_core::diff::FileBytes;
use harmonia_core::sync;
use std::collections::HashMap;

use harmonia_core::repo::{
    BisectMark, BisectStep, BlameLine, Cancel, CommitSummary, Divergence, FetchSummary, FileCommit, GitPath,
    Head, InProgress, Integration, Refs, RepoHandle, RepoStatus, Sequence, Upstream,
};

use crate::{GitBackend, GitError, LogEvent, LogOutcome, LogQuery, Net, cli};

/// Cache degli oggetti per thread: walk e decodifica rileggono gli stessi commit.
const OBJECT_CACHE_BYTES: usize = 16 * 1024 * 1024;

/// Oltre questo numero il conteggio ahead/behind si ferma (la UI mostra `N+`): evita di visitare
/// decine di migliaia di commit per un branch locale molto vecchio.
pub const DIVERGENCE_CAP: u32 = 1000;

/// Intervallo minimo tra due aggiornamenti dell'indice dello stesso repo (vedi [`IndexRefresh`]).
const INDEX_REFRESH_INTERVAL: Duration = Duration::from_secs(30);

/// Backend basato su `gix`. Ogni operazione apre il repository (costo misurato: ~1 ms), così config, index e ref
/// sono sempre letti aggiornati. L'unico stato è quello di [`IndexRefresh`].
#[derive(Debug)]
pub struct GixBackend {
    index_refresh: Option<Arc<IndexRefresh>>,
}

/// Aggiornamento dell'indice in background, come fa `git status`.
///
/// Dopo un clone o un checkout l'indice resta spesso "racy" (file con la stessa data dell'indice) e lo status di
/// `gix`, che non riscrive l'indice, rilegge quei file a ogni chiamata: misurato in M6 su cloni di docmost, status
/// sequenziale 220 ms invece di 58. Quando lo status lo segnala si lancia `git update-index -q --refresh` su un
/// thread a parte, al più una volta ogni [`INDEX_REFRESH_INTERVAL`] per repo. La scrittura dell'indice fa
/// ripartire uno status dal watcher, che a quel punto è veloce e non chiede altri aggiornamenti.
#[derive(Debug, Default)]
struct IndexRefresh {
    last: Mutex<HashMap<PathBuf, Instant>>,
}

impl IndexRefresh {
    fn request(&self, handle: &RepoHandle) {
        let Some(work_dir) = handle.work_dir.clone() else {
            return;
        };
        {
            let mut last = sync::lock(&self.last);
            let now = Instant::now();
            if last
                .get(&handle.git_dir)
                .is_some_and(|t| now.duration_since(*t) < INDEX_REFRESH_INTERVAL)
            {
                return;
            }
            last.insert(handle.git_dir.clone(), now);
        }
        let spawned = std::thread::Builder::new()
            .name("index-refresh".into())
            .spawn(move || {
                let started = Instant::now();
                // Con `-q` git aggiorna quello che può anche se alcuni file sono modificati; un errore (es. indice
                // bloccato da un altro comando git) non è grave: si riproverà al prossimo status.
                let result = cli::run_probe(&work_dir, &["update-index", "-q", "--refresh"]);
                tracing::debug!(repo = %work_dir.display(), elapsed = ?started.elapsed(), ok = result.is_ok(), "indice aggiornato");
            });
        if let Err(error) = spawned {
            tracing::warn!(%error, "impossibile avviare l'aggiornamento dell'indice");
        }
    }
}

impl Default for GixBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl GixBackend {
    pub fn new() -> Self {
        Self {
            index_refresh: Some(Arc::default()),
        }
    }

    /// Senza l'aggiornamento automatico dell'indice: per i test, dove un `git` lanciato in background si
    /// contenderebbe `index.lock` con i comandi della fixture.
    pub fn without_index_refresh() -> Self {
        Self { index_refresh: None }
    }

    fn status_with(&self, handle: &RepoHandle, threads: Option<usize>) -> Result<RepoStatus, GitError> {
        let (status, index_outdated) = status::status(&Self::repo(handle)?, threads)?;
        if index_outdated && let Some(refresh) = &self.index_refresh {
            refresh.request(handle);
        }
        Ok(status)
    }

    /// `git fetch --all` o `git fetch <remote>`, con il riepilogo dei ref remoti cambiati.
    fn fetch_from(
        &self,
        handle: &RepoHandle,
        remote: Option<&str>,
        net: &mut Net<'_>,
    ) -> Result<FetchSummary, GitError> {
        let repo = Self::repo(handle)?;
        if repo.remote_names().is_empty() {
            return Err(GitError::NoRemote);
        }
        let before = remote_tips(&repo)?;
        let dir = handle.work_dir.as_deref().unwrap_or(&handle.git_dir);
        let args: Vec<&str> = match remote {
            None => vec!["fetch", "--all", "--progress"],
            Some(r) => vec!["fetch", "--progress", "--", r],
        };
        crate::cli::run(dir, &args, net)?;
        // Si riapre il repository: i ref scritti dal processo git vanno riletti da disco.
        let after = remote_tips(&Self::repo(handle)?)?;
        Ok(compare_tips(&before, &after))
    }

    fn repo(handle: &RepoHandle) -> Result<gix::Repository, GitError> {
        let mut repo = gix::open(&handle.git_dir).map_err(GitError::open)?;
        repo.object_cache_size_if_unset(OBJECT_CACHE_BYTES);
        Ok(repo)
    }
}

/// Contenuto di `path` nell'index; [`FileBytes::Missing`] se non c'è o non è un file normale.
fn index_bytes(repo: &gix::Repository, path: &GitPath, max_bytes: u64) -> Result<FileBytes, GitError> {
    let index = repo.index_or_empty().map_err(GitError::status)?;
    let entry = index.entry_by_path(path.as_bytes().into()).filter(|e| {
        // Con `git add -N` la voce c'è ma è vuota: il contenuto non è ancora in stage.
        e.mode.contains(gix::index::entry::Mode::FILE)
            && !e.flags.contains(gix::index::entry::Flags::INTENT_TO_ADD)
    });
    match entry {
        Some(entry) => diff::blob_bytes(repo, entry.id, max_bytes),
        None => Ok(FileBytes::Missing),
    }
}

/// Contenuto di `path` in HEAD; [`FileBytes::Missing`] se non c'è, non è un file normale o non ci sono commit.
fn head_bytes(repo: &gix::Repository, path: &GitPath, max_bytes: u64) -> Result<FileBytes, GitError> {
    let Some(commit) = repo.head().map_err(GitError::refs)?.id() else {
        return Ok(FileBytes::Missing);
    };
    let tree = repo
        .find_commit(commit)
        .map_err(GitError::walk)?
        .tree()
        .map_err(GitError::walk)?;
    let entry = tree
        .lookup_entry(path.as_bytes().split(|&b| b == b'/'))
        .map_err(GitError::walk)?
        .filter(|e| e.mode().is_blob());
    match entry {
        Some(entry) => diff::blob_bytes(repo, entry.object_id(), max_bytes),
        None => Ok(FileBytes::Missing),
    }
}

/// Contenuto di `path` sul disco; [`FileBytes::Missing`] se non c'è o non è un file normale.
fn disk_bytes(handle: &RepoHandle, path: &GitPath, max_bytes: u64) -> Result<FileBytes, GitError> {
    let Some(dir) = &handle.work_dir else {
        return Ok(FileBytes::Missing);
    };
    let full = path.in_dir(dir);
    // Senza seguire i collegamenti simbolici: di quelli git confronta la destinazione, non il contenuto.
    let meta = match std::fs::symlink_metadata(&full) {
        Ok(meta) => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(FileBytes::Missing),
        Err(e) => return Err(GitError::status(e)),
    };
    if !meta.is_file() {
        return Ok(FileBytes::Missing);
    }
    if meta.len() > max_bytes {
        return Ok(FileBytes::TooLarge(meta.len()));
    }
    std::fs::read(&full)
        .map(FileBytes::Data)
        .map_err(GitError::status)
}

/// Commit in checkout nel submodule: `None` se non è inizializzato (repo assente o working tree vuota).
fn submodule_head(sm: &gix::Submodule<'_>) -> Option<Oid> {
    if !sm.state().ok()?.worktree_checkout {
        return None;
    }
    let repo = sm.open().ok()??;
    repo.head_id().ok().map(|id| oid(&id))
}

/// L'inverso di [`oid`].
fn gix_id(id: &Oid) -> Result<gix::ObjectId, GitError> {
    gix::hash::oid::try_from_bytes(id.as_bytes())
        .map(ToOwned::to_owned)
        .map_err(GitError::walk)
}

/// Legge il commit `id` e ne ricava quello che serve con `read`.
fn with_commit<T>(
    repo: &gix::Repository,
    id: gix::ObjectId,
    read: impl FnOnce(&gix::objs::CommitRef<'_>) -> T,
) -> Result<T, GitError> {
    let commit = repo.find_commit(id).map_err(GitError::walk)?;
    let decoded = commit.decode().map_err(GitError::walk)?;
    Ok(read(&decoded))
}

/// Data del commit (non quella dell'autore); 0 se non è leggibile.
fn commit_time(commit: &gix::objs::CommitRef<'_>) -> i64 {
    commit
        .committer()
        .ok()
        .and_then(|c| c.time().ok())
        .map_or(0, |t| t.seconds)
}

/// `time`: la data del commit, spesso già nota a chi scorre la history.
fn summary_of(id: Oid, commit: &gix::objs::CommitRef<'_>, time: i64) -> CommitSummary {
    CommitSummary {
        id,
        summary: commit.message_summary().to_string(),
        author: commit.author().map(|a| a.name.to_string()).unwrap_or_default(),
        time,
    }
}

pub(crate) fn oid(id: &gix::oid) -> Oid {
    // Gli id di gix sono sempre a 20 o 32 byte.
    Oid::from_bytes(id.as_bytes()).unwrap_or_else(|| unreachable!("hash di lunghezza inattesa"))
}

pub(crate) fn head(repo: &gix::Repository) -> Result<Head, GitError> {
    let head = repo.head().map_err(GitError::refs)?;
    let name = head.referent_name().map(|n| n.shorten().to_string());
    Ok(match (name, head.id()) {
        (Some(name), Some(id)) => Head::Branch {
            name,
            target: oid(&id),
        },
        (Some(name), None) => Head::Unborn { name },
        (None, Some(id)) => Head::Detached(oid(&id)),
        (None, None) => {
            return Err(GitError::Refs(
                harmonia_i18n::tr().err_head_without_branch().into(),
            ));
        }
    })
}

/// Upstream di un branch locale (`refs/heads/x`), con ahead/behind se il ref di tracking esiste.
pub(crate) fn upstream(
    repo: &gix::Repository,
    branch: &gix::refs::FullNameRef,
    local: gix::ObjectId,
) -> Option<Upstream> {
    let tracking = repo
        .branch_remote_tracking_ref_name(branch, gix::remote::Direction::Fetch)?
        .ok()?;
    let name = tracking.as_ref().shorten().to_string();
    let divergence = repo
        .find_reference(tracking.as_ref())
        .ok()
        .and_then(|mut r| r.peel_to_id().ok())
        .and_then(|upstream| divergence(repo, local, upstream.detach()));
    let remote = repo
        .branch_remote_name(branch.shorten(), gix::remote::Direction::Fetch)
        .and_then(|n| n.as_symbol().map(str::to_owned))
        .unwrap_or_default();
    let merge = repo
        .branch_remote_ref_name(branch, gix::remote::Direction::Fetch)
        .and_then(Result::ok)
        .map(|r| {
            let full = r.as_bstr().to_string();
            full.strip_prefix("refs/heads/")
                .map(str::to_owned)
                .unwrap_or(full)
        })
        .unwrap_or_default();
    Some(Upstream {
        name,
        remote,
        branch: merge,
        divergence,
    })
}

fn count_only(repo: &gix::Repository, tip: gix::ObjectId, hidden: gix::ObjectId) -> Option<u32> {
    let walk = repo.rev_walk([tip]).with_hidden([hidden]).all().ok()?;
    let n = walk
        .take(DIVERGENCE_CAP as usize)
        .take_while(Result::is_ok)
        .count();
    u32::try_from(n).ok()
}

pub(crate) fn divergence(
    repo: &gix::Repository,
    local: gix::ObjectId,
    upstream: gix::ObjectId,
) -> Option<Divergence> {
    if local == upstream {
        return Some(Divergence::default());
    }
    Some(Divergence {
        ahead: count_only(repo, local, upstream)?,
        behind: count_only(repo, upstream, local)?,
    })
}

/// Punte dei branch remoti (`refs/remotes/*`, senza `HEAD`), per confrontare lo stato prima e dopo un fetch.
fn remote_tips(repo: &gix::Repository) -> Result<HashMap<String, gix::ObjectId>, GitError> {
    let platform = repo.references().map_err(GitError::refs)?;
    let mut tips = HashMap::new();
    for r in platform.remote_branches().map_err(GitError::refs)? {
        let Ok(r) = r else { continue };
        let name = r.name().as_bstr().to_string();
        if name.ends_with("/HEAD") {
            continue;
        }
        if let Some(id) = r.target().try_id() {
            tips.insert(name, id.to_owned());
        }
    }
    Ok(tips)
}

fn compare_tips(
    before: &HashMap<String, gix::ObjectId>,
    after: &HashMap<String, gix::ObjectId>,
) -> FetchSummary {
    let mut summary = FetchSummary::default();
    for (name, id) in after {
        match before.get(name) {
            None => summary.new += 1,
            Some(old) if old != id => summary.updated += 1,
            Some(_) => {}
        }
    }
    summary.deleted =
        u32::try_from(before.keys().filter(|k| !after.contains_key(*k)).count()).unwrap_or(u32::MAX);
    summary
}

/// Toglie i `..` dal path senza leggere il disco: nei worktree collegati gix dà `.git/worktrees/x/../..`, che non
/// sarebbe riconosciuto come prefisso dei path degli eventi del filesystem.
fn without_parent_components(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            std::path::Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

impl GitBackend for GixBackend {
    fn open(&self, path: &Path) -> Result<RepoHandle, GitError> {
        // Path assoluti: il nome mostrato e la chiave del repo non devono dipendere dalla cartella corrente.
        let path = &std::path::absolute(path).map_err(GitError::open)?;
        if gix::discover::upwards(path).is_err() {
            return Err(GitError::NotARepository(path.to_path_buf()));
        }
        let repo = gix::discover(path).map_err(GitError::open)?;
        Ok(RepoHandle {
            git_dir: repo.git_dir().to_path_buf(),
            common_dir: without_parent_components(repo.common_dir()),
            work_dir: repo.workdir().map(Path::to_path_buf),
        })
    }

    fn head(&self, handle: &RepoHandle) -> Result<Head, GitError> {
        head(&Self::repo(handle)?)
    }

    fn status(&self, handle: &RepoHandle) -> Result<RepoStatus, GitError> {
        self.status_with(handle, None)
    }

    fn status_sequential(&self, handle: &RepoHandle) -> Result<RepoStatus, GitError> {
        self.status_with(handle, Some(1))
    }

    fn refs(&self, handle: &RepoHandle) -> Result<Refs, GitError> {
        refs::refs(&Self::repo(handle)?)
    }

    fn commit(&self, handle: &RepoHandle, id: &Oid) -> Result<harmonia_core::diff::CommitDetail, GitError> {
        diff::commit(&Self::repo(handle)?, id)
    }

    fn compare(
        &self,
        handle: &RepoHandle,
        base: &str,
        target: &str,
        from_merge_base: bool,
        limit: usize,
    ) -> Result<harmonia_core::diff::Comparison, GitError> {
        diff::compare(&Self::repo(handle)?, base, target, from_merge_base, limit)
    }

    fn file_diff_with(
        &self,
        handle: &RepoHandle,
        change: &harmonia_core::diff::FileChange,
        options: &harmonia_core::diff::DiffOptions,
    ) -> Result<harmonia_core::diff::FileDiff, GitError> {
        diff::file_diff(&Self::repo(handle)?, change, options)
    }

    fn commit_summary(&self, handle: &RepoHandle, id: &Oid) -> Result<CommitSummary, GitError> {
        with_commit(&Self::repo(handle)?, gix_id(id)?, |c| {
            summary_of(*id, c, commit_time(c))
        })
    }

    fn last_fetch(&self, handle: &RepoHandle) -> Option<std::time::SystemTime> {
        std::fs::metadata(handle.git_dir.join("FETCH_HEAD"))
            .and_then(|m| m.modified())
            .ok()
    }

    fn fetch(&self, handle: &RepoHandle, net: &mut Net<'_>) -> Result<FetchSummary, GitError> {
        self.fetch_from(handle, None, net)
    }

    fn fetch_remote(
        &self,
        handle: &RepoHandle,
        remote: &str,
        net: &mut Net<'_>,
    ) -> Result<FetchSummary, GitError> {
        self.fetch_from(handle, Some(remote), net)
    }

    fn working_patch_with(
        &self,
        handle: &RepoHandle,
        path: &harmonia_core::repo::GitPath,
        staged: bool,
        untracked: bool,
        options: &harmonia_core::diff::DiffOptions,
    ) -> Result<harmonia_core::patch::FilePatch, GitError> {
        crate::write::working_patch(handle, path, staged, untracked, options)
    }

    fn renamed_patch(
        &self,
        handle: &RepoHandle,
        from: &harmonia_core::repo::GitPath,
        path: &harmonia_core::repo::GitPath,
        options: &harmonia_core::diff::DiffOptions,
    ) -> Result<harmonia_core::patch::FilePatch, GitError> {
        crate::write::renamed_patch(handle, from, path, options)
    }

    fn working_text(
        &self,
        handle: &RepoHandle,
        path: &harmonia_core::repo::GitPath,
        staged: bool,
        max_bytes: u64,
    ) -> Result<Option<String>, GitError> {
        let bytes = if staged {
            index_bytes(&Self::repo(handle)?, path, max_bytes)?
        } else {
            disk_bytes(handle, path, max_bytes)?
        };
        Ok(match bytes {
            FileBytes::Data(data) => Some(String::from_utf8_lossy(&data).into_owned()),
            FileBytes::Missing | FileBytes::TooLarge(_) => None,
        })
    }

    fn working_bytes(
        &self,
        handle: &RepoHandle,
        path: &GitPath,
        from: Option<&GitPath>,
        staged: bool,
        max_bytes: u64,
    ) -> Result<[FileBytes; 2], GitError> {
        let repo = Self::repo(handle)?;
        let index = index_bytes(&repo, path, max_bytes)?;
        Ok(if staged {
            [head_bytes(&repo, from.unwrap_or(path), max_bytes)?, index]
        } else {
            [index, disk_bytes(handle, path, max_bytes)?]
        })
    }

    fn blob_bytes(&self, handle: &RepoHandle, id: &Oid, max_bytes: u64) -> Result<FileBytes, GitError> {
        diff::blob_bytes(&Self::repo(handle)?, gix_id(id)?, max_bytes)
    }

    fn stage(&self, handle: &RepoHandle, paths: &[harmonia_core::repo::GitPath]) -> Result<(), GitError> {
        crate::write::stage(handle, paths)
    }

    fn unstage(&self, handle: &RepoHandle, paths: &[harmonia_core::repo::GitPath]) -> Result<(), GitError> {
        let head = head(&Self::repo(handle)?)?;
        crate::write::unstage(handle, &head, paths)
    }

    fn discard(&self, handle: &RepoHandle, paths: &[harmonia_core::repo::GitPath]) -> Result<(), GitError> {
        crate::write::discard(handle, paths)
    }

    fn remove_untracked(
        &self,
        handle: &RepoHandle,
        paths: &[harmonia_core::repo::GitPath],
    ) -> Result<(), GitError> {
        crate::write::remove_untracked(handle, paths)
    }

    fn apply_patch(
        &self,
        handle: &RepoHandle,
        patch: Vec<u8>,
        target: harmonia_core::repo::PatchTarget,
    ) -> Result<(), GitError> {
        crate::write::apply_patch(handle, patch, target)
    }

    fn create_commit(
        &self,
        handle: &RepoHandle,
        message: &str,
        options: harmonia_core::repo::CommitOptions,
    ) -> Result<(), GitError> {
        crate::write::commit(handle, message, options)
    }

    fn commit_message(&self, handle: &RepoHandle, id: &Oid) -> Result<String, GitError> {
        with_commit(&Self::repo(handle)?, gix_id(id)?, |c| c.message.to_string())
    }

    fn checkout(&self, handle: &RepoHandle, branch: &str) -> Result<(), GitError> {
        crate::write::checkout(handle, branch)
    }

    fn checkout_tag(&self, handle: &RepoHandle, tag: &str) -> Result<(), GitError> {
        crate::write::checkout_tag(handle, tag)
    }

    fn create_branch(
        &self,
        handle: &RepoHandle,
        name: &str,
        start: Option<&str>,
        checkout: bool,
    ) -> Result<(), GitError> {
        crate::write::create_branch(handle, name, start, checkout)
    }

    fn rename_branch(&self, handle: &RepoHandle, old: &str, new: &str) -> Result<(), GitError> {
        crate::write::rename_branch(handle, old, new)
    }

    fn delete_branch(&self, handle: &RepoHandle, name: &str, force: bool) -> Result<(), GitError> {
        crate::write::delete_branch(handle, name, force)
    }

    fn merge(&self, handle: &RepoHandle, target: &str, no_ff: bool) -> Result<Integration, GitError> {
        crate::advanced::merge(handle, target, no_ff, || self.status(handle))
    }

    fn rebase(&self, handle: &RepoHandle, onto: &str) -> Result<Integration, GitError> {
        crate::advanced::rebase(handle, onto, || self.status(handle))
    }

    fn cherry_pick(&self, handle: &RepoHandle, commit: &Oid) -> Result<Integration, GitError> {
        crate::advanced::cherry_pick(handle, commit, || self.status(handle))
    }

    fn commit_helpers(&self, handle: &RepoHandle) -> Result<crate::CommitHelpers, GitError> {
        crate::write::commit_helpers(handle)
    }

    fn commit_template(&self, handle: &RepoHandle) -> Result<Option<String>, GitError> {
        crate::write::commit_template(handle)
    }

    fn submodules(&self, handle: &RepoHandle) -> Result<Vec<harmonia_core::repo::Submodule>, GitError> {
        let repo = Self::repo(handle)?;
        let Some(list) = repo.submodules().map_err(GitError::command)? else {
            return Ok(Vec::new());
        };
        let mut out = Vec::new();
        for sm in list {
            let Ok(path) = sm.path() else { continue };
            out.push(harmonia_core::repo::Submodule {
                name: sm.name().to_string(),
                path: GitPath::new(path.to_vec()),
                url: sm.url().ok().map(|u| u.to_bstring().to_string()),
                recorded: sm.index_id().ok().flatten().map(|id| oid(&id)),
                checked_out: submodule_head(&sm),
            });
        }
        out.sort_by(|a, b| a.path.as_bytes().cmp(b.path.as_bytes()));
        Ok(out)
    }

    fn submodule_update(&self, handle: &RepoHandle, paths: &[GitPath]) -> Result<(), GitError> {
        crate::advanced::submodule_update(handle, paths)
    }

    fn format_patch(&self, handle: &RepoHandle, commit: &Oid) -> Result<String, GitError> {
        crate::advanced::format_patch(handle, commit)
    }

    fn apply_patch_file(&self, handle: &RepoHandle, path: &std::path::Path) -> Result<Integration, GitError> {
        crate::advanced::apply_patch_file(handle, path, || self.status(handle))
    }

    fn revert(&self, handle: &RepoHandle, commit: &Oid) -> Result<Integration, GitError> {
        crate::advanced::revert(handle, commit, || self.status(handle))
    }

    fn sequence(
        &self,
        handle: &RepoHandle,
        op: InProgress,
        action: Sequence,
    ) -> Result<Integration, GitError> {
        crate::advanced::sequence(handle, op, action, || self.status(handle))
    }

    fn take_side(&self, handle: &RepoHandle, paths: &[GitPath], ours: bool) -> Result<(), GitError> {
        crate::advanced::take_side(handle, paths, ours)
    }

    fn mergetool(&self, handle: &RepoHandle, path: &GitPath, cancel: &Cancel) -> Result<(), GitError> {
        crate::advanced::mergetool(handle, path, cancel)
    }

    fn stash_push(
        &self,
        handle: &RepoHandle,
        message: Option<&str>,
        paths: &[GitPath],
        include_untracked: bool,
    ) -> Result<(), GitError> {
        crate::advanced::stash_push(handle, message, paths, include_untracked)
    }

    fn stash_apply(&self, handle: &RepoHandle, index: usize, pop: bool) -> Result<Integration, GitError> {
        crate::advanced::stash_apply(handle, index, pop, || self.status(handle))
    }

    fn stash_drop(&self, handle: &RepoHandle, index: usize) -> Result<(), GitError> {
        crate::advanced::stash_drop(handle, index)
    }

    fn commits_between(
        &self,
        handle: &RepoHandle,
        since: i64,
        until: i64,
        limit: usize,
    ) -> Result<Vec<CommitSummary>, GitError> {
        log::commits_between(&Self::repo(handle)?, since, until, limit)
    }

    fn grep_log(
        &self,
        handle: &RepoHandle,
        words: &[String],
        authors: &[String],
        limit: usize,
        cancel: &Cancel,
    ) -> Result<Vec<CommitSummary>, GitError> {
        crate::advanced::grep_log(handle, words, authors, limit, cancel)
    }

    fn commits_touching(
        &self,
        handle: &RepoHandle,
        path: &str,
        cancel: &Cancel,
    ) -> Result<Vec<Oid>, GitError> {
        crate::advanced::commits_touching(handle, path, cancel)
    }

    fn file_history(
        &self,
        handle: &RepoHandle,
        path: &GitPath,
        at: Option<&Oid>,
        limit: usize,
    ) -> Result<Vec<FileCommit>, GitError> {
        crate::advanced::file_history(handle, path, at, limit)
    }

    fn blame(
        &self,
        handle: &RepoHandle,
        path: &GitPath,
        at: Option<&Oid>,
        cancel: &Cancel,
    ) -> Result<Vec<BlameLine>, GitError> {
        crate::advanced::blame(handle, path, at, cancel)
    }

    fn branch_names(&self, handle: &RepoHandle) -> Result<crate::BranchNames, GitError> {
        let repo = Self::repo(handle)?;
        let platform = repo.references().map_err(GitError::refs)?;
        let mut names = crate::BranchNames::default();
        for r in platform.local_branches().map_err(GitError::refs)?.flatten() {
            names.local.push(r.name().shorten().to_string());
        }
        for r in platform.remote_branches().map_err(GitError::refs)?.flatten() {
            let short = r.name().shorten().to_string();
            if !short.ends_with("/HEAD") {
                names.remote.push(short);
            }
        }
        for r in platform.tags().map_err(GitError::refs)?.flatten() {
            names.tags.push(r.name().shorten().to_string());
        }
        names.remotes = repo.remote_names().iter().map(ToString::to_string).collect();
        names.local.sort();
        names.remote.sort();
        Ok(names)
    }

    fn create_tag(
        &self,
        handle: &RepoHandle,
        name: &str,
        message: Option<&str>,
        target: Option<&str>,
    ) -> Result<(), GitError> {
        crate::write::create_tag(handle, name, message, target)
    }

    fn delete_tag(&self, handle: &RepoHandle, name: &str) -> Result<(), GitError> {
        crate::write::delete_tag(handle, name)
    }

    fn checkout_remote_branch(
        &self,
        handle: &RepoHandle,
        remote_branch: &str,
        local: &str,
    ) -> Result<(), GitError> {
        crate::write::checkout_remote_branch(handle, remote_branch, local)
    }

    fn add_remote(&self, handle: &RepoHandle, name: &str, url: &str) -> Result<(), GitError> {
        crate::write::add_remote(handle, name, url)
    }

    fn rename_remote(&self, handle: &RepoHandle, old: &str, new: &str) -> Result<(), GitError> {
        crate::write::rename_remote(handle, old, new)
    }

    fn set_remote_url(&self, handle: &RepoHandle, name: &str, url: &str, push: bool) -> Result<(), GitError> {
        crate::write::set_remote_url(handle, name, url, push)
    }

    fn remove_remote(&self, handle: &RepoHandle, name: &str) -> Result<(), GitError> {
        crate::write::remove_remote(handle, name)
    }

    fn config_get(
        &self,
        handle: Option<&RepoHandle>,
        scope: crate::ConfigScope,
        key: &str,
    ) -> Result<Option<String>, GitError> {
        crate::write::config_get(handle, scope, key)
    }

    fn config_set(
        &self,
        handle: Option<&RepoHandle>,
        scope: crate::ConfigScope,
        key: &str,
        value: &str,
    ) -> Result<(), GitError> {
        crate::write::config_set(handle, scope, key, value)
    }

    fn push_tag(
        &self,
        handle: &RepoHandle,
        remote: &str,
        tag: &str,
        net: &mut Net<'_>,
    ) -> Result<(), GitError> {
        crate::write::push_tag(handle, remote, tag, net)
    }

    fn delete_remote_tag(
        &self,
        handle: &RepoHandle,
        remote: &str,
        tag: &str,
        net: &mut Net<'_>,
    ) -> Result<(), GitError> {
        crate::write::delete_remote_tag(handle, remote, tag, net)
    }

    fn clone_repo(
        &self,
        url: &str,
        dest: &Path,
        branch: Option<&str>,
        net: &mut Net<'_>,
    ) -> Result<(), GitError> {
        crate::write::clone(url, dest, branch, net)
    }

    fn pull(
        &self,
        handle: &RepoHandle,
        options: &harmonia_core::repo::PullOptions,
        net: &mut Net<'_>,
    ) -> Result<(), GitError> {
        crate::write::pull(handle, options, net)
    }

    fn divergence_between(&self, handle: &RepoHandle, local: &str, other: &str) -> Option<Divergence> {
        let repo = Self::repo(handle).ok()?;
        let id = |rev: &str| {
            repo.rev_parse_single(rev)
                .ok()?
                .object()
                .ok()?
                .peel_to_commit()
                .ok()
                .map(|c| c.id)
        };
        divergence(&repo, id(local)?, id(other)?)
    }

    fn reflog(
        &self,
        handle: &RepoHandle,
        reference: &str,
        limit: usize,
    ) -> Result<Vec<harmonia_core::repo::ReflogEntry>, GitError> {
        let repo = Self::repo(handle)?;
        let Ok(reference) = repo.find_reference(reference) else {
            return Ok(Vec::new());
        };
        let mut platform = reference.log_iter();
        let Some(lines) = platform.rev().map_err(GitError::refs)? else {
            return Ok(Vec::new());
        };
        let mut entries = Vec::new();
        for line in lines.take(limit) {
            let line = line.map_err(GitError::refs)?;
            entries.push(harmonia_core::repo::ReflogEntry {
                id: oid(&line.new_oid),
                previous: (!line.previous_oid.is_null()).then(|| oid(&line.previous_oid)),
                message: line.message.to_string(),
                time: line.signature.time.seconds,
            });
        }
        Ok(entries)
    }

    fn reset(
        &self,
        handle: &RepoHandle,
        target: &str,
        mode: harmonia_core::repo::ResetMode,
    ) -> Result<(), GitError> {
        crate::advanced::reset(handle, target, mode)
    }

    fn bisect_start(&self, handle: &RepoHandle, bad: &str, good: &str) -> Result<BisectStep, GitError> {
        crate::advanced::bisect_start(handle, bad, good)
    }

    fn bisect_mark(
        &self,
        handle: &RepoHandle,
        mark: BisectMark,
        commit: Option<&str>,
    ) -> Result<BisectStep, GitError> {
        crate::advanced::bisect_mark(handle, mark, commit)
    }

    fn rebase_commits(
        &self,
        handle: &RepoHandle,
        base: &Oid,
        limit: usize,
    ) -> Result<Vec<harmonia_core::repo::RebaseCommit>, GitError> {
        let repo = Self::repo(handle)?;
        let tr = harmonia_i18n::tr();
        let mut id = repo.head_id().map_err(GitError::walk)?.detach();
        let mut commits = Vec::new();
        loop {
            if commits.len() >= limit {
                return Err(GitError::Command(tr.err_rebase_too_many().into()));
            }
            let (commit, parent) = with_commit(&repo, id, |c| {
                let commit = harmonia_core::repo::RebaseCommit {
                    summary: summary_of(oid(&id), c, commit_time(c)),
                    message: c.message.to_string(),
                    is_merge: c.parents().count() > 1,
                };
                (commit, c.parents().next())
            })?;
            commits.push(commit);
            if oid(&id) == *base {
                return Ok(commits);
            }
            match parent {
                Some(parent) => id = parent,
                None => return Err(GitError::Command(tr.err_rebase_not_ancestor().into())),
            }
        }
    }

    fn rebase_interactive(
        &self,
        handle: &RepoHandle,
        base: &Oid,
        steps: &[harmonia_core::repo::RebaseStep],
    ) -> Result<Integration, GitError> {
        let repo = Self::repo(handle)?;
        let gid = gix_id(base)?;
        let has_parent = repo
            .find_commit(gid)
            .map_err(GitError::walk)?
            .parent_ids()
            .next()
            .is_some();
        crate::advanced::rebase_interactive(handle, base, has_parent, steps, || self.status(handle))
    }

    fn push(
        &self,
        handle: &RepoHandle,
        options: &harmonia_core::repo::PushOptions,
        net: &mut Net<'_>,
    ) -> Result<(), GitError> {
        crate::write::push(handle, options, net)
    }

    fn push_branches(
        &self,
        handle: &RepoHandle,
        remote: &str,
        branches: &[harmonia_core::repo::BranchPair],
        force_with_lease: bool,
        net: &mut Net<'_>,
    ) -> Result<(), GitError> {
        crate::write::push_branches(handle, remote, branches, force_with_lease, net)
    }

    fn fast_forward_branches(
        &self,
        handle: &RepoHandle,
        remote: &str,
        branches: &[harmonia_core::repo::BranchPair],
        net: &mut Net<'_>,
    ) -> Result<(), GitError> {
        crate::write::fast_forward_branches(handle, remote, branches, net)
    }

    fn ignored(&self, handle: &RepoHandle, paths: &[std::path::PathBuf]) -> Result<Vec<bool>, GitError> {
        let repo = Self::repo(handle)?;
        let index = repo.index_or_empty().map_err(GitError::status)?;
        let mut excludes = repo
            .excludes(
                &index,
                None,
                gix::worktree::stack::state::ignore::Source::WorktreeThenIdMappingIfNotSkipped,
            )
            .map_err(GitError::status)?;
        paths
            .iter()
            .map(|p| {
                let is_dir = handle.work_dir.as_ref().is_some_and(|w| w.join(p).is_dir());
                let mode = is_dir.then_some(gix::index::entry::Mode::DIR);
                excludes
                    .at_path(p, mode)
                    .map(|platform| platform.is_excluded())
                    .map_err(GitError::status)
            })
            .collect()
    }

    fn log(
        &self,
        handle: &RepoHandle,
        query: &LogQuery,
        cancel: &Cancel,
        sink: &mut dyn FnMut(LogEvent),
    ) -> Result<LogOutcome, GitError> {
        log::log(&Self::repo(handle)?, query, cancel, sink)
    }
}
