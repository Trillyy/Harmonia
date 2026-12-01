//! [`GitBackend`] in sola lettura con `gix`.

mod diff;
mod log;
mod refs;
mod status;

use std::path::Path;

use harmonia_core::Oid;
use harmonia_core::repo::{Cancel, Divergence, Head, Refs, RepoHandle, RepoStatus, Upstream};

use crate::{GitBackend, GitError, LogEvent, LogOutcome, LogQuery};

/// Cache degli oggetti per thread: walk e decodifica rileggono gli stessi commit.
const OBJECT_CACHE_BYTES: usize = 16 * 1024 * 1024;

/// Oltre questo numero il conteggio ahead/behind si ferma (la UI mostra `N+`): evita di visitare
/// decine di migliaia di commit per un branch locale molto vecchio.
pub const DIVERGENCE_CAP: u32 = 1000;

/// Backend basato su `gix`. Non tiene stato: ogni operazione apre il repository (costo misurato: ~1 ms),
/// così config, index e ref sono sempre letti aggiornati.
#[derive(Debug, Default)]
pub struct GixBackend;

impl GixBackend {
    pub fn new() -> Self {
        Self
    }

    fn repo(handle: &RepoHandle) -> Result<gix::Repository, GitError> {
        let mut repo = gix::open(&handle.git_dir).map_err(|e| GitError::Open(e.to_string()))?;
        repo.object_cache_size_if_unset(OBJECT_CACHE_BYTES);
        Ok(repo)
    }
}

pub(crate) fn oid(id: &gix::oid) -> Oid {
    // Gli id di gix sono sempre a 20 o 32 byte.
    Oid::from_bytes(id.as_bytes()).unwrap_or_else(|| unreachable!("hash di lunghezza inattesa"))
}

pub(crate) fn head(repo: &gix::Repository) -> Result<Head, GitError> {
    let head = repo.head().map_err(|e| GitError::Refs(e.to_string()))?;
    let name = head.referent_name().map(|n| n.shorten().to_string());
    Ok(match (name, head.id()) {
        (Some(name), Some(id)) => Head::Branch {
            name,
            target: oid(&id),
        },
        (Some(name), None) => Head::Unborn { name },
        (None, Some(id)) => Head::Detached(oid(&id)),
        (None, None) => return Err(GitError::Refs("HEAD senza branch né commit".into())),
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
    Some(Upstream { name, divergence })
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

impl GitBackend for GixBackend {
    fn open(&self, path: &Path) -> Result<RepoHandle, GitError> {
        // Path assoluti: il nome mostrato e la chiave del repo non devono dipendere dalla cartella corrente.
        let path = &std::path::absolute(path).map_err(|e| GitError::Open(e.to_string()))?;
        if gix::discover::upwards(path).is_err() {
            return Err(GitError::NotARepository(path.to_path_buf()));
        }
        let repo = gix::discover(path).map_err(|e| GitError::Open(e.to_string()))?;
        Ok(RepoHandle {
            git_dir: repo.git_dir().to_path_buf(),
            work_dir: repo.workdir().map(Path::to_path_buf),
        })
    }

    fn head(&self, handle: &RepoHandle) -> Result<Head, GitError> {
        head(&Self::repo(handle)?)
    }

    fn status(&self, handle: &RepoHandle) -> Result<RepoStatus, GitError> {
        status::status(&Self::repo(handle)?)
    }

    fn refs(&self, handle: &RepoHandle) -> Result<Refs, GitError> {
        refs::refs(&Self::repo(handle)?)
    }

    fn commit(&self, handle: &RepoHandle, id: &Oid) -> Result<harmonia_core::diff::CommitDetail, GitError> {
        diff::commit(&Self::repo(handle)?, id)
    }

    fn file_diff(
        &self,
        handle: &RepoHandle,
        change: &harmonia_core::diff::FileChange,
    ) -> Result<harmonia_core::diff::FileDiff, GitError> {
        diff::file_diff(&Self::repo(handle)?, change)
    }

    fn ignored(&self, handle: &RepoHandle, paths: &[std::path::PathBuf]) -> Result<Vec<bool>, GitError> {
        let repo = Self::repo(handle)?;
        let err = |e: &dyn std::fmt::Display| GitError::Status(e.to_string());
        let index = repo.index_or_empty().map_err(|e| err(&e))?;
        let mut excludes = repo
            .excludes(
                &index,
                None,
                gix::worktree::stack::state::ignore::Source::WorktreeThenIdMappingIfNotSkipped,
            )
            .map_err(|e| err(&e))?;
        paths
            .iter()
            .map(|p| {
                let is_dir = handle.work_dir.as_ref().is_some_and(|w| w.join(p).is_dir());
                let mode = is_dir.then_some(gix::index::entry::Mode::DIR);
                excludes
                    .at_path(p, mode)
                    .map(|platform| platform.is_excluded())
                    .map_err(|e| err(&e))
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
