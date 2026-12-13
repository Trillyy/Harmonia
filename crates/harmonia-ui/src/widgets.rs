//! Pezzi di interfaccia usati in più viste: pulsanti, campi di testo e finestre modali.

use egui::text::LayoutJob;
use egui::{Button, Response, RichText, TextEdit, Ui};
use harmonia_i18n::tr;
use harmonia_theme::Theme;

use crate::text_menu::{TextMenuExt, focus_on_open, submitted};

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

/// Campo da cui si comincia in una finestra: prende il cursore all'apertura. `true` se si è premuto Invio.
pub fn first_field(ui: &mut Ui, value: &mut String, hint: &str, width: f32) -> bool {
    let field = text_field(ui, value, hint, width);
    focus_on_open(&field);
    submitted(&field)
}

/// Dove [`loaded`] scrive attesa ed errore.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// In un pannello senza margine interno, come quelli dei diff.
    Pane,
    /// In un pannello con il suo margine: l'attesa ha anche la rotellina.
    Panel,
}

/// Dati letti in background: se non sono ancora arrivati (`loading` dice cosa si aspetta) o la lettura è fallita lo
/// scrive e restituisce `None`.
pub fn loaded<'a, T>(
    ui: &mut Ui,
    theme: &Theme,
    data: &'a Option<Result<T, String>>,
    loading: &str,
    place: Place,
) -> Option<&'a T> {
    let (text, color) = match data {
        Some(Ok(value)) => return Some(value),
        Some(Err(error)) => (error.as_str(), theme.ui.error),
        None => (loading, theme.ui.text_muted),
    };
    let text = RichText::new(text).color(color);
    match place {
        Place::Pane => crate::detail_view::pane_note(ui, text),
        Place::Panel if data.is_none() => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(text);
            });
        }
        Place::Panel => {
            ui.label(text);
        }
    }
    None
}

/// Aggiunge `text` in coda a `job`: più stili in una sola etichetta.
pub fn append_text(job: &mut LayoutJob, style: &egui::Style, text: RichText) {
    text.append_to(job, style, egui::FontSelection::Default, egui::Align::Center);
}

/// Riga cliccabile di un elenco, accorciata se non ci sta.
pub fn row_label(ui: &mut Ui, text: LayoutJob) -> Response {
    ui.add(
        egui::Label::new(text)
            .selectable(false)
            .truncate()
            .show_tooltip_when_elided(false)
            .sense(egui::Sense::click()),
    )
}

/// Porta davanti la finestra `id`, se è coperta da un'altra.
pub fn bring_to_front(ctx: &egui::Context, id: egui::Id) {
    ctx.move_to_top(egui::LayerId::new(egui::Order::Middle, id));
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
