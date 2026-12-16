//! Insieme dei temi disponibili (integrati + utente) e costruzione del [`Theme`] risolto.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use toml::Table;

use crate::model::{
    Density, DiffColors, DiffTokens, GraphTokens, KNOWN_SECTIONS, RefTokens, ShapeTokens, StatusTokens,
    TerminalTokens, Theme, ThemeKind, Typography, UiTokens,
};
use crate::resolve::Resolver;
use crate::{BUILTIN, Diagnostic, Level};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Origin {
    Builtin,
    User(PathBuf),
}

/// Tema caricato ma non ancora risolto.
#[derive(Debug, Clone)]
pub struct ThemeSource {
    pub id: String,
    pub name: String,
    pub author: Option<String>,
    /// `kind` dichiarato esplicitamente (se assente si eredita).
    pub kind: Option<ThemeKind>,
    pub extends: Option<String>,
    pub origin: Origin,
    table: Table,
}

impl ThemeSource {
    /// Interpreta un file di tema. Un TOML sintatticamente non valido scarta il tema; i problemi minori
    /// (sezioni o chiavi sconosciute, `kind` non valido) diventano avvisi.
    pub fn parse(id: &str, origin: Origin, text: &str) -> Result<(Self, Vec<Diagnostic>), Diagnostic> {
        let diag = |level, message| Diagnostic {
            theme: id.to_owned(),
            level,
            message,
        };
        let table: Table = toml::from_str(text)
            .map_err(|e| diag(Level::Error, harmonia_i18n::tr().theme_bad_toml_ignored(e)))?;

        let mut diagnostics = Vec::new();
        for (section, value) in &table {
            let Some((_, keys)) = KNOWN_SECTIONS.iter().find(|(s, _)| s == section) else {
                diagnostics.push(diag(
                    Level::Warning,
                    harmonia_i18n::tr().theme_unknown_section(section),
                ));
                continue;
            };
            let Some(entries) = value.as_table() else {
                diagnostics.push(diag(
                    Level::Error,
                    harmonia_i18n::tr().theme_not_a_section(section),
                ));
                continue;
            };
            if !keys.is_empty() {
                for key in entries.keys().filter(|k| !keys.contains(&k.as_str())) {
                    diagnostics.push(diag(
                        Level::Warning,
                        harmonia_i18n::tr().theme_unknown_key(section, key),
                    ));
                }
            }
        }

        let meta = table.get("meta").and_then(|m| m.as_table());
        let meta_str = |k: &str| {
            meta.and_then(|m| m.get(k))
                .and_then(|v| v.as_str())
                .map(str::to_owned)
        };
        let kind = match meta_str("kind") {
            None => None,
            Some(k) => ThemeKind::parse(&k).or_else(|| {
                diagnostics.push(diag(Level::Warning, harmonia_i18n::tr().theme_bad_kind(&k)));
                None
            }),
        };
        let source = Self {
            id: id.to_owned(),
            name: meta_str("name").unwrap_or_else(|| id.to_owned()),
            author: meta_str("author"),
            kind,
            extends: meta_str("extends"),
            origin,
            table,
        };
        Ok((source, diagnostics))
    }

    pub(crate) fn table(&self) -> &Table {
        &self.table
    }

    pub fn is_builtin(&self) -> bool {
        self.origin == Origin::Builtin
    }
}

/// Valore di un token come scritto nei file (prima della risoluzione) e tema che lo definisce.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawToken {
    pub text: String,
    pub defined_in: String,
}

/// Colore della palette visto da un tema.
#[derive(Debug, Clone, PartialEq)]
pub struct PaletteEntry {
    pub name: String,
    pub raw: RawToken,
    pub color: Option<egui::Color32>,
}

/// Tutti i temi disponibili, indicizzati per id.
#[derive(Debug, Clone)]
pub struct ThemeSet {
    sources: BTreeMap<String, ThemeSource>,
    load_diagnostics: Vec<Diagnostic>,
}

impl ThemeSet {
    /// Solo i temi integrati.
    pub fn builtin() -> Self {
        let mut set = Self {
            sources: BTreeMap::new(),
            load_diagnostics: Vec::new(),
        };
        for (id, text) in BUILTIN {
            match ThemeSource::parse(id, Origin::Builtin, text) {
                Ok((source, diags)) => {
                    set.load_diagnostics.extend(diags);
                    set.sources.insert((*id).to_owned(), source);
                }
                Err(d) => set.load_diagnostics.push(d),
            }
        }
        set
    }

