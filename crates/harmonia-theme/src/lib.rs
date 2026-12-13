//! Sistema di temi di Harmonia (PLAN.md §2.3).
//!
//! - Un tema è un file TOML con sezioni di token (`[ui]`, `[status]`, `[diff]`, `[refs]`, `[graph]`,
//!   `[typography]`, `[shape]`) e una `[palette]` di colori riutilizzabili con la sintassi `"$nome"`.
//! - `extends = "id"` eredita da un altro tema; ogni tema eredita comunque, in fondo alla catena, dal tema base
//!   integrato del suo `kind` (`harmonia-dark` o `harmonia-light`), quindi i token mancanti non rompono nulla.
//! - Gli errori non bloccano mai l'app: diventano [`Diagnostic`] e il token ricade sul valore ereditato.
//!
//! I widget leggono i colori **solo** da [`Theme`] (via [`current`]): è l'unico crate in cui si costruiscono
//! colori a partire da valori letterali.

#![allow(clippy::disallowed_methods)] // unico crate autorizzato a costruire Color32 da valori.

mod color;
pub mod edit;
mod egui_map;
mod model;
mod resolve;
mod set;

pub use color::{contrast_ratio, parse_hex};
pub use egui_map::{current, install, style_for};
pub use model::*;
pub use set::{Origin, PaletteEntry, RawToken, ThemeSet, ThemeSource};

use std::fmt;

/// Gravità di un problema in un tema.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Warning,
    Error,
}

/// Problema rilevato caricando o risolvendo un tema. Mostrato nei log e (da M5b) nell'editor di temi.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub theme: String,
    pub level: Level,
    pub message: String,
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let level = match self.level {
            Level::Warning => "avviso",
            Level::Error => "errore",
        };
        write!(f, "[tema {}] {level}: {}", self.theme, self.message)
    }
}

/// Id dei temi base integrati.
pub const BASE_DARK: &str = "harmonia-dark";
pub const BASE_LIGHT: &str = "harmonia-light";

/// Temi integrati: (id, sorgente TOML).
pub(crate) const BUILTIN: &[(&str, &str)] = &[
    (BASE_DARK, include_str!("../themes/harmonia-dark.toml")),
    (BASE_LIGHT, include_str!("../themes/harmonia-light.toml")),
    (
        "high-contrast-dark",
        include_str!("../themes/high-contrast-dark.toml"),
    ),
    (
        "high-contrast-light",
        include_str!("../themes/high-contrast-light.toml"),
    ),
    ("solarized-dark", include_str!("../themes/solarized-dark.toml")),
    ("solarized-light", include_str!("../themes/solarized-light.toml")),
    ("nord", include_str!("../themes/nord.toml")),
    ("dracula", include_str!("../themes/dracula.toml")),
    ("gruvbox-dark", include_str!("../themes/gruvbox-dark.toml")),
    ("gruvbox-light", include_str!("../themes/gruvbox-light.toml")),
];

/// Id di tutti i temi integrati, nell'ordine in cui vanno proposti.
pub fn builtin_ids() -> impl Iterator<Item = &'static str> {
    BUILTIN.iter().map(|(id, _)| *id)
}
