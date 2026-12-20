//! Scorciatoie da tastiera rimappabili con preset (PLAN.md M5b).
//!
//! Le combinazioni si scrivono nelle impostazioni come testo (`"Ctrl+Shift+F"`, `"F5"`); `Ctrl` corrisponde a
//! Cmd su macOS. L'app le consuma all'inizio del frame, prima dei widget: Ctrl+Invio non va a capo nel campo
//! del messaggio e un tasto funzione non arriva ai campi di testo.

use egui::{Key, KeyboardShortcut, Modifiers};
use harmonia_i18n::tr;
use harmonia_store::ShortcutSettings;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Action {
    Refresh,
    Fetch,
    Pull,
    Push,
    Stash,
    Commit,
    Dashboard,
    History,
    WorkingCopy,
    Search,
    Timeline,
    Palette,
    Settings,
    OpenRepo,
    Undo,
    Reflog,
    Terminal,
    Quit,
}

impl Action {
    pub const ALL: [Self; 18] = [
        Self::Refresh,
        Self::Fetch,
        Self::Pull,
        Self::Push,
        Self::Stash,
        Self::Commit,
        Self::Dashboard,
        Self::History,
        Self::WorkingCopy,
        Self::Search,
        Self::Timeline,
        Self::Palette,
        Self::Settings,
        Self::OpenRepo,
        Self::Undo,
        Self::Reflog,
        Self::Terminal,
        Self::Quit,
    ];

    /// Nome nel file delle impostazioni.
    pub fn key(self) -> &'static str {
        match self {
            Self::Refresh => "refresh",
            Self::Fetch => "fetch",
            Self::Pull => "pull",
            Self::Push => "push",
            Self::Stash => "stash",
            Self::Commit => "commit",
            Self::Dashboard => "dashboard",
            Self::History => "history",
            Self::WorkingCopy => "working_copy",
            Self::Search => "search",
            Self::Timeline => "timeline",
            Self::Palette => "palette",
            Self::Settings => "settings",
            Self::OpenRepo => "open_repo",
            Self::Undo => "undo",
            Self::Reflog => "reflog",
            Self::Terminal => "terminal",
            Self::Quit => "quit",
        }
    }

    pub fn label(self) -> &'static str {
        let t = tr();
        match self {
            Self::Refresh => t.action_refresh(),
            Self::Fetch => "Fetch",
            Self::Pull => "Pull",
            Self::Push => "Push",
            Self::Stash => "Stash",
            Self::Commit => t.action_commit(),
            Self::Dashboard => t.action_dashboard(),
            Self::History => t.action_history(),
            Self::WorkingCopy => t.action_working_copy(),
            Self::Search => t.action_search(),
            Self::Timeline => t.action_timeline(),
            Self::Palette => t.action_palette(),
            Self::Settings => t.action_settings(),
            Self::OpenRepo => t.action_open_repo(),
            Self::Undo => t.action_undo(),
            Self::Reflog => "Reflog",
            Self::Terminal => t.menu_open_terminal(),
            Self::Quit => t.menu_quit(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Preset {
    Default,
    FunctionKeys,
}

impl Preset {
    pub const ALL: [Self; 2] = [Self::Default, Self::FunctionKeys];

    pub fn key(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::FunctionKeys => "function-keys",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Default => tr().preset_default(),
            Self::FunctionKeys => tr().preset_function_keys(),
        }
    }

    pub fn parse(s: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|p| p.key() == s)
            .unwrap_or(Self::Default)
    }

    pub fn binding(self, action: Action) -> Option<&'static str> {
        use Action as A;
        Some(match (self, action) {
            (_, A::Refresh) => "F5",
            (_, A::Commit) => "Ctrl+Enter",
            (_, A::Search) => "Ctrl+F",
            // Non Ctrl+Shift+P (VS Code): nel preset predefinito è il Push.
            (_, A::Palette) => "Ctrl+K",
            (_, A::Settings) => "Ctrl+Comma",
            (_, A::OpenRepo) => "Ctrl+O",
            (_, A::Quit) => "Ctrl+Q",
            (Self::Default, A::Fetch) => "Ctrl+Shift+F",
            (Self::Default, A::Pull) => "Ctrl+Shift+L",
            (Self::Default, A::Push) => "Ctrl+Shift+P",
            (Self::Default, A::Stash) => "Ctrl+Shift+S",
            (Self::Default, A::Dashboard) => "Ctrl+D",
            (Self::Default, A::History) => "Ctrl+1",
            (Self::Default, A::WorkingCopy) => "Ctrl+2",
            (Self::Default, A::Timeline) => "Ctrl+T",
            (Self::FunctionKeys, A::Fetch) => "F6",
            (Self::FunctionKeys, A::Pull) => "F7",
            (Self::FunctionKeys, A::Push) => "F8",
            (Self::FunctionKeys, A::Stash) => "F9",
            (Self::FunctionKeys, A::Dashboard) => "F2",
            (Self::FunctionKeys, A::History) => "F3",
            (Self::FunctionKeys, A::WorkingCopy) => "F4",
            (Self::FunctionKeys, A::Timeline) => "Shift+F2",
            // Non Ctrl+Z, che è dei campi di testo; l'annulla chiede comunque conferma.
            (_, A::Undo) => "Ctrl+Alt+Z",
            (_, A::Reflog) => "Ctrl+Shift+R",
            (_, A::Terminal) => "Ctrl+Shift+T",
        })
    }
}

