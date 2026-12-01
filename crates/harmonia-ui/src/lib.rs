//! Applicazione egui di Harmonia.
//!
//! Regole (PLAN.md §2.3, §4.2): i widget leggono colori e tipografia solo da `harmonia_theme::current`; la UI non
//! fa I/O sul percorso di rendering (fa eccezione, solo in M0, la rilettura dei temi su evento del watcher).

mod theme_preview;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use egui::{Frame, Margin, RichText};
use harmonia_store::{AppDirs, Settings, ThemeMode};
use harmonia_theme::{Diagnostic, Level, ThemeKind, ThemeSet};
use harmonia_watch::DirWatcher;

/// Opzioni di avvio passate dal binario.
#[derive(Debug, Clone)]
pub struct LaunchOptions {
    /// Istante di avvio del processo, per misurare il tempo fino al primo frame.
    pub started: Instant,
    /// Chiude la finestra dopo il primo frame (misura del tempo di avvio).
    pub exit_after_first_frame: bool,
}

#[derive(Debug)]
pub struct HarmoniaApp {
    dirs: AppDirs,
    settings: Settings,
    themes: ThemeSet,
    /// Impostato dal watcher della cartella temi; letto in `logic`.
    themes_changed: Arc<AtomicBool>,
    _themes_watcher: Option<DirWatcher>,
    launch: LaunchOptions,
    frames: u64,
}

impl HarmoniaApp {
    pub fn new(cc: &eframe::CreationContext<'_>, dirs: AppDirs, launch: LaunchOptions) -> Self {
        let settings = Settings::load_or_default(&dirs.settings_file());
        let themes = ThemeSet::with_user_dir(&dirs.themes());
        log_diagnostics(themes.load_diagnostics());

        let themes_changed = Arc::new(AtomicBool::new(false));
        let watcher = {
            let flag = Arc::clone(&themes_changed);
            let ctx = cc.egui_ctx.clone();
            DirWatcher::new(&dirs.themes(), false, Duration::from_millis(150), move |paths| {
                tracing::debug!(?paths, "cartella temi modificata");
                flag.store(true, Ordering::Release);
                ctx.request_repaint();
            })
            .inspect_err(|error| tracing::warn!(%error, "hot-reload dei temi non disponibile"))
            .ok()
        };

        let app = Self {
            dirs,
            settings,
            themes,
            themes_changed,
            _themes_watcher: watcher,
            launch,
            frames: 0,
        };
        app.apply_theme(&cc.egui_ctx);
        app
    }

    fn apply_theme(&self, ctx: &egui::Context) {
        let a = &self.settings.appearance;
        let (light, mut diags) = self.themes.resolve(&a.light_theme, ThemeKind::Light);
        let (dark, dark_diags) = self.themes.resolve(&a.dark_theme, ThemeKind::Dark);
        diags.extend(dark_diags);
        log_diagnostics(&diags);
        let preference = match a.mode {
            ThemeMode::System => egui::ThemePreference::System,
            ThemeMode::Light => egui::ThemePreference::Light,
            ThemeMode::Dark => egui::ThemePreference::Dark,
        };
        harmonia_theme::install(ctx, light, dark, preference);
    }

    fn reload_themes(&mut self, ctx: &egui::Context) {
        let started = Instant::now();
        self.themes = ThemeSet::with_user_dir(&self.dirs.themes());
        log_diagnostics(self.themes.load_diagnostics());
        self.apply_theme(ctx);
        tracing::info!(elapsed = ?started.elapsed(), "temi ricaricati");
    }

    fn save_settings(&self) {
        if let Err(error) = self.settings.save(&self.dirs.settings_file()) {
            tracing::error!(%error, "salvataggio impostazioni fallito");
        }
    }