    /// Temi integrati + tutti i `*.toml` di `dir` (l'id è il nome del file senza estensione).
    /// Una cartella mancante equivale a nessun tema utente.
    pub fn with_user_dir(dir: &Path) -> Self {
        let mut set = Self::builtin();
        let entries = match std::fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return set,
            Err(e) => {
                set.load_diagnostics.push(Diagnostic {
                    theme: dir.display().to_string(),
                    level: Level::Error,
                    message: harmonia_i18n::tr().theme_folder_unreadable(e),
                });
                return set;
            }
        };
        let mut paths: Vec<PathBuf> = entries
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("toml")))
            .collect();
        paths.sort();
        for path in paths {
            set.load_user_file(&path);
        }
        set
    }

    fn load_user_file(&mut self, path: &Path) {
        let Some(id) = path.file_stem().and_then(|s| s.to_str()) else {
            return;
        };
        let diag = |message| Diagnostic {
            theme: id.to_owned(),
            level: Level::Error,
            message,
        };
        if self.sources.get(id).is_some_and(|s| s.origin == Origin::Builtin) {
            self.load_diagnostics
                .push(diag(harmonia_i18n::tr().theme_builtin_id(id)));
            return;
        }
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(e) => {
                return self
                    .load_diagnostics
                    .push(diag(harmonia_i18n::tr().theme_file_unreadable(e)));
            }
        };
        match ThemeSource::parse(id, Origin::User(path.to_path_buf()), &text) {
            Ok((source, diags)) => {
                self.load_diagnostics.extend(diags);
                self.sources.insert(id.to_owned(), source);
            }
            Err(d) => self.load_diagnostics.push(d),
        }
    }

    pub fn get(&self, id: &str) -> Option<&ThemeSource> {
        self.sources.get(id)
    }

    /// Temi disponibili, ordinati per id.
    pub fn iter(&self) -> impl Iterator<Item = &ThemeSource> {
        self.sources.values()
    }

    /// Copia del set con `source` aggiunto o sostituito (anteprima dell'editor, senza toccare il disco).
    pub fn with_source(&self, source: ThemeSource) -> Self {
        let mut set = self.clone();
        set.sources.insert(source.id.clone(), source);
        set
    }

    /// Catena completa usata nella risoluzione: `extends` più il tema base del `kind`.
    fn full_chain(&self, id: &str) -> Vec<&ThemeSource> {
        let (mut chain, _) = self.chain(id);
        let kind = chain.iter().find_map(|s| s.kind).unwrap_or(ThemeKind::Dark);
        self.add_base(&mut chain, kind);
        chain
    }

    /// Mette in fondo alla catena il tema base di `kind`, se non c'è già.
    fn add_base<'a>(&'a self, chain: &mut Vec<&'a ThemeSource>, kind: ThemeKind) {
        if let Some(base) = self.sources.get(kind.base_id())
            && !chain.iter().any(|s| s.id == base.id)
        {
            chain.push(base);
        }
    }

    /// Valore grezzo di `[section].key` per il tema `id`, cercato lungo la catena di ereditarietà.
    pub fn raw(&self, id: &str, section: &str, key: &str) -> Option<RawToken> {
        self.full_chain(id).into_iter().find_map(|s| {
            let value = s.table.get(section)?.get(key)?;
            let text = match value {
                toml::Value::String(t) => t.clone(),
                toml::Value::Array(items) => items
                    .iter()
                    .map(|v| v.as_str().map_or_else(|| v.to_string(), str::to_owned))
                    .collect::<Vec<_>>()
                    .join(", "),
                other => other.to_string(),
            };
            Some(RawToken {
                text,
                defined_in: s.id.clone(),
            })
        })
    }

    /// Palette effettiva del tema `id` (nomi da tutta la catena), con i colori risolti.
    pub fn palette(&self, id: &str) -> Vec<PaletteEntry> {
        let chain = self.full_chain(id);
        let mut names: Vec<&str> = Vec::new();
        for s in chain.iter().rev() {
            if let Some(p) = s.table.get("palette").and_then(|p| p.as_table()) {
                for k in p.keys() {
                    if !names.contains(&k.as_str()) {
                        names.push(k);
                    }
                }
            }
        }
        let r = Resolver {
            theme_id: id,
            layers: chain.iter().map(|s| &s.table).collect(),
            diagnostics: Vec::new(),
        };
        names
            .into_iter()
            .filter_map(|name| {
                let raw = self.raw(id, "palette", name)?;
                Some(PaletteEntry {
                    name: name.to_owned(),
                    color: r.palette_lookup(name),
                    raw,
                })
            })
            .collect()
    }

    /// Problemi emersi durante il caricamento dei file.
    pub fn load_diagnostics(&self) -> &[Diagnostic] {
        &self.load_diagnostics
    }

    /// `kind` effettivo di un tema (dichiarato o ereditato).
    pub fn kind_of(&self, id: &str) -> Option<ThemeKind> {
        self.chain(id).0.iter().find_map(|s| s.kind)
    }

    /// Catena `extends` a partire da `id` (incluso), dal più derivato. Si ferma su id sconosciuti e cicli.
    fn chain(&self, id: &str) -> (Vec<&ThemeSource>, Vec<Diagnostic>) {
        let mut chain = Vec::new();
        let mut diagnostics = Vec::new();
        let mut seen = HashSet::new();
        let mut current = self.sources.get(id);
        while let Some(source) = current {
            if !seen.insert(source.id.as_str()) {
                diagnostics.push(Diagnostic {
                    theme: id.to_owned(),
                    level: Level::Error,
                    message: harmonia_i18n::tr().theme_extends_cycle(&source.id),
                });
                break;
            }
            chain.push(source);
            current = match &source.extends {
                None => None,
                Some(parent) => {
                    let found = self.sources.get(parent);
                    if found.is_none() {
                        diagnostics.push(Diagnostic {
                            theme: source.id.clone(),
                            level: Level::Error,
                            message: harmonia_i18n::tr().theme_parent_missing(parent),
                        });
                    }
                    found
                }
            };
        }
        (chain, diagnostics)
    }

    /// Risolve un tema. Se `id` non esiste si usa il tema base di `fallback`. Non fallisce mai: i problemi
    /// sono restituiti come diagnostica.
    pub fn resolve(&self, id: &str, fallback: ThemeKind) -> (Arc<Theme>, Vec<Diagnostic>) {
        let mut diagnostics = Vec::new();
        let id = if self.sources.contains_key(id) {
            id
        } else {
            diagnostics.push(Diagnostic {
                theme: id.to_owned(),
                level: Level::Error,
                message: harmonia_i18n::tr().theme_missing(fallback.base_id()),
            });
            fallback.base_id()
        };

        let (mut chain, chain_diags) = self.chain(id);
        diagnostics.extend(chain_diags);

        let kind = chain.iter().find_map(|s| s.kind).unwrap_or_else(|| {
            diagnostics.push(Diagnostic {
                theme: id.to_owned(),
                level: Level::Warning,
                message: harmonia_i18n::tr().theme_kind_missing(&format!("{fallback:?}")),
            });
            fallback
        });
        self.add_base(&mut chain, kind);

        // La catena è vuota solo se manca anche il tema base integrato: i token diventano segnaposto.
        let top = chain.first();
        let mut r = Resolver {
            theme_id: id,
            layers: chain.iter().map(|s| &s.table).collect(),
            diagnostics: Vec::new(),
        };
        let theme = Theme {
            id: id.to_owned(),
            name: top.map_or_else(|| id.to_owned(), |s| s.name.clone()),
            author: top.and_then(|s| s.author.clone()),
            kind,
            ui: UiTokens::resolve(&mut r),
            status: StatusTokens::resolve(&mut r),
            diff: DiffTokens {
                colors: DiffColors::resolve(&mut r),
                syntax_theme: r.string("diff", "syntax_theme", "base16-ocean.dark"),
            },
            refs: RefTokens::resolve(&mut r),
            terminal: TerminalTokens::resolve(&mut r),
            graph: GraphTokens {
                lanes: r.color_list("graph", "lanes"),
                head: r.color("graph", "head"),
            },
            typography: Typography {
                ui_font: r.string("typography", "ui_font", "default"),
                mono_font: r.string("typography", "mono_font", "default"),
                size: r.number("typography", "size", (8.0, 32.0), 13.0),
                line_height: r.number("typography", "line_height", (1.0, 2.5), 1.35),
                ligatures: r.boolean("typography", "ligatures", true),
                density: r.parsed(
                    "typography",
                    "density",
                    "compact | normal | comfortable",
                    Density::parse,
                    Density::Normal,
                ),
            },
            shape: ShapeTokens {
                control_radius: r.number(ShapeTokens::SECTION, "control_radius", ShapeTokens::RANGE, 6.0),
                radius: r.number(ShapeTokens::SECTION, "radius", ShapeTokens::RANGE, 4.0),
                window_radius: r.number(ShapeTokens::SECTION, "window_radius", ShapeTokens::RANGE, 6.0),
            },
        };
        diagnostics.extend(r.diagnostics);
        (Arc::new(theme), diagnostics)
    }
}
