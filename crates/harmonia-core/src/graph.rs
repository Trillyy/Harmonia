//! Layout incrementale del grafo dei commit (assegnazione delle lane).
//!
//! I commit arrivano uno alla volta, dal più recente (ordine per data o topologico). Ogni lane attiva
//! "aspetta" un commit (il genitore del commit precedente sulla lane). Quando arriva un commit:
//! - occupa la prima lane che lo aspetta (o una lane libera se è una punta);
//! - le altre lane che lo aspettavano convergono sul nodo (diagonale *merge-in*) e si chiudono;
//! - la lane prosegue verso il primo genitore; ogni altro genitore va su una lane che già lo aspetta
//!   o su una lane nuova (diagonale *fork-out*).
//!
//! **Memoria.** Le linee verticali non sono salvate riga per riga (costerebbe righe × lane attive), ma come
//! [`Span`] con riga iniziale e finale; per riga si salvano solo il nodo e le diagonali. Un indice a blocchi
//! trova gli span visibili in una finestra di righe.

use std::ops::Range;

use crate::Oid;

/// Righe per blocco dell'indice degli span.
const BLOCK: u32 = 512;

/// Nodo (pallino del commit) di una riga.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Node {
    pub col: u16,
    /// Indice nella palette ciclica delle lane del tema.
    pub color: u32,
    /// Commit di merge (più genitori).
    pub merge: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EdgeKind {
    /// Dalla parte alta della riga (colonna `from`) al nodo (colonna `to`).
    MergeIn,
    /// Dal nodo (colonna `from`) alla parte bassa della riga (colonna `to`).
    ForkOut,
    /// Moncone verso un genitore già mostrato più in alto (ordine per data con orologi sfasati).
    Stub,
}

/// Diagonale all'interno di una riga.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Edge {
    pub row: u32,
    pub from: u16,
    pub to: u16,
    pub color: u32,
    pub kind: EdgeKind,
}

/// Dove inizia/finisce verticalmente uno span all'interno della sua riga.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Anchor {
    Top,
    Center,
    Bottom,
}

/// Tratto verticale di una lane, in una colonna, tra due righe (incluse).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub col: u16,
    pub color: u32,
    pub start_row: u32,
    pub start: Anchor,
    /// `u32::MAX` finché la lane è aperta.
    pub end_row: u32,
    pub end: Anchor,
}

/// Genitore di un commit in ingresso al layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Parent {
    pub id: Oid,
    /// Già inserito in una riga precedente: succede solo con l'ordine per data e orologi sfasati
    /// (il chiamante lo sa perché tiene traccia dei commit emessi, fuori da ogni lock).
    pub already_shown: bool,
}

#[derive(Debug, Clone, Copy)]
struct Lane {
    expect: Oid,
    color: u32,
    span: u32,
}

/// Elementi del grafo da disegnare per una finestra di righe.
#[derive(Debug)]
pub struct Visible<'a> {
    pub nodes: &'a [Node],
    pub edges: &'a [Edge],
    pub spans: Vec<&'a Span>,
}

#[derive(Debug, Default)]
pub struct GraphLayout {
    nodes: Vec<Node>,
    /// Ordinate per riga.
    edges: Vec<Edge>,
    spans: Vec<Span>,
    /// Per ogni blocco di righe, gli span chiusi che lo attraversano.
    blocks: Vec<Vec<u32>>,
    lanes: Vec<Option<Lane>>,
    next_color: u32,
    max_cols: u16,
    /// Istogramma della larghezza occupata (colonne) dopo ogni riga.
    width_hist: Vec<u32>,
}

impl GraphLayout {
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// Numero massimo di colonne usate finora.
    pub fn max_cols(&self) -> u16 {
        self.max_cols
    }

