//! Report di un'operazione di massa (per ora: fetch). Una riga per repo con esito, motivo o errore e durata.

use std::path::PathBuf;
use std::sync::Arc;

use egui::RichText;
use harmonia_core::repo::FetchSummary;
use harmonia_git::GitBackend;
use harmonia_theme::Theme;
use harmonia_workspace::ops::fetch_op;
use harmonia_workspace::{Bulk, ItemState, JobRunner, Outcome, RepoEntry};

#[derive(Debug)]
pub struct FetchRun {
    bulk: Bulk<FetchSummary>,
    applied: Vec<bool>,
    pub visible: bool,
}

impl FetchRun {
    pub fn start(
        runner: &JobRunner,
        backend: Arc<dyn GitBackend>,
        label: String,
        repos: Vec<RepoEntry>,
        ctx: &egui::Context,
    ) -> Self {
        let n = repos.len();
        let ctx = ctx.clone();
        // Esclusivo: il fetch scrive i ref; non deve sovrapporsi ad altre scritture sullo stesso repo.
        let bulk = Bulk::start(
            runner,
            label,
            repos,
            true,
            fetch_op(backend),
            Arc::new(move || ctx.request_repaint()),
        );
        Self {
            bulk,
            applied: vec![false; n],
            visible: true,
        }
    }

    /// Repo che hanno appena terminato con successo (da aggiornare in dashboard / vista repo).
    pub fn take_completed(&mut self) -> Vec<PathBuf> {
        let applied = &mut self.applied;
        self.bulk.with(|s| {
            s.items
                .iter()
                .enumerate()
                .filter_map(|(i, item)| match (&item.state, applied[i]) {
                    (ItemState::Done(o), false) => {
                        applied[i] = true;
                        matches!(o, Outcome::Ok(_)).then(|| item.repo.path.clone())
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
                text.push_str(&format!(
                    " · {}",
                    crate::dashboard_view::plural(c.failed, "errore", "errori")
                ));
            }
            match s.finished {
                Some(d) => text.push_str(&format!(" · finito in {:.1} s", d.as_secs_f32())),
                None => text.push('…'),
            }
            text
        })
    }

    pub fn show(&mut self, ui: &mut egui::Ui, theme: &Theme) {
        let muted = theme.ui.text_muted;
        let running = self.is_running();
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(self.status_text())
                    .strong()
                    .color(theme.ui.text_strong),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if running {
                    if ui.button("Annulla").clicked() {
                        self.cancel();
                    }
                } else if ui.button("Chiudi").clicked() {
                    self.visible = false;
                }
            });
        });
        ui.separator();
        let row_h = ui.spacing().interact_size.y;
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
                            ItemState::Queued => ("IN CODA", muted, String::new(), None),
                            ItemState::Running(p) => {
                                let msg = p.as_ref().map_or(String::new(), |p| p.message.clone());
                                ("IN CORSO", theme.ui.accent, msg, None)
                            }
                            ItemState::Done(Outcome::Ok(summary)) => {
                                ("OK", theme.status.ok, describe(summary), None)
                            }
                            ItemState::Done(Outcome::Skipped(why)) => {
                                ("SALTATO", theme.ui.warning, why.clone(), None)
                            }
                            ItemState::Done(Outcome::Failed(e)) => {
                                let last = e.lines().last().unwrap_or_default().to_owned();
                                ("ERRORE", theme.ui.error, last, Some(e.clone()))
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
                            let label = ui
                                .add(egui::Label::new(RichText::new(detail).color(theme.ui.text)).truncate());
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
    }
}

fn describe(s: &FetchSummary) -> String {
    if s.is_empty() {
        return "nessuna novità".into();
    }
    let mut parts = Vec::new();
    if s.new > 0 {
        parts.push(format!("{} nuovi", s.new));
    }
    if s.updated > 0 {
        parts.push(format!("{} aggiornati", s.updated));
    }
    if s.deleted > 0 {
        parts.push(format!("{} eliminati", s.deleted));
    }
    format!("branch remoti: {}", parts.join(", "))
}
