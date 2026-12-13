//! Scheda "Reflog": dove è stato HEAD e perché. Serve a ritrovare commit non più raggiungibili (dopo un reset,
//! un rebase o l'eliminazione di un branch).

use std::sync::Arc;

use egui::RichText;
use egui_extras::{Column, TableBuilder};
use harmonia_core::Oid;
use harmonia_core::repo::{ReflogEntry, RepoHandle};
use harmonia_git::GitBackend;
use harmonia_i18n::tr;
use harmonia_theme::Theme;

use crate::list_nav;
use crate::task::Task;

/// Voci lette: le più vecchie servono di rado e la lettura resta istantanea.
const LIMIT: usize = 500;

type Loaded = Result<Vec<ReflogEntry>, String>;

/// Accorcia gli SHA completi che git scrive nei messaggi del reflog (`moving to 0800a4e9b2e9…`).
pub fn short_shas(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut run = String::new();
    let flush = |run: &mut String, out: &mut String| {
        if run.len() >= 40 {
            out.push_str(&run[..8]);
        } else {
            out.push_str(run);
        }
        run.clear();
    };
    for c in text.chars() {
        if c.is_ascii_hexdigit() {
            run.push(c);
        } else {
            flush(&mut run, &mut out);
            out.push(c);
        }
    }
    flush(&mut run, &mut out);
    out
}

pub enum ReflogAction {
    NewBranch(Oid),
    Reset(Oid),
}

#[derive(Debug)]
pub struct ReflogView {
    backend: Arc<dyn GitBackend>,
    handle: RepoHandle,
    entries: Option<Loaded>,
    task: Option<Task<Loaded>>,
    selected: Option<usize>,
    /// Righe in vista nell'ultimo frame (navigazione con le frecce).
    view: list_nav::View,
}

impl ReflogView {
    pub fn open(backend: Arc<dyn GitBackend>, handle: RepoHandle, ctx: &egui::Context) -> Self {
        let mut view = Self {
            backend,
            handle,
            entries: None,
            task: None,
            selected: None,
            view: list_nav::View::default(),
        };
        view.reload(ctx);
        view
    }

    /// Rilegge il reflog (all'apertura e quando cambiano i riferimenti).
    pub fn reload(&mut self, ctx: &egui::Context) {
        let (backend, handle) = (Arc::clone(&self.backend), self.handle.clone());
        self.task = Some(Task::spawn("reflog", ctx, move || {
            backend.reflog(&handle, "HEAD", LIMIT).map_err(|e| e.to_string())
        }));
    }

    pub fn poll(&mut self) {
        if let Some(loaded) = self.task.as_ref().and_then(Task::take) {
            self.task = None;
            // La voce e non il commit: più voci possono portare allo stesso commit.
            self.selected = match (&loaded, self.selected_entry()) {
                (Ok(entries), Some(old)) => entries.iter().position(|e| e == old),
                _ => None,
            };
            self.entries = Some(loaded);
        }
    }

    fn selected_entry(&self) -> Option<&ReflogEntry> {
        match (&self.entries, self.selected) {
            (Some(Ok(entries)), Some(i)) => entries.get(i),
            _ => None,
        }
    }

    /// Commit della voce scelta, da mostrare nel pannello di dettaglio.
    pub fn selected_id(&self) -> Option<Oid> {
        self.selected_entry().map(|e| e.id)
    }

    pub fn show(&mut self, ui: &mut egui::Ui, theme: &Theme, busy: bool) -> Option<ReflogAction> {
        let muted = theme.ui.text_muted;
        ui.label(RichText::new(tr().reflog_intro()).small().color(muted));
        ui.add_space(4.0);
        let entries = match &self.entries {
            None => {
                ui.label(RichText::new(tr().reflog_loading()).color(muted));
                return None;
            }
            Some(Err(e)) => {
                ui.label(RichText::new(e.as_str()).color(theme.ui.error));
                return None;
            }
            Some(Ok(entries)) if entries.is_empty() => {
                ui.label(RichText::new(tr().reflog_empty()).color(muted));
                return None;
            }
            Some(Ok(entries)) => entries,
        };
        let mut action = None;
        let mut clicked = None;
        // Le etichette non devono prendere i clic, che vanno alla riga.
        let text = |ui: &mut egui::Ui, text: RichText| {
            ui.add(egui::Label::new(text).selectable(false).truncate());
        };
        let row_h = ui.spacing().interact_size.y;
        let pitch = row_h + ui.spacing().item_spacing.y;
        let mut scroll_to = None;
        if let Some(step) = list_nav::arrow(ui)
            && let Some(i) = step.target(self.selected, self.view, pitch, entries.len())
        {
            self.selected = Some(i);
            scroll_to = self.view.offset_to_show(i, pitch);
        }
        let mut table = TableBuilder::new(ui);
        if let Some(offset) = scroll_to {
            table = table.vertical_scroll_offset(offset);
        }
        let output = table
            .id_salt("reflog")
            .striped(true)
            .sense(egui::Sense::click())
            .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
            .column(Column::initial(150.0).at_least(90.0).clip(true))
            .column(Column::initial(150.0).at_least(80.0).clip(true))
            .column(Column::exact(80.0))
            .column(Column::remainder().clip(true))
            .header(row_h, |mut header| {
                for title in [
                    tr().reflog_when(),
                    tr().reflog_action(),
                    "SHA",
                    tr().reflog_message(),
                ] {
                    header.col(|ui| {
                        ui.label(RichText::new(title).small().color(muted));
                    });
                }
            })
            .body(|body| {
                body.rows(row_h, entries.len(), |mut row| {
                    let index = row.index();
                    let entry = &entries[index];
                    row.set_selected(self.selected == Some(index));
                    let detail = short_shas(entry.message.split_once(": ").map_or("", |(_, rest)| rest));
                    row.col(|ui| {
                        text(ui, RichText::new(tr().format_date_time(entry.time)).color(muted));
                    });
                    row.col(|ui| {
                        text(ui, RichText::new(entry.action()).color(theme.ui.text));
                    });
                    row.col(|ui| {
                        text(ui, RichText::new(entry.id.short(8)).monospace().color(muted));
                    });
                    row.col(|ui| {
                        text(ui, RichText::new(detail).color(theme.ui.text));
                    });
                    let response = row.response();
                    if response.clicked() {
                        clicked = Some(index);
                    }
                    response.context_menu(|ui| {
                        if ui
                            .add_enabled(!busy, egui::Button::new(tr().repo_new_branch_here()))
                            .on_disabled_hover_text(tr().wc_busy())
                            .clicked()
                        {
                            action = Some(ReflogAction::NewBranch(entry.id));
                            ui.close();
                        }
                        if ui
                            .add_enabled(!busy, egui::Button::new(tr().hist_reset_here()))
                            .on_disabled_hover_text(tr().wc_busy())
                            .on_hover_text(tr().help_reset())
                            .clicked()
                        {
                            action = Some(ReflogAction::Reset(entry.id));
                            ui.close();
                        }
                        if ui.button(tr().hist_copy_sha()).clicked() {
                            ui.ctx().copy_text(entry.id.to_string());
                            ui.close();
                        }
                    });
                });
            });
        self.view = list_nav::View::of(&output);
        if let Some(i) = clicked {
            list_nav::focus_main(ui.ctx());
            self.selected = (self.selected != Some(i)).then_some(i);
        }
        action
    }
}
