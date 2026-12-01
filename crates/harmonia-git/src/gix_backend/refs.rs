//! Branch, tag, stash e remote.

use harmonia_core::repo::{LocalBranch, Refs, Remote, RemoteBranch, Stash, Tag};

use super::{oid, upstream};
use crate::GitError;

pub(super) fn refs(repo: &gix::Repository) -> Result<Refs, GitError> {
    let err = |e: &dyn std::fmt::Display| GitError::Refs(e.to_string());
    let head_name = repo.head_name().map_err(|e| err(&e))?;
    let platform = repo.references().map_err(|e| err(&e))?;
    let mut out = Refs::default();

    for r in platform.local_branches().map_err(|e| err(&e))? {
        let Ok(mut r) = r else { continue };
        let Ok(id) = r.peel_to_id() else { continue };
        let id = id.detach();
        out.local.push(LocalBranch {
            name: r.name().shorten().to_string(),
            target: oid(&id),
            is_head: head_name.as_ref().is_some_and(|h| h.as_ref() == r.name()),
            upstream: upstream(repo, r.name(), id),
        });
    }

    for r in platform.remote_branches().map_err(|e| err(&e))? {
        let Ok(mut r) = r else { continue };
        let short = r.name().shorten().to_string();
        // `origin/HEAD` è un alias del branch di default del remote, non un branch.
        let Some((remote, name)) = short.split_once('/').filter(|(_, n)| *n != "HEAD") else {
            continue;
        };
        let (remote, name) = (remote.to_owned(), name.to_owned());
        let Ok(id) = r.peel_to_id() else { continue };
        out.remote.push(RemoteBranch {
            remote,
            name,
            target: oid(&id),
        });
    }

    for r in platform.tags().map_err(|e| err(&e))? {
        let Ok(mut r) = r else { continue };
        let name = r.name().shorten().to_string();
        let annotated = r
            .target()
            .try_id()
            .and_then(|id| repo.find_header(id).ok())
            .is_some_and(|h| h.kind() == gix::object::Kind::Tag);
        // Tag verso oggetti che non sono commit (alberi, blob) non compaiono nel grafo.
        let Ok(id) = r.peel_to_id() else { continue };
        let Ok(header) = repo.find_header(id) else {
            continue;
        };
        if header.kind() != gix::object::Kind::Commit {
            continue;
        }
        out.tags.push(Tag {
            name,
            target: oid(&id),
            annotated,
        });
    }

    if let Ok(stash) = repo.find_reference("refs/stash") {
        let mut log = stash.log_iter();
        if let Ok(Some(entries)) = log.rev() {
            for (index, line) in entries.filter_map(Result::ok).enumerate() {
                out.stashes.push(Stash {
                    index,
                    message: line.message.to_string(),
                    target: oid(&line.new_oid),
                });
            }
        }
    }

    for name in repo.remote_names() {
        let Ok(remote) = repo.find_remote(&**name) else {
            continue;
        };
        let url = |d: gix::remote::Direction| remote.url(d).map(|u| u.to_bstring().to_string());
        out.remotes.push(Remote {
            name: name.to_string(),
            fetch_url: url(gix::remote::Direction::Fetch),
            push_url: url(gix::remote::Direction::Push),
        });
    }

    out.local.sort_by(|a, b| a.name.cmp(&b.name));
    out.remote
        .sort_by(|a, b| (&a.remote, &a.name).cmp(&(&b.remote, &b.name)));
    out.tags.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}
