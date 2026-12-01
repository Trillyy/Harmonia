//! Ricerca cross-repo e timeline (PLAN.md §2.2, decisione M5: soluzione ibrida).
//!
//! - **Indice in memoria** per repo: SHA, data, autore (una volta per repo) e oggetto di ogni commit. Si
//!   costruisce in background la prima volta che serve e, quando cambiano i ref di un repo, si ricostruisce solo
//!   quello. Un [`RepoIndex`] non cambia dopo la costruzione: la ricerca lavora su `Arc` condivisi, su un thread a
//!   parte, senza lock.
//! - **Corpo dei messaggi**: `git log --grep` su richiesta ([`grep_op`]).
//! - **Timeline**: commit dalla data scelta in poi, senza indice ([`timeline_op`]).

use harmonia_i18n::tr;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use harmonia_core::Oid;
use harmonia_core::history::CommitOrder;
use harmonia_core::repo::{Cancel, CommitSummary, Progress};
use harmonia_git::{GitBackend, LogEvent, LogQuery};

use crate::bulk::{Outcome, RepoOp};
use crate::model::RepoEntry;

#[derive(Debug, Clone)]
struct IndexedCommit {
    id: Oid,
    time: i64,
    author: u32,
    summary: Box<str>,
}

/// Indice di un repository. Immutabile dopo la costruzione.
#[derive(Debug)]
pub struct RepoIndex {
    pub repo: RepoEntry,
    commits: Vec<IndexedCommit>,
    authors: Vec<Box<str>>,
    pub built_in: Duration,
}

