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
/// Punti di partenza della history, separati: HEAD, branch e remote da una parte, tag dall'altra.
///
/// I tag vanno tenuti a parte per il topo-order: puntano spesso a commit molto vecchi e costringono la preparazione
/// a esplorare quasi tutta la storia (rust-lang/rust, 167 tag: 264 ms invece di 24). Quasi sempre i loro commit
/// sono già raggiungibili dai branch; quelli che non lo sono si aggiungono alla fine (vedi [`log`]).
struct Tips {
    branches: Vec<gix::ObjectId>,
    tags: Vec<gix::ObjectId>,
}

fn split_tips(repo: &gix::Repository) -> Result<Tips, GitError> {
    let err = |e: &dyn std::fmt::Display| GitError::Refs(e.to_string());
    let mut branches = Vec::new();
    let mut tags = Vec::new();
    let platform = repo.references().map_err(|e| err(&e))?;
    for r in platform.all().map_err(|e| err(&e))? {
        let Ok(mut r) = r else { continue };
        let name = r.name().as_bstr();
        let target = if name.starts_with(b"refs/heads/")
            || (name.starts_with(b"refs/remotes/") && !name.ends_with(b"/HEAD"))
        {
            &mut branches
        } else if name.starts_with(b"refs/tags/") {
            &mut tags
        } else {
            continue;
        };
        let Ok(id) = r.peel_to_id() else { continue };
        if repo
            .find_header(id)
            .is_ok_and(|h| h.kind() == gix::object::Kind::Commit)
        {
            target.push(id.detach());
        }
    }
    if let Ok(id) = repo.head_id() {
        branches.push(id.detach());
    }
    for v in [&mut branches, &mut tags] {
        v.sort();
        v.dedup();
    }
    tags.retain(|t| branches.binary_search(t).is_err());
    Ok(Tips { branches, tags })
}

/// Punti di partenza scelti dall'utente (branch, tag, `HEAD`, SHA), risolti al commit a cui puntano.
fn chosen_tips(repo: &gix::Repository, revs: &[String]) -> Result<Tips, GitError> {
    let mut branches = Vec::with_capacity(revs.len());
    for rev in revs {
        let id = repo
            .rev_parse_single(rev.as_str())
            .map_err(|e| GitError::Refs(format!("{rev}: {e}")))?
            .object()
            .and_then(|o| o.peel_to_commit())
            .map_err(|e| GitError::Refs(format!("{rev}: {e}")))?
            .id;
        branches.push(id);
    }
    branches.sort();
    branches.dedup();
    Ok(Tips {
        branches,
        tags: Vec::new(),
    })
}

/// Tutti i punti di partenza (branch, remote, tag, HEAD).
fn tips(repo: &gix::Repository) -> Result<Vec<gix::ObjectId>, GitError> {
    let Tips { mut branches, tags } = split_tips(repo)?;
    branches.extend(tags);
    branches.sort();
    branches.dedup();
    Ok(branches)
}

