//! Dettaglio di un commit (file cambiati rispetto al primo genitore) e diff testuale di un file.
//!
//! Il diff usa il contenuto dei blob così come sono salvati (come `git show`), senza filtri di checkout
//! (`core.autocrlf`, smudge): mostra cosa contiene davvero il commit.

use std::sync::Arc;

use gix::bstr::ByteSlice;
use gix::diff::blob::{Algorithm, Diff, InternedInput};
use harmonia_core::Oid;
use harmonia_core::diff::{
    CommitDetail, DiffContent, DiffOptions, Edit, FileChange, FileDiff, Signature, unified_rows_with,
};
use harmonia_core::repo::{Change, GitPath};

use super::oid;
use crate::GitError;

/// Byte esaminati per riconoscere un file binario (come git: un NUL nei primi 8000 byte).
const BINARY_PROBE: usize = 8000;

fn err(e: &dyn std::fmt::Display) -> GitError {
    GitError::Walk(e.to_string())
}

fn gix_id(id: &Oid) -> Result<gix::ObjectId, GitError> {
    gix::hash::oid::try_from_bytes(id.as_bytes())
        .map(ToOwned::to_owned)
        .map_err(|e| err(&e))
}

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
    let commit = repo.find_commit(gix_id(id)?).map_err(|e| err(&e))?;
    let decoded = commit.decode().map_err(|e| err(&e))?;
    let parents: Vec<Oid> = decoded.parents().map(|p| oid(&p)).collect();
    let author = signature(decoded.author().map_err(|e| err(&e))?);
    let committer = signature(decoded.committer().map_err(|e| err(&e))?);
    let message = decoded.message.to_str_lossy().into_owned();

    let new_tree = commit.tree().map_err(|e| err(&e))?;
    let old_tree = match decoded.parents().next() {
        Some(parent) => Some(
            repo.find_commit(parent)
                .map_err(|e| err(&e))?
                .tree()
                .map_err(|e| err(&e))?,
        ),
        None => None,
    };
    let mut options = gix::diff::Options::default();
    options.track_rewrites(Some(gix::diff::Rewrites::default()));
    let changes = repo
        .diff_tree_to_tree(old_tree.as_ref(), Some(&new_tree), options)
        .map_err(|e| err(&e))?;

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

    Ok(CommitDetail {
        id: *id,
        parents,
        author,
        committer,
        message,
        files,
    })
}

/// Contenuto di un blob, o `None` per il lato mancante di un'aggiunta/cancellazione.
fn blob(repo: &gix::Repository, id: Option<&Oid>) -> Result<Option<Vec<u8>>, GitError> {
    let Some(id) = id else { return Ok(None) };
    let object = repo.find_object(gix_id(id)?).map_err(|e| err(&e))?;
    Ok(Some(object.detach().data))
}

fn blob_size(repo: &gix::Repository, id: Option<&Oid>) -> Result<Option<u64>, GitError> {
    let Some(id) = id else { return Ok(None) };
    Ok(Some(repo.find_header(gix_id(id)?).map_err(|e| err(&e))?.size()))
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
    if largest > FileDiff::MAX_BYTES {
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
