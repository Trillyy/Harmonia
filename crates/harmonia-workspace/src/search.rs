//! Ricerca cross-repo e timeline (PLAN.md §2.2, decisione M5: soluzione ibrida).
//!
//! - **Indice in memoria** per repo: SHA, data, autore (una volta per repo) e oggetto di ogni commit. Si
//!   costruisce in background la prima volta che serve e, quando cambiano i ref di un repo, si ricostruisce solo
//!   quello. Un [`RepoIndex`] non cambia dopo la costruzione: la ricerca lavora su `Arc` condivisi, su un thread a
//!   parte, senza lock.
//! - **Corpo dei messaggi**: `git log --grep` su richiesta ([`grep_op`]).
//! - **Timeline**: commit dalla data scelta in poi, senza indice ([`timeline_op`]).
//!
//! Gli oggetti dei commit stanno in un unico buffer di testo: una parola si cerca con una sola passata (SIMD)
//! sull'intero buffer, poi le altre parole si verificano solo sui commit candidati.

use harmonia_i18n::tr;
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};
use std::sync::Arc;
use std::time::{Duration, Instant};

use aho_corasick::{AhoCorasick, Input};
use harmonia_core::Oid;
use harmonia_core::history::CommitOrder;
use harmonia_core::repo::{Cancel, CommitSummary, Progress};
use harmonia_git::{GitBackend, LogEvent, LogQuery};

use crate::bulk::{Outcome, RepoOp};
use crate::model::RepoEntry;

#[derive(Debug, Clone, Copy)]
struct IndexedCommit {
    id: Oid,
    time: i64,
    author: u32,
}

/// Indice di un repository. Immutabile dopo la costruzione.
#[derive(Debug)]
pub struct RepoIndex {
    pub repo: RepoEntry,
    /// Dal più recente.
    commits: Vec<IndexedCommit>,
    /// Oggetti di tutti i commit, ognuno seguito da `\n`.
    text: String,
    /// Inizio dell'oggetto di ogni commit in `text`, più la fine del buffer (`commits.len() + 1` valori).
    starts: Vec<u32>,
    authors: Vec<Box<str>>,
    /// `authors` in minuscolo, per la ricerca.
    authors_lower: Vec<Box<str>>,
    /// Nome del repo in minuscolo (filtro `repo:`).
    name_lower: String,
    pub built_in: Duration,
}

