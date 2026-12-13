//! Finestra Impostazioni: sezioni a sinistra, contenuto a destra. Ogni modifica si applica e si salva subito
//! (le confronta l'app con le impostazioni di prima); solo l'identità git e il merge tool si salvano con un
//! pulsante, perché scrivono nella configurazione di git.

use std::sync::Arc;

use egui::RichText;
use harmonia_core::repo::{PullMode, RepoHandle};
use harmonia_git::{ConfigScope, GitBackend};
use harmonia_i18n::tr;
use harmonia_store::{AppDirs, IconSet, Settings, ThemeMode};
use harmonia_theme::{Theme, ThemeKind, ThemeSet};

use crate::browse::{self, Pick};
use crate::shortcut_window::ShortcutWindow;
use crate::task::Task;
use crate::text_menu::TextMenuExt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Section {
    #[default]
    General,
    Appearance,
    Git,
    Diff,
    Network,
    Bulk,
    Shortcuts,
    Advanced,
}

impl Section {
    const ALL: [Section; 8] = [
        Self::General,
        Self::Appearance,
        Self::Git,
        Self::Diff,
        Self::Network,
        Self::Bulk,
        Self::Shortcuts,
        Self::Advanced,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::General => tr().sec_general(),
            Self::Appearance => tr().sec_appearance(),
            Self::Git => tr().sec_git(),
            Self::Diff => tr().sec_diff(),
            Self::Network => tr().sec_network(),
            Self::Bulk => tr().sec_bulk(),
            Self::Shortcuts => tr().sec_shortcuts(),
            Self::Advanced => tr().sec_advanced(),
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "general" => Self::General,
            "appearance" => Self::Appearance,
            "git" => Self::Git,
            "diff" => Self::Diff,
            "network" => Self::Network,
            "bulk" => Self::Bulk,
            "shortcuts" => Self::Shortcuts,
            "advanced" => Self::Advanced,
            _ => return None,
        })
    }
}

/// Valori della configurazione di git modificabili nella sezione Git.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct GitConfig {
    global_name: String,
    global_email: String,
    local_name: String,
    local_email: String,
    merge_tool: String,
}

const KEYS: [(&str, ConfigScope); 5] = [
    ("user.name", ConfigScope::Global),
    ("user.email", ConfigScope::Global),
    ("user.name", ConfigScope::Local),
    ("user.email", ConfigScope::Local),
    ("merge.tool", ConfigScope::Global),
];

impl GitConfig {
    fn fields_mut(&mut self) -> [&mut String; 5] {
        [
            &mut self.global_name,
            &mut self.global_email,
            &mut self.local_name,
            &mut self.local_email,
            &mut self.merge_tool,
        ]
    }

    fn read(backend: &dyn GitBackend, repo: Option<&RepoHandle>) -> Result<Self, String> {
        let mut cfg = Self::default();
        for ((key, scope), field) in KEYS.iter().zip(cfg.fields_mut()) {
            if *scope == ConfigScope::Local && repo.is_none() {
                continue;
            }
            *field = backend
                .config_get(repo, *scope, key)
                .map_err(|e| e.to_string())?
                .unwrap_or_default();
        }
        Ok(cfg)
    }

    /// Valori appena letti, con sopra le modifiche non salvate ai campi globali (`edited` rispetto a `before`). Quelle
    /// ai campi del repo si perdono: la rilettura avviene quando il repo aperto è un altro.
    fn keeping_global_edits(&self, before: &Self, edited: &Self) -> Self {
        let (mut out, mut before, mut edited) = (self.clone(), before.clone(), edited.clone());
        let typed = before.fields_mut().into_iter().zip(edited.fields_mut());
        for (((_, scope), new), (old, typed)) in KEYS.iter().zip(out.fields_mut()).zip(typed) {
            if *scope == ConfigScope::Global && typed != old {
                new.clone_from(typed);
            }
        }
        out
    }

