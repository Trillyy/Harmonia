//! Modifica dei temi utente (editor in-app, M5b): bozza modificabile, duplicazione, importazione, salvataggio e
//! controllo del contrasto.
//!
//! La bozza è il TOML del tema stesso: ciò che si salva è esattamente ciò che si è modificato (solo i token
//! sovrascritti, il resto si eredita con `extends`).

use std::path::{Path, PathBuf};

use egui::Color32;
use toml::{Table, Value};

use crate::model::{DiffColors, RefTokens, StatusTokens, Theme, UiTokens};
use crate::set::{Origin, ThemeSet, ThemeSource};
use crate::{Diagnostic, color::contrast_ratio};

/// Tema utente in modifica.
#[derive(Debug, Clone, PartialEq)]
pub struct ThemeDraft {
    pub id: String,
    table: Table,
}

impl ThemeDraft {
    /// Bozza di un tema esistente (di solito un tema utente).
    pub fn from_source(source: &ThemeSource) -> Self {
        Self {
            id: source.id.clone(),
            table: source.table().clone(),
        }
    }

    /// Nuovo tema che eredita da `from` senza sovrascrivere nulla: identico in partenza.
    pub fn duplicate(set: &ThemeSet, from: &str, name: &str) -> Self {
        let mut meta = Table::new();
        meta.insert("name".into(), Value::String(name.to_owned()));
        meta.insert("extends".into(), Value::String(from.to_owned()));
        if let Some(kind) = set.kind_of(from) {
            let kind = match kind {
                crate::ThemeKind::Dark => "dark",
                crate::ThemeKind::Light => "light",
            };
            meta.insert("kind".into(), Value::String(kind.into()));
        }
        let mut table = Table::new();
        table.insert("meta".into(), Value::Table(meta));
        Self {
            id: unique_id(set, &slug(name)),
            table,
        }
    }

    /// Tema incollato (TOML completo). L'id deriva dal nome e non sovrascrive temi esistenti.
    pub fn import(set: &ThemeSet, text: &str) -> Result<Self, String> {
        let table: Table = toml::from_str(text).map_err(|e| harmonia_i18n::tr().theme_bad_toml(e))?;
        let name = table
            .get("meta")
            .and_then(|m| m.get("name"))
            .and_then(Value::as_str)
            .ok_or_else(|| harmonia_i18n::tr().theme_missing_name())?
            .to_owned();
        let draft = Self {
            id: unique_id(set, &slug(&name)),
            table,
        };
        // Stessi controlli del caricamento da file: un tema che non si caricherebbe non va importato.
        ThemeSource::parse(&draft.id, Origin::Builtin, &draft.to_toml()).map_err(|d| d.message)?;
        Ok(draft)
    }

    pub fn name(&self) -> &str {
        self.table
            .get("meta")
            .and_then(|m| m.get("name"))
            .and_then(Value::as_str)
            .unwrap_or(&self.id)
    }

    pub fn set_name(&mut self, name: &str) {
        self.set_value("meta", "name", Value::String(name.to_owned()));
    }

    /// Valore scritto in questo tema (non ereditato), come testo: stringa, o lista separata da virgole.
    pub fn raw(&self, section: &str, key: &str) -> Option<String> {
        self.table.get(section)?.get(key).map(value_text)
    }

    pub fn set(&mut self, section: &str, key: &str, value: &str) {
        self.set_value(section, key, Value::String(value.to_owned()));
    }

    pub fn set_list(&mut self, section: &str, key: &str, values: &[String]) {
        let list = values.iter().cloned().map(Value::String).collect();
        self.set_value(section, key, Value::Array(list));
    }

    pub fn set_number(&mut self, section: &str, key: &str, value: f64) {
        self.set_value(section, key, Value::Float(value));
    }

    /// Toglie la sovrascrittura: il token torna a essere ereditato.
    pub fn unset(&mut self, section: &str, key: &str) {
        if let Some(Value::Table(t)) = self.table.get_mut(section) {
            t.remove(key);
            if t.is_empty() && section != "meta" {
                self.table.remove(section);
            }
        }
    }

    fn set_value(&mut self, section: &str, key: &str, value: Value) {
        let entry = self
            .table
            .entry(section)
            .or_insert_with(|| Value::Table(Table::new()));
        if !entry.is_table() {
            *entry = Value::Table(Table::new());
        }
        if let Value::Table(t) = entry {
            t.insert(key.to_owned(), value);
        }
    }

    /// TOML del tema, con le sezioni nell'ordine abituale.
    pub fn to_toml(&self) -> String {
        const ORDER: &[&str] = &[
            "meta",
            "palette",
            "ui",
            "status",
            "diff",
            "refs",
            "graph",
            "typography",
            "shape",
        ];
        let mut out = String::new();
        let sections = ORDER.iter().copied().chain(
            self.table
                .keys()
                .map(String::as_str)
                .filter(|k| !ORDER.contains(k)),
        );
        for section in sections {
            let Some(Value::Table(t)) = self.table.get(section) else {
                continue;
            };
            let mut one = Table::new();
            one.insert(section.to_owned(), Value::Table(t.clone()));
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(&toml::to_string(&one).unwrap_or_default());
        }
        out
    }

