//! Syntax highlighting per i diff.
//!
//! - Sintassi: quelle di `bat` (via `two-face`, include TypeScript, TOML, Dockerfile…); regex con oniguruma.
//! - Le definizioni di sintassi e i temi di `syntect` si caricano una sola volta (decine di ms): chiamare
//!   [`preload`] da un thread in background all'avvio, o lasciare che lo faccia il primo [`highlight`].
//! - [`highlight`] analizza il file **intero** (syntect è sequenziale: lo stato del parser a una riga dipende
//!   da tutte le precedenti) e va eseguito fuori dal thread UI. Oltre [`MAX_BYTES`] / [`MAX_LINES`] rinuncia:
//!   il diff si mostra senza colori (PLAN.md §4.5).
//! - I colori vengono dal tema di sintassi indicato dal token `diff.syntax_theme`: questo crate è l'unico,
//!   oltre a `harmonia-theme`, autorizzato a costruire `Color32` (li converte da quel tema).

#![allow(clippy::disallowed_methods)] // conversione dei colori del tema syntect scelto dal tema UI.

use std::ops::Range;
use std::sync::OnceLock;

use egui::Color32;
use syntect::easy::HighlightLines;
use syntect::highlighting::ThemeSet;
use syntect::parsing::{SyntaxReference, SyntaxSet};

/// Oltre questa dimensione il file non viene colorato.
pub const MAX_BYTES: usize = 1024 * 1024;
/// Oltre queste righe il file non viene colorato.
pub const MAX_LINES: usize = 20_000;
/// Righe più lunghe di così (file minificati) restano senza colori: le regex diventerebbero lentissime.
const MAX_LINE_BYTES: usize = 4096;

const FALLBACK_THEME: &str = "base16-ocean.dark";

/// Tratto colorato di una riga: intervallo di byte nel testo della riga (senza terminatore).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Span {
    pub range: Range<usize>,
    pub color: Color32,
}

/// Colori riga per riga di un file (indice 0-based = numero di riga - 1).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Highlighted {
    pub lines: Vec<Vec<Span>>,
}

struct Assets {
    syntaxes: SyntaxSet,
    themes: ThemeSet,
}

fn assets() -> &'static Assets {
    static ASSETS: OnceLock<Assets> = OnceLock::new();
    ASSETS.get_or_init(|| {
        let started = std::time::Instant::now();
        let assets = Assets {
            syntaxes: two_face::syntax::extra_newlines(),
            // Temi di syntect più quelli di bat (Nord, Dracula, Gruvbox, GitHub...), usati dai temi integrati.
            themes: ThemeSet::from(two_face::theme::extra()),
        };
        tracing::info!(elapsed = ?started.elapsed(), "definizioni di sintassi caricate");
        assets
    })
}

/// Carica definizioni e temi se non lo sono già. Bloccante: da chiamare su un thread in background.
pub fn preload() {
    let _ = assets();
}

/// Nomi dei temi di sintassi disponibili (per l'editor di temi).
pub fn theme_names() -> Vec<String> {
    assets().themes.themes.keys().cloned().collect()
}

fn syntax_for<'a>(syntaxes: &'a SyntaxSet, path: &str, first_line: &str) -> Option<&'a SyntaxReference> {
    let file_name = path.rsplit('/').next().unwrap_or(path);
    let ext = file_name.rsplit_once('.').map_or(file_name, |(_, e)| e);
    syntaxes
        .find_syntax_by_extension(ext)
        .or_else(|| syntaxes.find_syntax_by_extension(file_name))
        .or_else(|| syntaxes.find_syntax_by_first_line(first_line))
        .filter(|s| s.name != "Plain Text")
}

/// Colora `text` (contenuto completo di un file) riconoscendo il linguaggio da `path`.
/// `None` se il linguaggio non è riconosciuto o il file è troppo grande.
pub fn highlight(text: &str, path: &str, theme_name: &str) -> Option<Highlighted> {
    if text.len() > MAX_BYTES {
        return None;
    }
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    if lines.len() > MAX_LINES {
        return None;
    }
    let assets = assets();
    let syntax = syntax_for(&assets.syntaxes, path, lines.first().copied().unwrap_or_default())?;
    let theme = assets
        .themes
        .themes
        .get(theme_name)
        .or_else(|| assets.themes.themes.get(FALLBACK_THEME))?;
    let mut highlighter = HighlightLines::new(syntax, theme);

    let mut out = Vec::with_capacity(lines.len());
    for line in lines {
        let content_len = line.trim_end_matches(['\n', '\r']).len();
        if line.len() > MAX_LINE_BYTES {
            // Si perde lo stato del parser per questa riga, ma si evita il caso patologico.
            out.push(Vec::new());
            continue;
        }
        let Ok(regions) = highlighter.highlight_line(line, &assets.syntaxes) else {
            out.push(Vec::new());
            continue;
        };
        let mut spans: Vec<Span> = Vec::with_capacity(regions.len());
        let mut start = 0;
        for (style, piece) in regions {
            let end = (start + piece.len()).min(content_len);
            if start < end {
                let c = style.foreground;
                let color = Color32::from_rgba_unmultiplied(c.r, c.g, c.b, c.a);
                match spans.last_mut() {
                    Some(last) if last.color == color && last.range.end == start => last.range.end = end,
                    _ => spans.push(Span {
                        range: start..end,
                        color,
                    }),
                }
            }
            start += piece.len();
        }
        out.push(spans);
    }
    Some(Highlighted { lines: out })
}
