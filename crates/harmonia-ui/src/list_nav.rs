//! Navigazione con le frecce nelle liste virtualizzate a righe di altezza fissa (history, ricerca, dashboard, reflog,
//! file).

use egui::{Id, Key, Modifiers};

/// Freccia premuta.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Step {
    Up,
    Down,
}

impl Step {
    /// Riga da scegliere partendo da `current`; senza una scelta, la prima in vista.
    pub(crate) fn target(self, current: Option<usize>, view: View, row_h: f32, len: usize) -> Option<usize> {
        let last = len.checked_sub(1)?;
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let first_visible = (view.offset / row_h).ceil().max(0.0) as usize;
        Some(match (self, current) {
            (_, None) => first_visible.min(last),
            (Self::Up, Some(i)) => i.saturating_sub(1).min(last),
            (Self::Down, Some(i)) => (i + 1).min(last),
        })
    }
}

/// Lista secondaria (i file sotto la history) a cui vanno le frecce dall'ultimo clic, e l'ultimo frame in cui c'era.
#[derive(Debug, Clone, Copy)]
struct Secondary {
    list: Id,
    seen: u64,
}

fn secondary_key() -> Id {
    Id::unique("list-nav-secondary")
}

/// Le frecce passano alla lista secondaria `list` (clic su una sua riga).
pub(crate) fn focus_secondary(ctx: &egui::Context, list: Id) {
    let seen = ctx.cumulative_pass_nr();
    ctx.data_mut(|d| d.insert_temp(secondary_key(), Secondary { list, seen }));
}

/// Le frecce tornano alla lista principale (clic su una sua riga).
pub(crate) fn focus_main(ctx: &egui::Context) {
    ctx.data_mut(|d| d.remove::<Secondary>(secondary_key()));
}

/// Freccia per la lista principale della vista: nessuna, se è in vista una lista secondaria che le aspetta.
pub(crate) fn arrow(ui: &egui::Ui) -> Option<Step> {
    let pass = ui.ctx().cumulative_pass_nr();
    let taken = ui
        .data(|d| d.get_temp::<Secondary>(secondary_key()))
        .is_some_and(|s| s.seen + 1 >= pass);
    if taken { None } else { take_arrow(ui) }
}

/// Freccia per la lista secondaria `list`: solo se l'ultimo clic è stato suo.
pub(crate) fn arrow_secondary(ui: &egui::Ui, list: Id) -> Option<Step> {
    let active = ui
        .data(|d| d.get_temp::<Secondary>(secondary_key()))
        .is_some_and(|s| s.list == list);
    if !active {
        return None;
    }
    focus_secondary(ui.ctx(), list);
    take_arrow(ui)
}

/// Ritira una freccia premuta, se nessun campo di testo, finestra modale o menu la aspetta.
fn take_arrow(ui: &egui::Ui) -> Option<Step> {
    if ui.memory(|m| m.focused().is_some() || m.top_modal_layer().is_some())
        || egui::Popup::is_any_open(ui.ctx())
    {
        return None;
    }
    ui.input_mut(|i| {
        if i.consume_key(Modifiers::NONE, Key::ArrowUp) {
            Some(Step::Up)
        } else if i.consume_key(Modifiers::NONE, Key::ArrowDown) {
            Some(Step::Down)
        } else {
            None
        }
    })
}

/// Porta la lista allo scorrimento richiesto, se c'è ([`View::offset_to_show`]).
pub(crate) fn scroll_to(area: egui::ScrollArea, offset: Option<f32>) -> egui::ScrollArea {
    match offset {
        Some(offset) => area.vertical_scroll_offset(offset),
        None => area,
    }
}

/// Parte di lista in vista nell'ultimo frame.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct View {
    pub offset: f32,
    pub height: f32,
}

impl View {
    pub(crate) fn of<R>(output: &egui::scroll_area::ScrollAreaOutput<R>) -> Self {
        Self {
            offset: output.state.clamped_offset().y,
            height: output.inner_rect.height(),
        }
    }

    /// Scorrimento minimo per vedere tutta la riga `row`; `None` se si vede già.
    pub(crate) fn offset_to_show(self, row: usize, row_h: f32) -> Option<f32> {
        #[allow(clippy::cast_precision_loss)]
        let top = row as f32 * row_h;
        let bottom = top + row_h;
        if top < self.offset {
            Some(top)
        } else if bottom > self.offset + self.height {
            Some((bottom - self.height).max(0.0))
        } else {
            None
        }
    }
}