    /// Sorgente equivalente, per risolvere l'anteprima senza scrivere su disco.
    pub fn source(&self, dir: &Path) -> Result<(ThemeSource, Vec<Diagnostic>), Diagnostic> {
        ThemeSource::parse(&self.id, Origin::User(self.path(dir)), &self.to_toml())
    }

    pub fn path(&self, dir: &Path) -> PathBuf {
        dir.join(format!("{}.toml", self.id))
    }

    /// Scrive `<dir>/<id>.toml` (prima in un file temporaneo, poi rinomina: il watcher non vede file a metà).
    pub fn save(&self, dir: &Path) -> std::io::Result<PathBuf> {
        std::fs::create_dir_all(dir)?;
        let path = self.path(dir);
        let tmp = dir.join(format!(".{}.toml.tmp", self.id));
        std::fs::write(&tmp, self.to_toml())?;
        std::fs::rename(&tmp, &path)?;
        Ok(path)
    }
}

fn value_text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Array(items) => items.iter().map(value_text).collect::<Vec<_>>().join(", "),
        other => other.to_string(),
    }
}

/// Id di file a partire da un nome: minuscole, cifre e trattini.
pub fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    let out = out.trim_end_matches('-').to_owned();
    if out.is_empty() { "tema".into() } else { out }
}

/// `base`, o `base-2`, `base-3`... se l'id è già usato.
pub fn unique_id(set: &ThemeSet, base: &str) -> String {
    if set.get(base).is_none() {
        return base.to_owned();
    }
    (2..)
        .map(|n| format!("{base}-{n}"))
        .find(|id| set.get(id).is_none())
        .unwrap_or_else(|| base.to_owned())
}

/// `#rrggbb` o `#rrggbbaa` (se trasparente).
pub fn to_hex(c: Color32) -> String {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    if a == 255 {
        format!("#{r:02x}{g:02x}{b:02x}")
    } else {
        format!("#{r:02x}{g:02x}{b:02x}{a:02x}")
    }
}

/// Colore effettivo di un token colore `[section].key` del tema risolto (lane escluse).
pub fn token_color(theme: &Theme, section: &str, key: &str) -> Option<Color32> {
    match section {
        UiTokens::SECTION => theme.ui.get(key),
        StatusTokens::SECTION => theme.status.get(key),
        DiffColors::SECTION => theme.diff.colors.get(key),
        RefTokens::SECTION => theme.refs.get(key),
        "graph" if key == "head" => Some(theme.graph.head),
        _ => None,
    }
}

/// Una coppia testo/sfondo verificata.
#[derive(Debug, Clone, PartialEq)]
pub struct ContrastCheck {
    pub what: String,
    pub ratio: f32,
    pub min: f32,
}

impl ContrastCheck {
    pub fn passes(&self) -> bool {
        self.ratio >= self.min
    }
}

/// Coppie che contano per la leggibilità, con le soglie WCAG AA: 4,5:1 per il testo, 3:1 per testo secondario,
/// badge, ref e lane del grafo.
pub fn contrast_report(t: &Theme) -> Vec<ContrastCheck> {
    let mut out = Vec::new();
    let mut check = |what: String, fg: Color32, bg: Color32, min: f32| {
        out.push(ContrastCheck {
            what,
            ratio: contrast_ratio(fg, bg),
            min,
        });
    };
    let pair = |text: &str, background: &str| harmonia_i18n::tr().theme_contrast_pair(text, background);
    for (bg_name, bg) in [("window_bg", t.ui.window_bg), ("panel_bg", t.ui.panel_bg)] {
        check(pair("ui.text", bg_name), t.ui.text, bg, 4.5);
        check(pair("ui.text_muted", bg_name), t.ui.text_muted, bg, 3.0);
        for (name, c) in [
            ("status.ok", t.status.ok),
            ("status.dirty", t.status.dirty),
            ("status.ahead", t.status.ahead),
            ("status.behind", t.status.behind),
            ("status.conflict", t.status.conflict),
            ("refs.head", t.refs.head),
            ("refs.local_branch", t.refs.local_branch),
            ("refs.remote_branch", t.refs.remote_branch),
            ("refs.tag", t.refs.tag),
        ] {
            check(pair(name, bg_name), c, bg, 3.0);
        }
    }
    check(pair("ui.text", "surface_bg"), t.ui.text, t.ui.surface_bg, 4.5);
    check(
        pair("ui.accent_text", "accent"),
        t.ui.accent_text,
        t.ui.accent,
        4.5,
    );
    for (i, &lane) in t.graph.lanes.iter().enumerate() {
        check(
            format!("graph.lanes[{i}] su window_bg"),
            lane,
            t.ui.window_bg,
            3.0,
        );
    }
    out
}
