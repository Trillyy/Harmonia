//! Menu contestuale dei campi di testo (tasto destro): Taglia, Copia, Incolla, Seleziona tutto.
//!
//! `TextEdit` di egui non ne ha uno. Le voci non toccano il testo direttamente: ridanno il fuoco al campo e
//! gli consegnano gli stessi eventi della tastiera (copia, taglia, Ctrl+A); l'incolla passa da
//! `ViewportCommand::RequestPaste`, che legge gli appunti di sistema e arriva qualche frame dopo come
//! `Event::Paste`. Così funziona con qualsiasi campo senza passargli il testo, e rispetta i campi password
//! (egui non copia il loro contenuto).
//!
//! La selezione va protetta in due momenti, perché egui la cambia:
//! - mentre il tasto destro è premuto: il campo sposta il cursore a ogni pressione di un tasto del mouse e,
//!   finché il tasto resta giù, tratta il movimento come un trascinamento. Si salva la selezione del campo col
//!   fuoco quando il tasto viene premuto e la si rimette in ogni frame fino al rilascio;
//! - mentre il menu è aperto: egui riduce a un cursore la selezione di un campo senza fuoco, e il clic su una
//!   voce toglie il fuoco al campo. Il menu ricorda la selezione dell'ultimo frame in cui il campo aveva il
//!   fuoco; la voce scelta la porta con sé e la rimette nel campo (ridandogli il fuoco) subito prima di
//!   consegnare l'evento.

use std::time::Duration;

use egui::text_edit::TextEditState;
use egui::text_selection::CCursorRange;
use egui::{Event, Id, Key, KeyboardShortcut, Modifiers, PointerButton, Response, ViewportCommand};
use harmonia_i18n::tr;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Action {
    Cut,
    Copy,
    Paste,
    SelectAll,
}

/// Voce scelta nel menu, da consegnare al campo `id` con la selezione `range`.
#[derive(Debug, Clone, Copy)]
struct Pending {
    id: Id,
    action: Action,
    range: Option<CCursorRange>,
    /// Istante della scelta (`InputState::time`): un incolla che non arriva viene lasciato perdere.
    since: f64,
}

/// Selezione del campo col fuoco, presa quando si preme il tasto destro.
#[derive(Debug, Clone, Copy)]
struct Saved {
    id: Id,
    range: CCursorRange,
}

/// Selezione del campo a cui appartiene il menu aperto, presa l'ultima volta che il campo aveva il fuoco.
#[derive(Debug, Clone, Copy)]
struct MenuTarget {
    id: Id,
    range: Option<CCursorRange>,
}

/// Oltre questo tempo un `Event::Paste` atteso non arriva più (appunti vuoti o non testuali).
const PASTE_TIMEOUT: Duration = Duration::from_secs(1);

fn pending_slot() -> Id {
    Id::unique("text-menu-pending")
}

fn target_slot() -> Id {
    Id::unique("text-menu-target")
}

fn saved_slot() -> Id {
    Id::unique("text-menu-saved")
}

fn set_range(ctx: &egui::Context, id: Id, range: CCursorRange) {
    if let Some(mut state) = TextEditState::load(ctx, id) {
        state.cursor.set_char_range(Some(range));
        state.store(ctx, id);
    }
}

pub trait TextMenuExt {
    /// Aggiunge il menu contestuale a un campo di testo.
    fn text_menu(self) -> Self;
}

