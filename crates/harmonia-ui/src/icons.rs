//! Icone dell'interfaccia (PLAN.md M5b): font Phosphor (contorno o pieno) oppure solo testo.
//!
//! Il set scelto è globale; i widget scrivono `icons::label(Icon::Fetch, "Fetch")` e ottengono icona + testo, o
//! solo il testo (con le frecce Unicode dove servono) se il set è "Simboli".

use std::sync::atomic::{AtomicU8, Ordering};

use harmonia_store::IconSet;

static SET: AtomicU8 = AtomicU8::new(0);

pub fn set(icons: IconSet) {
    SET.store(icons as u8, Ordering::Relaxed);
}

fn phosphor() -> bool {
    SET.load(Ordering::Relaxed) != IconSet::Symbols as u8
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Fetch,
    Pull,
    Push,
    Stash,
    Bulk,
    Appearance,
    Open,
    Refresh,
    Workspace,
    Branch,
    Tag,
    Remote,
    Ahead,
    Behind,
    Conflict,
    List,
    Search,
    Timeline,
    Merge,
    Changes,
    History,
    Blame,
    Add,
    Success,
    Failure,
    /// Scambia due valori (lati di un confronto).
    Swap,
    /// Apre un elenco a discesa.
    Dropdown,
    Previous,
    Next,
}

impl Icon {
    /// Codepoint Phosphor (uguale per tutte le varianti).
    fn glyph(self) -> &'static str {
        match self {
            Self::Fetch => "\u{E1AC}",      // CLOUD_ARROW_DOWN
            Self::Pull => "\u{E05C}",       // ARROW_LINE_DOWN
            Self::Push => "\u{E066}",       // ARROW_LINE_UP
            Self::Stash => "\u{E00E}",      // ARCHIVE_BOX
            Self::Bulk => "\u{E466}",       // STACK
            Self::Appearance => "\u{E6C8}", // PALETTE
            Self::Open => "\u{E256}",       // FOLDER_OPEN
            Self::Refresh => "\u{E036}",    // ARROW_CLOCKWISE
            Self::Workspace => "\u{E260}",  // FOLDERS
            Self::Branch => "\u{E278}",     // GIT_BRANCH
            Self::Tag => "\u{E478}",        // TAG
            Self::Remote => "\u{E1AA}",     // CLOUD
            Self::Ahead => "\u{E08E}",      // ARROW_UP
            Self::Behind => "\u{E03E}",     // ARROW_DOWN
            Self::Conflict => "\u{E4E0}",   // WARNING
            Self::List => "\u{E2F2}",       // LIST_BULLETS
            Self::Search => "\u{E30C}",     // MAGNIFYING_GLASS
            Self::Timeline => "\u{E1A0}",   // CLOCK_COUNTER_CLOCKWISE
            Self::Merge => "\u{E280}",      // GIT_MERGE
            Self::Changes => "\u{E27C}",    // GIT_DIFF
            Self::History => "\u{E19A}",    // CLOCK
            Self::Blame => "\u{E4C2}",      // USER
            Self::Add => "\u{E3D4}",        // PLUS
            Self::Success => "\u{E184}",    // CHECK_CIRCLE
            Self::Failure => "\u{E4F8}",    // X_CIRCLE
            Self::Swap => "\u{E0A0}",       // ARROWS_LEFT_RIGHT
            Self::Dropdown => "\u{E136}",   // CARET_DOWN
            Self::Previous => "\u{E138}",   // CARET_LEFT
            Self::Next => "\u{E13A}",       // CARET_RIGHT
        }
    }

    /// Alternativa testuale quando non si usa il font di icone (vuota = solo testo).
    fn symbol(self) -> &'static str {
        match self {
            Self::Ahead => "↑",
            Self::Behind => "↓",
            Self::Add => "+",
            Self::Swap => "⇄",
            Self::Dropdown => "▾",
            Self::Previous => "‹",
            Self::Next => "›",
            _ => "",
        }
    }

    /// L'icona da sola (stringa vuota se il set è "Simboli" e non c'è alternativa).
    pub fn text(self) -> &'static str {
        if phosphor() { self.glyph() } else { self.symbol() }
    }
}

/// Icona seguita dal testo, o solo il testo.
pub fn label(icon: Icon, text: &str) -> String {
    match icon.text() {
        "" => text.to_owned(),
        i => format!("{i} {text}"),
    }
}
