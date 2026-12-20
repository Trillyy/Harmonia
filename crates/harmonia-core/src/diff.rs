//! Dettaglio di un commit e diff di un file.

use std::sync::Arc;

use crate::Oid;
use crate::repo::{Change, GitPath};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Signature {
    pub name: String,
    pub email: String,
    /// Secondi Unix.
    pub time: i64,
    /// Fuso orario dell'autore, in secondi a est di UTC.
    pub offset_seconds: i32,
}

/// File cambiato da un commit rispetto al primo genitore (o all'albero vuoto per un commit radice).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileChange {
    pub path: GitPath,
    pub change: Change,
    /// Blob prima e dopo: `None` per file aggiunti / cancellati.
    pub old: Option<Oid>,
    pub new: Option<Oid>,
    /// Submodule (il "contenuto" è un commit di un altro repo, non un file).
    pub submodule: bool,
}

/// Confronto tra due revisioni (branch, tag, SHA): file che cambiano passando da `base` a `target` e commit di
/// ciascun lato rispetto al punto di divergenza.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comparison {
    pub base: Oid,
    pub target: Oid,
    /// Ultimo commit comune, se le due storie si incontrano.
    pub merge_base: Option<Oid>,
    /// Con `true` i file sono confrontati a partire da `merge_base` (solo le modifiche di `target`, come
    /// `git diff base...target`); altrimenti direttamente tra le due revisioni (`git diff base target`).
    pub from_merge_base: bool,
    /// Commit raggiungibili da `target` ma non da `base`, dal più recente, al massimo il limite richiesto.
    pub only_target: Vec<crate::repo::CommitSummary>,
    /// Commit raggiungibili da `base` ma non da `target`.
    pub only_base: Vec<crate::repo::CommitSummary>,
    /// Le liste dei commit sono state tagliate al limite.
    pub truncated: bool,
    /// Ordinati per path.
    pub files: Vec<FileChange>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitDetail {
    pub id: Oid,
    pub parents: Vec<Oid>,
    pub author: Signature,
    pub committer: Signature,
    pub message: String,
    /// Ordinati per path.
    pub files: Vec<FileChange>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineKind {
    Context,
    Added,
    Removed,
}

/// Riga di un diff. I numeri sono 1-based; l'indice 0-based nel testo vecchio/nuovo è `numero - 1`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffLine {
    pub kind: LineKind,
    pub old_no: Option<u32>,
    pub new_no: Option<u32>,
    /// Senza terminatore di riga.
    pub text: Box<str>,
    /// Intervalli di byte di `text` cambiati rispetto alla riga corrispondente dell'altro lato (vuoto se non
    /// calcolati o non significativi). Vedi [`crate::inline`].
    pub changed: Box<[std::ops::Range<u32>]>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiffRow {
    /// Intestazione di un blocco: `@@ -a,b +c,d @@`.
    Hunk(String),
    Line(DiffLine),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiffContent {
    Text {
        rows: Vec<DiffRow>,
        additions: u32,
        deletions: u32,
        /// Diff tagliato dopo [`FileDiff::MAX_ROWS`] righe.
        truncated: bool,
    },
    Binary {
        old_size: Option<u64>,
        new_size: Option<u64>,
    },
    /// Oltre [`FileDiff::MAX_BYTES`]: non si calcola il diff.
    TooLarge { size: u64 },
    /// Cambio del commit puntato da un submodule.
    Submodule { old: Option<Oid>, new: Option<Oid> },
}

/// Contenuto grezzo di un lato di un diff, per mostrare un file che non è testo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileBytes {
    /// Il file non esiste da questo lato (aggiunto o eliminato).
    Missing,
    /// Oltre il limite chiesto: non è stato letto.
    TooLarge(u64),
    Data(Vec<u8>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileDiff {
    pub path: GitPath,
    pub content: DiffContent,
    /// Testo completo prima/dopo (solo per i diff testuali): serve all'highlighting, che deve leggere il file
    /// dall'inizio per conoscere lo stato del parser a ogni riga.
    pub old_text: Option<Arc<str>>,
    pub new_text: Option<Arc<str>>,
}

impl FileDiff {
    /// Righe di contesto attorno a ogni modifica, come `git diff`.
    pub const CONTEXT: u32 = 3;
    /// Oltre questa dimensione (per lato) il diff non viene calcolato.
    pub const MAX_BYTES: u64 = 8 * 1024 * 1024;
    /// Righe massime mostrate.
    pub const MAX_ROWS: usize = 100_000;
}

/// Opzioni di calcolo e presentazione di un diff (impostazioni dell'utente).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiffOptions {
    /// Righe invariate attorno a ogni modifica.
    pub context: u32,
    /// Le righe che differiscono solo per spazi non contano come modificate (`git diff -w`).
    pub ignore_whitespace: bool,
    /// Calcola il diff anche oltre [`FileDiff::MAX_BYTES`]: lo chiede l'utente per un singolo file, non è
    /// un'impostazione.
    pub ignore_size_limit: bool,
}

impl Default for DiffOptions {
    fn default() -> Self {
        Self {
            context: FileDiff::CONTEXT,
            ignore_whitespace: false,
            ignore_size_limit: false,
        }
    }
}

/// Un blocco di modifica: righe `before` del vecchio testo sostituite dalle righe `after` del nuovo (0-based).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edit {
    pub before: std::ops::Range<u32>,
    pub after: std::ops::Range<u32>,
}

/// `inizio,lunghezza` come `git diff`: 1-based, lunghezza omessa se 1, e con lunghezza 0 l'inizio indica la riga
/// *precedente* (quindi `0,0` per un lato vuoto).
fn range_header(start: u32, len: u32) -> String {
    match len {
        0 => format!("{start},0"),
        1 => format!("{}", start + 1),
        n => format!("{},{n}", start + 1),
    }
}

/// Costruisce le righe di un diff unificato da una lista di modifiche ordinate, con [`FileDiff::CONTEXT`] righe
/// di contesto e blocchi vicini fusi (come `git diff`). Restituisce righe, aggiunte, rimozioni e troncamento.
pub fn unified_rows(old: &[&str], new: &[&str], edits: &[Edit]) -> (Vec<DiffRow>, u32, u32, bool) {
    unified_rows_with(old, new, edits, FileDiff::CONTEXT)
}

/// Come [`unified_rows`], con `ctx` righe di contesto.
pub fn unified_rows_with(
    old: &[&str],
    new: &[&str],
    edits: &[Edit],
    ctx: u32,
) -> (Vec<DiffRow>, u32, u32, bool) {
    let (mut rows, mut additions, mut deletions) = (Vec::new(), 0, 0);
    let len = |v: &[&str]| u32::try_from(v.len()).unwrap_or(u32::MAX);
    let (old_len, new_len) = (len(old), len(new));
    let line = |s: &str| -> Box<str> { s.trim_end_matches(['\n', '\r']).into() };

    let mut i = 0;
    while i < edits.len() {
        // Gruppo di modifiche separate da al massimo 2·CONTEXT righe invariate.
        let mut j = i;
        while j + 1 < edits.len() && edits[j + 1].before.start.saturating_sub(edits[j].before.end) <= 2 * ctx
        {
            j += 1;
        }
        let (first, last) = (&edits[i], &edits[j]);
        let lead = first.before.start.min(first.after.start).min(ctx);
        let (b0, a0) = (first.before.start - lead, first.after.start - lead);
        let trail = (old_len - last.before.end).min(new_len - last.after.end).min(ctx);
        let (b1, a1) = (last.before.end + trail, last.after.end + trail);
        rows.push(DiffRow::Hunk(format!(
            "@@ -{} +{} @@",
            range_header(b0, b1 - b0),
            range_header(a0, a1 - a0)
        )));

        let (mut b, mut a) = (b0, a0);
        let context_until = |rows: &mut Vec<DiffRow>, b: &mut u32, a: &mut u32, end_b: u32| {
            while *b < end_b {
                rows.push(DiffRow::Line(DiffLine {
                    kind: LineKind::Context,
                    old_no: Some(*b + 1),
                    new_no: Some(*a + 1),
                    text: line(old[*b as usize]),
                    changed: Box::default(),
                }));
                *b += 1;
                *a += 1;
            }
        };
        for e in &edits[i..=j] {
            context_until(&mut rows, &mut b, &mut a, e.before.start);
            for k in e.before.clone() {
                rows.push(DiffRow::Line(DiffLine {
                    kind: LineKind::Removed,
                    old_no: Some(k + 1),
                    new_no: None,
                    text: line(old[k as usize]),
                    changed: Box::default(),
                }));
            }
            for k in e.after.clone() {
                rows.push(DiffRow::Line(DiffLine {
                    kind: LineKind::Added,
                    old_no: None,
                    new_no: Some(k + 1),
                    text: line(new[k as usize]),
                    changed: Box::default(),
                }));
            }
            deletions += e.before.end - e.before.start;
            additions += e.after.end - e.after.start;
            b = e.before.end;
            a = e.after.end;
        }
        context_until(&mut rows, &mut b, &mut a, b1);
        debug_assert_eq!(a, a1);

        if rows.len() > FileDiff::MAX_ROWS {
            rows.truncate(FileDiff::MAX_ROWS);
            crate::inline::mark_inline_changes(&mut rows);
            return (rows, additions, deletions, true);
        }
        i = j + 1;
    }
    crate::inline::mark_inline_changes(&mut rows);
    (rows, additions, deletions, false)
}