    /// Scrive solo le chiavi cambiate rispetto a `before`.
    fn write(
        &self,
        before: &Self,
        backend: &dyn GitBackend,
        repo: Option<&RepoHandle>,
    ) -> Result<(), String> {
        let (mut now, mut old) = (self.clone(), before.clone());
        for (((key, scope), new), prev) in KEYS.iter().zip(now.fields_mut()).zip(old.fields_mut()) {
            if new.trim() == prev.trim() || (*scope == ConfigScope::Local && repo.is_none()) {
                continue;
            }
            backend
                .config_set(repo, *scope, key, new.trim())
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}

#[derive(Debug, Default)]
struct GitState {
    loaded: Option<GitConfig>,
    edited: GitConfig,
    loading: Option<Task<Result<GitConfig, String>>>,
    saving: Option<Task<Result<GitConfig, String>>>,
    message: Option<(String, bool)>,
    /// Repo per cui sono stati letti i valori locali.
    repo: Option<std::path::PathBuf>,
}

/// Dati dell'app che la finestra mostra ma non possiede.
pub struct Env<'a> {
    /// Il workspace attivo ha un tema suo: quelli scelti qui non si vedono.
    pub theme_covered: bool,
    pub dirs: &'a AppDirs,
    pub themes: &'a ThemeSet,
    pub font_problems: &'a [String],
    pub backend: &'a Arc<dyn GitBackend>,
    /// Repository aperto, per l'identità locale.
    pub repo: Option<RepoHandle>,
}

/// Cosa l'app deve fare dopo il frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    OpenThemeEditor,
    CheckUpdates,
}

#[derive(Debug, Default)]
pub struct SettingsWindow {
    section: Section,
    shortcuts: ShortcutWindow,
    font_list: Option<Vec<String>>,
    git: GitState,
    confirm_reset: bool,
    /// Chiusura chiesta con la configurazione di git non salvata.
    confirm_close: bool,
}

impl SettingsWindow {
    pub fn new(section: Section) -> Self {
        Self {
            section,
            ..Self::default()
        }
    }

    fn window_id() -> egui::Id {
        egui::Id::unique("settings-window")
    }

    /// Porta davanti la finestra, se è coperta da un'altra.
    pub fn bring_to_front(ctx: &egui::Context) {
        ctx.move_to_top(egui::LayerId::new(egui::Order::Middle, Self::window_id()));
    }

    /// Identità o merge tool cambiati e non salvati. Le altre impostazioni si salvano subito.
    pub fn git_unsaved(&self) -> bool {
        self.git.saving.is_none() && self.git.loaded.as_ref().is_some_and(|l| *l != self.git.edited)
    }

