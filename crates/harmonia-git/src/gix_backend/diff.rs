//! Dettaglio di un commit (file cambiati rispetto al primo genitore), confronto tra due revisioni e diff
//! testuale di un file.
//!
//! Il diff usa il contenuto dei blob così come sono salvati (come `git show`), senza filtri di checkout
//! (`core.autocrlf`, smudge): mostra cosa contiene davvero il commit.

use std::sync::Arc;

use gix::bstr::ByteSlice;
use gix::diff::blob::{Algorithm, Diff, InternedInput};
use gix::traverse::commit::simple::CommitTimeOrder;
use harmonia_core::Oid;
use harmonia_core::diff::{
    CommitDetail, Comparison, DiffContent, DiffOptions, Edit, FileBytes, FileChange, FileDiff, Signature,
    unified_rows_with,
};
use harmonia_core::repo::{Change, GitPath};

use super::{gix_id, oid, summary_of};
use crate::GitError;

/// Byte esaminati per riconoscere un file binario (come git: un NUL nei primi 8000 byte).
const BINARY_PROBE: usize = 8000;

fn signature(s: gix::actor::SignatureRef<'_>) -> Signature {
    let time = s.time().unwrap_or_default();
    Signature {
        name: s.name.trim().to_str_lossy().into_owned(),
        email: s.email.trim().to_str_lossy().into_owned(),
        time: time.seconds,
        offset_seconds: time.offset,
    }
}

pub(super) fn commit(repo: &gix::Repository, id: &Oid) -> Result<CommitDetail, GitError> {
    let commit = repo.find_commit(gix_id(id)?).map_err(GitError::walk)?;
    let decoded = commit.decode().map_err(GitError::walk)?;
    let parents: Vec<Oid> = decoded.parents().map(|p| oid(&p)).collect();
    let author = signature(decoded.author().map_err(GitError::walk)?);
    let committer = signature(decoded.committer().map_err(GitError::walk)?);
    let message = decoded.message.to_str_lossy().into_owned();

    let new_tree = commit.tree().map_err(GitError::walk)?;
    let old_tree = match decoded.parents().next() {
        Some(parent) => Some(
            repo.find_commit(parent)
                .map_err(GitError::walk)?
                .tree()
                .map_err(GitError::walk)?,
        ),
        None => None,
    };
    let files = tree_changes(repo, old_tree.as_ref(), &new_tree)?;

    Ok(CommitDetail {
        id: *id,
        parents,
        author,
        committer,
        message,
        files,
    })
}

/// Commit a cui porta `spec` (branch, tag anche annotato, SHA anche abbreviato, `HEAD~2`...).
fn resolve(repo: &gix::Repository, spec: &str) -> Result<gix::ObjectId, GitError> {
    let fail = |e: &dyn std::fmt::Display| {
        GitError::Command(harmonia_i18n::tr().err_unknown_revision(spec, &e.to_string()))
    };
    let id = repo.rev_parse_single(spec.trim()).map_err(|e| fail(&e))?;
    let commit = id
        .object()
        .map_err(|e| fail(&e))?
        .peel_to_commit()
        .map_err(|e| fail(&e))?;
    Ok(commit.id)
}

/// Commit raggiungibili da `tip` ma non da `hidden`, dal più recente, al massimo `limit` (`true` se ce n'erano altri).
fn only_in(
    repo: &gix::Repository,
    tip: gix::ObjectId,
    hidden: gix::ObjectId,
    limit: usize,
) -> Result<(Vec<harmonia_core::repo::CommitSummary>, bool), GitError> {
    if tip == hidden {
        return Ok((Vec::new(), false));
    }
    let walk = repo
        .rev_walk([tip])
        .with_hidden([hidden])
        .sorting(gix::revision::walk::Sorting::ByCommitTime(
            CommitTimeOrder::NewestFirst,
        ))
        .all()
        .map_err(GitError::walk)?;
    let mut out = Vec::new();
    for info in walk {
        if out.len() >= limit {
            return Ok((out, true));
        }
        let info = info.map_err(GitError::walk)?;
        let commit = info.object().map_err(GitError::walk)?;
        let decoded = commit.decode().map_err(GitError::walk)?;
        out.push(summary_of(
            oid(&info.id),
            &decoded,
            info.commit_time.unwrap_or_default(),
        ));
    }
    Ok((out, false))
}