impl RepoIndex {
    /// Visita tutti i ref del repo e indicizza ogni commit (una volta sola anche se raggiungibile da più ref).
    pub fn build(backend: &dyn GitBackend, entry: &RepoEntry, cancel: &Cancel) -> Result<Self, String> {
        let started = Instant::now();
        let repo = backend.open(&entry.path).map_err(|e| e.to_string())?;
        let mut commits = Vec::new();
        let mut text = String::new();
        let mut starts = vec![0u32];
        let mut authors: Vec<Box<str>> = Vec::new();
        let mut author_ids: HashMap<String, u32> = HashMap::new();
        let query = LogQuery {
            order: CommitOrder::Date,
            first_batch: 4096,
            batch: 4096,
            revs: None,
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
                        push_summary(&mut text, &c.summary);
                        let Ok(end) = u32::try_from(text.len()) else {
                            // Oltre 4 GB di oggetti: il resto non entra nell'indice.
                            text.truncate(starts.last().copied().unwrap_or_default() as usize);
                            break;
                        };
                        starts.push(end);
                        commits.push(IndexedCommit {
                            id: c.id,
                            time: c.time,
                            author,
                        });
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        if outcome.cancelled {
            return Err(tr().out_cancelled().into());
        }
        let authors_lower = authors.iter().map(|a| a.to_lowercase().into()).collect();
        let mut index = Self {
            repo: entry.clone(),
            commits,
            text,
            starts,
            authors,
            authors_lower,
            name_lower: entry.name().to_lowercase(),
            built_in: Duration::ZERO,
        };
        // La visita per data è quasi sempre già ordinata; con orologi sballati un genitore può arrivare dopo un
        // figlio più vecchio. La ricerca conta sull'ordine per fermarsi ai primi `limit` risultati.
        if !index.commits.is_sorted_by(|a, b| a.time >= b.time) {
            index.sort_by_time();
        }
        index.commits.shrink_to_fit();
        index.starts.shrink_to_fit();
        index.text.shrink_to_fit();
        index.built_in = started.elapsed();
        Ok(index)
    }

    /// Riordina i commit dal più recente ricostruendo il buffer degli oggetti.
    fn sort_by_time(&mut self) {
        let mut order: Vec<usize> = (0..self.commits.len()).collect();
        order.sort_by_key(|&i| Reverse(self.commits[i].time));
        let mut text = String::with_capacity(self.text.len());
        let mut starts = Vec::with_capacity(self.starts.len());
        starts.push(0);
        for &i in &order {
            text.push_str(self.summary_text(i));
            text.push('\n');
            starts.push(u32::try_from(text.len()).unwrap_or(u32::MAX));
        }
        self.commits = order.iter().map(|&i| self.commits[i]).collect();
        self.text = text;
        self.starts = starts;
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
            + self.starts.capacity() * 4
            + self.text.capacity()
            + self
                .authors
                .iter()
                .chain(&self.authors_lower)
                .map(|a| a.len() + 16)
                .sum::<usize>()
    }

    /// Oggetto del commit `i` (senza il `\n` finale).
    fn summary_text(&self, i: usize) -> &str {
        let (start, end) = (self.starts[i] as usize, self.starts[i + 1] as usize);
        self.text.get(start..end.saturating_sub(1)).unwrap_or_default()
    }

    fn summary(&self, i: usize) -> CommitSummary {
        let c = &self.commits[i];
        CommitSummary {
            id: c.id,
            summary: self.summary_text(i).to_owned(),
            author: self
                .authors
                .get(c.author as usize)
                .map(ToString::to_string)
                .unwrap_or_default(),
            time: c.time,
        }
    }
}

/// Aggiunge un oggetto al buffer: niente `\n` all'interno, che separa i commit.
fn push_summary(text: &mut String, summary: &str) {
    if summary.contains('\n') {
        text.push_str(&summary.replace(['\r', '\n'], " "));
    } else {
        text.push_str(summary);
    }
    text.push('\n');
}

/// Parola da cercare nell'oggetto o nell'autore.
#[derive(Debug, Clone)]
struct Word {
    lower: String,
    /// Ricerca SIMD senza maiuscole, solo per parole ASCII (le altre: `to_lowercase` commit per commit).
    finder: Option<AhoCorasick>,
    /// Parola esadecimale di almeno 4 caratteri: vale anche come prefisso di SHA.
    sha: Option<Vec<u8>>,
}

impl Word {
    fn new(lower: String) -> Self {
        let finder = lower.is_ascii().then(|| {
            AhoCorasick::builder()
                .ascii_case_insensitive(true)
                .build([lower.as_str()])
                .ok()
        });
        Self {
            sha: sha_nibbles(&lower),
            finder: finder.flatten(),
            lower,
        }
    }

