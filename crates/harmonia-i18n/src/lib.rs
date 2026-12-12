//! Testi dell'interfaccia in italiano e inglese (PLAN.md §5, M6).
//!
//! Ogni testo è un metodo di [`Tr`] che contiene entrambe le lingue una accanto all'altra: una traduzione
//! mancante non compila. La lingua è globale (un atomico): leggere un testo costa un `match`, senza allocazioni,
//! perché la UI li rilegge a ogni frame. I testi con parametri restituiscono `String`.
//!
//! Uso: `tr().fetch_all()`, `tr().fetch_of(name)`.

#![deny(unsafe_code)]

use std::sync::atomic::{AtomicU8, Ordering};

mod date;
pub use date::{civil_from_days, days_from_civil, local_day, local_day_start};
mod git;
mod ui;
mod workspace;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Lang {
    #[default]
    It,
    En,
}

impl Lang {
    pub const ALL: [Self; 2] = [Self::It, Self::En];

    /// Codice nelle impostazioni.
    pub fn code(self) -> &'static str {
        match self {
            Self::It => "it",
            Self::En => "en",
        }
    }

    /// Nome della lingua scritto nella lingua stessa.
    pub fn native_name(self) -> &'static str {
        match self {
            Self::It => "Italiano",
            Self::En => "English",
        }
    }

    pub fn parse(code: &str) -> Option<Self> {
        let primary = code.split(['-', '_', '.']).next()?.to_ascii_lowercase();
        match primary.as_str() {
            "it" => Some(Self::It),
            "en" => Some(Self::En),
            _ => None,
        }
    }

    /// Lingua del sistema (letta una volta); inglese se non è tra quelle disponibili.
    pub fn system() -> Self {
        static SYSTEM: std::sync::OnceLock<Lang> = std::sync::OnceLock::new();
        *SYSTEM.get_or_init(|| {
            sys_locale::get_locales()
                .find_map(|l| Self::parse(&l))
                .unwrap_or(Self::En)
        })
    }

    /// Lingua da un'impostazione (`None` o codice sconosciuto = quella del sistema).
    pub fn from_setting(code: Option<&str>) -> Self {
        code.and_then(Self::parse).unwrap_or_else(Self::system)
    }
}

static LANG: AtomicU8 = AtomicU8::new(0);

/// Imposta la lingua di tutti i testi (anche quelli prodotti dai crate di dominio).
pub fn set_lang(lang: Lang) {
    LANG.store(lang as u8, Ordering::Relaxed);
}

pub fn lang() -> Lang {
    match LANG.load(Ordering::Relaxed) {
        1 => Lang::En,
        _ => Lang::It,
    }
}

/// Accesso ai testi nella lingua corrente.
#[derive(Debug, Clone, Copy)]
pub struct Tr(Lang);

pub fn tr() -> Tr {
    Tr(lang())
}

impl Tr {
    pub fn lang(self) -> Lang {
        self.0
    }

    /// Sceglie tra il testo italiano e quello inglese (valori già pronti; per i `format!` c'è `choose!`).
    pub fn pick<T>(self, it: T, en: T) -> T {
        match self.0 {
            Lang::It => it,
            Lang::En => en,
        }
    }

    /// `n` seguito dalla forma singolare o plurale (`1 repo`, `3 file`).
    pub fn count(self, n: usize, one: &str, many: &str) -> String {
        format!("{n} {}", if n == 1 { one } else { many })
    }
}

/// Come [`Tr::pick`] ma valuta solo il ramo della lingua corrente: per i testi con `format!`.
macro_rules! choose {
    ($t:expr, $it:expr, $en:expr $(,)?) => {
        match $t.lang() {
            $crate::Lang::It => $it,
            $crate::Lang::En => $en,
        }
    };
}
pub(crate) use choose;

/// Testi senza parametri: `nome => "italiano", "english";`.
macro_rules! strings {
    ($( $(#[$m:meta])* $name:ident => $it:literal, $en:literal; )*) => {
        impl $crate::Tr {
            $(
                $(#[$m])*
                pub fn $name(self) -> &'static str {
                    self.pick($it, $en)
                }
            )*
        }
    };
}
pub(crate) use strings;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_codes() {
        assert_eq!(Lang::parse("it-IT"), Some(Lang::It));
        assert_eq!(Lang::parse("en_US.UTF-8"), Some(Lang::En));
        assert_eq!(Lang::parse("EN"), Some(Lang::En));
        assert_eq!(Lang::parse("de-DE"), None);
        for l in Lang::ALL {
            assert_eq!(Lang::parse(l.code()), Some(l));
        }
    }

    #[test]
    fn switching_language_changes_every_text() {
        // Unico test che cambia la lingua globale (gli altri test del crate non dipendono dalla lingua).
        set_lang(Lang::En);
        assert_eq!(tr().count(1, "file", "files"), "1 file");
        assert_eq!(tr().pick("sì", "yes"), "yes");
        set_lang(Lang::It);
        assert_eq!(tr().pick("sì", "yes"), "sì");
    }
}
