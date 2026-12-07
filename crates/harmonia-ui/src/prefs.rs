//! Preferenze che le viste leggono mentre disegnano (formato delle date, opzioni del diff, valori predefiniti
//! delle finestre…).
//!
//! Le scrive l'app quando carica o cambia le impostazioni; leggerle costa un lock in lettura non conteso e la
//! copia di un `Arc`. Come `icons::set`, evita di passare le impostazioni a ogni vista.

use std::sync::{Arc, PoisonError, RwLock};

use harmonia_core::repo::PullMode;
use harmonia_store::{DiffSettings, Settings};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prefs {
    pub absolute_dates: bool,
    /// Tempi di caricamento nella status bar.
    pub show_metrics: bool,
    pub subject_limit: usize,
    pub signoff: bool,
    pub co_authors: Vec<String>,
    pub pull_mode: PullMode,
    pub skip_dirty: bool,
    pub diff: DiffSettings,
}

impl Default for Prefs {
    fn default() -> Self {
        Self::from_settings(&Settings::default())
    }
}

impl Prefs {
    pub fn diff_options(&self) -> harmonia_core::diff::DiffOptions {
        harmonia_core::diff::DiffOptions {
            context: self.diff.context_lines.clamp(1, 10),
            ignore_whitespace: self.diff.ignore_whitespace,
            ignore_size_limit: false,
        }
    }

    pub fn from_settings(s: &Settings) -> Self {
        Self {
            absolute_dates: s.general.absolute_dates,
            show_metrics: s.general.show_metrics,
            subject_limit: s.git.subject_limit,
            signoff: s.git.signoff,
            co_authors: s.git.co_authors.clone(),
            pull_mode: parse_pull_mode(&s.git.pull_mode),
            skip_dirty: s.bulk.skip_dirty,
            diff: s.diff.clone(),
        }
    }
}

pub fn parse_pull_mode(s: &str) -> PullMode {
    match s {
        "rebase" => PullMode::Rebase,
        "ff-only" => PullMode::FastForwardOnly,
        _ => PullMode::Merge,
    }
}

pub fn pull_mode_key(mode: PullMode) -> &'static str {
    match mode {
        PullMode::Merge => "merge",
        PullMode::Rebase => "rebase",
        PullMode::FastForwardOnly => "ff-only",
    }
}

static PREFS: RwLock<Option<Arc<Prefs>>> = RwLock::new(None);

pub fn get() -> Arc<Prefs> {
    let current = PREFS.read().unwrap_or_else(PoisonError::into_inner).clone();
    current.unwrap_or_default()
}

/// Aggiorna le preferenze; restituisce `true` se sono cambiate.
pub fn set(prefs: Prefs) -> bool {
    let mut slot = PREFS.write().unwrap_or_else(PoisonError::into_inner);
    if slot.as_deref() == Some(&prefs) {
        return false;
    }
    *slot = Some(Arc::new(prefs));
    true
}
