//! Token semantici del tema, già risolti e tipizzati.

use egui::Color32;

use crate::resolve::Resolver;

/// Definisce un gruppo di token colore letti da una sezione del TOML.
macro_rules! color_group {
    ($(#[$m:meta])* $name:ident, $section:literal { $($(#[$fm:meta])* $field:ident),* $(,)? }) => {
        $(#[$m])*
        #[derive(Debug, Clone, PartialEq)]
        pub struct $name { $($(#[$fm])* pub $field: Color32,)* }

        impl $name {
            pub const SECTION: &'static str = $section;
            pub const KEYS: &'static [&'static str] = &[$(stringify!($field)),*];

            pub(crate) fn resolve(r: &mut Resolver<'_>) -> Self {
                Self { $($field: r.color($section, stringify!($field)),)* }
            }

            /// Token per nome (editor di temi).
            pub fn get(&self, key: &str) -> Option<Color32> {
                match key {
                    $(stringify!($field) => Some(self.$field),)*
                    _ => None,
                }
            }
        }
    };
}

color_group!(
    /// Colori generali dell'interfaccia.
    UiTokens, "ui" {
        /// Sfondo della finestra / area centrale.
        window_bg,
        /// Sfondo dei pannelli laterali, toolbar, popup.
        panel_bg,
        /// Sfondo dei controlli (pulsanti, campi) a riposo, righe alternate.
        surface_bg,
        surface_hover_bg,
        surface_active_bg,
        /// Sfondo di campi di testo e aree "incassate".
        extreme_bg,
        code_bg,
        text,
        text_muted,
        text_strong,
        accent,
        /// Testo sopra un fondo `accent`.
        accent_text,
        selection_bg,
        border,
        link,
        warning,
        error,
    }
);

color_group!(
    /// Badge di stato dei repository (dashboard, sidebar).
    StatusTokens, "status" { ok, dirty, ahead, behind, conflict }
);

color_group!(
    /// Colori dei diff.
    DiffColors, "diff" { added_fg, removed_fg, added_bg, removed_bg, added_word, removed_word }
);

color_group!(
    /// Colori dei riferimenti Git (etichette nel grafo e nella sidebar).
    RefTokens, "refs" { head, local_branch, remote_branch, tag, stash }
);

color_group!(
    /// Tavolozza a 16 colori del terminale, per l'output colorato dei comandi.
    TerminalTokens, "terminal" {
        black, red, green, yellow, blue, magenta, cyan, white,
        bright_black, bright_red, bright_green, bright_yellow, bright_blue, bright_magenta, bright_cyan, bright_white,
    }
);

impl TerminalTokens {
    /// Colore ANSI `i` (0–7 normali, 8–15 chiari; oltre, si ricomincia).
    pub fn ansi(&self, i: u8) -> Color32 {
        match i % 16 {
            0 => self.black,
            1 => self.red,
            2 => self.green,
            3 => self.yellow,
            4 => self.blue,
            5 => self.magenta,
            6 => self.cyan,
            7 => self.white,
            8 => self.bright_black,
            9 => self.bright_red,
            10 => self.bright_green,
            11 => self.bright_yellow,
            12 => self.bright_blue,
            13 => self.bright_magenta,
            14 => self.bright_cyan,
            _ => self.bright_white,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct DiffTokens {
    pub colors: DiffColors,
    /// Nome del tema `syntect` abbinato.
    pub syntax_theme: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GraphTokens {
    /// Palette ciclica delle lane del grafo dei commit (mai vuota).
    pub lanes: Vec<Color32>,
    pub head: Color32,
}

impl GraphTokens {
    pub const KEYS: &'static [&'static str] = &["lanes", "head"];

    /// Colore della lane `i` (la palette è ciclica).
    pub fn lane(&self, i: usize) -> Color32 {
        self.lanes[i % self.lanes.len()]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Density {
    Compact,
    #[default]
    Normal,
    Comfortable,
}

impl Density {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "compact" => Some(Self::Compact),
            "normal" => Some(Self::Normal),
            "comfortable" => Some(Self::Comfortable),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Typography {
    /// Famiglia del font UI (`"default"` = font integrato di egui).
    pub ui_font: String,
    pub mono_font: String,
    /// Dimensione del testo base, in punti.
    pub size: f32,
    pub line_height: f32,
    pub ligatures: bool,
    pub density: Density,
}

impl Typography {
    pub const KEYS: &'static [&'static str] = &[
        "ui_font",
        "mono_font",
        "size",
        "line_height",
        "ligatures",
        "density",
    ];

    /// Altezza di una riga di testo con `extra` punti di margine, arrotondata al punto.
    pub fn row_height(&self, extra: f32) -> f32 {
        (self.size * self.line_height + extra).round()
    }
}

/// Raggi degli angoli, in punti (0 = squadrati).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShapeTokens {
    /// Pulsanti, campi, caselle.
    pub control_radius: f32,
    /// Riquadri, righe evidenziate, etichette dei riferimenti.
    pub radius: f32,
    /// Finestre, menu e notifiche.
    pub window_radius: f32,
}

impl ShapeTokens {
    pub const SECTION: &'static str = "shape";
    pub const KEYS: &'static [&'static str] = &["control_radius", "radius", "window_radius"];
    /// Intervallo accettato nel TOML.
    pub const RANGE: (f32, f32) = (0.0, 16.0);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeKind {
    Dark,
    Light,
}

impl ThemeKind {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "dark" => Some(Self::Dark),
            "light" => Some(Self::Light),
            _ => None,
        }
    }

    /// Tema base integrato da cui eredita ogni tema di questo tipo.
    pub fn base_id(self) -> &'static str {
        match self {
            Self::Dark => crate::BASE_DARK,
            Self::Light => crate::BASE_LIGHT,
        }
    }
}

/// Tema completamente risolto: ogni token ha un valore.
#[derive(Debug, Clone, PartialEq)]
pub struct Theme {
    pub id: String,
    pub name: String,
    pub author: Option<String>,
    pub kind: ThemeKind,
    pub ui: UiTokens,
    pub status: StatusTokens,
    pub diff: DiffTokens,
    pub refs: RefTokens,
    pub terminal: TerminalTokens,
    pub graph: GraphTokens,
    pub typography: Typography,
    pub shape: ShapeTokens,
}

/// Sezioni riconosciute nel TOML con le relative chiavi (per segnalare refusi).
pub(crate) const KNOWN_SECTIONS: &[(&str, &[&str])] = &[
    ("meta", &["name", "author", "extends", "kind"]),
    ("palette", &[]), // chiavi libere
    (UiTokens::SECTION, UiTokens::KEYS),
    (StatusTokens::SECTION, StatusTokens::KEYS),
    (
        "diff",
        &[
            "added_fg",
            "removed_fg",
            "added_bg",
            "removed_bg",
            "added_word",
            "removed_word",
            "syntax_theme",
        ],
    ),
    (RefTokens::SECTION, RefTokens::KEYS),
    (TerminalTokens::SECTION, TerminalTokens::KEYS),
    ("graph", GraphTokens::KEYS),
    ("typography", Typography::KEYS),
    (ShapeTokens::SECTION, ShapeTokens::KEYS),
];