impl TextMenuExt for Response {
    fn text_menu(self) -> Self {
        let id = self.id;
        let ctx = self.ctx.clone();
        // Il campo ha appena disegnato: se il tasto destro l'ha spostato, si rimette la selezione salvata.
        if let Some(saved) = ctx.data(|d| d.get_temp::<Saved>(saved_slot()))
            && saved.id == id
        {
            set_range(&ctx, id, saved.range);
        }
        let editable = self.enabled();
        let focused = self.has_focus();
        self.context_menu(|ui| {
            // Il clic su una voce toglie il fuoco al campo ed egui, nello stesso frame, riduce la sua selezione a
            // un cursore: vale la selezione dell'ultimo frame in cui il campo aveva ancora il fuoco.
            let current = TextEditState::load(&ctx, id).and_then(|s| s.cursor.char_range());
            let range = if focused {
                ctx.data_mut(|d| d.insert_temp(target_slot(), MenuTarget { id, range: current }));
                current
            } else {
                ctx.data(|d| d.get_temp::<MenuTarget>(target_slot()))
                    .filter(|t| t.id == id)
                    .map_or(current, |t| t.range)
            };
            let selected = range.is_some_and(|r| !r.is_empty());
            let shortcut = |key| ctx.format_shortcut(&KeyboardShortcut::new(Modifiers::COMMAND, key));
            let pick = |ui: &mut egui::Ui, label: &str, key, enabled: bool| {
                ui.add_enabled(enabled, egui::Button::new(label).shortcut_text(shortcut(key)))
                    .clicked()
            };
            let mut action = None;
            if pick(ui, tr().text_cut(), Key::X, editable && selected) {
                action = Some(Action::Cut);
            }
            if pick(ui, tr().text_copy(), Key::C, selected) {
                action = Some(Action::Copy);
            }
            if pick(ui, tr().text_paste(), Key::V, editable) {
                action = Some(Action::Paste);
            }
            ui.separator();
            if pick(ui, tr().text_select_all(), Key::A, true) {
                action = Some(Action::SelectAll);
            }
            if let Some(action) = action {
                ctx.data_mut(|d| d.remove::<MenuTarget>(target_slot()));
                let since = ctx.input(|i| i.time);
                ctx.memory_mut(|m| {
                    m.request_focus(id);
                    m.data.insert_temp(
                        pending_slot(),
                        Pending {
                            id,
                            action,
                            range,
                            since,
                        },
                    );
                });
                if action == Action::Paste {
                    ctx.send_viewport_cmd(ViewportCommand::RequestPaste);
                }
                ctx.request_repaint();
                ui.close();
            }
        });
        self
    }
}

/// Da chiamare all'inizio del frame, prima di disegnare: protegge la selezione dal tasto destro e consegna al
/// campo la voce scelta nel menu.
pub fn deliver(ctx: &egui::Context) {
    let (pressed, held) = ctx.input(|i| {
        (
            i.pointer.button_pressed(PointerButton::Secondary),
            i.pointer.button_down(PointerButton::Secondary)
                || i.pointer.button_released(PointerButton::Secondary),
        )
    });
    if pressed {
        let saved = ctx.memory(egui::Memory::focused).and_then(|id| {
            let range = TextEditState::load(ctx, id).and_then(|s| s.cursor.char_range())?;
            Some(Saved { id, range })
        });
        ctx.data_mut(|d| {
            if let Some(s) = saved {
                d.insert_temp(saved_slot(), s);
            } else {
                d.remove::<Saved>(saved_slot());
            }
        });
    } else if !held {
        ctx.data_mut(|d| d.remove::<Saved>(saved_slot()));
    }

    let Some(p) = ctx.data(|d| d.get_temp::<Pending>(pending_slot())) else {
        return;
    };
    let (now, pasted) = ctx.input(|i| (i.time, i.events.iter().any(|e| matches!(e, Event::Paste(_)))));
    let event = match p.action {
        Action::Cut => Some(Event::Cut),
        Action::Copy => Some(Event::Copy),
        Action::SelectAll => Some(Event::Key {
            key: Key::A,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::COMMAND,
        }),
        // Il testo arriva dalla piattaforma: si aspetta l'evento (per poco) senza aggiungerne.
        Action::Paste if pasted => None,
        Action::Paste => {
            if now - p.since > PASTE_TIMEOUT.as_secs_f64() {
                ctx.data_mut(|d| d.remove::<Pending>(pending_slot()));
            } else {
                ctx.request_repaint();
            }
            return;
        }
    };
    ctx.data_mut(|d| d.remove::<Pending>(pending_slot()));
    ctx.memory_mut(|m| m.request_focus(p.id));
    if let Some(range) = p.range {
        set_range(ctx, p.id, range);
    }
    if let Some(event) = event {
        ctx.input_mut(|i| i.events.push(event));
    }
}

/// Invio premuto in un campo a riga singola (che così perde il fuoco): conferma la finestra che lo contiene.
pub(crate) fn submitted(field: &Response) -> bool {
    field.lost_focus() && field.ctx.input(|i| i.key_pressed(egui::Key::Enter))
}

/// Mette il cursore nel campo al primo frame in cui compare (apertura di una finestra): un campo non disegnato
/// nel frame precedente è appena comparso.
pub(crate) fn focus_on_open(field: &Response) {
    let frame = field.ctx.cumulative_frame_nr();
    let slot = field.id.with("focus-on-open");
    let previous = field.ctx.data_mut(|d| {
        let previous = d.get_temp::<u64>(slot);
        d.insert_temp(slot, frame);
        previous
    });
    if previous.is_none_or(|p| p + 1 < frame) {
        field.request_focus();
    }
}