    fn toolbar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            for label in ["Fetch", "Pull", "Push", "Branch", "Stash"] {
                ui.add_enabled(false, egui::Button::new(label));
            }
            ui.separator();
            ui.add_enabled(false, egui::Button::new("Bulk ops…"));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                self.appearance_menu(ui);
            });
        });
    }

    fn appearance_menu(&mut self, ui: &mut egui::Ui) {
        let before = self.settings.appearance.clone();
        ui.menu_button("Aspetto", |ui| {
            let a = &mut self.settings.appearance;
            ui.label(RichText::new("Modalità").strong());
            ui.radio_value(&mut a.mode, ThemeMode::System, "Segui il sistema");
            ui.radio_value(&mut a.mode, ThemeMode::Light, "Chiaro");
            ui.radio_value(&mut a.mode, ThemeMode::Dark, "Scuro");
            ui.separator();
            theme_combo(
                ui,
                "Tema chiaro",
                &self.themes,
                ThemeKind::Light,
                &mut a.light_theme,
            );
            theme_combo(ui, "Tema scuro", &self.themes, ThemeKind::Dark, &mut a.dark_theme);
            ui.separator();
            if ui.button("Apri cartella temi").clicked() {
                open_in_file_manager(&self.dirs.themes());
                ui.close();
            }
        });
        if self.settings.appearance != before {
            self.apply_theme(ui.ctx());
            self.save_settings();
        }
    }
}

fn theme_combo(ui: &mut egui::Ui, label: &str, themes: &ThemeSet, kind: ThemeKind, selected: &mut String) {
    let selected_name = themes
        .get(selected)
        .map_or(selected.as_str(), |s| s.name.as_str())
        .to_owned();
    ui.horizontal(|ui| {
        ui.label(label);
        egui::ComboBox::from_id_salt(label)
            .selected_text(selected_name)
            .show_ui(ui, |ui| {
                for source in themes.iter().filter(|s| themes.kind_of(&s.id) == Some(kind)) {
                    ui.selectable_value(selected, source.id.clone(), &source.name);
                }
            });
    });
}

fn open_in_file_manager(path: &std::path::Path) {
    let program = if cfg!(windows) {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    if let Err(error) = std::process::Command::new(program).arg(path).spawn() {
        tracing::warn!(%error, path = %path.display(), "impossibile aprire la cartella");
    }
}

fn log_diagnostics(diags: &[Diagnostic]) {
    for d in diags {
        match d.level {
            Level::Warning => tracing::warn!("{d}"),
            Level::Error => tracing::error!("{d}"),
        }
    }
}

impl eframe::App for HarmoniaApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.themes_changed.swap(false, Ordering::AcqRel) {
            self.reload_themes(ctx);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let theme = harmonia_theme::current(ui.ctx());
        let tokens = &theme.ui;
        let panel_frame = Frame::new()
            .fill(tokens.panel_bg)
            .inner_margin(Margin::symmetric(8, 6));

        egui::Panel::top("toolbar")
            .frame(panel_frame)
            .show(ui, |ui| self.toolbar(ui));

        egui::Panel::bottom("status_bar")
            .frame(panel_frame)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Nessun job in corso")
                            .color(tokens.text_muted)
                            .small(),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!("Tema: {}", theme.name))
                                .color(tokens.text_muted)
                                .small(),
                        );
                    });
                });
            });

        egui::Panel::left("sidebar")
            .frame(panel_frame)
            .resizable(true)
            .default_size(220.0)
            .size_range(160.0..=480.0)
            .show(ui, |ui| {
                ui.label(
                    RichText::new("WORKSPACES")
                        .color(tokens.text_muted)
                        .small()
                        .strong(),
                );
                ui.add_space(4.0);
                ui.label(RichText::new("Nessun workspace").color(tokens.text_muted));
                ui.add_space(12.0);
                for section in ["BRANCHES", "REMOTES", "TAGS", "STASH"] {
                    ui.label(RichText::new(section).color(tokens.text_muted).small().strong());
                    ui.add_space(8.0);
                }
            });

        egui::CentralPanel::default()
            .frame(Frame::new().fill(tokens.window_bg).inner_margin(Margin::same(16)))
            .show(ui, |ui| {
                ui.heading("Harmonia");
                ui.label(RichText::new("Client Git multi-repository — M0").color(tokens.text_muted));
                ui.add_space(16.0);
                theme_preview::show(ui, &theme);
            });

        self.frames += 1;
        if self.frames == 1 {
            tracing::info!(elapsed = ?self.launch.started.elapsed(), "primo frame");
            if self.launch.exit_after_first_frame {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }
}