    fn matches_text(&self, hay: &str) -> bool {
        match &self.finder {
            Some(f) => f.is_match(hay),
            None => hay.to_lowercase().contains(&self.lower),
        }
    }
}

/// Testo da cercare, già preparato.
///
/// Sintassi: parole separate da spazi, tutte richieste (in qualsiasi ordine, nell'oggetto o nell'autore);
/// `"più parole"` tra virgolette come frase unica; `author:`, `repo:` e `sha:` restringono a quel campo.
/// Una parola esadecimale di almeno 4 caratteri vale anche come prefisso di SHA. Maiuscole ignorate.
#[derive(Debug, Clone)]
pub struct Query {
    /// Dalla più lunga, che di solito scarta più commit.
    words: Vec<Word>,
    authors: Vec<String>,
    repos: Vec<String>,
    shas: Vec<Vec<u8>>,
}

impl Query {
    pub fn new(text: &str) -> Option<Self> {
        let mut q = Self {
            words: Vec::new(),
            authors: Vec::new(),
            repos: Vec::new(),
            shas: Vec::new(),
        };
        for token in tokens(text) {
            let lower = token.to_lowercase();
            let field = |prefix: &str| {
                lower
                    .strip_prefix(prefix)
                    .filter(|v| !v.is_empty())
                    .map(str::to_owned)
            };
            if let Some(v) = field("author:") {
                q.authors.push(v);
            } else if let Some(v) = field("repo:") {
                q.repos.push(v);
            } else if let Some(v) = field("sha:") {
                // Un valore non esadecimale non può corrispondere a nessuno SHA.
                q.shas.push(sha_nibbles(&v).unwrap_or_else(|| vec![u8::MAX]));
            } else {
                q.words.push(Word::new(lower));
            }
        }
        q.words.sort_by_key(|w| Reverse(w.lower.len()));
        let empty = q.words.is_empty() && q.authors.is_empty() && q.repos.is_empty() && q.shas.is_empty();
        (!empty).then_some(q)
    }
}

impl Query {
    /// Parole e autori per la ricerca nel corpo con git (`sha:` e `repo:` non servono: il primo è nell'indice,
    /// il secondo sceglie i repo, vedi [`Query::matches_repo`]). `None` senza parole da cercare.
    pub fn body_terms(&self) -> Option<(Vec<String>, Vec<String>)> {
        (!self.words.is_empty()).then(|| {
            (
                self.words.iter().map(|w| w.lower.clone()).collect(),
                self.authors.clone(),
            )
        })
    }

