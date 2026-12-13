//! Report di un'operazione di massa (fetch, pull, push…). Una riga per repo con esito, motivo o errore e durata.

use harmonia_i18n::tr;
use std::path::PathBuf;
use std::sync::Arc;

use egui::RichText;
use harmonia_theme::Theme;
use harmonia_workspace::bulk::RepoOp;
use harmonia_workspace::{Bulk, ItemState, JobRunner, Outcome, RepoEntry};

use crate::failure_view::{FailureWindow, details_button, output_button};
use crate::toast::Kind;

#[derive(Debug)]
pub struct BulkRun {
    bulk: Bulk<String>,
    applied: Vec<bool>,
    pub visible: bool,
    /// Un solo repo: niente report all'avvio, l'esito arriva come notifica (il report si apre solo se fallisce).
    single: bool,
    /// Esito finale già consegnato (notifica o apertura del report).
    notified: bool,
    details: Option<FailureWindow>,
}

impl BulkRun {
    /// Avvia `op` su ogni repo. Le operazioni di rete scrivono i ref: vanno eseguite come job esclusivi.
    pub fn start(
        runner: &JobRunner,
        label: String,
        repos: Vec<RepoEntry>,
        exclusive: bool,
        op: Arc<RepoOp<String>>,
        ctx: &egui::Context,
    ) -> Self {
        let n = repos.len();
        let ctx = ctx.clone();
        let bulk = Bulk::start(
            runner,
            label,
            repos,
            exclusive,
            op,
            Arc::new(move || ctx.request_repaint()),
        );
        Self {
            bulk,
            applied: vec![false; n],
            visible: n != 1,
            single: n == 1,
            notified: false,
            details: None,
        }
    }

    /// Report di un'operazione su un solo repo già fallita altrove (scritture della working copy e del repo):
    /// si apre subito, con l'errore e i comandi `git` falliti. Lo stato del repo lo ricarica chi l'ha eseguita.
    pub fn failed(
        label: String,
        repo: RepoEntry,
        error: String,
        failures: Vec<Arc<harmonia_git::failures::CommandFailure>>,
        elapsed: std::time::Duration,
    ) -> Self {
        Self {
            bulk: Bulk::completed(label, repo, Outcome::Failed(error), failures, elapsed),
            applied: vec![true],
            visible: true,
            single: true,
            notified: true,
            details: None,
        }
    }

    /// Una volta sola, a operazione finita: la notifica da mostrare per un'operazione su un solo repo.
    /// Se è fallita, o ha un output su più righe, apre il report (il testo completo sta lì) e non restituisce niente.
    pub fn take_notice(&mut self) -> Option<(Kind, String, String)> {
        if self.notified || !self.single || !self.bulk.is_finished() {
            return None;
        }
        self.notified = true;
        let (kind, label, detail) = self.bulk.with(|s| {
            let detail = match s.items.first().map(|i| &i.state) {
                Some(ItemState::Done(Outcome::Ok(text))) => (Kind::Success, text.clone()),
                Some(ItemState::Done(Outcome::Skipped(why))) => (Kind::Warning, why.clone()),
                _ => (Kind::Error, String::new()),
            };
            (detail.0, s.label.clone(), detail.1)
        });
        // Anche l'output di un comando, su più righe, si legge nel report e non in una notifica.
        if kind == Kind::Error || detail.trim().lines().nth(1).is_some() {
            self.visible = true;
            return None;
        }
        Some((kind, label, detail))
    }

    /// Primo errore di un report aperto (non ancora chiuso dall'utente): da mostrare altrove se un altro report ne
    /// prende il posto.
    pub fn unread_error(&self) -> Option<(String, String)> {
        if !self.visible {
            return None;
        }
        self.bulk.with(|s| {
            s.items.iter().find_map(|i| match &i.state {
                ItemState::Done(Outcome::Failed(e)) => {
                    Some((s.label.clone(), format!("{}: {e}", i.repo.name())))
                }
                _ => None,
            })
        })
    }

    /// Il testo va nella status bar mentre l'operazione gira, e dopo solo se serve a riaprire un report
    /// (operazioni di massa o fallite) che non è già aperto.
    pub fn in_status_bar(&self) -> bool {
        if self.is_running() {
            return true;
        }
        let failed = self.bulk.with(|s| s.counts().failed) > 0;
        !self.visible && (!self.single || failed)
    }

    /// Repo che hanno appena terminato (con qualsiasi esito): il loro stato va riletto.
    pub fn take_completed(&mut self) -> Vec<PathBuf> {
        let applied = &mut self.applied;
        self.bulk.with(|s| {
            s.items
                .iter()
                .enumerate()
                .filter_map(|(i, item)| match (&item.state, applied[i]) {
                    (ItemState::Done(_), false) => {
                        applied[i] = true;
                        Some(item.repo.path.clone())
                    }
                    _ => None,
                })
                .collect()
        })
    }

