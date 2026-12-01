//! Finestra "Scorciatoie da tastiera": preset, modifica per azione (cattura del tasto), conflitti.

use egui::RichText;
use harmonia_store::ShortcutSettings;
use harmonia_theme::Theme;

use crate::shortcuts::{Action, Keymap, Preset, format};

#[derive(Debug, Default)]
pub struct ShortcutWindow {
    /// Azione in attesa del tasto da assegnare.
    capturing: Option<Action>,
}

impl ShortcutWindow {
    /// In cattura: l'app non deve eseguire scorciatoie in questo frame.
    pub fn is_capturing(&self) -> bool {
        self.capturing.is_some()
    }

    /// Restituisce `false` quando la finestra va chiusa. Modifica `settings` sul posto.
    pub fn show(&mut self, ctx: &egui::Context, theme: &Theme, settings: &mut ShortcutSettings) -> bool {
        let mut open = true;
        if let Some(action) = self.capturing {
            self.capture(ctx, action, settings);
        }
        let map = Keymap::new(settings);
        egui::Window::new("Scorciatoie da tastiera")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(560.0)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Preset");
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
                            .button("Ripristina tutto")
                            .on_hover_text("Togli le modifiche: valgono solo le scorciatoie del preset")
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
                            let text = if self.capturing == Some(a) {
                                RichText::new("premi una combinazione… (Esc annulla)")
                                    .italics()
                                    .color(theme.ui.accent)
                            } else {
                                match map.binding(a) {
                                    Some(s) => RichText::new(ctx.format_shortcut(&s)).monospace().color(
                                        if in_conflict {
                                            theme.ui.warning
                                        } else {
                                            theme.ui.text_strong
                                        },
                                    ),
                                    None => RichText::new("—").color(theme.ui.text_muted),
                                }
                            };
                            ui.label(text);
                            ui.horizontal(|ui| {
                                if ui.small_button("Cambia").clicked() {
                                    self.capturing = Some(a);
                                }
                                if map.binding(a).is_some() && ui.small_button("Nessuna").clicked() {
                                    settings.overrides.insert(a.key().into(), String::new());
                                }
                                if settings.overrides.contains_key(a.key())
                                    && ui
                                        .small_button("Preset")
                                        .on_hover_text("Torna alla scorciatoia del preset")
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
                            RichText::new(format!(
                                "{} è assegnata a più azioni: {} (vale solo la prima)",
                                ctx.format_shortcut(k),
                                names.join(", ")
                            ))
                            .small()
                            .color(theme.ui.warning),
                        );
                    }
                }
                ui.add_space(4.0);
                ui.label(
                    RichText::new("Ctrl corrisponde a Cmd su macOS. Le modifiche si salvano subito.")
                        .small()
                        .color(theme.ui.text_muted),
                );
            });
        if !open {
            self.capturing = None;
        }
        open
    }

    /// Prende il primo tasto premuto (non un modificatore da solo) e lo assegna; Esc annulla.
    fn capture(&mut self, ctx: &egui::Context, action: Action, settings: &mut ShortcutSettings) {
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
        self.capturing = None;
        if key == egui::Key::Escape && modifiers.is_none() {
            return;
        }
        let shortcut = egui::KeyboardShortcut::new(modifiers, key);
        settings.overrides.insert(action.key().into(), format(&shortcut));
    }
}
