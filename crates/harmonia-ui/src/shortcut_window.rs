//! Finestra "Scorciatoie da tastiera": preset, modifica per azione (cattura del tasto), conflitti.

use egui::RichText;
use harmonia_i18n::tr;
use harmonia_store::ShortcutSettings;
use harmonia_theme::Theme;

use crate::shortcuts::{Action, Keymap, Preset, display, format};

#[derive(Debug, Default)]
pub struct ShortcutWindow {
    /// Azione in attesa del tasto da assegnare.
    capturing: Option<Action>,
    /// In cattura è stata premuta una combinazione che non si può assegnare: il motivo, da mostrare.
    rejected: Option<&'static str>,
}

impl ShortcutWindow {
    fn window_id() -> egui::Id {
        egui::Id::unique("shortcut-window")
    }

    /// Porta davanti la finestra, se è coperta da un'altra.
    pub fn bring_to_front(ctx: &egui::Context) {
        ctx.move_to_top(egui::LayerId::new(egui::Order::Middle, Self::window_id()));
    }

    /// In cattura: l'app non deve eseguire scorciatoie in questo frame.
    pub fn is_capturing(&self) -> bool {
        self.capturing.is_some()
    }

    /// L'elenco non è più in vista: niente resta in attesa di un tasto.
    pub fn cancel_capture(&mut self) {
        self.capturing = None;
    }

