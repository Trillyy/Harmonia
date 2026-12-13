//! Liste a righe virtualizzate disegnate col `painter` (history, dashboard, ricerca): area delle righe visibili e
//! separatori trascinabili tra le colonne dell'intestazione.

use std::ops::Range;

use egui::{FontId, Painter, Pos2, Rect, Response, Sense, Stroke, Ui, pos2, vec2};
use harmonia_i18n::tr;
use harmonia_theme::Theme;

/// Le righe visibili, allocate come un solo widget: il costo non dipende da quante sono.
pub struct RowArea {
    pub rect: Rect,
    pub response: Response,
    pub painter: Painter,
    range: Range<usize>,
    row_h: f32,
}

impl RowArea {
    /// `range`: le righe passate da `ScrollArea::show_rows`, alte `row_h` e senza spazio in mezzo.
    pub fn new(ui: &mut Ui, range: &Range<usize>, row_h: f32) -> Self {
        #[allow(clippy::cast_precision_loss)]
        let size = vec2(ui.available_width(), row_h * range.len() as f32);
        let (rect, response) = ui.allocate_exact_size(size, Sense::click());
        Self {
            rect,
            response,
            painter: ui.painter_at(rect),
            range: range.clone(),
            row_h,
        }
    }

    pub fn row_rect(&self, row: usize) -> Rect {
        #[allow(clippy::cast_precision_loss)]
        let top = self.rect.top() + (row - self.range.start) as f32 * self.row_h;
        Rect::from_min_size(pos2(self.rect.left(), top), vec2(self.rect.width(), self.row_h))
    }

    /// Riga sotto `pointer`, che sta nell'area.
    pub fn row_at(&self, pointer: Pos2) -> Option<usize> {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let offset = ((pointer.y - self.rect.top()) / self.row_h) as usize;
        // Sul bordo inferiore l'arrotondamento darebbe la riga dopo l'ultima.
        let last = self.range.end.checked_sub(1)?;
        (!self.range.is_empty()).then(|| (self.range.start + offset).min(last))
    }

    /// Sfondo delle righe scelte e di quella sotto il puntatore.
    pub fn paint_backgrounds(
        &self,
        theme: &Theme,
        hovered: Option<usize>,
        is_selected: impl Fn(usize) -> bool,
    ) {
        for row in self.range.clone() {
            let fill = if is_selected(row) {
                theme.ui.selection_bg
            } else if Some(row) == hovered {
                theme.ui.surface_hover_bg
            } else {
                continue;
            };
            self.painter.rect_filled(self.row_rect(row), 0.0, fill);
        }
    }
}

/// Intestazione delle colonne, fissa sopra una lista: area, sfondo e font comuni a tutte le liste.
pub struct HeaderArea {
    pub rect: Rect,
    pub response: Response,
    pub painter: Painter,
    pub font: FontId,
}

impl HeaderArea {
    pub fn new(ui: &mut Ui, theme: &Theme) -> Self {
        let height = (theme.typography.size * 1.9).round();
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
        let painter = ui.painter_at(rect);
        let line = Stroke::new(1.0, theme.ui.border);
        painter.hline(rect.x_range(), rect.bottom() - 0.5, line);
        Self {
            rect,
            response,
            painter,
            font: FontId::proportional((theme.typography.size * 0.9).round()),
        }
    }
}

/// Cosa chiede l'utente con il separatore di una colonna.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Resize {
    /// Doppio clic: larghezza iniziale.
    Reset,
    /// Trascinato: posizione orizzontale del puntatore. Non il delta: il layout arrotonda e ignorerebbe i
    /// movimenti piccoli.
    To(f32),
}

/// Separatore tra due colonne in `x`, nell'intestazione `header`.
pub fn column_separator(
    ui: &Ui,
    painter: &Painter,
    theme: &Theme,
    header: Rect,
    x: f32,
    id: egui::Id,
) -> Option<Resize> {
    let handle = Rect::from_center_size(pos2(x, header.center().y), vec2(9.0, header.height()));
    let drag = ui
        .interact(handle, id, Sense::click_and_drag())
        .on_hover_text(tr().hist_col_resize());
    let active = drag.hovered() || drag.dragged();
    let line = if active { theme.ui.accent } else { theme.ui.border };
    painter.vline(x, header.y_range().shrink(6.0), Stroke::new(1.0, line));
    if active {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
    }
    if drag.double_clicked() {
        Some(Resize::Reset)
    } else if drag.dragged() {
        drag.interact_pointer_pos().map(|p| Resize::To(p.x))
    } else {
        None
    }
}