/// `"Ctrl+Shift+F"` → scorciatoia. Modificatori: Ctrl (Cmd su macOS), Shift, Alt.
pub fn parse(text: &str) -> Option<KeyboardShortcut> {
    let mut modifiers = Modifiers::NONE;
    let mut key = None;
    for part in text.split('+').map(str::trim) {
        match part.to_ascii_lowercase().as_str() {
            "ctrl" | "cmd" | "command" => modifiers |= Modifiers::COMMAND,
            "shift" => modifiers |= Modifiers::SHIFT,
            "alt" | "option" => modifiers |= Modifiers::ALT,
            _ if key.is_none() => key = Some(Key::from_name(part)?),
            _ => return None,
        }
    }
    Some(KeyboardShortcut::new(modifiers, key?))
}

/// Testo da salvare nelle impostazioni (inverso di [`parse`]).
pub fn format(s: &KeyboardShortcut) -> String {
    let mut parts = Vec::new();
    if s.modifiers.command || s.modifiers.ctrl || s.modifiers.mac_cmd {
        parts.push("Ctrl");
    }
    if s.modifiers.shift {
        parts.push("Shift");
    }
    if s.modifiers.alt {
        parts.push("Alt");
    }
    parts.push(s.logical_key.name());
    parts.join("+")
}

/// Testo da mostrare, nel formato della piattaforma. La punteggiatura con il suo simbolo e non con il nome inglese che
/// le dà egui (`Ctrl+,` e non `Ctrl+Comma`).
pub fn display(ctx: &egui::Context, s: &KeyboardShortcut) -> String {
    let text = ctx.format_shortcut(s);
    let symbol = match s.logical_key {
        Key::Comma => ",",
        Key::Period => ".",
        Key::Colon => ":",
        Key::Semicolon => ";",
        Key::Slash => "/",
        Key::Backslash => "\\",
        Key::Quote => "'",
        Key::Backtick => "`",
        Key::OpenBracket => "[",
        Key::CloseBracket => "]",
        Key::Plus => "+",
        Key::Minus => "-",
        Key::Equals => "=",
        _ => return text,
    };
    match text.strip_suffix(s.logical_key.name()) {
        Some(modifiers) => format!("{modifiers}{symbol}"),
        None => text,
    }
}

/// Scorciatoie effettive.
#[derive(Debug, Clone)]
pub struct Keymap {
    bindings: Vec<(Action, Option<KeyboardShortcut>)>,
}

impl Keymap {
    pub fn new(settings: &ShortcutSettings) -> Self {
        let preset = Preset::parse(&settings.preset);
        let bindings = Action::ALL
            .into_iter()
            .map(|a| {
                let text = settings
                    .overrides
                    .get(a.key())
                    .map_or(preset.binding(a), |t| Some(t.as_str()));
                (a, text.filter(|t| !t.is_empty()).and_then(parse))
            })
            .collect();
        Self { bindings }
    }