pub(super) fn compare(
    repo: &gix::Repository,
    base: &str,
    target: &str,
    from_merge_base: bool,
    limit: usize,
) -> Result<Comparison, GitError> {
    let (base_id, target_id) = (resolve(repo, base)?, resolve(repo, target)?);
    let merge_base = repo
        .merge_base(base_id, target_id)
        .map_err(GitError::walk)?
        .map(gix::Id::detach);
    let start = if from_merge_base {
        merge_base.unwrap_or(base_id)
    } else {
        base_id
    };
    let tree_of = |id: gix::ObjectId| -> Result<gix::Tree<'_>, GitError> {
        repo.find_commit(id)
            .map_err(GitError::walk)?
            .tree()
            .map_err(GitError::walk)
    };
    // Senza un antenato comune, "dal punto di divergenza" vuol dire dall'albero vuoto: tutto è aggiunto.
    let old_tree = if from_merge_base && merge_base.is_none() {
        None
    } else {
        Some(tree_of(start)?)
    };
    let files = tree_changes(repo, old_tree.as_ref(), &tree_of(target_id)?)?;
    let (only_target, more_target) = only_in(repo, target_id, base_id, limit)?;
    let (only_base, more_base) = only_in(repo, base_id, target_id, limit)?;
    Ok(Comparison {
        base: oid(&base_id),
        target: oid(&target_id),
        merge_base: merge_base.as_ref().map(|i| oid(i)),
        from_merge_base,
        only_target,
        only_base,
        truncated: more_target || more_base,
        files,
    })
}

/// File cambiati tra due alberi (`old` assente: albero vuoto), con i rename riconosciuti, ordinati per path.
fn tree_changes(
    repo: &gix::Repository,
    old_tree: Option<&gix::Tree<'_>>,
    new_tree: &gix::Tree<'_>,
) -> Result<Vec<FileChange>, GitError> {
    let mut options = gix::diff::Options::default();
    options.track_rewrites(Some(gix::diff::Rewrites::default()));
    let changes = repo
        .diff_tree_to_tree(old_tree, Some(new_tree), options)
        .map_err(GitError::walk)?;

    use gix::object::tree::diff::ChangeDetached as C;
    let mut files: Vec<FileChange> = changes
        .into_iter()
        .filter_map(|c| {
            let (path, change, old, new, mode) = match c {
                C::Addition {
                    location,
                    entry_mode,
                    id,
                    ..
                } => (location, Change::Added, None, Some(id), entry_mode),
                C::Deletion {
                    location,
                    entry_mode,
                    id,
                    ..
                } => (location, Change::Deleted, Some(id), None, entry_mode),
                C::Modification {
                    location,
                    previous_entry_mode,
                    previous_id,
                    entry_mode,
                    id,
                } => {
                    let kind = if previous_entry_mode.kind() == entry_mode.kind() {
                        Change::Modified
                    } else {
                        Change::TypeChange
                    };
                    (location, kind, Some(previous_id), Some(id), entry_mode)
                }
                C::Rewrite {
                    source_location,
                    source_id,
                    entry_mode,
                    id,
                    location,
                    copy,
                    ..
                } => {
                    let from = GitPath::new(source_location.to_vec());
                    let kind = if copy {
                        Change::Copied { from }
                    } else {
                        Change::Renamed { from }
                    };
                    (location, kind, Some(source_id), Some(id), entry_mode)
                }
            };
            // Gli alberi compaiono solo come contenitori: interessano i file al loro interno.
            if mode.is_tree() {
                return None;
            }
            Some(FileChange {
                path: GitPath::new(path.to_vec()),
                change,
                old: old.as_ref().map(|i| oid(i)),
                new: new.as_ref().map(|i| oid(i)),
                submodule: mode.is_commit(),
            })
        })
        .collect();
    files.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(files)
}

/// Contenuto di un blob, o `None` per il lato mancante di un'aggiunta/cancellazione.
fn blob(repo: &gix::Repository, id: Option<&Oid>) -> Result<Option<Vec<u8>>, GitError> {
    let Some(id) = id else { return Ok(None) };
    let object = repo.find_object(gix_id(id)?).map_err(GitError::walk)?;
    Ok(Some(object.detach().data))
}

