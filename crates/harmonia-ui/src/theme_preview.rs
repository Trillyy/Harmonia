//! Schermata campione con i token di dominio del tema attivo (stato, ref, diff, lane del grafo).
//! È l'anteprima live dell'editor di temi.

use egui::{Frame, Margin, RichText, Sense, Stroke, Vec2};
use harmonia_i18n::tr;
use harmonia_theme::Theme;

pub fn show(ui: &mut egui::Ui, theme: &Theme) {
    let t = &theme.ui;
    Frame::new()
        .fill(t.panel_bg)
        .stroke(Stroke::new(1.0, t.border))
        .corner_radius(theme.shape.window_radius)
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            ui.label(
                RichText::new(tr().theme_preview_title())
                    .strong()
                    .color(t.text_strong),
            );
            ui.add_space(6.0);

            ui.horizontal(|ui| {
                let s = &theme.status;
                for (text, color) in [
                    ("clean", s.ok),
                    ("* dirty", s.dirty),
                    ("↑2", s.ahead),
                    ("↓3", s.behind),
                    ("conflict", s.conflict),
                ] {
                    ui.label(RichText::new(text).monospace().color(color).strong());
                }
            });

            ui.horizontal(|ui| {
                let r = &theme.refs;
                for (text, color) in [
                    ("HEAD", r.head),
                    ("main", r.local_branch),
                    ("origin/main", r.remote_branch),
                    ("v1.0.0", r.tag),
                    ("stash", r.stash),
                ] {
                    Frame::new()
                        .stroke(Stroke::new(1.0, color))
                        .corner_radius(theme.shape.radius)
                        .inner_margin(Margin::symmetric(5, 1))
                        .show(ui, |ui| ui.label(RichText::new(text).color(color).small()));
                }
            });

            ui.add_space(6.0);
            let d = &theme.diff.colors;
            for (prefix, text, fg, bg) in [
                (" ", "fn main() {", t.text, t.code_bg),
                ("-", "    println!(\"hello\");", d.removed_fg, d.removed_bg),
                ("+", "    println!(\"hello, harmonia\");", d.added_fg, d.added_bg),
                (" ", "}", t.text, t.code_bg),
            ] {
                Frame::new()
                    .fill(bg)
                    .inner_margin(Margin::symmetric(6, 0))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(RichText::new(format!("{prefix} {text}")).monospace().color(fg));
                    });
            }

            ui.add_space(8.0);
            let lanes = &theme.graph.lanes;
            let spacing = 18.0;
            #[allow(clippy::cast_precision_loss)]
            let width = spacing * lanes.len() as f32;
            let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 40.0), Sense::hover());
            let painter = ui.painter_at(rect);
            for (i, &color) in lanes.iter().enumerate() {
                #[allow(clippy::cast_precision_loss)]
                let x = rect.left() + spacing * (i as f32 + 0.5);
                painter.line_segment(
                    [egui::pos2(x, rect.top()), egui::pos2(x, rect.bottom())],
                    Stroke::new(2.0, color),
                );
                let radius = if i == 0 { 6.0 } else { 4.5 };
                let stroke = if i == 0 {
                    Stroke::new(2.0, theme.graph.head)
                } else {
                    Stroke::NONE
                };
                painter.circle(egui::pos2(x, rect.center().y), radius, color, stroke);
            }
        });
}