pub(super) fn log(
    repo: &gix::Repository,
    query: &LogQuery,
    cancel: &Cancel,
    sink: &mut dyn FnMut(LogEvent),
) -> Result<LogOutcome, GitError> {
    let Tips { branches, tags } = match &query.revs {
        Some(revs) => chosen_tips(repo, revs)?,
        None => split_tips(repo)?,
    };
    let all: Vec<gix::ObjectId> = branches.iter().chain(&tags).copied().collect();
    let (order, reason) = resolve_order(repo, &all, query.order);
    tracing::debug!(?order, %reason, "ordine dei commit");
    sink(LogEvent::Started { order });
    let mut emitter = Emitter {
        batch: Vec::with_capacity(query.first_batch),
        limit: query.first_batch.max(1),
        next_limit: query.batch.max(1),
        shown: HashSet::new(),
        last_flush: Instant::now(),
    };
    let walk_err = |e: &dyn std::fmt::Display| GitError::Walk(e.to_string());

    // 1. HEAD, branch e remote.
    if !branches.is_empty() {
        let walk = repo
            .rev_walk(branches.iter().copied())
            .sorting(sorting(order))
            .all()
            .map_err(|e| walk_err(&e))?;
        if !emitter.drain(walk, cancel, sink)? {
            return Ok(LogOutcome {
                order,
                cancelled: true,
            });
        }
    }
    // 2. Commit raggiungibili solo da tag (es. rami di release cancellati): di solito nessuno, e allora nessuna
    //    visita. Si escludono i commit raggiungibili dai branch, già mostrati.
    let extra: Vec<gix::ObjectId> = tags
        .into_iter()
        .filter(|t| !emitter.shown.contains(&oid(t)))
        .collect();
    if !extra.is_empty() {
        let walk = repo
            .rev_walk(extra)
            .with_hidden(branches)
            .sorting(sorting(order))
            .all()
            .map_err(|e| walk_err(&e))?;
        if !emitter.drain(walk, cancel, sink)? {
            return Ok(LogOutcome {
                order,
                cancelled: true,
            });
        }
    }
    emitter.flush(sink);
    Ok(LogOutcome {
        order,
        cancelled: false,
    })
}

/// Raccoglie i commit visitati in lotti per il chiamante.
struct Emitter {
    batch: Vec<CommitInput>,
    limit: usize,
    next_limit: usize,
    /// Commit già emessi: serve al layout per i genitori fuori ordine e a evitare doppioni tra le visite.
    shown: HashSet<Oid>,
    last_flush: Instant,
}

impl Emitter {
    /// Consuma una visita. `Ok(false)` se annullato.
    fn drain(
        &mut self,
        walk: gix::revision::Walk<'_>,
        cancel: &Cancel,
        sink: &mut dyn FnMut(LogEvent),
    ) -> Result<bool, GitError> {
        let walk_err = |e: &dyn std::fmt::Display| GitError::Walk(e.to_string());
        for info in walk {
            if cancel.is_cancelled() {
                return Ok(false);
            }
            let info = info.map_err(|e| walk_err(&e))?;
            let id = oid(&info.id);
            if self.shown.contains(&id) {
                continue;
            }
            let commit = info.object().map_err(|e| walk_err(&e))?;
            let decoded = commit.decode().map_err(|e| walk_err(&e))?;
            let parents = info
                .parent_ids
                .iter()
                .map(|p| {
                    let id = oid(p);
                    Parent {
                        id,
                        already_shown: self.shown.contains(&id),
                    }
                })
                .collect();
            self.shown.insert(id);
            self.batch.push(CommitInput {
                id,
                parents,
                author: decoded.author().map(|s| s.name.to_string()).unwrap_or_default(),
                time: info.commit_time.unwrap_or_default(),
                summary: decoded.message_summary().to_string(),
            });
            if self.batch.len() >= self.limit || self.last_flush.elapsed() >= MAX_BATCH_DELAY {
                self.flush(sink);
            }
        }
        Ok(true)
    }

    fn flush(&mut self, sink: &mut dyn FnMut(LogEvent)) {
        if !self.batch.is_empty() {
            sink(LogEvent::Batch(std::mem::take(&mut self.batch)));
            self.limit = self.next_limit;
            self.last_flush = Instant::now();
        }
    }
}

/// Commit di tutti i ref con data di commit tra `since` e `until` (secondi Unix, inclusi), dal più recente,
/// al massimo `limit`. La visita si ferma da sola appena non restano commit più recenti di `since`: costa in
/// proporzione ai commit da `since` a oggi, non a tutta la history. Quelli dopo `until` si scartano senza
/// leggerne il messaggio.
pub(super) fn commits_between(
    repo: &gix::Repository,
    since: i64,
    until: i64,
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
    for info in walk {
        if out.len() >= limit {
            break;
        }
        let info = info.map_err(|e| GitError::Walk(e.to_string()))?;
        if info.commit_time.unwrap_or_default() > until {
            continue;
        }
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