    /// Il repo passa i filtri `repo:`?
    pub fn matches_repo(&self, entry: &RepoEntry) -> bool {
        let name = entry.name().to_lowercase();
        self.repos.iter().all(|r| name.contains(r.as_str()))
    }
}

/// Divide il testo in parole; le virgolette tengono insieme gli spazi (e non fanno parte della parola).
fn tokens(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    for ch in text.chars() {
        match ch {
            '"' => quoted = !quoted,
            c if c.is_whitespace() && !quoted => {
                if !current.is_empty() {
                    out.push(std::mem::take(&mut current));
                }
            }
            c => current.push(c),
        }
    }
    if !current.trim().is_empty() {
        out.push(current);
    }
    out.retain(|t| !t.trim().is_empty());
    out
}

/// Cifre esadecimali di un prefisso di SHA (4–64 caratteri), già minuscolo.
fn sha_nibbles(lower: &str) -> Option<Vec<u8>> {
    (lower.len() >= 4 && lower.len() <= 64 && lower.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| lower.bytes().map(hex_value).collect())
}

fn hex_value(b: u8) -> u8 {
    match b {
        b'0'..=b'9' => b - b'0',
        _ => b - b'a' + 10,
    }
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

/// Risultati di una ricerca: i più recenti (al massimo il limite) e quanti sono in tutto.
#[derive(Debug, Clone, Default)]
pub struct Results {
    pub hits: Vec<Hit>,
    pub total: usize,
}

/// Cerca in tutti gli indici (vedi [`Query`]). Risultati dal più recente, al massimo `limit`.
pub fn search(indices: &[Arc<RepoIndex>], query: &Query, limit: usize) -> Vec<Hit> {
    search_cancellable(indices, query, limit, &Cancel::default())
        .map(|r| r.hits)
        .unwrap_or_default()
}

/// Come [`search`], con il totale dei risultati; `None` se annullata.
pub fn search_cancellable(
    indices: &[Arc<RepoIndex>],
    query: &Query,
    limit: usize,
    cancel: &Cancel,
) -> Option<Results> {
    let mut per_repo: Vec<(&RepoIndex, Vec<u32>)> = Vec::new();
    for index in indices {
        if cancel.is_cancelled() {
            return None;
        }
        let found = matches_in(index, query, cancel)?;
        if !found.is_empty() {
            per_repo.push((index, found));
        }
    }
    let total = per_repo.iter().map(|(_, f)| f.len()).sum();

    // Ogni lista è già dal più recente: fusione a K vie fino al limite, senza ordinare tutto.
    let mut heap: BinaryHeap<(i64, Reverse<usize>, usize)> = per_repo
        .iter()
        .enumerate()
        .map(|(r, (index, found))| (index.commits[found[0] as usize].time, Reverse(r), 0))
        .collect();
    let mut hits = Vec::with_capacity(limit.min(total));
    while hits.len() < limit
        && let Some((_, Reverse(r), pos)) = heap.pop()
    {
        let (index, found) = &per_repo[r];
        hits.push(Hit {
            repo: index.repo.clone(),
            commit: index.summary(found[pos] as usize),
        });
        if let Some(&next) = found.get(pos + 1) {
            heap.push((index.commits[next as usize].time, Reverse(r), pos + 1));
        }
    }
    Some(Results { hits, total })
}

/// Commit di un repo che soddisfano la query, dal più recente. `None` se annullata.
fn matches_in(index: &RepoIndex, query: &Query, cancel: &Cancel) -> Option<Vec<u32>> {
    let n = index.commits.len();
    if n == 0 || !query.repos.iter().all(|r| index.name_lower.contains(r.as_str())) {
        return Some(Vec::new());
    }
    // Filtri sugli autori: calcolati una volta per autore, non per commit.
    let author_ok: Option<Vec<bool>> = (!query.authors.is_empty()).then(|| {
        index
            .authors_lower
            .iter()
            .map(|a| query.authors.iter().all(|w| a.contains(w.as_str())))
            .collect()
    });
    if author_ok.as_ref().is_some_and(|ok| !ok.contains(&true)) {
        return Some(Vec::new());
    }
    // Autori che contengono ciascuna parola.
    let word_authors: Vec<Vec<bool>> = query
        .words
        .iter()
        .map(|w| {
            index
                .authors_lower
                .iter()
                .map(|a| a.contains(w.lower.as_str()))
                .collect()
        })
        .collect();

    let passes = |i: usize, skip_first: bool| {
        let c = &index.commits[i];
        let author = c.author as usize;
        author_ok.as_ref().is_none_or(|ok| ok[author])
            && query.shas.iter().all(|s| oid_has_prefix(&c.id, s))
            && query
                .words
                .iter()
                .zip(&word_authors)
                .skip(usize::from(skip_first))
                .all(|(w, by_author)| {
                    by_author[author]
                        || w.sha.as_ref().is_some_and(|s| oid_has_prefix(&c.id, s))
                        || w.matches_text(index.summary_text(i))
                })
    };

    let Some(first) = query.words.first() else {
        // Solo filtri: si verificano tutti i commit (operazioni economiche, niente testo).
        let found = (0..n).filter(|&i| passes(i, false)).map(to_u32).collect();
        return Some(found);
    };
    let candidates = word_candidates(index, first, &word_authors[0]);
    if cancel.is_cancelled() {
        return None;
    }
    let found = candidates
        .ones()
        .filter(|&i| passes(i, true))
        .map(to_u32)
        .collect();
    Some(found)
}

#[allow(clippy::cast_possible_truncation)]
fn to_u32(i: usize) -> u32 {
    // Gli indici dei commit stanno in u32: il buffer degli oggetti è limitato a 4 GB e ogni commit ne occupa
    // almeno un byte.
    i as u32
}

/// Commit in cui compare la parola (oggetto, autore o prefisso di SHA).
fn word_candidates(index: &RepoIndex, word: &Word, by_author: &[bool]) -> Bits {
    let n = index.commits.len();
    let mut bits = Bits::new(n);
    let hay = index.text.as_bytes();
    // Una passata sull'intero buffer; dopo un risultato si salta all'oggetto successivo. Le posizioni crescono:
    // il commit si trova avanzando da quello precedente (O(commit) in tutto, niente ricerche binarie).
    let mut scan = |find: &dyn Fn(usize) -> Option<usize>| {
        let (mut pos, mut i) = (0, 0);
        while pos < hay.len() {
            let Some(at) = find(pos) else { break };
            while index.starts[i + 1] as usize <= at {
                i += 1;
            }
            bits.set(i);
            pos = index.starts[i + 1] as usize;
        }
    };
    match (&word.finder, word.lower.as_bytes()) {
        // Un solo carattere ASCII: memchr sulle due forme (maiuscola e minuscola), più rapido di un automa.
        (Some(_), &[b]) => {
            let upper = b.to_ascii_uppercase();
            scan(&|pos| memchr::memchr2(b, upper, &hay[pos..]).map(|o| pos + o));
        }
        (Some(finder), _) => {
            scan(&|pos| {
                finder
                    .find(Input::new(hay).span(pos..hay.len()))
                    .map(|m| m.start())
            });
        }
        (None, _) => {
            for i in 0..n {
                if word.matches_text(index.summary_text(i)) {
                    bits.set(i);
                }
            }
        }
    }
    if by_author.contains(&true) || word.sha.is_some() {
        for (i, c) in index.commits.iter().enumerate() {
            if by_author[c.author as usize] || word.sha.as_ref().is_some_and(|s| oid_has_prefix(&c.id, s)) {
                bits.set(i);
            }
        }
    }
    bits
}

/// Insieme di commit (un bit per commit).
struct Bits(Vec<u64>);

impl Bits {
    fn new(n: usize) -> Self {
        Self(vec![0; n.div_ceil(64)])
    }

    fn set(&mut self, i: usize) {
        self.0[i / 64] |= 1 << (i % 64);
    }

    /// Indici dei bit accesi, in ordine crescente.
    fn ones(&self) -> impl Iterator<Item = usize> + '_ {
        self.0.iter().enumerate().flat_map(|(w, &word)| {
            let mut rest = word;
            std::iter::from_fn(move || {
                (rest != 0).then(|| {
                    let bit = rest.trailing_zeros() as usize;
                    rest &= rest - 1;
                    w * 64 + bit
                })
            })
        })
    }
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

/// Commit tra `since` e `until` (secondi Unix, inclusi), per la timeline.
pub fn timeline_op(
    backend: Arc<dyn GitBackend>,
    since: i64,
    until: i64,
    limit: usize,
) -> Arc<RepoOp<Vec<CommitSummary>>> {
    Arc::new(
        move |entry: &RepoEntry, _: &Cancel, _: &mut dyn FnMut(Progress)| {
            if !entry.path.exists() {
                return Outcome::Skipped(tr().out_missing_folder().into());
            }
            match backend
                .open(&entry.path)
                .and_then(|r| backend.commits_between(&r, since, until, limit))
            {
                Ok(commits) => Outcome::Ok(commits),
                Err(e) => Outcome::Failed(e.to_string()),
            }
        },
    )
}

/// Ricerca nel messaggio completo (corpo compreso) con `git log --grep`: tutte le `words`, con `authors` solo
/// i commit di quegli autori (vedi [`Query::body_terms`]). Annullando l'operazione si chiude il processo git.
pub fn grep_op(
    backend: Arc<dyn GitBackend>,
    words: Vec<String>,
    authors: Vec<String>,
    limit: usize,
) -> Arc<RepoOp<Vec<CommitSummary>>> {
    Arc::new(
        move |entry: &RepoEntry, cancel: &Cancel, _: &mut dyn FnMut(Progress)| {
            if !entry.path.exists() {
                return Outcome::Skipped(tr().out_missing_folder().into());
            }
            match backend
                .open(&entry.path)
                .and_then(|r| backend.grep_log(&r, &words, &authors, limit, cancel))
            {
                Ok(commits) => Outcome::Ok(commits),
                Err(e) => Outcome::Failed(e.to_string()),
            }
        },
    )
}