    /// Larghezza (colonne occupate) sotto la quale cade la frazione `p` delle righe (0.0–1.0).
    pub fn width_percentile(&self, p: f64) -> usize {
        let total: u64 = self.width_hist.iter().map(|&n| u64::from(n)).sum();
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            clippy::cast_precision_loss
        )]
        let target = ((total as f64) * p).ceil() as u64;
        let mut acc = 0;
        for (w, &n) in self.width_hist.iter().enumerate() {
            acc += u64::from(n);
            if acc >= target {
                return w;
            }
        }
        self.width_hist.len().saturating_sub(1)
    }

    /// Lane attive in questo momento.
    pub fn active_lanes(&self) -> usize {
        self.lanes.iter().flatten().count()
    }

    /// Byte occupati (approssimati) dalle strutture del layout.
    pub fn heap_bytes(&self) -> usize {
        use std::mem::size_of;
        self.nodes.capacity() * size_of::<Node>()
            + self.edges.capacity() * size_of::<Edge>()
            + self.spans.capacity() * size_of::<Span>()
            + self.blocks.iter().map(|b| b.capacity() * 4 + 24).sum::<usize>()
    }

    fn free_col(&mut self) -> usize {
        if let Some(i) = self.lanes.iter().position(Option::is_none) {
            return i;
        }
        self.lanes.push(None);
        self.lanes.len() - 1
    }

    fn new_color(&mut self) -> u32 {
        let c = self.next_color;
        self.next_color = self.next_color.wrapping_add(1);
        c
    }

    #[allow(clippy::cast_possible_truncation)]
    fn open_span(&mut self, col: usize, color: u32, row: u32, start: Anchor) -> u32 {
        let id = self.spans.len() as u32;
        self.spans.push(Span {
            col: col as u16,
            color,
            start_row: row,
            start,
            end_row: u32::MAX,
            end: Anchor::Bottom,
        });
        id
    }

    fn close_span(&mut self, id: u32, row: u32, end: Anchor) {
        let span = &mut self.spans[id as usize];
        span.end_row = row;
        span.end = end;
        let (first, last) = (span.start_row / BLOCK, row / BLOCK);
        if self.blocks.len() <= last as usize {
            self.blocks.resize_with(last as usize + 1, Vec::new);
        }
        for b in first..=last {
            self.blocks[b as usize].push(id);
        }
    }

    /// Aggiunge il commit successivo (riga `self.len()`).
    #[allow(clippy::cast_possible_truncation)]
    pub fn push(&mut self, id: Oid, parents: &[Parent]) {
        let row = self.nodes.len() as u32;
        let stub = |s: &mut Self, col: usize, color: u32| {
            s.edges.push(Edge {
                row,
                from: col as u16,
                to: col as u16,
                color,
                kind: EdgeKind::Stub,
            });
        };

        // Lane che aspettano questo commit: la prima lo ospita, le altre convergono e si chiudono.
        let mut col = None;
        for i in 0..self.lanes.len() {
            let Some(lane) = self.lanes[i] else { continue };
            if lane.expect != id {
                continue;
            }
            match col {
                None => col = Some(i),
                Some(c) => {
                    self.edges.push(Edge {
                        row,
                        from: i as u16,
                        to: c as u16,
                        color: lane.color,
                        kind: EdgeKind::MergeIn,
                    });
                    self.close_span(lane.span, row.saturating_sub(1), Anchor::Bottom);
                    self.lanes[i] = None;
                }
            }
        }

        let (col, color, span) = match col.and_then(|c| self.lanes[c].map(|l| (c, l))) {
            Some((c, lane)) => (c, lane.color, lane.span),
            None => {
                // Punta di un branch: nuova lane che inizia al centro di questa riga.
                let c = self.free_col();
                let color = self.new_color();
                let span = self.open_span(c, color, row, Anchor::Center);
                (c, color, span)
            }
        };
        self.nodes.push(Node {
            col: col as u16,
            color,
            merge: parents.len() > 1,
        });

        match parents.split_first() {
            None => {
                // Commit radice: la lane finisce qui.
                self.close_span(span, row, Anchor::Center);
                self.lanes[col] = None;
            }
            Some((first, rest)) => {
                if first.already_shown {
                    // Il genitore è già stato mostrato sopra: la lane non può proseguire.
                    self.close_span(span, row, Anchor::Center);
                    self.lanes[col] = None;
                    stub(self, col, color);
                } else if let Some(k) = (0..self.lanes.len())
                    .find(|&k| k != col && self.lanes[k].is_some_and(|l| l.expect == first.id))
                {
                    // Un'altra lane aspetta già lo stesso genitore: ci si unisce subito (come `git log --graph`)
                    // invece di tenere due lane parallele fino al genitore.
                    let target = self.lanes[k].map_or(color, |l| l.color);
                    self.close_span(span, row, Anchor::Center);
                    self.lanes[col] = None;
                    self.edges.push(Edge {
                        row,
                        from: col as u16,
                        to: k as u16,
                        color: target,
                        kind: EdgeKind::ForkOut,
                    });
                } else {
                    self.lanes[col] = Some(Lane {
                        expect: first.id,
                        color,
                        span,
                    });
                }
                for parent in rest {
                    if parent.already_shown {
                        stub(self, col, color);
                        continue;
                    }
                    let existing = self
                        .lanes
                        .iter()
                        .position(|l| l.is_some_and(|l| l.expect == parent.id));
                    let (to, edge_color) = match existing {
                        Some(k) => (k, self.lanes[k].map_or(color, |l| l.color)),
                        None => {
                            let k = self.free_col();
                            let c = self.new_color();
                            let span = self.open_span(k, c, row + 1, Anchor::Top);
                            self.lanes[k] = Some(Lane {
                                expect: parent.id,
                                color: c,
                                span,
                            });
                            (k, c)
                        }
                    };
                    self.edges.push(Edge {
                        row,
                        from: col as u16,
                        to: to as u16,
                        color: edge_color,
                        kind: EdgeKind::ForkOut,
                    });
                }
            }
        }
        // Larghezza della riga: misurata prima di liberare le lane in coda, così include il nodo e le
        // diagonali verso lane chiuse in questa stessa riga.
        let width = self.lanes.len().max(col + 1);
        self.max_cols = self.max_cols.max(width as u16);
        while self.lanes.last().is_some_and(Option::is_none) {
            self.lanes.pop();
        }
        if self.width_hist.len() <= width {
            self.width_hist.resize(width + 1, 0);
        }
        self.width_hist[width] += 1;
    }

    /// Elementi da disegnare per le righe `rows`.
    #[allow(clippy::cast_possible_truncation)]
    pub fn visible(&self, rows: Range<usize>) -> Visible<'_> {
        let rows = rows.start.min(self.len())..rows.end.min(self.len());
        let (first, last) = (rows.start as u32, rows.end.saturating_sub(1) as u32);

        let e0 = self.edges.partition_point(|e| e.row < first);
        let e1 = self.edges.partition_point(|e| e.row <= last);

        let mut ids: Vec<u32> = Vec::new();
        for b in (first / BLOCK)..=(last / BLOCK) {
            if let Some(block) = self.blocks.get(b as usize) {
                ids.extend(block);
            }
        }
        ids.extend(self.lanes.iter().flatten().map(|l| l.span));
        ids.sort_unstable();
        ids.dedup();
        let spans = ids
            .into_iter()
            .map(|id| &self.spans[id as usize])
            .filter(|s| s.start_row <= last && s.end_row >= first)
            .collect();

        Visible {
            nodes: &self.nodes[rows],
            edges: &self.edges[e0..e1],
            spans,
        }
    }
}