fn blob_size(repo: &gix::Repository, id: Option<&Oid>) -> Result<Option<u64>, GitError> {
    let Some(id) = id else { return Ok(None) };
    Ok(Some(
        repo.find_header(gix_id(id)?).map_err(GitError::walk)?.size(),
    ))
}

/// Contenuto del blob `id`, se non supera `max_bytes`.
pub(super) fn blob_bytes(
    repo: &gix::Repository,
    id: gix::ObjectId,
    max_bytes: u64,
) -> Result<FileBytes, GitError> {
    let size = repo.find_header(id).map_err(GitError::walk)?.size();
    if size > max_bytes {
        return Ok(FileBytes::TooLarge(size));
    }
    let object = repo.find_object(id).map_err(GitError::walk)?;
    Ok(FileBytes::Data(object.detach().data))
}

fn is_binary(data: &[u8]) -> bool {
    data[..data.len().min(BINARY_PROBE)].contains(&0)
}

pub(super) fn file_diff(
    repo: &gix::Repository,
    change: &FileChange,
    options: &DiffOptions,
) -> Result<FileDiff, GitError> {
    let path = change.path.clone();
    let done = |content| {
        Ok(FileDiff {
            path: path.clone(),
            content,
            old_text: None,
            new_text: None,
        })
    };
    if change.submodule {
        return done(DiffContent::Submodule {
            old: change.old,
            new: change.new,
        });
    }
    let (old_size, new_size) = (
        blob_size(repo, change.old.as_ref())?,
        blob_size(repo, change.new.as_ref())?,
    );
    let largest = old_size.unwrap_or(0).max(new_size.unwrap_or(0));
    if largest > FileDiff::MAX_BYTES && !options.ignore_size_limit {
        return done(DiffContent::TooLarge { size: largest });
    }
    let (old, new) = (blob(repo, change.old.as_ref())?, blob(repo, change.new.as_ref())?);
    if old.as_deref().is_some_and(is_binary) || new.as_deref().is_some_and(is_binary) {
        return done(DiffContent::Binary { old_size, new_size });
    }

    let old_text: Arc<str> = String::from_utf8_lossy(old.as_deref().unwrap_or_default()).into();
    let new_text: Arc<str> = String::from_utf8_lossy(new.as_deref().unwrap_or_default()).into();
    // Con "ignora gli spazi" si confrontano righe senza spazi, ma si mostrano quelle originali: la
    // normalizzazione è riga per riga, quindi gli indici delle modifiche restano validi.
    let normalized = |text: &str| -> String {
        text.split_inclusive('\n')
            .map(|l| {
                let mut n: String = l.chars().filter(|c| !c.is_whitespace()).collect();
                if l.ends_with('\n') {
                    n.push('\n');
                }
                n
            })
            .collect()
    };
    let (old_cmp, new_cmp) = if options.ignore_whitespace {
        (normalized(&old_text).into(), normalized(&new_text).into())
    } else {
        (Arc::clone(&old_text), Arc::clone(&new_text))
    };
    let input = InternedInput::new(&*old_cmp, &*new_cmp);
    let mut diff = Diff::compute(Algorithm::Histogram, &input);
    // Sposta i blocchi ambigui sui confini più leggibili (come l'"indent heuristic" di git).
    diff.postprocess_lines(&input);
    let edits: Vec<Edit> = diff
        .hunks()
        .map(|h| Edit {
            before: h.before,
            after: h.after,
        })
        .collect();

    let old_lines: Vec<&str> = old_text.split_inclusive('\n').collect();
    let new_lines: Vec<&str> = new_text.split_inclusive('\n').collect();
    let (rows, additions, deletions, truncated) =
        unified_rows_with(&old_lines, &new_lines, &edits, options.context.clamp(1, 10));
    Ok(FileDiff {
        path,
        content: DiffContent::Text {
            rows,
            additions,
            deletions,
            truncated,
        },
        old_text: change.old.is_some().then_some(old_text),
        new_text: change.new.is_some().then_some(new_text),
    })
}
