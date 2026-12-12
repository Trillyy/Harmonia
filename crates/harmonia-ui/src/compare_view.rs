//! Scheda di confronto tra due revisioni qualsiasi (branch, tag, SHA): sopra si scelgono i due lati, sotto il
//! pannello di dettaglio mostra commit di ciascun lato, file cambiati e diff.

use std::sync::Arc;

use egui::{Key, RichText};
use harmonia_core::Oid;
use harmonia_core::repo::{GitPath, Refs, RepoHandle};
use harmonia_git::GitBackend;
use harmonia_i18n::tr;
use harmonia_theme::Theme;

use crate::detail_view::{DetailView, Subject, pane_note};
use crate::text_menu::TextMenuExt;

/// Altezza massima dell'elenco dei ref nel menu di scelta.
const PICKER_HEIGHT: f32 = 360.0;

#[derive(Debug)]
pub struct CompareView {
    base: String,
    target: String,
    from_merge_base: bool,
    /// Lati del confronto mostrato (i campi possono essere stati cambiati dopo).
    shown: Option<(String, String)>,
    /// I riferimenti sono cambiati: il confronto si ricalcola quando la scheda è in vista.
    stale: bool,
    detail: DetailView,
}

impl CompareView {
    /// Apre il confronto; se entrambi i lati sono indicati parte subito.
    pub fn new(
        backend: Arc<dyn GitBackend>,
        repo: RepoHandle,
        base: String,
        target: String,
        ctx: &egui::Context,
    ) -> Self {
        let mut view = Self {
            base,
            target,
            from_merge_base: true,
            shown: None,
            stale: false,
            detail: DetailView::new(backend, repo),
        };
        view.run(ctx);
        view
    }

    /// Cambia i due lati (es. da un altro menu "Confronta") e confronta.
    pub fn set(&mut self, base: String, target: String, ctx: &egui::Context) {
        self.base = base;
        self.target = target;
        self.run(ctx);
    }

    fn ready(&self) -> bool {
        !self.base.trim().is_empty() && !self.target.trim().is_empty()
    }

    fn run(&mut self, ctx: &egui::Context) {
        if !self.ready() {
            return;
        }
        let (base, target) = (self.base.trim().to_owned(), self.target.trim().to_owned());
        self.shown = Some((base.clone(), target.clone()));
        self.stale = false;
        // Sempre riletto, anche se è lo stesso confronto: i branch potrebbero essersi spostati.
        self.detail.load(
            Subject::Compare {
                base,
                target,
                from_merge_base: self.from_merge_base,
            },
            ctx,
        );
    }

    /// I riferimenti sono cambiati (commit, fetch…): i branch confrontati potrebbero essersi spostati.
    pub fn reload(&mut self) {
        self.stale = true;
    }

    /// Titolo della scheda.
    pub fn title(&self) -> String {
        match &self.shown {
            Some((base, target)) => tr().compare_tab(short(base), short(target)),
            None => tr().compare_title().to_owned(),
        }
    }

    pub fn poll(&mut self, ctx: &egui::Context) {
        self.detail.poll(ctx);
    }

    /// Commit scelto in una delle liste, da mostrare nella history.
    pub fn take_reveal(&mut self) -> Option<Oid> {
        self.detail.reveal_request.take()
    }

    /// Richiesta di aprire history o blame di un file.
    pub fn take_file_request(&mut self) -> Option<(GitPath, crate::file_view::FileTab)> {
        self.detail.file_request.take()
    }

    pub fn show(&mut self, ui: &mut egui::Ui, theme: &Theme, refs: Option<&Refs>) {
        let mut go = false;
        crate::layout::wrapped(ui, |ui| {
            ui.label(RichText::new(tr().compare_base()).color(theme.ui.text_muted));
            go |= rev_field(ui, theme, &mut self.base, refs);
            if ui
                .small_button(crate::icons::Icon::Swap.rich())
                .on_hover_text(tr().compare_swap())
                .clicked()
            {
                std::mem::swap(&mut self.base, &mut self.target);
                go = true;
            }
            ui.label(RichText::new(tr().compare_target()).color(theme.ui.text_muted));
            go |= rev_field(ui, theme, &mut self.target, refs);
            go |= ui
                .checkbox(&mut self.from_merge_base, tr().compare_from_merge_base_label())
                .on_hover_text(tr().help_compare_merge_base())
                .changed()
                && self.shown.is_some();
            go |= ui
                .add_enabled(self.ready(), egui::Button::new(tr().compare_run()))
                .clicked();
            if self.detail.is_loading() {
                ui.spinner();
            }
        });
        if go {
            self.run(ui.ctx());
        }
        if std::mem::take(&mut self.stale) {
            self.detail.refresh(ui.ctx());
        }
        ui.add_space(4.0);
        if self.shown.is_none() {
            pane_note(ui, RichText::new(tr().compare_empty()).color(theme.ui.text_muted));
            return;
        }
        self.detail.show(ui, theme);
    }
}

/// SHA completi accorciati per i titoli; gli altri nomi restano come sono.
pub(crate) fn short(rev: &str) -> &str {
    if rev.len() >= 40 && rev.bytes().all(|b| b.is_ascii_hexdigit()) {
        &rev[..10]
    } else {
        rev
    }
}

/// Campo per una revisione, con un menu dei branch e dei tag. `true` se va confrontato subito (Invio o scelta
/// dal menu).
fn rev_field(ui: &mut egui::Ui, theme: &Theme, value: &mut String, refs: Option<&Refs>) -> bool {
    let mut submit = false;
    let response = ui
        .add(
            egui::TextEdit::singleline(value)
                .hint_text(tr().compare_rev_hint())
                .desired_width(180.0),
        )
        .text_menu();
    if response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
        submit = true;
    }
    ui.menu_button(crate::icons::Icon::Dropdown.rich(), |ui| {
        egui::ScrollArea::vertical()
            .max_height(PICKER_HEIGHT)
            .show(ui, |ui| {
                let mut pick = |ui: &mut egui::Ui, name: String| {
                    if ui.button(&name).clicked() {
                        *value = name;
                        submit = true;
                        ui.close();
                    }
                };
                pick(ui, "HEAD".to_owned());
                let Some(refs) = refs else { return };
                let sections: [(&str, Vec<String>); 3] = [
                    (
                        tr().compare_local(),
                        refs.local.iter().map(|b| b.name.clone()).collect(),
                    ),
                    (
                        tr().compare_remote(),
                        refs.remote.iter().map(|b| b.full_name()).collect(),
                    ),
                    (
                        tr().compare_tags(),
                        refs.tags.iter().map(|t| t.name.clone()).collect(),
                    ),
                ];
                for (title, names) in sections {
                    if names.is_empty() {
                        continue;
                    }
                    ui.separator();
                    ui.label(RichText::new(title).small().color(theme.ui.text_muted));
                    for name in names {
                        pick(ui, name);
                    }
                }
            });
    })
    .response
    .on_hover_text(tr().compare_pick_ref());
    submit
}
