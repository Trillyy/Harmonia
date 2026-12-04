//! Font dell'interfaccia: integrati di egui, inclusi in Harmonia (Inter, JetBrains Mono), file dell'utente nella
//! cartella `fonts/` e font di icone.
//!
//! Costo (PLAN.md §4.5): all'avvio si legge solo il file del font scelto; l'elenco della cartella si legge
//! quando si apre il menu. I font inclusi stanno nell'eseguibile (circa 670 KB) e si registrano solo se scelti,
//! senza copie; egui rasterizza i glifi solo quando servono.

use harmonia_i18n::tr;
use std::path::{Path, PathBuf};

use egui::{FontData, FontDefinitions, FontFamily};
use harmonia_store::IconSet;

static PHOSPHOR: &[u8] = include_bytes!("../assets/fonts/Phosphor.ttf");
static PHOSPHOR_FILL: &[u8] = include_bytes!("../assets/fonts/Phosphor-Fill.ttf");

/// Font di testo inclusi nell'eseguibile, scelti per nome come quelli della cartella (i temi integrati li usano).
/// Un file dell'utente con lo stesso nome ha la precedenza.
struct Bundled {
    name: &'static str,
    bytes: &'static [u8],
    /// Peso da usare nei font variabili, il cui peso predefinito è spesso leggero. I file restano quelli originali:
    /// alcune licenze (nomi riservati "Plex", "Source") vietano di distribuirne versioni modificate.
    weight: Option<f32>,
}

const REGULAR: Option<f32> = Some(400.0);

macro_rules! bundled {
    ($name:literal, $file:literal) => {
        bundled!($name, $file, None)
    };
    ($name:literal, $file:literal, $weight:expr) => {
        Bundled {
            name: $name,
            bytes: include_bytes!(concat!("../assets/fonts/", $file)),
            weight: $weight,
        }
    };
}

const BUNDLED: &[Bundled] = &[
    bundled!("Atkinson Hyperlegible", "AtkinsonHyperlegible.ttf"),
    bundled!(
        "Atkinson Hyperlegible Mono",
        "AtkinsonHyperlegibleMono.ttf",
        REGULAR
    ),
    bundled!("Fira Code", "FiraCode.ttf", REGULAR),
    bundled!("Fira Sans", "FiraSans.ttf"),
    bundled!("IBM Plex Mono", "IBMPlexMono.ttf"),
    bundled!("IBM Plex Sans", "IBMPlexSans.ttf", REGULAR),
    bundled!("Inter", "Inter.ttf"),
    bundled!("JetBrains Mono", "JetBrainsMono.ttf"),
    bundled!("Source Code Pro", "SourceCodePro.ttf", REGULAR),
    bundled!("Source Sans 3", "SourceSans3.ttf", REGULAR),
    bundled!("Space Grotesk", "SpaceGrotesk.ttf", REGULAR),
    bundled!("Space Mono", "SpaceMono.ttf"),
];

const EXTENSIONS: &[&str] = &["ttf", "otf", "ttc"];

/// Configurazione effettiva: cambia solo quando cambiano le impostazioni o il tema.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FontChoice {
    pub ui: Option<String>,
    pub mono: Option<String>,
    pub icons: IconSet,
}

/// Font disponibili: quelli inclusi più quelli nella cartella (nomi = file senza estensione), ordinati.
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
        .chain(BUNDLED.iter().map(|b| b.name.to_owned()))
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
        let data = match find(dir, name) {
            Some(p) => std::fs::read(&p)
                .map_err(|e| tr().font_error(name, e))
                .and_then(|b| {
                    ttf_parser_ok(&b)
                        .then(|| FontData::from_owned(b))
                        .ok_or_else(|| tr().font_not_truetype(name))
                }),
            None => BUNDLED
                .iter()
                .find(|b| b.name == name)
                .map(|b| {
                    let data = FontData::from_static(b.bytes);
                    match b.weight {
                        Some(w) => data.tweak(egui::FontTweak {
                            coords: egui::epaint::text::VariationCoords::new([(b"wght", w)]),
                            ..Default::default()
                        }),
                        None => data,
                    }
                })
                .ok_or_else(|| tr().font_not_found(name, dir.display())),
        };
        match data {
            Ok(data) => {
                defs.font_data.insert(key.into(), data.into());
                defs.families.entry(family).or_default().insert(0, key.into());
            }
            Err(e) => problems.push(e),
        }
    }
    let icons = match choice.icons {
        IconSet::Phosphor => Some(PHOSPHOR),
        IconSet::PhosphorFill => Some(PHOSPHOR_FILL),
        IconSet::Symbols => None,
    };
    // Ultima riserva del testo normale: il monospace integrato (Hack), che ha le frecce (← ↑ → ↓ ⇄) e i triangoli
    // (▾) assenti in Ubuntu e nei font emoji. Senza, quei caratteri nei testi compaiono come quadrati. Hack è già
    // caricato per la famiglia monospace: nessun costo in più.
    if defs.font_data.contains_key(FALLBACK) {
        let keys = defs.families.entry(FontFamily::Proportional).or_default();
        if !keys.iter().any(|k| k == FALLBACK) {
            keys.push(FALLBACK.into());
        }
    }
    // Famiglia delle icone: il font di icone in testa, poi la catena del testo normale (con "Simboli" le icone sono
    // caratteri Unicode). Va sempre definita: egui va in panico su una famiglia sconosciuta.
    let mut icon_keys = defs
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    if let Some(bytes) = icons {
        defs.font_data
            .insert(crate::icons::FAMILY.into(), FontData::from_static(bytes).into());
        icon_keys.insert(0, crate::icons::FAMILY.into());
    }
    defs.families.insert(crate::icons::family(), icon_keys);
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
