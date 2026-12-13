//! History di un repository caricata in streaming: righe + layout del grafo + etichette dei ref.

use std::collections::HashMap;
use std::time::Duration;

use crate::graph::{GraphLayout, Parent};
use crate::{Oid, RefLabel};

/// Una riga della history. I genitori servono solo al layout e non vengono conservati.
#[derive(Debug, Clone)]
pub struct CommitRow {
    pub id: Oid,
    /// Indice in [`History::authors`] (gli autori sono pochi rispetto ai commit).
    pub author: u32,
    /// Data del committer, secondi Unix.
    pub time: i64,
    /// Ha più di un genitore (sta nello spazio di allineamento: la riga non cresce).
    pub merge: bool,
    pub summary: Box<str>,
}

/// Commit decodificato, in arrivo dal backend.
#[derive(Debug, Clone)]
pub struct CommitInput {
    pub id: Oid,
    pub parents: Vec<Parent>,
    pub author: String,
    pub time: i64,
    pub summary: String,
}

/// Ordine dei commit nella history.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CommitOrder {
    /// Sceglie il backend in base al repository (vedi `harmonia-git`).
    #[default]
    Auto,
    /// Per data del commit, in streaming. Non garantisce i figli prima dei genitori (orologi sfasati).
    Date,
    /// Come `git log --date-order`: figli prima dei genitori, poi per data.
    GitDate,
    /// Come `git log --topo-order`: figli prima dei genitori e linee di sviluppo non intercalate.
    Topo,
}

impl CommitOrder {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "auto" => Some(Self::Auto),
            "date" => Some(Self::Date),
            "git-date" => Some(Self::GitDate),
            "topo" => Some(Self::Topo),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "automatico",
            Self::Date => "per data",
            Self::GitDate => "date-order",
            Self::Topo => "topo-order",
        }
    }
}

#[derive(Debug, Clone, Default)]
pub enum LoadState {
    #[default]
    Loading,
    Done {
        elapsed: Duration,
    },
    Cancelled,
    Failed(String),
}

#[derive(Debug, Default)]
pub struct History {
    pub rows: Vec<CommitRow>,
    pub graph: GraphLayout,
    pub authors: Vec<Box<str>>,
    author_index: HashMap<Box<str>, u32>,
    pub refs: HashMap<Oid, Vec<RefLabel>>,
    pub state: LoadState,
    /// Ordine effettivamente usato (risolto se era `Auto`).
    pub order: Option<CommitOrder>,
    /// Tempo fino alla prima pagina di commit.
    pub first_page: Option<Duration>,
}

impl History {
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    #[allow(clippy::cast_possible_truncation)]
    fn intern_author(&mut self, name: String) -> u32 {
        if let Some(&i) = self.author_index.get(name.as_str()) {
            return i;
        }
        let i = self.authors.len() as u32;
        let name: Box<str> = name.into();
        self.authors.push(name.clone());
        self.author_index.insert(name, i);
        i
    }

    pub fn push(&mut self, c: CommitInput) {
        self.graph.push(c.id, &c.parents);
        let author = self.intern_author(c.author);
        self.rows.push(CommitRow {
            id: c.id,
            author,
            time: c.time,
            merge: c.parents.len() > 1,
            summary: c.summary.into(),
        });
    }

    pub fn author(&self, row: &CommitRow) -> &str {
        self.authors.get(row.author as usize).map_or("", |s| s)
    }

    /// Byte occupati (approssimati), per verificare il budget di memoria.
    pub fn heap_bytes(&self) -> usize {
        self.rows.capacity() * std::mem::size_of::<CommitRow>()
            + self.rows.iter().map(|r| r.summary.len()).sum::<usize>()
            + self.authors.iter().map(|a| a.len() * 2 + 48).sum::<usize>()
            + self.graph.heap_bytes()
    }
}

/// Etichette da mostrare accanto ai commit: HEAD, branch locali e remoti, tag, ultimo stash.
pub fn ref_labels(refs: &crate::repo::Refs, head: &crate::repo::Head) -> HashMap<Oid, Vec<RefLabel>> {
    use crate::RefKind;
    let mut labels: HashMap<Oid, Vec<RefLabel>> = HashMap::new();
    let mut add = |target: Oid, name: String, kind: RefKind, is_head: bool| {
        labels
            .entry(target)
            .or_default()
            .push(RefLabel { name, kind, is_head });
    };
    for b in &refs.local {
        add(b.target, b.name.clone(), RefKind::LocalBranch, b.is_head);
    }
    for b in &refs.remote {
        add(b.target, b.full_name(), RefKind::RemoteBranch, false);
    }
    for t in &refs.tags {
        add(t.target, t.name.clone(), RefKind::Tag, false);
    }
    if let Some(s) = refs.stashes.first() {
        add(s.target, "stash".into(), RefKind::Stash, false);
    }
    if let crate::repo::Head::Detached(target) = head {
        add(*target, "HEAD".into(), RefKind::Head, true);
    }
    for list in labels.values_mut() {
        // HEAD prima, poi locali, remoti, tag, stash.
        list.sort_by(|a, b| (!a.is_head, a.kind as u8, &a.name).cmp(&(!b.is_head, b.kind as u8, &b.name)));
    }
    labels
}