    /// Conferma della chiusura con modifiche non salvate. `true` se va chiusa.
    fn confirm_close_dialog(&mut self, ctx: &egui::Context) -> bool {
        let mut discard = false;
        let modal = egui::Modal::new(egui::Id::unique("settings-close")).show(ctx, |ui| {
            ui.set_width(380.0);
            ui.heading(tr().confirm());
            ui.label(tr().set_git_unsaved());
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button(tr().te_close_without_saving()).clicked() {
                    discard = true;
                }
                if ui.button(tr().back()).clicked() {
                    self.confirm_close = false;
                }
            });
        });
        if modal.should_close() {
            self.confirm_close = false;
        }
        discard
    }

    /// In cattura di una scorciatoia: l'app non deve eseguire scorciatoie in questo frame.
    pub fn is_capturing(&self) -> bool {
        self.shortcuts.is_capturing()
    }

    /// Disegna la finestra. Restituisce `false` quando va chiusa.
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        theme: &Theme,
        settings: &mut Settings,
        env: &Env<'_>,
        events: &mut Vec<Event>,
    ) -> bool {
        self.poll_git(ctx, env);
        let mut open = true;
        // Mai più grande dello schermo (finestre piccole, zoom alto): il contenuto scorre.
        let screen = ctx.content_rect().size() - egui::vec2(16.0, 16.0);
        egui::Window::new(tr().settings_title())
            .id(Self::window_id())
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_size([760.0, 520.0])
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.content_rect().center())
            .min_size([600.0_f32.min(screen.x), 360.0_f32.min(screen.y)])
            .max_size(screen)
            .show(ctx, |ui| {
                ui.horizontal_top(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(170.0);
                        for s in Section::ALL {
                            if ui.selectable_label(self.section == s, s.label()).clicked() {
                                self.section = s;
                                self.confirm_reset = false;
                                self.shortcuts.cancel_capture();
                            }
                        }
                    });
                    ui.separator();
                    ui.vertical(|ui| {
                        egui::ScrollArea::vertical()
                            .id_salt(("settings-section", self.section.label()))
                            .auto_shrink([false, false])
                            .show(ui, |ui| self.section_ui(ui, theme, settings, env, events));
                    });
                });
            });
        if !open && self.git_unsaved() {
            self.confirm_close = true;
            // Dietro la domanda si vede che cosa non è salvato.
            self.section = Section::Git;
            self.shortcuts.cancel_capture();
            open = true;
        }
        if self.confirm_close && self.confirm_close_dialog(ctx) {
            open = false;
        }
        open
    }

    fn section_ui(
        &mut self,
        ui: &mut egui::Ui,
        theme: &Theme,
        settings: &mut Settings,
        env: &Env<'_>,
        events: &mut Vec<Event>,
    ) {
        ui.heading(self.section.label());
        ui.add_space(6.0);
        let note = |ui: &mut egui::Ui, text: &str| {
            ui.label(RichText::new(text).small().color(theme.ui.text_muted));
        };
        match self.section {
            Section::General => {
                let a = &mut settings.appearance;
                ui.label(RichText::new(tr().language()).strong());
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut a.language, None, tr().language_system());
                    for lang in harmonia_i18n::Lang::ALL {
                        ui.selectable_value(
                            &mut a.language,
                            Some(lang.code().to_owned()),
                            lang.native_name(),
                        );
                    }
                });
                ui.add_space(8.0);
                let g = &mut settings.general;
                ui.label(RichText::new(tr().set_startup()).strong());
                ui.radio_value(&mut g.reopen_last_workspace, true, tr().set_startup_last());
                ui.radio_value(&mut g.reopen_last_workspace, false, tr().set_startup_welcome());
                ui.add_space(8.0);
                ui.label(RichText::new(tr().set_dates()).strong());
                ui.radio_value(&mut g.absolute_dates, false, tr().set_dates_relative());
                ui.radio_value(&mut g.absolute_dates, true, tr().set_dates_absolute());
                ui.add_space(8.0);
                ui.label(RichText::new(tr().set_updates()).strong());
                ui.horizontal(|ui| {
                    ui.checkbox(&mut settings.updates.check_automatically, tr().set_updates_auto());
                    if ui.button(tr().set_updates_now()).clicked() {
                        events.push(Event::CheckUpdates);
                    }
                });
                note(ui, tr().set_updates_help());
            }
            Section::Appearance => self.appearance(ui, theme, settings, env, events),
            Section::Git => self.git_section(ui, theme, settings, env),
            Section::Diff => {
                let d = &mut settings.diff;
                ui.checkbox(&mut d.ignore_whitespace, tr().set_ignore_ws());
                note(ui, tr().set_ignore_ws_help());
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(tr().set_context());
                    ui.add(egui::DragValue::new(&mut d.context_lines).range(1..=10));
                });
            }
            Section::Network => {
                ui.horizontal(|ui| {
                    ui.label(tr().set_timeout());
                    ui.add(
                        egui::DragValue::new(&mut settings.network.timeout_secs)
                            .range(30..=3600)
                            .speed(10),
                    );
                    ui.label(tr().set_seconds());
                });
                ui.add_space(8.0);
                let auto = harmonia_workspace::jobs::default_workers();
                let jobs = &mut settings.jobs.max_concurrency;
                ui.label(RichText::new(tr().set_jobs()).strong());
                ui.horizontal(|ui| {
                    let mut automatic = jobs.is_none();
                    if ui.checkbox(&mut automatic, tr().set_jobs_auto_n(auto)).changed() {
                        *jobs = if automatic { None } else { Some(auto) };
                    }
                    if let Some(n) = jobs {
                        ui.add(egui::DragValue::new(n).range(1..=64));
                    }
                });
                note(ui, tr().set_jobs_restart());
            }
            Section::Bulk => {
                let b = &mut settings.bulk;
                ui.checkbox(&mut b.skip_dirty, tr().set_skip_dirty());
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(tr().set_scan_depth());
                    ui.add(egui::DragValue::new(&mut b.scan_depth).range(1..=12));
                    ui.label(tr().set_levels());
                });
                ui.add_space(6.0);
                ui.label(tr().set_clone_dir());
                let mut dir = b.clone_dir.clone().unwrap_or_default();
                if browse::path_row(ui, &mut dir, tr().ws_destination_hint(), Pick::Folder, 520.0).changed {
                    b.clone_dir = (!dir.trim().is_empty()).then(|| dir.trim().to_owned());
                }
            }
            Section::Shortcuts => self.shortcuts.contents(ui, theme, &mut settings.shortcuts),
            Section::Advanced => {
                ui.label(RichText::new(tr().set_folders()).strong());
                ui.horizontal(|ui| {
                    if ui.button(tr().set_open_config()).clicked() {
                        crate::open_in_file_manager(&env.dirs.config);
                    }
                    if ui.button(tr().set_open_logs()).clicked() {
                        crate::open_in_file_manager(&env.dirs.logs);
                    }
                    if ui.button(tr().set_open_cache()).clicked() {
                        crate::open_in_file_manager(&env.dirs.cache);
                    }
                });
                ui.add_space(12.0);
                ui.label(RichText::new(tr().set_diagnostics()).strong());
                ui.checkbox(&mut settings.general.show_metrics, tr().set_show_metrics());
                ui.add_space(12.0);
                note(ui, tr().set_reset_note());
                if self.confirm_reset {
                    ui.horizontal(|ui| {
                        if ui
                            .button(RichText::new(tr().set_reset_confirm()).color(theme.ui.error))
                            .clicked()
                        {
                            reset(settings);
                            self.confirm_reset = false;
                        }
                        if ui.button(tr().cancel()).clicked() {
                            self.confirm_reset = false;
                        }
                    });
                } else if ui.button(tr().set_reset()).clicked() {
                    self.confirm_reset = true;
                }
            }
        }
    }

    fn appearance(
        &mut self,
        ui: &mut egui::Ui,
        theme: &Theme,
        settings: &mut Settings,
        env: &Env<'_>,
        events: &mut Vec<Event>,
    ) {
        let a = &mut settings.appearance;
        if env.theme_covered {
            ui.label(
                RichText::new(tr().set_theme_covered())
                    .small()
                    .color(theme.ui.warning),
            );
            ui.add_space(4.0);
        }
        ui.label(RichText::new(tr().mode()).strong());
        ui.horizontal(|ui| {
            ui.radio_value(&mut a.mode, ThemeMode::System, tr().mode_system());
            ui.radio_value(&mut a.mode, ThemeMode::Light, tr().mode_light());
            ui.radio_value(&mut a.mode, ThemeMode::Dark, tr().mode_dark());
        });
        ui.add_space(4.0);
        theme_combo(
            ui,
            tr().light_theme(),
            env.themes,
            ThemeKind::Light,
            &mut a.light_theme,
        );
        theme_combo(
            ui,
            tr().dark_theme(),
            env.themes,
            ThemeKind::Dark,
            &mut a.dark_theme,
        );
        ui.horizontal(|ui| {
            if ui.button(tr().set_open_theme_editor()).clicked() {
                events.push(Event::OpenThemeEditor);
            }
            if ui.button(tr().open_themes_folder()).clicked() {
                crate::open_in_file_manager(&env.dirs.themes());
            }
        });
        ui.add_space(8.0);
        ui.label(RichText::new(tr().fonts_and_icons()).strong());
        let fonts = self
            .font_list
            .get_or_insert_with(|| crate::fonts::list(&env.dirs.fonts()));
        let dir = env.dirs.fonts();
        font_combo(ui, tr().font_text(), &dir, fonts, &mut a.ui_font);
        font_combo(ui, tr().font_code(), &dir, fonts, &mut a.mono_font);
        for p in env.font_problems {
            ui.label(RichText::new(p).small().color(theme.ui.warning));
        }
        ui.horizontal(|ui| {
            if ui
                .button(tr().open_fonts_folder())
                .on_hover_text(tr().open_fonts_folder_hint())
                .clicked()
            {
                crate::open_in_file_manager(&env.dirs.fonts());
            }
        });
        ui.horizontal(|ui| {
            ui.label(tr().density());
            for (value, label) in [
                (None, tr().from_theme()),
                (Some("compact"), tr().density_compact()),
                (Some("normal"), tr().density_normal()),
                (Some("comfortable"), tr().density_comfortable()),
            ] {
                if ui
                    .selectable_label(a.density.as_deref() == value, label)
                    .clicked()
                {
                    a.density = value.map(str::to_owned);
                }
            }
        });
        ui.horizontal(|ui| {
            ui.label(tr().icons());
            ui.selectable_value(&mut a.icons, IconSet::Phosphor, tr().icons_outline());
            ui.selectable_value(&mut a.icons, IconSet::PhosphorFill, tr().icons_fill());
            ui.selectable_value(&mut a.icons, IconSet::Symbols, tr().icons_text());
        });
        ui.horizontal(|ui| {
            ui.label(tr().set_zoom());
            let mut percent = (a.zoom * 100.0).round();
            if ui
                .add(
                    egui::DragValue::new(&mut percent)
                        .range(50.0..=250.0)
                        .speed(5.0)
                        .suffix(" %"),
                )
                .changed()
            {
                a.zoom = percent / 100.0;
            }
            if (a.zoom - 1.0).abs() > f32::EPSILON && ui.small_button("100 %").clicked() {
                a.zoom = 1.0;
            }
        });
    }

    fn git_section(&mut self, ui: &mut egui::Ui, theme: &Theme, settings: &mut Settings, env: &Env<'_>) {
        let repo_path = env.repo.as_ref().map(|r| r.git_dir.clone());
        if self.git.loading.is_none()
            && self.git.saving.is_none()
            && (self.git.loaded.is_none() || self.git.repo != repo_path)
        {
            self.start_git_read(ui.ctx(), env);
        }
        ui.label(RichText::new(tr().set_identity()).strong());
        ui.label(
            RichText::new(tr().set_identity_help())
                .small()
                .color(theme.ui.text_muted),
        );
        if self.git.loaded.is_none() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(tr().set_git_loading());
            });
        } else {
            // Durante una rilettura i campi del repo sono ancora quelli del repo di prima: salvarli li scriverebbe nel nuovo.
            let busy = self.git.saving.is_some() || self.git.loading.is_some();
            let field = |ui: &mut egui::Ui, label: &str, value: &mut String, hint: &str| {
                ui.horizontal(|ui| {
                    ui.add_sized([70.0, 18.0], egui::Label::new(label));
                    ui.add(
                        egui::TextEdit::singleline(value)
                            .hint_text(hint)
                            .desired_width(360.0),
                    )
                    .text_menu();
                });
            };
            let e = &mut self.git.edited;
            ui.add_space(4.0);
            ui.label(tr().set_identity_global());
            field(ui, tr().set_git_name(), &mut e.global_name, "");
            field(ui, tr().set_git_email(), &mut e.global_email, "");
            ui.add_space(4.0);
            ui.label(tr().set_identity_repo());
            if env.repo.is_some() {
                field(
                    ui,
                    tr().set_git_name(),
                    &mut e.local_name,
                    tr().set_identity_repo_hint(),
                );
                field(
                    ui,
                    tr().set_git_email(),
                    &mut e.local_email,
                    tr().set_identity_repo_hint(),
                );
            } else {
                ui.label(
                    RichText::new(tr().set_identity_no_repo())
                        .small()
                        .color(theme.ui.text_muted),
                );
            }
            ui.add_space(4.0);
            ui.label(tr().set_merge_tool());
            ui.add(
                egui::TextEdit::singleline(&mut e.merge_tool)
                    .hint_text(tr().set_merge_tool_hint())
                    .desired_width(430.0),
            )
            .text_menu();
            let changed = self.git.loaded.as_ref() != Some(&self.git.edited);
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(changed && !busy, egui::Button::new(tr().set_git_save()))
                    .clicked()
                {
                    self.start_git_write(ui.ctx(), env);
                }
                if busy {
                    ui.spinner();
                }
                if let Some((text, error)) = &self.git.message {
                    let color = if *error { theme.ui.error } else { theme.status.ok };
                    ui.label(RichText::new(text).small().color(color));
                }
            });
        }
        ui.add_space(12.0);
        ui.label(RichText::new(tr().set_defaults()).strong());
        let g = &mut settings.git;
        let mut mode = crate::prefs::parse_pull_mode(&g.pull_mode);
        ui.horizontal(|ui| {
            ui.label(tr().set_pull_mode());
            ui.radio_value(&mut mode, PullMode::Merge, "Merge")
                .on_hover_text(tr().help_merge());
            ui.radio_value(&mut mode, PullMode::Rebase, "Rebase")
                .on_hover_text(tr().help_rebase());
            ui.radio_value(&mut mode, PullMode::FastForwardOnly, tr().pull_ff_only())
                .on_hover_text(tr().help_ff());
        });
        let key = crate::prefs::pull_mode_key(mode);
        if g.pull_mode != key {
            g.pull_mode = key.to_owned();
        }
        ui.checkbox(&mut g.signoff, tr().set_signoff());
        ui.horizontal(|ui| {
            ui.label(tr().set_subject_limit());
            ui.add(egui::DragValue::new(&mut g.subject_limit).range(40..=200));
            ui.label(tr().set_characters());
        });
    }

    fn start_git_read(&mut self, ctx: &egui::Context, env: &Env<'_>) {
        let (backend, repo) = (Arc::clone(env.backend), env.repo.clone());
        self.git.repo = repo.as_ref().map(|r| r.git_dir.clone());
        // L'esito mostrato era di un altro repo.
        self.git.message = None;
        self.git.loading = Some(Task::spawn("git-config-read", ctx, move || {
            GitConfig::read(backend.as_ref(), repo.as_ref())
        }));
    }

    fn start_git_write(&mut self, ctx: &egui::Context, env: &Env<'_>) {
        let (backend, repo) = (Arc::clone(env.backend), env.repo.clone());
        let (edited, before) = (
            self.git.edited.clone(),
            self.git.loaded.clone().unwrap_or_default(),
        );
        self.git.message = None;
        self.git.saving = Some(Task::spawn("git-config-write", ctx, move || {
            edited.write(&before, backend.as_ref(), repo.as_ref())?;
            GitConfig::read(backend.as_ref(), repo.as_ref())
        }));
    }

    fn poll_git(&mut self, _ctx: &egui::Context, _env: &Env<'_>) {
        if let Some(result) = self.git.loading.as_ref().and_then(Task::take) {
            self.git.loading = None;
            match result {
                Ok(cfg) => {
                    self.git.edited = match &self.git.loaded {
                        Some(before) => cfg.keeping_global_edits(before, &self.git.edited),
                        None => cfg.clone(),
                    };
                    self.git.loaded = Some(cfg);
                }
                Err(e) => {
                    // I valori del repo di prima non valgono per questo.
                    let loaded = self.git.loaded.get_or_insert_default();
                    for cfg in [loaded, &mut self.git.edited] {
                        cfg.local_name.clear();
                        cfg.local_email.clear();
                    }
                    self.git.message = Some((tr().set_git_error(e), true));
                }
            }
        }
        if let Some(result) = self.git.saving.as_ref().and_then(Task::take) {
            self.git.saving = None;
            match result {
                Ok(cfg) => {
                    self.git.edited = cfg.clone();
                    self.git.loaded = Some(cfg);
                    self.git.message = Some((tr().set_git_saved().to_owned(), false));
                }
                Err(e) => self.git.message = Some((tr().set_git_error(e), true)),
            }
        }
    }
}

