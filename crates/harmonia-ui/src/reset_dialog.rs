//! Finestra "Reset del branch qui": modalità (soft / mixed / hard) e conseguenze, calcolate una volta all'apertura.

use std::sync::Arc;

use egui::RichText;
use harmonia_core::Oid;
use harmonia_core::repo::{Divergence, RepoHandle, ResetMode};
use harmonia_git::GitBackend;
use harmonia_i18n::tr;
use harmonia_theme::Theme;

use crate::task::Task;

pub enum Response {
    None,
    Close,
    Start(Oid, ResetMode),
}

#[derive(Debug)]
pub struct ResetDialog {
    target: Oid,
    /// Branch corrente, o `None` con HEAD staccato.
    branch: Option<String>,
    mode: ResetMode,
    /// L'utente ha scelto la modalità: non la si cambia più da sola.
    mode_chosen: bool,
    /// Commit locali non ancora sull'upstream; `None` senza upstream.
    unpublished: Option<u32>,
    /// Da HEAD al commit scelto: `ahead` = commit che escono dal branch, `behind` = commit che entrano.
    divergence: Option<Divergence>,
    task: Option<Task<Option<Divergence>>>,
}

impl ResetDialog {
    pub fn new(
        target: Oid,
        branch: Option<String>,
        unpublished: Option<u32>,
        backend: &Arc<dyn GitBackend>,
        handle: &RepoHandle,
        ctx: &egui::Context,
    ) -> Self {
        let (backend, handle) = (Arc::clone(backend), handle.clone());
        let other = target.to_string();
        let task = Task::spawn("reset-count", ctx, move || {
            backend.divergence_between(&handle, "HEAD", &other)
        });
        Self {
            target,
            branch,
            mode: ResetMode::Mixed,
            mode_chosen: false,
            unpublished,
            divergence: None,
            task: Some(task),
        }
    }

    /// `dirty`: la working copy ha modifiche adesso (con hard vanno perse). Si passa a ogni frame: possono comparire
    /// a finestra aperta.
    pub fn show(&mut self, ctx: &egui::Context, theme: &Theme, busy: bool, dirty: bool) -> Response {
        if let Some(d) = self.task.as_ref().and_then(Task::take) {
            self.task = None;
            self.divergence = d;
        }
        // Il branch solo avanza (recupero dal reflog) e non ci sono modifiche: con hard i file seguono il branch e non
        // si perde niente; con mixed i file dei commit recuperati risulterebbero cancellati.
        if !self.mode_chosen {
            let only_advances = self.divergence.is_some_and(|d| d.ahead == 0 && d.behind > 0);
            self.mode = if only_advances && !dirty {
                ResetMode::Hard
            } else {
                ResetMode::Mixed
            };
        }
        let mut response = Response::None;
        let muted = theme.ui.text_muted;
        let modal = egui::Modal::new(egui::Id::unique("reset-dialog")).show(ctx, |ui| {
            ui.set_width(480.0);
            let short = self.target.short(8);
            ui.heading(match &self.branch {
                Some(b) => tr().reset_title(b, &short),
                None => tr().reset_title_detached(&short),
            });
            ui.add_space(4.0);
            for (mode, label, help) in [
                (ResetMode::Soft, "Soft", tr().reset_soft_help()),
                (ResetMode::Mixed, "Mixed", tr().reset_mixed_help()),
                (ResetMode::Hard, "Hard", tr().reset_hard_help()),
            ] {
                // Anche il clic sulla modalità già attiva è una scelta: da lì in poi non si cambia più da sola.
                if ui.radio_value(&mut self.mode, mode, label).clicked() {
                    self.mode_chosen = true;
                }
                ui.indent(label, |ui| {
                    ui.label(RichText::new(help).small().color(muted));
                });
            }
            ui.add_space(6.0);
            match self.divergence {
                Some(d) => {
                    if d.ahead > 0 {
                        ui.label(tr().reset_leaving(d.ahead as usize));
                    }
                    if d.behind > 0 {
                        ui.label(tr().reset_entering(d.behind as usize));
                    }
                    if let Some(unpublished) = self.unpublished
                        && d.ahead > unpublished
                    {
                        ui.label(
                            RichText::new(tr().reset_published((d.ahead - unpublished) as usize))
                                .color(theme.ui.warning),
                        );
                    }
                }
                None if self.task.is_some() => {
                    ui.label(RichText::new(tr().net_counting()).small().color(muted));
                }
                None => {}
            }
            if self.mode == ResetMode::Hard && dirty {
                ui.label(
                    RichText::new(tr().reset_hard_dirty())
                        .strong()
                        .color(theme.ui.warning),
                );
            }
            ui.label(RichText::new(tr().reset_reflog_note()).small().color(muted));
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(!busy, egui::Button::new("Reset"))
                    .on_disabled_hover_text(tr().wc_busy())
                    .clicked()
                {
                    response = Response::Start(self.target, self.mode);
                }
                if ui.button(tr().cancel()).clicked() {
                    response = Response::Close;
                }
            });
        });
        if modal.should_close() && matches!(response, Response::None) {
            response = Response::Close;
        }
        response
    }
}
