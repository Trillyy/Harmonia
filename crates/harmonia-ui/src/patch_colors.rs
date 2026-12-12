//! Colori di sintassi del diff della working copy.
//!
//! Il file può cambiare a ogni salvataggio, quindi qui si lavora il meno possibile: si legge un solo lato (l'altro si
//! ricava dalla patch), si colora fino all'ultima riga del diff e si tengono solo i colori delle righe mostrate.

use std::collections::HashMap;

use harmonia_core::diff::{DiffContent, DiffRow, FileDiff, LineKind};
use harmonia_core::patch::FilePatch;
use harmonia_core::repo::RepoHandle;
use harmonia_git::GitBackend;
use harmonia_syntax::Span;

/// Tratti colorati di ogni riga del diff (stesso indice di `DiffContent::Text::rows`); vuoto = nessun colore.
pub(crate) type RowColors = Vec<Vec<Span>>;

fn rows(diff: &FileDiff) -> &[DiffRow] {
    match &diff.content {
        DiffContent::Text { rows, .. } => rows,
        _ => &[],
    }
}

/// Calcola i colori. Bloccante: da chiamare su un thread in background. `None` se il file non si può colorare
/// (linguaggio sconosciuto, troppo grande) o è cambiato dopo il calcolo della patch.
pub(crate) fn compute(
    backend: &dyn GitBackend,
    repo: &RepoHandle,
    patch: &FilePatch,
    diff: &FileDiff,
    staged: bool,
    syntax_theme: &str,
) -> Option<RowColors> {
    let text = if patch.covers_whole_file() {
        None
    } else {
        let limit = harmonia_syntax::MAX_BYTES as u64;
        match backend.working_text(repo, &diff.path, staged, limit) {
            Ok(text) => Some(text?),
            Err(error) => {
                tracing::debug!(%error, "testo per i colori del diff");
                return None;
            }
        }
    };
    let (old, new) = patch.sides(text.as_deref())?;
    let rows = rows(diff);
    let has = |removed: bool| {
        rows.iter()
            .any(|r| matches!(r, DiffRow::Line(l) if (l.kind == LineKind::Removed) == removed))
    };
    let path = diff.path.display();
    let side = |needed: bool, text: &str| {
        needed
            .then(|| harmonia_syntax::highlight(text, &path, syntax_theme))
            .flatten()
            .map(|h| h.lines)
            .unwrap_or_default()
    };
    let (mut old, mut new) = (side(has(true), &old), side(has(false), &new));
    if old.is_empty() && new.is_empty() {
        return None;
    }
    let colors = rows
        .iter()
        .map(|row| {
            let DiffRow::Line(line) = row else {
                return Vec::new();
            };
            let (lines, no) = match line.kind {
                LineKind::Removed => (&mut old, line.old_no),
                LineKind::Added | LineKind::Context => (&mut new, line.new_no),
            };
            // Ogni riga compare una volta sola nel diff: i suoi colori si spostano senza copiarli.
            no.and_then(|n| lines.get_mut((n as usize).checked_sub(1)?))
                .map(std::mem::take)
                .unwrap_or_default()
        })
        .collect();
    Some(colors)
}

/// Colori provvisori per `new` presi dalle righe con lo stesso testo di `old`: dopo un salvataggio o uno stage il
/// diff non torna per un attimo senza colori mentre si ricalcolano.
pub(crate) fn carry(old: &FileDiff, colors: &RowColors, new: &FileDiff) -> RowColors {
    if colors.is_empty() {
        return Vec::new();
    }
    let known: HashMap<&str, &Vec<Span>> = rows(old)
        .iter()
        .zip(colors)
        .filter_map(|(row, spans)| match row {
            DiffRow::Line(line) => Some((&*line.text, spans)),
            DiffRow::Hunk(_) => None,
        })
        .collect();
    rows(new)
        .iter()
        .map(|row| match row {
            DiffRow::Line(line) => known.get(&*line.text).map(|s| (*s).clone()).unwrap_or_default(),
            DiffRow::Hunk(_) => Vec::new(),
        })
        .collect()
}
