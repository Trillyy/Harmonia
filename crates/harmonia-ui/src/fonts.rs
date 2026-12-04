//! Font dell'interfaccia: integrati di egui, file dell'utente nella cartella `fonts/` e font di icone.
//!
//! Costo (PLAN.md §4.5): all'avvio si legge solo il file del font scelto; l'elenco della cartella si legge
//! quando si apre il menu. Il font di icone è incluso nell'eseguibile; egui rasterizza i glifi solo quando servono.

use harmonia_i18n::tr;
use std::path::{Path, PathBuf};

use egui::{FontData, FontDefinitions, FontFamily};
use harmonia_store::IconSet;

static PHOSPHOR: &[u8] = include_bytes!("../assets/fonts/Phosphor.ttf");
static PHOSPHOR_FILL: &[u8] = include_bytes!("../assets/fonts/Phosphor-Fill.ttf");

const EXTENSIONS: &[&str] = &["ttf", "otf", "ttc"];

/// Configurazione effettiva: cambia solo quando cambiano le impostazioni o il tema.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FontChoice {
    pub ui: Option<String>,
    pub mono: Option<String>,
    pub icons: IconSet,
}

/// Font disponibili nella cartella (nomi = file senza estensione), ordinati.
pub fn list(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
        })
        .filter_map(|p| p.file_stem().and_then(|s| s.to_str()).map(str::to_owned))
        .collect();
    names.sort_by_key(|n| n.to_lowercase());
    names.dedup();
    names
}

fn find(dir: &Path, name: &str) -> Option<PathBuf> {
    EXTENSIONS
        .iter()
        .flat_map(|e| [e.to_string(), e.to_ascii_uppercase()])
        .map(|e| dir.join(format!("{name}.{e}")))
        .find(|p| p.is_file())
}

/// Costruisce i font. I font utente vanno in testa alla loro famiglia; quelli di egui restano come riserva per i
/// caratteri mancanti. Restituisce anche i problemi (font non trovato o non valido): non bloccano mai.
pub fn build(dir: &Path, choice: &FontChoice) -> (FontDefinitions, Vec<String>) {
    let mut defs = FontDefinitions::default();
    let mut problems = Vec::new();
    for (name, family, key) in [
        (&choice.ui, FontFamily::Proportional, "user-ui"),
        (&choice.mono, FontFamily::Monospace, "user-mono"),
    ] {
        let Some(name) = name.as_deref().filter(|n| *n != "default") else {
            continue;
        };
        let bytes = find(dir, name).ok_or_else(|| tr().font_not_found(name, dir.display()));
        match bytes.and_then(|p| std::fs::read(&p).map_err(|e| tr().font_error(name, e))) {
            Ok(bytes) if ttf_parser_ok(&bytes) => {
                defs.font_data
                    .insert(key.into(), FontData::from_owned(bytes).into());
                defs.families.entry(family).or_default().insert(0, key.into());
            }
            Ok(_) => problems.push(tr().font_not_truetype(name)),
            Err(e) => problems.push(e),
        }
    }
    let icons = match choice.icons {
        IconSet::Phosphor => Some(PHOSPHOR),
        IconSet::PhosphorFill => Some(PHOSPHOR_FILL),
        IconSet::Symbols => None,
    };
    if let Some(bytes) = icons {
        defs.font_data
            .insert("icons".into(), FontData::from_static(bytes).into());
        // Secondo: dopo il font del testo (le lettere restano sue), prima delle riserve di egui.
        for family in [FontFamily::Proportional, FontFamily::Monospace] {
            let keys = defs.families.entry(family).or_default();
            let at = keys.len().min(1);
            keys.insert(at, "icons".into());
        }
    }
    // Ultima riserva del testo normale: il monospace integrato (Hack), che ha le frecce (← ↑ → ↓ ⇄) e i triangoli
    // (▾) assenti in Ubuntu e nei font emoji. Senza, quei caratteri nei testi compaiono come quadrati. Hack è già
    // caricato per la famiglia monospace: nessun costo in più.
    if defs.font_data.contains_key(FALLBACK) {
        let keys = defs.families.entry(FontFamily::Proportional).or_default();
        if !keys.iter().any(|k| k == FALLBACK) {
            keys.push(FALLBACK.into());
        }
    }
    (defs, problems)
}

/// Font monospace integrato di egui, usato come riserva anche per il testo normale.
const FALLBACK: &str = "Hack";

/// Firma del file: un file che non è un font viene segnalato subito. (egui scarta comunque, con un avviso nel log,
/// un font che non riesce a leggere.)
fn ttf_parser_ok(bytes: &[u8]) -> bool {
    matches!(
        bytes.get(..4),
        Some([0x00, 0x01, 0x00, 0x00] | b"OTTO" | b"true" | b"ttcf")
    )
}
