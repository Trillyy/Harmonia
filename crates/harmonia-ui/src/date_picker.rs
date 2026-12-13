//! Scelta di una data: un bottone con la data che apre un calendario mensile.
//!
//! Le date sono giorni contati dal 1° gennaio 1970, nell'ora locale come le date dei commit mostrate nell'app.
//! Niente dipendenze esterne: i calcoli di calendario sono in `harmonia_i18n`.

use crate::widgets::small_label;
use egui::RichText;
use harmonia_i18n::{civil_from_days, days_from_civil, tr};
use harmonia_theme::Theme;

/// Giorno di oggi, nell'ora locale.
pub fn today() -> i64 {
    harmonia_i18n::local_day(crate::dashboard_view::now_unix())
}

/// Bottone con la data `day`; al clic apre il calendario. Restituisce `true` se la data è cambiata.
pub fn date_picker(ui: &mut egui::Ui, theme: &Theme, id_salt: &str, day: &mut i64) -> bool {
    let button = ui.button(tr().civil_date(*day * 86_400));
    // Mese mostrato nel calendario (anno, mese), separato dalla data scelta: si sfoglia senza cambiarla.
    let shown_id = ui.make_persistent_id(("date-picker-month", id_salt));
    if button.clicked() {
        let (y, m, _) = civil_from_days(*day);
        ui.data_mut(|d| d.insert_temp(shown_id, (y, m)));
    }
    let mut changed = false;
    egui::Popup::from_toggle_button_response(&button)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            let (mut year, mut month) =
                ui.data(|d| d.get_temp::<(i64, u32)>(shown_id))
                    .unwrap_or_else(|| {
                        let (y, m, _) = civil_from_days(*day);
                        (y, m)
                    });
            ui.horizontal(|ui| {
                if ui
                    .small_button(crate::icons::Icon::Previous.rich())
                    .on_hover_text(tr().date_prev_month())
                    .clicked()
                {
                    (year, month) = if month == 1 {
                        (year - 1, 12)
                    } else {
                        (year, month - 1)
                    };
                }
                ui.label(RichText::new(tr().month_year(year, month)).strong());
                if ui
                    .small_button(crate::icons::Icon::Next.rich())
                    .on_hover_text(tr().date_next_month())
                    .clicked()
                {
                    (year, month) = if month == 12 {
                        (year + 1, 1)
                    } else {
                        (year, month + 1)
                    };
                }
            });
            ui.data_mut(|d| d.insert_temp(shown_id, (year, month)));

            let first = days_from_civil(year, month, 1);
            let next = if month == 12 {
                days_from_civil(year + 1, 1, 1)
            } else {
                days_from_civil(year, month + 1, 1)
            };
            // 1970-01-01 era giovedì: lunedì = 0.
            let lead = (first + 3).rem_euclid(7);
            let today = today();
            egui::Grid::new(("date-picker-grid", id_salt))
                .spacing([2.0, 2.0])
                .show(ui, |ui| {
                    for name in tr().weekdays_short() {
                        small_label(ui, name, theme.ui.text_muted);
                    }
                    ui.end_row();
                    for _ in 0..lead {
                        ui.label("");
                    }
                    for (i, d) in (first..next).enumerate() {
                        let (_, _, n) = civil_from_days(d);
                        let mut text = RichText::new(format!("{n:>2}")).monospace();
                        if d == today {
                            text = text.strong().color(theme.ui.accent);
                        }
                        if ui.selectable_label(d == *day, text).clicked() {
                            *day = d;
                            changed = true;
                            ui.close();
                        }
                        #[allow(clippy::cast_possible_wrap)]
                        if (lead + i as i64 + 1) % 7 == 0 {
                            ui.end_row();
                        }
                    }
                });
            ui.separator();
            if ui.small_button(tr().date_today()).clicked() {
                changed = *day != today;
                *day = today;
                ui.close();
            }
        });
    changed
}
