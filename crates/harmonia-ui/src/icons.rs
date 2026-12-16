//! Icone dell'interfaccia (PLAN.md M5b): font Phosphor (contorno o pieno) oppure solo testo.
//!
//! Il set scelto è globale; i widget scrivono `icons::label(Icon::Fetch, "Fetch")` e ottengono icona + testo, o
//! solo il testo (con le frecce Unicode dove servono) se il set è "Simboli".
//!
//! Le icone hanno una famiglia di font propria ([`FAMILY`]): i loro codepoint stanno nell'area Unicode privata,
//! dove anche molti font di testo hanno glifi (Inter, Nerd Fonts); nella stessa famiglia vincerebbe il font del
//! testo.

use std::sync::atomic::{AtomicU8, Ordering};

use egui::text::LayoutJob;
use egui::{Atoms, FontFamily, RichText, Style};
use harmonia_store::IconSet;

/// Nome della famiglia di font delle icone (definita in `fonts::build`).
pub const FAMILY: &str = "icons";

pub fn family() -> FontFamily {
    FontFamily::Name(FAMILY.into())
}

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
    Swap,
    Dropdown,
    Previous,
    Next,
    Close,
    Joins,
    Terminal,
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
            Self::Close => "\u{E4F6}",      // X
            Self::Joins => "\u{E046}",      // ARROW_ELBOW_DOWN_RIGHT
            Self::Terminal => "\u{EAE8}",   // TERMINAL_WINDOW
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
            Self::Close => "×",
            Self::Joins => "↳",
            _ => "",
        }
    }

    /// L'icona da sola (stringa vuota se il set è "Simboli" e non c'è alternativa).
    fn text(self) -> &'static str {
        if phosphor() { self.glyph() } else { self.symbol() }
    }

    /// `false` se il set è "Simboli" e l'icona non ha un'alternativa testuale.
    pub fn is_shown(self) -> bool {
        !self.text().is_empty()
    }

    /// L'icona da sola, nella famiglia delle icone (dimensione e colore come gli altri `RichText`).
    pub fn rich(self) -> RichText {
        RichText::new(self.text()).family(family())
    }
}

/// Icona seguita dal testo, per bottoni, menu e schede; solo il testo se l'icona non c'è.
pub fn label<'a>(icon: Icon, text: impl Into<egui::Atom<'a>>) -> Atoms<'a> {
    let mut atoms = Atoms::new(());
    if icon.is_shown() {
        atoms.push_right(icon.rich());
    }
    atoms.push_right(text);
    atoms
}

/// Icona seguita dal testo in un solo testo (etichette, titoli): l'icona prende dimensione e colore del testo.
pub fn text(style: &Style, icon: Icon, text: impl Into<RichText>) -> LayoutJob {
    let mut job = LayoutJob::default();
    append(&mut job, style, icon, text);
    job
}

/// Come [`text`], aggiunto in coda a `job`.
pub fn append(job: &mut LayoutJob, style: &Style, icon: Icon, text: impl Into<RichText>) {
    let mut rest = LayoutJob::default();
    crate::widgets::append_text(&mut rest, style, text.into());
    if icon.is_shown()
        && let Some(first) = rest.sections.first()
    {
        let mut format = first.format.clone();
        format.font_id.family = family();
        job.append(icon.text(), 0.0, format);
        job.append(" ", 0.0, first.format.clone());
    }
    let offset = job.text.len();
    job.text.push_str(&rest.text);
    for mut section in rest.sections {
        section.byte_range = section.byte_range.start + offset..section.byte_range.end + offset;
        job.sections.push(section);
    }
}
