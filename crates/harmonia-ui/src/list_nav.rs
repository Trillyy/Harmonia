//! Navigazione con le frecce nelle liste virtualizzate a righe di altezza fissa (history, ricerca, dashboard).

use egui::{Key, Modifiers};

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

/// Ritira una freccia premuta, se nessun campo di testo, finestra modale o menu la aspetta.
pub(crate) fn arrow(ui: &egui::Ui) -> Option<Step> {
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
