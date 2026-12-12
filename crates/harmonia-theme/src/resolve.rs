//! Risoluzione dei token: per ogni chiave si cerca il valore nel tema più derivato e, se manca o non è valido,
//! si risale la catena `extends` fino al tema base. I riferimenti `"$nome"` puntano alla palette, anch'essa
//! ereditata: se un tema figlio ridefinisce `bg0`, anche i token del padre che usano `$bg0` cambiano.

use egui::Color32;
use toml::{Table, Value};

use crate::color::{MISSING, parse_hex};
use crate::{Diagnostic, Level};

const MAX_PALETTE_DEPTH: usize = 8;

pub(crate) struct Resolver<'a> {
    pub theme_id: &'a str,
    /// Tabelle TOML dei temi della catena, dal più derivato al tema base.
    pub layers: Vec<&'a Table>,
    pub diagnostics: Vec<Diagnostic>,
}

impl Resolver<'_> {
    fn diag(&mut self, level: Level, message: String) {
        self.diagnostics.push(Diagnostic {
            theme: self.theme_id.to_owned(),
            level,
            message,
        });
    }

    /// Valori di `[section].key` nei vari livelli, dal più derivato.
    fn values<'b>(layers: &[&'b Table], section: &str, key: &str) -> Vec<&'b Value> {
        layers
            .iter()
            .filter_map(|t| t.get(section)?.as_table()?.get(key))
            .collect()
    }

    /// Colore di palette risolto (per l'editor), `None` se non definito o non valido.
    pub fn palette_lookup(&self, name: &str) -> Option<Color32> {
        self.palette_color(name, 0).ok()
    }

    fn palette_color(&self, name: &str, depth: usize) -> Result<Color32, String> {
        if depth > MAX_PALETTE_DEPTH {
            return Err(harmonia_i18n::tr().theme_palette_cycle(name));
        }
        let value = Self::values(&self.layers, "palette", name)
            .into_iter()
            .next()
            .ok_or_else(|| harmonia_i18n::tr().theme_palette_undefined(name))?;
        let text = value
            .as_str()
            .ok_or_else(|| harmonia_i18n::tr().theme_palette_not_string(name))?;
        self.parse_color(text, depth + 1)
    }

    fn parse_color(&self, text: &str, depth: usize) -> Result<Color32, String> {
        match text.strip_prefix('$') {
            Some(name) => self.palette_color(name, depth),
            None => parse_hex(text).ok_or_else(|| harmonia_i18n::tr().theme_bad_color(text)),
        }
    }

    fn value_color(&self, value: &Value) -> Result<Color32, String> {
        let text = value
            .as_str()
            .ok_or_else(|| harmonia_i18n::tr().theme_not_a_color())?;
        self.parse_color(text, 0)
    }

    pub fn color(&mut self, section: &str, key: &str) -> Color32 {
        for value in Self::values(&self.layers, section, key) {
            match self.value_color(value) {
                Ok(c) => return c,
                Err(e) => self.diag(
                    Level::Error,
                    harmonia_i18n::tr().theme_using_inherited(&format!("{section}.{key}"), &e),
                ),
            }
        }
        self.diag(
            Level::Error,
            harmonia_i18n::tr().theme_token_missing(&format!("{section}.{key}")),
        );
        MISSING
    }

    pub fn color_list(&mut self, section: &str, key: &str) -> Vec<Color32> {
        for value in Self::values(&self.layers, section, key) {
            let Some(items) = value.as_array() else {
                self.diag(
                    Level::Error,
                    harmonia_i18n::tr().theme_not_a_color_list(&format!("{section}.{key}")),
                );
                continue;
            };
            let mut colors = Vec::with_capacity(items.len());
            for (i, item) in items.iter().enumerate() {
                match self.value_color(item) {
                    Ok(c) => colors.push(c),
                    Err(e) => self.diag(Level::Error, format!("{section}.{key}[{i}]: {e}")),
                }
            }
            if !colors.is_empty() {
                return colors;
            }
        }
        self.diag(
            Level::Error,
            harmonia_i18n::tr().theme_list_empty(&format!("{section}.{key}")),
        );
        vec![MISSING]
    }

    /// Valore generico tipizzato, con fallback sui livelli ereditati.
    fn typed<T>(
        &mut self,
        section: &str,
        key: &str,
        expected: &str,
        parse: impl Fn(&Value) -> Option<T>,
        default: T,
    ) -> T {
        for value in Self::values(&self.layers, section, key) {
            match parse(value) {
                Some(v) => return v,
                None => self.diag(
                    Level::Error,
                    harmonia_i18n::tr().theme_expected(&format!("{section}.{key}"), expected),
                ),
            }
        }
        self.diag(
            Level::Error,
            harmonia_i18n::tr().theme_token_missing(&format!("{section}.{key}")),
        );
        default
    }

    pub fn string(&mut self, section: &str, key: &str, default: &str) -> String {
        self.typed(
            section,
            key,
            harmonia_i18n::tr().theme_a_string(),
            |v| v.as_str().map(str::to_owned),
            default.to_owned(),
        )
    }

    pub fn number(&mut self, section: &str, key: &str, range: (f32, f32), default: f32) -> f32 {
        let (lo, hi) = range;
        let expected = harmonia_i18n::tr().theme_a_number(lo, hi);
        #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
        self.typed(
            section,
            key,
            &expected,
            |v| {
                let n = v.as_float().or_else(|| v.as_integer().map(|i| i as f64))? as f32;
                (lo..=hi).contains(&n).then_some(n)
            },
            default,
        )
    }

    pub fn boolean(&mut self, section: &str, key: &str, default: bool) -> bool {
        self.typed(
            section,
            key,
            harmonia_i18n::tr().theme_a_boolean(),
            Value::as_bool,
            default,
        )
    }

    pub fn parsed<T>(
        &mut self,
        section: &str,
        key: &str,
        expected: &str,
        parse: fn(&str) -> Option<T>,
        default: T,
    ) -> T {
        self.typed(section, key, expected, |v| v.as_str().and_then(parse), default)
    }
}
