//! Visita della history in streaming (vedi PLAN.md, esito dello spike del grafo).

use std::collections::HashSet;
use std::time::{Duration, Instant};

use gix::revision::walk::Sorting;
use gix::traverse::commit::simple::CommitTimeOrder;
use harmonia_core::Oid;
use harmonia_core::graph::Parent;
use harmonia_core::history::{CommitInput, CommitOrder};
use harmonia_core::repo::Cancel;

use super::oid;
use crate::{GitError, LogEvent, LogOutcome, LogQuery};

/// Consegna comunque un blocco parziale dopo questo intervallo (repo lenti, cache fredda).
const MAX_BATCH_DELAY: Duration = Duration::from_millis(50);

/// Sotto questo numero di commit il topo-order senza commit-graph resta nel budget della prima pagina
/// (misura: ~10 µs/commit di preparazione → 10.000 commit ≈ 100 ms, più la sonda).
const SMALL_REPO_COMMITS: usize = 10_000;

fn sorting(order: CommitOrder) -> Sorting {
    match order {
        CommitOrder::Date | CommitOrder::Auto => Sorting::ByCommitTime(CommitTimeOrder::NewestFirst),
        CommitOrder::GitDate => Sorting::DateOrder,
        CommitOrder::Topo => Sorting::TopoOrder,
    }
}

/// Risolve [`CommitOrder::Auto`]: topo-order se il repo ha il commit-graph (preparazione incrementale) o è
/// piccolo; altrimenti ordine per data in streaming, che dà subito la prima pagina anche su repo enormi.
/// "Piccolo" si verifica con una sonda che conta i commit fino a [`SMALL_REPO_COMMITS`] senza decodificare
/// messaggi e autori; la sonda riscalda anche la cache degli oggetti usata subito dopo.
fn resolve_order(
    repo: &gix::Repository,
    tips: &[gix::ObjectId],
    requested: CommitOrder,
) -> (CommitOrder, String) {
    if requested != CommitOrder::Auto {
        return (requested, "scelto esplicitamente".into());
    }
    if let Ok(Some(graph)) = repo.commit_graph_if_enabled() {
        return (
            CommitOrder::Topo,
            format!("commit-graph presente ({} commit)", graph.num_commits()),
        );
    }
    let probe_started = Instant::now();
    let count = repo
        .rev_walk(tips.iter().copied())
        .sorting(Sorting::BreadthFirst)
        .all()
        .map(|walk| walk.take(SMALL_REPO_COMMITS).take_while(Result::is_ok).count())
        .unwrap_or(SMALL_REPO_COMMITS);
    let probe = probe_started.elapsed();
    if count < SMALL_REPO_COMMITS {
        (
            CommitOrder::Topo,
            format!("repo piccolo ({count} commit, sonda {probe:?})"),
        )
    } else {
        (
            CommitOrder::Date,
            format!("repo grande senza commit-graph (≥ {SMALL_REPO_COMMITS} commit, sonda {probe:?})"),
        )
    }
}

/// Punte della visita: tutti i branch locali e remoti, i tag che puntano a commit e HEAD (anche staccato).
fn tips(repo: &gix::Repository) -> Result<Vec<gix::ObjectId>, GitError> {
    let err = |e: &dyn std::fmt::Display| GitError::Refs(e.to_string());
    let mut tips = Vec::new();
    let platform = repo.references().map_err(|e| err(&e))?;
    for r in platform.all().map_err(|e| err(&e))? {
        let Ok(mut r) = r else { continue };
        let name = r.name().as_bstr();
        let wanted = name.starts_with(b"refs/heads/")
            || (name.starts_with(b"refs/remotes/") && !name.ends_with(b"/HEAD"))
            || name.starts_with(b"refs/tags/");
        if !wanted {
            continue;
        }
        let Ok(id) = r.peel_to_id() else { continue };
        if repo
            .find_header(id)
            .is_ok_and(|h| h.kind() == gix::object::Kind::Commit)
        {
            tips.push(id.detach());
        }
    }
    if let Ok(id) = repo.head_id() {
        tips.push(id.detach());
    }
    tips.sort();
    tips.dedup();
    Ok(tips)
}

