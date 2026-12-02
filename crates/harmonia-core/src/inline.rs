//! Parti cambiate dentro le righe di un diff ("word diff"), da evidenziare sopra lo sfondo della riga.
//!
//! In ogni blocco di righe rimosse seguite da righe aggiunte, la k-esima rimossa si confronta con la k-esima
//! aggiunta. Le righe si dividono in token (parole, spazi, singoli simboli); si tolgono prefisso e suffisso
//! comuni e la parte centrale si confronta con una LCS. Se le due righe hanno poco in comune non si evidenzia
//! niente: sarebbe solo rumore.
//!
//! Costo limitato: righe oltre [`MAX_LINE_BYTES`] e coppie oltre [`MAX_PAIRS`] per file restano senza
//! evidenziazione, e la LCS si fa solo se la parte centrale è piccola ([`MAX_LCS_CELLS`]). Va chiamato dove
//! si calcola il diff (thread di lavoro), non sul percorso di rendering.

use std::ops::Range;

use crate::diff::{DiffRow, LineKind};

/// Righe più lunghe non si confrontano (file minificati, dati).
pub const MAX_LINE_BYTES: usize = 1000;
/// Coppie di righe confrontate al massimo per diff.
pub const MAX_PAIRS: usize = 5000;
/// Celle massime della tabella LCS sulla parte centrale (token vecchi × token nuovi).
pub const MAX_LCS_CELLS: usize = 16_384;
/// Oltre questa quota di byte cambiati (sulle due righe insieme) le righe sono "riscritte": niente evidenziazione.
const MAX_CHANGED_RATIO: f32 = 0.7;

/// Riempie `DiffLine::changed` per le coppie di righe rimosse/aggiunte di `rows`.
pub fn mark_inline_changes(rows: &mut [DiffRow]) {
    let mut budget = MAX_PAIRS;
    let mut i = 0;
    while i < rows.len() && budget > 0 {
        let removed = run_len(&rows[i..], LineKind::Removed);
        if removed == 0 {
            i += 1;
            continue;
        }
        let added = run_len(&rows[i + removed..], LineKind::Added);
        let pairs = removed.min(added).min(budget);
        for k in 0..pairs {
            let (head, tail) = rows.split_at_mut(i + removed);
            if let (DiffRow::Line(old), DiffRow::Line(new)) = (&mut head[i + k], &mut tail[k])
                && let Some((o, n)) = line_changes(&old.text, &new.text)
            {
                old.changed = o.into();
                new.changed = n.into();
            }
        }
        budget -= pairs;
        i += removed + added;
    }
}

fn run_len(rows: &[DiffRow], kind: LineKind) -> usize {
    rows.iter()
        .take_while(|r| matches!(r, DiffRow::Line(l) if l.kind == kind))
        .count()
}

/// Intervalli di byte cambiati in una riga.
pub type Changes = Vec<Range<u32>>;

/// Intervalli di byte cambiati nella riga vecchia e nella nuova; `None` se non vale la pena evidenziarli.
pub fn line_changes(old: &str, new: &str) -> Option<(Changes, Changes)> {
    if old.len() > MAX_LINE_BYTES || new.len() > MAX_LINE_BYTES || old == new {
        return None;
    }
    let a = tokens(old);
    let b = tokens(new);
    let prefix = a
        .iter()
        .zip(&b)
        .take_while(|(x, y)| old[(*x).clone()] == new[(*y).clone()])
        .count();
    let suffix = a[prefix..]
        .iter()
        .rev()
        .zip(b[prefix..].iter().rev())
        .take_while(|(x, y)| old[(*x).clone()] == new[(*y).clone()])
        .count();
    let (mid_a, mid_b) = (&a[prefix..a.len() - suffix], &b[prefix..b.len() - suffix]);

    let (keep_a, keep_b) = if mid_a.len() * mid_b.len() <= MAX_LCS_CELLS {
        lcs(old, new, mid_a, mid_b)
    } else {
        (vec![false; mid_a.len()], vec![false; mid_b.len()])
    };
    let changed_a = ranges(mid_a, &keep_a);
    let changed_b = ranges(mid_b, &keep_b);

    let bytes = |r: &[Range<u32>]| r.iter().map(|r| r.end - r.start).sum::<u32>();
    #[allow(clippy::cast_precision_loss)]
    let ratio = (bytes(&changed_a) + bytes(&changed_b)) as f32 / (old.len() + new.len()).max(1) as f32;
    if ratio > MAX_CHANGED_RATIO {
        return None;
    }
    Some((changed_a, changed_b))
}

/// Token: sequenze di lettere/cifre/`_`, sequenze di spazi, oppure un singolo altro carattere.
fn tokens(s: &str) -> Vec<Range<usize>> {
    #[derive(PartialEq)]
    enum Class {
        Word,
        Space,
        Other,
    }
    let class = |c: char| {
        if c.is_alphanumeric() || c == '_' {
            Class::Word
        } else if c.is_whitespace() {
            Class::Space
        } else {
            Class::Other
        }
    };
    let mut out: Vec<Range<usize>> = Vec::new();
    let mut prev: Option<Class> = None;
    for (i, c) in s.char_indices() {
        let k = class(c);
        let joins = matches!((&prev, &k), (Some(p), k) if p == k && *k != Class::Other);
        match out.last_mut() {
            Some(last) if joins => last.end = i + c.len_utf8(),
            _ => out.push(i..i + c.len_utf8()),
        }
        prev = Some(k);
    }
    out
}

/// LCS sui token (confrontati per testo): per ciascun token, se fa parte della sottosequenza comune.
fn lcs(old: &str, new: &str, a: &[Range<usize>], b: &[Range<usize>]) -> (Vec<bool>, Vec<bool>) {
    let (n, m) = (a.len(), b.len());
    // table[i][j] = LCS di a[i..] e b[j..]
    let mut table = vec![0u16; (n + 1) * (m + 1)];
    let at = |i: usize, j: usize| i * (m + 1) + j;
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            table[at(i, j)] = if old[a[i].clone()] == new[b[j].clone()] {
                table[at(i + 1, j + 1)] + 1
            } else {
                table[at(i + 1, j)].max(table[at(i, j + 1)])
            };
        }
    }
    let (mut keep_a, mut keep_b) = (vec![false; n], vec![false; m]);
    let (mut i, mut j) = (0, 0);
    while i < n && j < m {
        if old[a[i].clone()] == new[b[j].clone()] {
            keep_a[i] = true;
            keep_b[j] = true;
            i += 1;
            j += 1;
        } else if table[at(i + 1, j)] >= table[at(i, j + 1)] {
            i += 1;
        } else {
            j += 1;
        }
    }
    (keep_a, keep_b)
}

/// Token non tenuti → intervalli di byte, fondendo quelli contigui.
fn ranges(tokens: &[Range<usize>], keep: &[bool]) -> Vec<Range<u32>> {
    let mut out: Vec<Range<u32>> = Vec::new();
    for (t, kept) in tokens.iter().zip(keep) {
        if *kept {
            continue;
        }
        let (start, end) = (to_u32(t.start), to_u32(t.end));
        match out.last_mut() {
            Some(last) if last.end == start => last.end = end,
            _ => out.push(start..end),
        }
    }
    out
}

fn to_u32(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}