    pub fn is_running(&self) -> bool {
        !self.bulk.is_finished()
    }

    pub fn cancel(&self) {
        self.bulk.cancel();
    }

    /// Testo breve per la status bar.
    pub fn status_text(&self) -> String {
        self.bulk.with(|s| {
            let c = s.counts();
            let mut text = format!("{} {}/{}", s.label, c.done, c.total);
            if c.failed > 0 {
                text.push_str(&format!(" · {}", tr().n_errors(c.failed)));
            }
            match s.finished {
                Some(d) => text.push_str(&tr().report_finished_in(d.as_secs_f32())),
                None => text.push('…'),
            }
            text
        })
    }

    pub fn show(&mut self, ui: &mut egui::Ui, theme: &Theme) {
        let muted = theme.ui.text_muted;
        let running = self.is_running();
        ui.horizontal(|ui| {
            // Il nome di un'operazione può contenere un comando intero: il pulsante accanto deve restare in vista.
            crate::layout::truncated_label(
                ui,
                RichText::new(self.status_text())
                    .strong()
                    .color(theme.ui.text_strong),
                theme.typography.size * 9.0,
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if running {
                    if ui.button(tr().cancel()).clicked() {
                        self.cancel();
                    }
                } else if ui.button(tr().report_close()).clicked() {
                    self.visible = false;
                }
            });
        });
        ui.separator();
        let row_h = ui.spacing().interact_size.y;
        let mut details = None;
        self.bulk.with(|s| {
            egui_extras::TableBuilder::new(ui)
                .id_salt("bulk_report")
                .striped(true)
                .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                .column(egui_extras::Column::initial(200.0).at_least(100.0).clip(true))
                .column(egui_extras::Column::exact(80.0))
                .column(egui_extras::Column::remainder().clip(true))
                .column(egui_extras::Column::exact(60.0))
                .body(|body| {
                    body.rows(row_h, s.items.len(), |mut row| {
                        let item = &s.items[row.index()];
                        let (tag, color, detail, tooltip) = match &item.state {
                            ItemState::Queued => (tr().report_queued(), muted, String::new(), None),
                            ItemState::Running(p) => {
                                let msg = p.as_ref().map_or(String::new(), |p| p.message.clone());
                                (tr().report_running(), theme.ui.accent, msg, None)
                            }
                            ItemState::Done(Outcome::Ok(text)) => {
                                let last = text.trim_end().lines().last().unwrap_or_default();
                                ("OK", theme.status.ok, last.to_owned(), None)
                            }
                            ItemState::Done(Outcome::Skipped(why)) => {
                                (tr().report_skipped(), theme.ui.warning, why.clone(), None)
                            }
                            ItemState::Done(Outcome::Failed(e)) => {
                                let last = e.lines().last().unwrap_or_default().to_owned();
                                (tr().report_error(), theme.ui.error, last, Some(e.clone()))
                            }
                        };
                        row.col(|ui| {
                            ui.label(RichText::new(item.repo.name()).color(theme.ui.text))
                                .on_hover_text(item.repo.path.display().to_string());
                        });
                        row.col(|ui| {
                            ui.label(RichText::new(tag).small().strong().color(color));
                        });
                        row.col(|ui| {
                            let what = || format!("{} · {}", s.label, item.repo.name());
                            let window = match &item.state {
                                ItemState::Done(Outcome::Failed(e)) => {
                                    details_button(ui, &what(), e, &item.failures)
                                }
                                ItemState::Done(Outcome::Ok(text)) => output_button(ui, &what(), text),
                                _ => None,
                            };
                            if window.is_some() {
                                details = window;
                            }
                            // Un tooltip solo: l'errore completo, se c'è, al posto di quello dei testi tagliati.
                            let label = ui.add(
                                egui::Label::new(RichText::new(detail).color(theme.ui.text))
                                    .truncate()
                                    .show_tooltip_when_elided(tooltip.is_none()),
                            );
                            if let Some(t) = tooltip {
                                label.on_hover_text(t);
                            }
                        });
                        row.col(|ui| {
                            let time = item
                                .elapsed
                                .map_or(String::new(), |d| format!("{:.1} s", d.as_secs_f32()));
                            ui.label(RichText::new(time).color(muted));
                        });
                    });
                });
        });
        if details.is_some() {
            self.details = details;
        }
        if let Some(window) = &mut self.details
            && !window.show(ui.ctx(), theme)
        {
            self.details = None;
        }
    }
}