/// Riporta ai valori predefiniti ciò che si cambia da questa finestra; restano workspace, layout, recenti,
/// co-autori salvati e stato degli aggiornamenti.
fn reset(settings: &mut Settings) {
    let defaults = Settings::default();
    let keep = Settings {
        git: harmonia_store::GitSettings {
            co_authors: std::mem::take(&mut settings.git.co_authors),
            ..defaults.git
        },
        updates: harmonia_store::UpdateSettings {
            last_check: settings.updates.last_check,
            skipped_version: settings.updates.skipped_version.take(),
            ..defaults.updates
        },
        recent_repos: std::mem::take(&mut settings.recent_repos),
        last_workspace: settings.last_workspace.take(),
        recent_commands: std::mem::take(&mut settings.recent_commands),
        layouts: std::mem::take(&mut settings.layouts),
        ..Settings::default()
    };
    *settings = keep;
}

pub(crate) fn theme_combo(
    ui: &mut egui::Ui,
    label: &str,
    themes: &ThemeSet,
    kind: ThemeKind,
    selected: &mut String,
) {
    let selected_name = themes
        .get(selected)
        .map_or(selected.as_str(), |s| s.name.as_str())
        .to_owned();
    ui.horizontal(|ui| {
        ui.add_sized([110.0, 18.0], egui::Label::new(label));
        egui::ComboBox::from_id_salt(label)
            .selected_text(selected_name)
            .width(220.0)
            .show_ui(ui, |ui| {
                for source in themes.iter().filter(|s| themes.kind_of(&s.id) == Some(kind)) {
                    ui.selectable_value(selected, source.id.clone(), &source.name);
                }
            });
    });
}

/// Scelta di un font. `fonts` è l'elenco letto da `dir`, riletto ogni volta che il menu si apre: chi ha appena copiato
/// un font nella cartella lo trova.
fn font_combo(
    ui: &mut egui::Ui,
    label: &str,
    dir: &std::path::Path,
    fonts: &mut Vec<String>,
    selected: &mut Option<String>,
) {
    ui.horizontal(|ui| {
        ui.add_sized([110.0, 18.0], egui::Label::new(label));
        egui::ComboBox::from_id_salt(("font", label))
            .selected_text(selected.as_deref().unwrap_or(tr().from_theme()))
            .width(220.0)
            .show_ui(ui, |ui| {
                if crate::layout::appeared(ui.ctx(), ui.scope_id()) {
                    *fonts = crate::fonts::list(dir);
                }
                ui.selectable_value(selected, None, tr().from_theme());
                for f in fonts.iter() {
                    ui.selectable_value(selected, Some(f.clone()), f);
                }
                if fonts.is_empty() {
                    ui.label(tr().no_fonts());
                }
            });
    });
}