    pub fn binding(&self, action: Action) -> Option<KeyboardShortcut> {
        self.bindings
            .iter()
            .find(|(a, _)| *a == action)
            .and_then(|(_, s)| *s)
    }

    /// Testo per i tooltip, nel formato della piattaforma.
    pub fn hint(&self, ctx: &egui::Context, action: Action) -> String {
        self.binding(action).map(|s| display(ctx, &s)).unwrap_or_default()
    }

    /// Azioni con la stessa combinazione.
    pub fn conflicts(&self) -> Vec<(KeyboardShortcut, Vec<Action>)> {
        let mut out: Vec<(KeyboardShortcut, Vec<Action>)> = Vec::new();
        for (a, s) in &self.bindings {
            let Some(s) = s else { continue };
            match out.iter_mut().find(|(k, _)| k == s) {
                Some((_, actions)) => actions.push(*a),
                None => out.push((*s, vec![*a])),
            }
        }
        out.retain(|(_, actions)| actions.len() > 1);
        out
    }

    /// Consuma la prima scorciatoia premuta in questo frame. Le combinazioni con più modificatori si controllano
    /// prima: egui ignora Shift e Alt in più, quindi Ctrl+F scatterebbe anche con Ctrl+Shift+F.
    pub fn consume(&self, ctx: &egui::Context) -> Option<Action> {
        let mut ordered: Vec<&(Action, Option<KeyboardShortcut>)> = self.bindings.iter().collect();
        ordered.sort_by_key(|(_, s)| {
            std::cmp::Reverse(s.map_or(0, |s| {
                u8::from(s.modifiers.command) + u8::from(s.modifiers.shift) + u8::from(s.modifiers.alt)
            }))
        });
        ctx.input_mut(|i| {
            ordered
                .into_iter()
                .find_map(|(a, s)| s.as_ref().filter(|s| i.consume_shortcut(s)).map(|_| *a))
        })
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn parse_and_format_round_trip() {
        for text in [
            "F5",
            "Ctrl+Shift+F",
            "Ctrl+Enter",
            "Shift+F2",
            "Alt+1",
            "Ctrl+Shift+Alt+K",
        ] {
            let s = parse(text).unwrap_or_else(|| panic!("{text}"));
            assert_eq!(format(&s), text);
        }
        assert_eq!(parse("ctrl + shift + f"), parse("Ctrl+Shift+F"));
        assert_eq!(
            parse("Alt+Shift+Ctrl+K"),
            parse("Ctrl+Shift+Alt+K"),
            "ordine libero"
        );
        for bad in ["", "Ctrl", "Ctrl+F+G", "Ctrl+Nonesiste", "Hyper+F"] {
            assert!(parse(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn presets_are_complete_and_without_conflicts() {
        for preset in Preset::ALL {
            let settings = ShortcutSettings {
                preset: preset.key().into(),
                overrides: Default::default(),
            };
            let map = Keymap::new(&settings);
            for a in Action::ALL {
                assert!(map.binding(a).is_some(), "{preset:?}: {a:?} senza scorciatoia");
            }
            assert!(map.conflicts().is_empty(), "{preset:?}: {:?}", map.conflicts());
        }
    }

    #[test]
    fn overrides_replace_disable_and_conflict() {
        let mut settings = ShortcutSettings::default();
        settings.overrides.insert("fetch".into(), "F6".into());
        settings.overrides.insert("pull".into(), String::new());
        settings.overrides.insert("push".into(), "F5".into());
        let map = Keymap::new(&settings);
        assert_eq!(map.binding(Action::Fetch), parse("F6"));
        assert_eq!(map.binding(Action::Pull), None, "stringa vuota = disattivata");
        assert_eq!(
            map.conflicts(),
            vec![(parse("F5").unwrap(), vec![Action::Refresh, Action::Push])]
        );
        // Preset sconosciuto: si usa quello predefinito.
        let unknown = ShortcutSettings {
            preset: "boh".into(),
            overrides: Default::default(),
        };
        assert_eq!(
            Keymap::new(&unknown).binding(Action::Fetch),
            parse("Ctrl+Shift+F")
        );
    }
}
