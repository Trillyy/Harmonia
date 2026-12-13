//! Pezzi di interfaccia usati in più viste: pulsanti, campi di testo e finestre modali.

use egui::{Button, Response, TextEdit, Ui};
use harmonia_i18n::tr;

use crate::text_menu::TextMenuExt;

/// Pulsante spento (con il motivo al passaggio del mouse) mentre è in corso un'altra scrittura nel repository.
pub fn busy_button<'a>(ui: &mut Ui, busy: bool, label: impl egui::IntoAtoms<'a>) -> Response {
    busy_add(ui, busy, Button::new(label))
}

/// Come [`busy_button`], piccolo.
pub fn busy_small_button<'a>(ui: &mut Ui, busy: bool, label: impl egui::IntoAtoms<'a>) -> Response {
    busy_add(ui, busy, Button::new(label).small())
}

fn busy_add(ui: &mut Ui, busy: bool, button: Button<'_>) -> Response {
    ui.add_enabled(!busy, button)
        .on_disabled_hover_text(tr().wc_busy())
}

/// Campo di testo a riga singola, con il menu contestuale.
pub fn text_field(ui: &mut Ui, value: &mut String, hint: &str, width: f32) -> Response {
    ui.add(TextEdit::singleline(value).hint_text(hint).desired_width(width))
        .text_menu()
}

/// Finestra modale larga `width`. Chi la usa decide se Esc o un clic fuori (`should_close`) la chiudono: di regola
/// solo se non c'è niente da perdere.
pub fn modal<R>(
    ctx: &egui::Context,
    id: &str,
    width: f32,
    content: impl FnOnce(&mut Ui) -> R,
) -> egui::ModalResponse<R> {
    egui::Modal::new(egui::Id::unique(id)).show(ctx, |ui| {
        ui.set_width(width);
        content(ui)
    })
}

/// Pulsante premuto in fondo a una finestra.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    Confirm,
    Cancel,
}

/// Finestra modale che chiede una conferma: Esc e un clic fuori valgono [`Answer::Cancel`].
pub fn ask(
    ctx: &egui::Context,
    id: &str,
    width: f32,
    content: impl FnOnce(&mut Ui) -> Option<Answer>,
) -> Option<Answer> {
    let modal = modal(ctx, id, width, content);
    modal
        .inner
        .or_else(|| modal.should_close().then_some(Answer::Cancel))
}

/// Riga di pulsanti in fondo a una finestra: quello disegnato da `confirm` (`true` se confermata) e `cancel`.
pub fn answer_row(ui: &mut Ui, cancel: &str, confirm: impl FnOnce(&mut Ui) -> bool) -> Option<Answer> {
    ui.horizontal(|ui| {
        let confirmed = confirm(ui);
        let cancelled = ui.button(cancel).clicked();
        if confirmed {
            Some(Answer::Confirm)
        } else {
            cancelled.then_some(Answer::Cancel)
        }
    })
    .inner
}

/// Conferma e «Annulla»: se `ok`, conferma anche Invio (`enter`) in uno dei campi.
pub fn submit_row(ui: &mut Ui, label: &str, ok: bool, enter: bool) -> Option<Answer> {
    answer_row(ui, tr().cancel(), |ui| {
        ui.add_enabled(ok, Button::new(label)).clicked() || (ok && enter)
    })
}

/// Chiede se chiudere una finestra con modifiche non salvate (`text` dice quali). `true`: va chiusa; se si torna
/// indietro `asking` diventa `false`.
pub fn confirm_discard(ctx: &egui::Context, id: &str, text: &str, asking: &mut bool) -> bool {
    let answer = ask(ctx, id, 380.0, |ui| {
        ui.heading(tr().confirm());
        ui.label(text);
        ui.add_space(8.0);
        answer_row(ui, tr().back(), |ui| {
            ui.button(tr().te_close_without_saving()).clicked()
        })
    });
    if answer == Some(Answer::Cancel) {
        *asking = false;
    }
    answer == Some(Answer::Confirm)
}
