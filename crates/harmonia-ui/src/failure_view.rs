//! Testo completo di un esito (errore di un comando `git` fallito, output di un comando), aperto dal pulsante "Dettagli" nel report delle operazioni.

use std::sync::Arc;

use egui::RichText;
use harmonia_git::failures::{self, CommandFailure};
use harmonia_i18n::tr;
use harmonia_theme::Theme;

#[derive(Debug, Clone)]
pub struct FailureWindow {
    title: String,
    /// Comando e output completo, uno dopo l'altro se i comandi sono più di uno.
    text: String,
}

/// Pulsante "Dettagli" accanto all'errore `error`: al clic restituisce la finestra con l'errore completo dei
/// comandi `git` da cui viene, scelti tra `failures` (quelli falliti durante l'operazione). Non disegna nulla se
/// l'errore non viene da un comando git.
pub fn details_button(
    ui: &mut egui::Ui,
    what: &str,
    error: &str,
    failures: &[Arc<CommandFailure>],
) -> Option<FailureWindow> {
    let failures = failures::behind(error, failures);
    if failures.is_empty() {
        return None;
    }
    if ui
        .small_button(tr().fail_details())
        .on_hover_text(tr().fail_details_hint())
        .clicked()
    {
        let text = failures
            .iter()
            .map(|f| format!("$ {}\n{}", f.command, f.output.trim_end()))
            .collect::<Vec<_>>()
            .join("\n\n");
        return Some(FailureWindow {
            title: what.to_owned(),
            text,
        });
    }
    None
}

/// L'output non sta nella riga del report.
fn is_long(output: &str) -> bool {
    output.trim().lines().nth(1).is_some() || output.chars().nth(80).is_some()
}

/// Pulsante "Dettagli" accanto a un esito riuscito: al clic restituisce la finestra con l'output completo, da leggere e
/// copiare. Non disegna nulla se l'output sta nella riga.
pub fn output_button(ui: &mut egui::Ui, what: &str, output: &str) -> Option<FailureWindow> {
    let clicked = is_long(output)
        && ui
            .small_button(tr().fail_details())
            .on_hover_text(tr().fail_output_hint())
            .clicked();
    clicked.then(|| FailureWindow {
        title: what.to_owned(),
        text: output.trim_end().to_owned(),
    })
}

impl FailureWindow {
    /// Restituisce `false` quando la finestra va chiusa.
    pub fn show(&mut self, ctx: &egui::Context, theme: &Theme) -> bool {
        let mut open = true;
        egui::Window::new(self.title.as_str())
            .id(egui::Id::unique("failure-window"))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_width(720.0)
            .default_height(360.0)
            .max_height(ctx.content_rect().height() - 16.0)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(theme.ui.code_bg)
                    .stroke(egui::Stroke::new(1.0, theme.ui.border))
                    .inner_margin(egui::Margin::same(6))
                    .show(ui, |ui| {
                        egui::ScrollArea::both()
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&self.text).monospace().color(theme.ui.text),
                                    )
                                    .selectable(true)
                                    .extend(),
                                );
                            });
                    });
            });
        open
    }
}