    /// Restituisce `false` quando la finestra va chiusa. Modifica `settings` sul posto.
    pub fn show(&mut self, ctx: &egui::Context, theme: &Theme, settings: &mut ShortcutSettings) -> bool {
        let mut open = true;
        egui::Window::new(tr().shortcuts_title())
            .id(Self::window_id())
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(560.0)
            // Schermi bassi e zoom alto: l'elenco scorre invece di uscire dalla finestra.
            .max_height(ctx.content_rect().height() - 16.0)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, true])
                    .show(ui, |ui| self.contents(ui, theme, settings));
            });
        if !open {
            self.capturing = None;
        }
        open
    }

    /// Preset, elenco delle azioni con la loro scorciatoia e conflitti; usato anche nelle Impostazioni.
    pub fn contents(&mut self, ui: &mut egui::Ui, theme: &Theme, settings: &mut ShortcutSettings) {
        let ctx = ui.ctx().clone();
        if let Some(action) = self.capturing {
            self.capture(&ctx, action, settings);
        }
        let map = Keymap::new(settings);
        ui.horizontal(|ui| {
            ui.label(tr().shortcuts_preset());
            let current = Preset::parse(&settings.preset);
            egui::ComboBox::from_id_salt("shortcut-preset")
                .selected_text(current.label())
                .show_ui(ui, |ui| {
                    for p in Preset::ALL {
                        if ui.selectable_label(p == current, p.label()).clicked() {
                            settings.preset = p.key().into();
                        }
                    }
                });
            if !settings.overrides.is_empty()
                && ui
                    .button(tr().shortcuts_reset_all())
                    .on_hover_text(tr().shortcuts_reset_all_hint())
                    .clicked()
            {
                settings.overrides.clear();
            }
        });
        ui.add_space(6.0);
        let conflicts = map.conflicts();
        egui::Grid::new("shortcut-grid")
            .num_columns(4)
            .striped(true)
            .spacing([12.0, 6.0])
            .show(ui, |ui| {
                for a in Action::ALL {
                    ui.label(a.label());
                    let in_conflict = map
                        .binding(a)
                        .is_some_and(|b| conflicts.iter().any(|(k, _)| *k == b));
                    let text = if self.capturing == Some(a)
                        && let Some(reason) = self.rejected
                    {
                        RichText::new(reason).italics().color(theme.ui.warning)
                    } else if self.capturing == Some(a) {
                        RichText::new(tr().shortcuts_capturing())
                            .italics()
                            .color(theme.ui.accent)
                    } else {
                        match map.binding(a) {
                            Some(s) => RichText::new(display(&ctx, &s))
                                .monospace()
                                .color(if in_conflict {
                                    theme.ui.warning
                                } else {
                                    theme.ui.text_strong
                                }),
                            None => RichText::new("—").color(theme.ui.text_muted),
                        }
                    };
                    ui.label(text);
                    ui.horizontal(|ui| {
                        if ui.small_button(tr().shortcuts_change()).clicked() {
                            self.capturing = Some(a);
                            self.rejected = None;
                        }
                        if map.binding(a).is_some() && ui.small_button(tr().shortcuts_none()).clicked() {
                            settings.overrides.insert(a.key().into(), String::new());
                        }
                        if settings.overrides.contains_key(a.key())
                            && ui
                                .small_button(tr().shortcuts_preset())
                                .on_hover_text(tr().shortcuts_back_to_preset())
                                .clicked()
                        {
                            settings.overrides.remove(a.key());
                        }
                    });
                    ui.end_row();
                }
            });
        if !conflicts.is_empty() {
            ui.add_space(6.0);
            for (k, actions) in &conflicts {
                let names: Vec<&str> = actions.iter().map(|a| a.label()).collect();
                ui.label(
                    RichText::new(tr().shortcuts_conflict(&display(&ctx, k), &names.join(", ")))
                        .small()
                        .color(theme.ui.warning),
                );
            }
        }
        ui.add_space(4.0);
        ui.label(
            RichText::new(tr().shortcuts_footer())
                .small()
                .color(theme.ui.text_muted),
        );
    }

    /// Prende il primo tasto premuto (non un modificatore da solo) e lo assegna; Esc annulla.
    fn capture(&mut self, ctx: &egui::Context, action: Action, settings: &mut ShortcutSettings) {
        // Copia, taglia e incolla arrivano come eventi propri e non come tasti: restano ai campi di testo.
        let clipboard = ctx.input_mut(|i| {
            let before = i.events.len();
            i.events
                .retain(|e| !matches!(e, egui::Event::Copy | egui::Event::Cut | egui::Event::Paste(_)));
            i.events.len() != before
        });
        if clipboard {
            self.rejected = Some(tr().shortcuts_clipboard());
            return;
        }
        let pressed = ctx.input_mut(|i| {
            let found = i.events.iter().find_map(|e| match e {
                egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } => Some((*key, *modifiers)),
                _ => None,
            });
            if found.is_some() {
                // Il tasto non deve arrivare ad altri widget (es. Invio che preme un pulsante).
                i.events
                    .retain(|e| !matches!(e, egui::Event::Key { .. } | egui::Event::Text(_)));
            }
            found
        });
        let Some((key, modifiers)) = pressed else { return };
        if key == egui::Key::Escape && modifiers.is_none() {
            self.capturing = None;
            return;
        }
        if !assignable(key, modifiers) {
            self.rejected = Some(tr().shortcuts_needs_modifier());
            return;
        }
        self.capturing = None;
        let shortcut = egui::KeyboardShortcut::new(modifiers, key);
        settings.overrides.insert(action.key().into(), format(&shortcut));
    }
}

/// Una scorciatoia vale in tutta l'app, anche mentre si scrive in un campo: serve Ctrl (Cmd) o Alt, oppure un tasto
/// funzione. Una lettera da sola o con Maiusc renderebbe impossibile digitarla.
fn assignable(key: egui::Key, modifiers: egui::Modifiers) -> bool {
    let function_key = key
        .name()
        .strip_prefix('F')
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    function_key || modifiers.ctrl || modifiers.command || modifiers.alt
}

#[cfg(test)]
mod tests {
    use egui::{Key, Modifiers};

    use super::assignable;

    #[test]
    fn plain_keys_cannot_be_shortcuts() {
        assert!(!assignable(Key::A, Modifiers::NONE));
        assert!(!assignable(Key::A, Modifiers::SHIFT));
        assert!(
            !assignable(Key::F, Modifiers::NONE),
            "la lettera F non è un tasto funzione"
        );
        assert!(!assignable(Key::Enter, Modifiers::NONE));
        assert!(assignable(Key::F5, Modifiers::NONE));
        assert!(assignable(Key::A, Modifiers::CTRL));
        assert!(assignable(Key::A, Modifiers::ALT));
    }
}
