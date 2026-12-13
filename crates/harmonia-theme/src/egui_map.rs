//! Mappatura dei token su `egui::Style` e accesso al tema attivo dai widget.

use std::sync::{Arc, OnceLock};

use egui::{FontFamily, FontId, Id, Stroke, Style, TextStyle, Vec2, Visuals};

use crate::model::{Density, Theme, ThemeKind};
use crate::set::ThemeSet;

/// Costruisce lo stile egui di un tema partendo da `base` (che fornisce i valori non tematizzabili).
pub fn style_for(theme: &Theme, base: &Style) -> Style {
    let ui = &theme.ui;
    let mut style = base.clone();

    let mut v = match theme.kind {
        ThemeKind::Dark => Visuals::dark(),
        ThemeKind::Light => Visuals::light(),
    };
    v.override_text_color = None;
    v.weak_text_color = Some(ui.text_muted);
    v.hyperlink_color = ui.link;
    v.panel_fill = ui.window_bg;
    v.window_fill = ui.panel_bg;
    v.window_stroke = Stroke::new(1.0, ui.border);
    v.faint_bg_color = ui.surface_bg;
    v.extreme_bg_color = ui.extreme_bg;
    v.text_edit_bg_color = Some(ui.extreme_bg);
    v.code_bg_color = ui.code_bg;
    v.warn_fg_color = ui.warning;
    v.error_fg_color = ui.error;
    v.selection.bg_fill = ui.selection_bg;
    v.selection.stroke = Stroke::new(1.0, ui.text_strong);
    v.text_cursor.stroke = Stroke::new(2.0, ui.accent);

    let w = &mut v.widgets;
    w.noninteractive.bg_fill = ui.panel_bg;
    w.noninteractive.weak_bg_fill = ui.panel_bg;
    w.noninteractive.bg_stroke = Stroke::new(1.0, ui.border);
    w.noninteractive.fg_stroke = Stroke::new(1.0, ui.text);

    w.inactive.bg_fill = ui.surface_bg;
    w.inactive.weak_bg_fill = ui.surface_bg;
    w.inactive.bg_stroke = Stroke::NONE;
    w.inactive.fg_stroke = Stroke::new(1.0, ui.text);

    w.hovered.bg_fill = ui.surface_hover_bg;
    w.hovered.weak_bg_fill = ui.surface_hover_bg;
    w.hovered.bg_stroke = Stroke::new(1.0, ui.border);
    w.hovered.fg_stroke = Stroke::new(1.5, ui.text_strong);

    w.active.bg_fill = ui.surface_active_bg;
    w.active.weak_bg_fill = ui.surface_active_bg;
    w.active.bg_stroke = Stroke::new(1.0, ui.accent);
    w.active.fg_stroke = Stroke::new(2.0, ui.text_strong);

    w.open.bg_fill = ui.surface_active_bg;
    w.open.weak_bg_fill = ui.surface_active_bg;
    w.open.bg_stroke = Stroke::new(1.0, ui.border);
    w.open.fg_stroke = Stroke::new(1.0, ui.text);

    let shape = &theme.shape;
    w.noninteractive.corner_radius = shape.radius.into();
    for control in [&mut w.inactive, &mut w.hovered, &mut w.active, &mut w.open] {
        control.corner_radius = shape.control_radius.into();
    }
    v.window_corner_radius = shape.window_radius.into();
    v.menu_corner_radius = shape.window_radius.into();
    style.visuals = v;

    // Tipografia. I font (ui_font/mono_font) si installano in `harmonia-ui` (`fonts::build`).
    let size = theme.typography.size;
    style.text_styles = [
        (
            TextStyle::Small,
            FontId::new(size * 0.8, FontFamily::Proportional),
        ),
        (TextStyle::Body, FontId::new(size, FontFamily::Proportional)),
        (TextStyle::Button, FontId::new(size, FontFamily::Proportional)),
        (
            TextStyle::Heading,
            FontId::new(size * 1.4, FontFamily::Proportional),
        ),
        (TextStyle::Monospace, FontId::new(size, FontFamily::Monospace)),
    ]
    .into();

    // Densità: altezza delle righe interattive e spaziature.
    let row = size * theme.typography.line_height;
    let (pad, gap, extra) = match theme.typography.density {
        Density::Compact => (Vec2::new(4.0, 1.0), Vec2::new(6.0, 2.0), 2.0),
        Density::Normal => (Vec2::new(6.0, 2.0), Vec2::new(8.0, 4.0), 4.0),
        Density::Comfortable => (Vec2::new(8.0, 4.0), Vec2::new(10.0, 6.0), 8.0),
    };
    style.spacing.button_padding = pad;
    style.spacing.item_spacing = gap;
    style.spacing.interact_size.y = row + extra;
    style
}

#[derive(Clone)]
struct Installed {
    light: Arc<Theme>,
    dark: Arc<Theme>,
}

fn installed_id() -> Id {
    Id::unique("harmonia-theme::installed")
}

/// Installa i temi per le due modalità di egui e la preferenza (sistema / chiaro / scuro).
/// egui sceglie da solo lo stile giusto quando il sistema cambia modalità.
pub fn install(ctx: &egui::Context, light: Arc<Theme>, dark: Arc<Theme>, preference: egui::ThemePreference) {
    let base = Style::default();
    ctx.set_style_of(egui::Theme::Light, style_for(&light, &base));
    ctx.set_style_of(egui::Theme::Dark, style_for(&dark, &base));
    ctx.data_mut(|d| d.insert_temp(installed_id(), Installed { light, dark }));
    ctx.set_theme(preference);
}

/// Tema attivo in questo momento. I widget leggono **solo** da qui colori, tipografia e raggi.
pub fn current(ctx: &egui::Context) -> Arc<Theme> {
    let installed = ctx.data(|d| d.get_temp::<Installed>(installed_id()));
    match (installed, ctx.theme()) {
        (Some(i), egui::Theme::Light) => i.light,
        (Some(i), egui::Theme::Dark) => i.dark,
        (None, _) => fallback(),
    }
}

/// Tema base scuro, usato solo se nessun tema è stato installato.
fn fallback() -> Arc<Theme> {
    static FALLBACK: OnceLock<Arc<Theme>> = OnceLock::new();
    FALLBACK
        .get_or_init(|| ThemeSet::builtin().resolve(crate::BASE_DARK, ThemeKind::Dark).0)
        .clone()
}