pub(super) fn log(
    repo: &gix::Repository,
    query: &LogQuery,
    cancel: &Cancel,
    sink: &mut dyn FnMut(LogEvent),
) -> Result<LogOutcome, GitError> {
    let tips = tips(repo)?;
    let (order, reason) = resolve_order(repo, &tips, query.order);
    tracing::debug!(?order, %reason, "ordine dei commit");
    sink(LogEvent::Started { order });
    if tips.is_empty() {
        return Ok(LogOutcome {
            order,
            cancelled: false,
        });
    }

    let walk = repo
        .rev_walk(tips)
        .sorting(sorting(order))
        .all()
        .map_err(|e| GitError::Walk(e.to_string()))?;
    let mut batch: Vec<CommitInput> = Vec::with_capacity(query.first_batch);
    let mut limit = query.first_batch.max(1);
    // Commit già emessi: serve al layout per i genitori fuori ordine (solo con l'ordine per data).
    let mut shown: HashSet<Oid> = HashSet::new();
    let mut last_flush = Instant::now();

    for info in walk {
        if cancel.is_cancelled() {
            return Ok(LogOutcome {
                order,
                cancelled: true,
            });
        }
        let walk_err = |e: &dyn std::fmt::Display| GitError::Walk(e.to_string());
        let info = info.map_err(|e| walk_err(&e))?;
        let commit = info.object().map_err(|e| walk_err(&e))?;
        let decoded = commit.decode().map_err(|e| walk_err(&e))?;
        let id = oid(&info.id);
        let parents = info
            .parent_ids
            .iter()
            .map(|p| {
                let id = oid(p);
                Parent {
                    id,
                    already_shown: shown.contains(&id),
                }
            })
            .collect();
        shown.insert(id);
        batch.push(CommitInput {
            id,
            parents,
            author: decoded.author().map(|s| s.name.to_string()).unwrap_or_default(),
            time: info.commit_time.unwrap_or_default(),
            summary: decoded.message_summary().to_string(),
        });
        if batch.len() >= limit || last_flush.elapsed() >= MAX_BATCH_DELAY {
            sink(LogEvent::Batch(std::mem::take(&mut batch)));
            limit = query.batch.max(1);
            last_flush = Instant::now();
        }
    }
    if !batch.is_empty() {
        sink(LogEvent::Batch(batch));
    }
    Ok(LogOutcome {
        order,
        cancelled: false,
    })
}

/// Commit di tutti i ref con data di commit dal momento `since` (secondi Unix) in poi, dal più recente,
/// al massimo `limit`. La visita si ferma da sola appena non restano commit più recenti del limite: costa
/// in proporzione ai commit recenti, non a tutta la history.
pub(super) fn commits_since(
    repo: &gix::Repository,
    since: i64,
    limit: usize,
) -> Result<Vec<harmonia_core::repo::CommitSummary>, GitError> {
    let tips = tips(repo)?;
    if tips.is_empty() {
        return Ok(Vec::new());
    }
    let walk = repo
        .rev_walk(tips)
        .sorting(Sorting::ByCommitTimeCutoff {
            order: CommitTimeOrder::NewestFirst,
            seconds: since,
        })
        .all()
        .map_err(|e| GitError::Walk(e.to_string()))?;
    let mut out = Vec::new();
    for info in walk.take(limit) {
        let info = info.map_err(|e| GitError::Walk(e.to_string()))?;
        let commit = info.object().map_err(|e| GitError::Walk(e.to_string()))?;
        let decoded = commit.decode().map_err(|e| GitError::Walk(e.to_string()))?;
        out.push(harmonia_core::repo::CommitSummary {
            id: oid(&info.id),
            summary: decoded.message_summary().to_string(),
            author: decoded.author().map(|a| a.name.to_string()).unwrap_or_default(),
            time: info.commit_time.unwrap_or_default(),
        });
    }
    Ok(out)
}