impl RepoIndex {
    /// Visita tutti i ref del repo e indicizza ogni commit (una volta sola anche se raggiungibile da più ref).
    pub fn build(backend: &dyn GitBackend, entry: &RepoEntry, cancel: &Cancel) -> Result<Self, String> {
        let started = Instant::now();
        let repo = backend.open(&entry.path).map_err(|e| e.to_string())?;
        let mut commits = Vec::new();
        let mut authors: Vec<Box<str>> = Vec::new();
        let mut author_ids: HashMap<String, u32> = HashMap::new();
        let query = LogQuery {
            order: CommitOrder::Date,
            first_batch: 4096,
            batch: 4096,
        };
        let outcome = backend
            .log(&repo, &query, cancel, &mut |event| {
                if let LogEvent::Batch(batch) = event {
                    for c in batch {
                        let next = u32::try_from(authors.len()).unwrap_or(u32::MAX);
                        let author = *author_ids.entry(c.author.clone()).or_insert_with(|| {
                            authors.push(c.author.clone().into());
                            next
                        });
                        commits.push(IndexedCommit {
                            id: c.id,
                            time: c.time,
                            author,
                            summary: c.summary.into(),
                        });
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        if outcome.cancelled {
            return Err(tr().out_cancelled().into());
        }
        commits.shrink_to_fit();
        Ok(Self {
            repo: entry.clone(),
            commits,
            authors,
            built_in: started.elapsed(),
        })
    }

    pub fn len(&self) -> usize {
        self.commits.len()
    }

    pub fn is_empty(&self) -> bool {
        self.commits.is_empty()
    }

    /// Byte occupati (approssimati).
    pub fn heap_bytes(&self) -> usize {
        self.commits.capacity() * std::mem::size_of::<IndexedCommit>()
            + self.commits.iter().map(|c| c.summary.len()).sum::<usize>()
            + self.authors.iter().map(|a| a.len() + 16).sum::<usize>()
    }

    fn summary(&self, c: &IndexedCommit) -> CommitSummary {
        CommitSummary {
            id: c.id,
            summary: c.summary.to_string(),
            author: self
                .authors
                .get(c.author as usize)
                .map(ToString::to_string)
                .unwrap_or_default(),
            time: c.time,
        }
    }
}

/// Testo da cercare, già preparato.
#[derive(Debug, Clone)]
pub struct Query {
    lower: String,
    ascii: bool,
    /// Prefisso esadecimale di SHA (almeno 4 caratteri).
    sha: Option<Vec<u8>>,
}

impl Query {
    pub fn new(text: &str) -> Option<Self> {
        let text = text.trim();
        if text.is_empty() {
            return None;
        }
        let lower = text.to_lowercase();
        let sha = (lower.len() >= 4 && lower.len() <= 64 && lower.bytes().all(|b| b.is_ascii_hexdigit()))
            .then(|| lower.bytes().map(hex_value).collect());
        Some(Self {
            ascii: lower.is_ascii(),
            lower,
            sha,
        })
    }

    fn matches_text(&self, hay: &str) -> bool {
        if self.ascii {
            contains_ascii_ignore_case(hay.as_bytes(), self.lower.as_bytes())
        } else {
            hay.to_lowercase().contains(&self.lower)
        }
    }
}

fn hex_value(b: u8) -> u8 {
    match b {
        b'0'..=b'9' => b - b'0',
        _ => b - b'a' + 10,
    }
}

/// `needle` è già minuscolo (ASCII). Nessuna allocazione.
fn contains_ascii_ignore_case(hay: &[u8], needle: &[u8]) -> bool {
    if needle.len() > hay.len() {
        return false;
    }
    hay.windows(needle.len())
        .any(|w| w.iter().zip(needle).all(|(a, b)| a.to_ascii_lowercase() == *b))
}

/// L'id inizia con queste cifre esadecimali?
fn oid_has_prefix(id: &Oid, nibbles: &[u8]) -> bool {
    let bytes = id.as_bytes();
    nibbles.iter().enumerate().all(|(i, n)| {
        let byte = bytes.get(i / 2).copied().unwrap_or_default();
        let nibble = if i % 2 == 0 { byte >> 4 } else { byte & 0x0f };
        nibble == *n
    })
}

/// Commit trovato.
#[derive(Debug, Clone)]
pub struct Hit {
    pub repo: RepoEntry,
    pub commit: CommitSummary,
}

/// Cerca in tutti gli indici: SHA per prefisso, oggetto e autore per sottostringa (senza maiuscole).
/// Risultati dal più recente, al massimo `limit`.
pub fn search(indices: &[Arc<RepoIndex>], query: &Query, limit: usize) -> Vec<Hit> {
    let mut found: Vec<(&RepoIndex, &IndexedCommit)> = Vec::new();
    for index in indices {
        for c in &index.commits {
            let author = index.authors.get(c.author as usize).map_or("", |a| a);
            let hit = query.sha.as_ref().is_some_and(|n| oid_has_prefix(&c.id, n))
                || query.matches_text(&c.summary)
                || query.matches_text(author);
            if hit {
                found.push((index, c));
            }
        }
    }
    found.sort_by_key(|(_, c)| std::cmp::Reverse(c.time));
    found.truncate(limit);
    found
        .into_iter()
        .map(|(index, c)| Hit {
            repo: index.repo.clone(),
            commit: index.summary(c),
        })
        .collect()
}

/// Indicizzazione di un repo (lettura: non esclusiva).
pub fn index_op(backend: Arc<dyn GitBackend>) -> Arc<RepoOp<Arc<RepoIndex>>> {
    Arc::new(
        move |entry: &RepoEntry, cancel: &Cancel, _: &mut dyn FnMut(Progress)| {
            if !entry.path.exists() {
                return Outcome::Skipped(tr().out_missing_folder().into());
            }
            match RepoIndex::build(backend.as_ref(), entry, cancel) {
                Ok(index) => Outcome::Ok(Arc::new(index)),
                Err(e) => Outcome::Failed(e),
            }
        },
    )
}

/// Commit dal momento `since` in poi, per la timeline.
pub fn timeline_op(
    backend: Arc<dyn GitBackend>,
    since: i64,
    limit: usize,
) -> Arc<RepoOp<Vec<CommitSummary>>> {
    Arc::new(
        move |entry: &RepoEntry, _: &Cancel, _: &mut dyn FnMut(Progress)| {
            if !entry.path.exists() {
                return Outcome::Skipped(tr().out_missing_folder().into());
            }
            match backend
                .open(&entry.path)
                .and_then(|r| backend.commits_since(&r, since, limit))
            {
                Ok(commits) => Outcome::Ok(commits),
                Err(e) => Outcome::Failed(e.to_string()),
            }
        },
    )
}

/// Ricerca nel messaggio completo (corpo compreso) con `git log --grep`.
pub fn grep_op(backend: Arc<dyn GitBackend>, text: String, limit: usize) -> Arc<RepoOp<Vec<CommitSummary>>> {
    Arc::new(
        move |entry: &RepoEntry, _: &Cancel, _: &mut dyn FnMut(Progress)| {
            if !entry.path.exists() {
                return Outcome::Skipped(tr().out_missing_folder().into());
            }
            match backend
                .open(&entry.path)
                .and_then(|r| backend.grep_log(&r, &text, limit))
            {
                Ok(commits) => Outcome::Ok(commits),
                Err(e) => Outcome::Failed(e.to_string()),
            }
        },
    )
}
