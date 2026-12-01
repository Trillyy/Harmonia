//! Stato della working copy (equivalente di `git status`).

use std::collections::BTreeMap;

use gix::status::index_worktree::iter::Summary;
use harmonia_core::repo::{Change, FileStatus, GitPath, Head, InProgress, RepoStatus};

use super::{head, upstream};
use crate::GitError;

fn path(p: &gix::bstr::BStr) -> GitPath {
    GitPath::new(p.to_vec())
}

fn entry<'a>(files: &'a mut BTreeMap<GitPath, FileStatus>, p: &gix::bstr::BStr) -> &'a mut FileStatus {
    let key = path(p);
    files.entry(key.clone()).or_insert_with(|| FileStatus {
        path: key,
        staged: None,
        unstaged: None,
        conflicted: false,
    })
}

fn in_progress(state: gix::state::InProgress) -> InProgress {
    use gix::state::InProgress as S;
    match state {
        S::ApplyMailbox | S::ApplyMailboxRebase => InProgress::ApplyMailbox,
        S::Bisect => InProgress::Bisect,
        S::CherryPick | S::CherryPickSequence => InProgress::CherryPick,
        S::Merge => InProgress::Merge,
        S::Rebase | S::RebaseInteractive => InProgress::Rebase,
        S::Revert | S::RevertSequence => InProgress::Revert,
    }
}

/// `threads`: limite dei thread per il controllo dei file tracciati (`None` = tutti i core).
///
/// Il secondo valore è `true` se l'indice andrebbe aggiornato (voci "racy" o con dati di stat superati, tipico dopo
/// un clone o un checkout): finché non lo si riscrive, ogni status rilegge il contenuto di quei file.
pub(super) fn status(repo: &gix::Repository, threads: Option<usize>) -> Result<(RepoStatus, bool), GitError> {
    let err = |e: &dyn std::fmt::Display| GitError::Status(e.to_string());
    let head = head(repo)?;
    let upstream = match &head {
        Head::Branch { name, .. } => repo
            .find_reference(format!("refs/heads/{name}").as_str())
            .ok()
            .and_then(|mut r| {
                let id = r.peel_to_id().ok()?.detach();
                upstream(repo, r.name(), id)
            }),
        _ => None,
    };

    let mut files: BTreeMap<GitPath, FileStatus> = BTreeMap::new();
    let mut index_outdated = false;
    if repo.workdir().is_some() {
        let mut iter = repo
            .status(gix::progress::Discard)
            .map_err(|e| err(&e))?
            // Come `git status` di default: una cartella non tracciata compare come `cartella/`.
            .untracked_files(gix::status::UntrackedFiles::Collapsed)
            .index_worktree_options_mut(|o| {
                if threads.is_some() {
                    o.thread_limit = threads;
                }
            })
            .into_iter(None)
            .map_err(|e| err(&e))?;
        for item in iter.by_ref() {
            match item.map_err(|e| err(&e))? {
                gix::status::Item::IndexWorktree(item) => {
                    let Some(summary) = item.summary() else { continue };
                    let change = match summary {
                        Summary::Removed => Change::Deleted,
                        Summary::Added => Change::Untracked,
                        Summary::Modified => Change::Modified,
                        Summary::TypeChange => Change::TypeChange,
                        Summary::Renamed | Summary::Copied => Change::Modified,
                        Summary::IntentToAdd => Change::Added,
                        Summary::Conflict => {
                            entry(&mut files, item.rela_path()).conflicted = true;
                            continue;
                        }
                    };
                    entry(&mut files, item.rela_path()).unstaged = Some(change);
                }
                gix::status::Item::TreeIndex(change) => {
                    use gix::diff::index::ChangeRef as C;
                    let (location, staged) = match &change {
                        C::Addition { location, .. } => (location.as_ref(), Change::Added),
                        C::Deletion { location, .. } => (location.as_ref(), Change::Deleted),
                        C::Modification {
                            location,
                            previous_entry_mode,
                            entry_mode,
                            ..
                        } => {
                            let kind = if previous_entry_mode == entry_mode {
                                Change::Modified
                            } else {
                                Change::TypeChange
                            };
                            (location.as_ref(), kind)
                        }
                        C::Rewrite {
                            source_location,
                            location,
                            copy,
                            ..
                        } => {
                            let from = path(source_location.as_ref());
                            (
                                location.as_ref(),
                                if *copy {
                                    Change::Copied { from }
                                } else {
                                    Change::Renamed { from }
                                },
                            )
                        }
                    };
                    entry(&mut files, location).staged = Some(staged);
                }
            }
        }
        index_outdated = iter.into_outcome().is_some_and(|o| o.has_changes());
    }

    let status = RepoStatus {
        head,
        upstream,
        in_progress: repo.state().map(in_progress),
        files: files.into_values().collect(),
    };
    Ok((status, index_outdated))
}
