//! Applicazione egui di Harmonia.
//!
//! Regole (PLAN.md §2.3, §4.2): i widget leggono colori e tipografia solo da `harmonia_theme::current`; la UI non
//! fa I/O sul percorso di rendering: Git gira su thread dedicati (fa eccezione la rilettura dei temi, pochi file
//! TOML, su evento del watcher).

mod browse;
mod bulk_dialog;
mod bulk_view;
mod command_palette;
mod command_panel;
mod command_state;
mod compare_view;
mod dashboard_view;
mod date_picker;
mod detail_view;
mod diff_pane;
mod failure_view;
mod file_menu;
mod file_view;
mod fonts;
mod gitignore;
mod history_filter;
mod history_view;
mod icons;
mod layout;
mod list_nav;
mod menu_bar;
mod names;
mod net_dialog;
mod patch_colors;
mod prefs;
mod rebase_dialog;
mod reflog_view;
mod repo_view;
mod repo_watch;
mod reset_dialog;
mod rows;
mod search_view;
mod settings_window;
mod shortcut_window;
mod shortcuts;
mod task;
mod terminal;
mod text_menu;
mod theme_editor;
mod theme_preview;
mod toast;
mod tools_window;
mod updater;
mod welcome;
mod widgets;
mod working_copy_view;
mod workspace_panel;

use harmonia_core::sync;
use harmonia_i18n::tr;
use std::path::PathBuf;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use egui::{Frame, Margin, RichText};
use harmonia_git::{GitBackend, GixBackend};
use harmonia_store::{AppDirs, Settings, ThemeMode};
use harmonia_theme::{Diagnostic, Level, ThemeKind, ThemeSet};
use harmonia_watch::DirWatcher;
use harmonia_workspace::model::same_path;
use harmonia_workspace::{JobRunner, RepoEntry, WorkspaceId, WorkspaceList};

use crate::bulk_view::BulkRun;
use crate::dashboard_view::{DashboardAction, DashboardView};
use crate::terminal::TerminalTarget;
use crate::widgets::{Answer, answer_row, ask, bring_to_front, menu_item};
use crate::workspace_panel::{PanelAction, WorkspacePanel};

/// Cosa mostra l'area centrale.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Center {
    Welcome,
    Dashboard,
    Repo,
}

/// Dimensione minima della finestra in punti (pixel logici a zoom 100%); con lo zoom cresce in proporzione.
pub const MIN_WINDOW_SIZE: [f32; 2] = [720.0, 480.0];
/// Zoom ammesso, uguale da Impostazioni, menu e tastiera (egui da solo arriverebbe da 0,2 a 5).
pub(crate) const ZOOM_RANGE: std::ops::RangeInclusive<f32> = 0.5..=2.5;

/// Uscita in attesa di conferma, perché qualcosa andrebbe perso.
#[derive(Debug)]
enum ExitRequest {
    Quit,
    /// Aggiornamento da installare: l'app si chiude per farlo.
    Install(Box<harmonia_update::Downloaded>),
}

/// Opzioni di avvio passate dal binario.
#[derive(Debug, Clone)]
pub struct LaunchOptions {
    /// Istante di avvio del processo, per misurare il tempo fino al primo frame.
    pub started: Instant,
    /// Chiude la finestra dopo il primo frame (misura del tempo di avvio).
    pub exit_after_first_frame: bool,
    /// Repository da aprire all'avvio.
    pub repo: Option<PathBuf>,
}

#[derive(Debug)]
pub struct HarmoniaApp {
    dirs: AppDirs,
    settings: Settings,
    themes: ThemeSet,
    /// Impostato dal watcher della cartella temi; letto in `logic`.
    themes_changed: Arc<AtomicBool>,
    _themes_watcher: Option<DirWatcher>,
    theme_editor: Option<theme_editor::ThemeEditor>,
    /// Font installati in egui: si ricostruiscono solo quando cambia la scelta.
    fonts_applied: Option<fonts::FontChoice>,
    font_problems: Vec<String>,
    /// (id, nome) dei temi, per il menu "Tema del workspace".
    theme_names: Vec<(String, String)>,
    /// Chiave del layout dei pannelli attivo (workspace o `global`).
    layout_key: Option<String>,
    layout_saved: Instant,
    keymap: shortcuts::Keymap,
    /// Azione da scorciatoia arrivata in questo frame (per i pulsanti della toolbar).
    fired: Option<shortcuts::Action>,
    shortcut_window: Option<shortcut_window::ShortcutWindow>,
    settings_window: Option<settings_window::SettingsWindow>,
    app_dialog: Option<menu_bar::AppDialog>,
    /// Repo appena clonato da File → Clona: si apre a clone finito.
    open_after_clone: Option<PathBuf>,
    sidebar_visible: bool,
    /// Zoom applicato al contesto (per riconoscere quello cambiato da tastiera).
    zoom_applied: f32,
    /// Tema del sistema con cui sono stati scelti i font, se si segue il sistema ([`Self::sync_system_theme`]).
    system_theme_applied: Option<egui::Theme>,
    /// Dimensione minima della finestra chiesta al sistema e zoom di allora ([`Self::sync_min_size`]).
    min_size_sent: Option<(egui::Vec2, f32)>,
    palette: Option<command_palette::CommandPalette>,
    /// Etichette dei comandi usati di recente dalla palette (solo per la sessione).
    palette_recent: Vec<String>,
    /// Tema in anteprima dalla palette, già applicato.
    palette_preview: Option<String>,
    launch: LaunchOptions,
    frames: u64,
    backend: Arc<dyn GitBackend>,
    runner: Arc<JobRunner>,
    workspaces: WorkspaceList,
    panel: WorkspacePanel,
    active_ws: Option<WorkspaceId>,
    dashboard: Option<DashboardView>,
    repo: Option<repo_view::RepoView>,
    /// Working copy dei repo lasciati con un messaggio di commit scritto o una scrittura in corso: tornano al loro
    /// posto riaprendo il repo. Nessun watcher né lettura: solo il testo e l'esito da ritirare.
    parked: Vec<(PathBuf, Box<working_copy_view::WorkingCopyView>)>,
    exit_request: Option<ExitRequest>,
    /// L'utente ha confermato l'uscita: la prossima richiesta di chiusura non si ferma più.
    exit_confirmed: bool,
    /// Ultimo salvataggio fallito: l'avviso compare una volta, non a ogni tentativo.
    settings_failed: bool,
    workspaces_failed: bool,
    center: Center,
    /// Ultima operazione di rete o di massa (fetch, pull, push): una alla volta.
    fetch: Option<BulkRun>,
    /// Report di una scrittura fallita in attesa che l'operazione in corso nel report finisca.
    pending_report: Option<BulkRun>,
    net_dialog: Option<net_dialog::NetDialog>,
    bulk_dialog: Option<bulk_dialog::BulkDialog>,
    /// Comandi personalizzati lanciati sui repository e la finestra aperta per gestirli.
    command_runs: command_panel::CommandRuns,
    command_dialog: Option<command_panel::Dialog>,
    toasts: toast::Toasts,
    updater: updater::Updater,
    welcome: welcome::Welcome,
    bench: Option<ScrollBench>,
}

/// Benchmark di scroll: salta di molte righe a ogni frame e raccoglie il tempo CPU dei frame,
/// separando quelli durante lo streaming della history da quelli a caricamento finito.
#[derive(Debug, Default)]
struct ScrollBench {
    offset: f32,
    loading: Vec<f32>,
    loaded: Vec<f32>,
}

impl ScrollBench {
    const FRAMES: usize = 600;

    fn report(name: &str, samples: &mut [f32]) {
        if samples.is_empty() {
            return;
        }
        samples.sort_by(f32::total_cmp);
        #[allow(clippy::cast_precision_loss)]
        let mean = samples.iter().sum::<f32>() / samples.len() as f32;
        let p95 = samples[samples.len() * 95 / 100];
        let max = samples[samples.len() - 1];
        tracing::info!(
            fase = name,
            frame = samples.len(),
            media_ms = format!("{:.2}", mean * 1000.0),
            p95_ms = format!("{:.2}", p95 * 1000.0),
            max_ms = format!("{:.2}", max * 1000.0),
            "benchmark scroll"
        );
    }
}

impl HarmoniaApp {
    pub fn new(cc: &eframe::CreationContext<'_>, dirs: AppDirs, launch: LaunchOptions) -> Self {
        log_environment();
        let (settings, settings_error) = Settings::load(&dirs.settings_file());
        let themes = ThemeSet::with_user_dir(&dirs.themes());
        log_diagnostics(themes.load_diagnostics());

        let themes_changed = Arc::new(AtomicBool::new(false));
        let watcher = {
            let flag = Arc::clone(&themes_changed);
            let ctx = cc.egui_ctx.clone();
            DirWatcher::new(
                &dirs.themes(),
                false,
                Duration::from_millis(150),
                move |changes| {
                    tracing::debug!(?changes, "cartella temi modificata");
                    flag.store(true, Ordering::Release);
                    ctx.request_repaint();
                },
            )
            .inspect_err(|error| tracing::warn!(%error, "hot-reload dei temi non disponibile"))
            .ok()
        };

        let (workspaces, workspaces_error) = WorkspaceList::load(&dirs.workspaces_file());
        let app = Self {
            dirs,
            settings: settings.clone(),
            themes,
            themes_changed,
            _themes_watcher: watcher,
            theme_editor: None,
            fonts_applied: None,
            font_problems: Vec::new(),
            theme_names: Vec::new(),
            layout_key: None,
            layout_saved: Instant::now(),
            keymap: shortcuts::Keymap::new(&harmonia_store::ShortcutSettings::default()),
            fired: None,
            shortcut_window: None,
            settings_window: None,
            app_dialog: None,
            open_after_clone: None,
            sidebar_visible: true,
            zoom_applied: 1.0,
            system_theme_applied: None,
            min_size_sent: None,
            palette: None,
            palette_recent: Vec::new(),
            palette_preview: None,
            repo: None,
            parked: Vec::new(),
            exit_request: None,
            exit_confirmed: false,
            settings_failed: false,
            workspaces_failed: false,
            backend: Arc::new(GixBackend::new()),
            runner: Arc::new(JobRunner::new(settings_workers(&settings))),
            workspaces,
            panel: WorkspacePanel::default(),
            active_ws: None,
            dashboard: None,
            center: Center::Welcome,
            fetch: None,
            pending_report: None,
            net_dialog: None,
            bulk_dialog: None,
            command_runs: command_panel::CommandRuns::default(),
            command_dialog: None,
            toasts: toast::Toasts::default(),
            updater: updater::Updater::default(),
            welcome: welcome::Welcome::new(),
            bench: std::env::var_os("HARMONIA_BENCH_SCROLL").map(|_| ScrollBench::default()),
            launch,
            frames: 0,
        };
        let mut app = app;
        app.theme_names = theme_names(&app.themes);
        app.keymap = shortcuts::Keymap::new(&app.settings.shortcuts);
        app.apply_settings(&cc.egui_ctx);
        app.apply_theme(&cc.egui_ctx);
        for (title, invalid) in [
            (tr().settings_invalid(), settings_error),
            (tr().workspaces_invalid(), workspaces_error),
        ] {
            let Some(invalid) = invalid else { continue };
            let kept = match invalid.backup {
                Some(backup) => tr().file_backup(backup.display()),
                None => tr().file_backup_failed().to_owned(),
            };
            app.toasts
                .push(toast::Kind::Error, title, format!("{}\n{kept}", invalid.error));
        }
        if let Some(path) = app.launch.repo.clone() {
            app.open_repo(&path, &cc.egui_ctx);
        } else if let Some(last) = app.settings.last_workspace.clone().map(WorkspaceId)
            && app.settings.general.reopen_last_workspace
            && app.workspaces.get(&last).is_some()
        {
            app.select_workspace(&last, &cc.egui_ctx);
            // Sviluppo/verifiche: `HARMONIA_START_VIEW=bulk-checkout:<branch>` apre l'anteprima del checkout coordinato.
            if let Ok(view) = std::env::var("HARMONIA_START_VIEW")
                && let Some(d) = &mut app.dashboard
            {
                d.start_view(&view);
            }
            if let Ok(view) = std::env::var("HARMONIA_START_VIEW")
                && let Some(name) = view.strip_prefix("bulk-checkout:")
            {
                app.open_bulk(bulk_dialog::BulkKind::Checkout);
                if let Some(d) = &mut app.bulk_dialog {
                    d.set_name(name);
                }
            }
        }
        // `HARMONIA_START_VIEW=palette[:testo]`: palette aperta, con una ricerca già scritta.
        if let Ok(view) = std::env::var("HARMONIA_START_VIEW")
            && let Some(rest) = view.strip_prefix("palette")
        {
            app.open_palette(&cc.egui_ctx);
            if let (Some(p), Some(query)) = (&mut app.palette, rest.strip_prefix(':')) {
                p.set_query(query);
            }
        }
        if std::env::var("HARMONIA_START_VIEW").is_ok_and(|v| v == "shortcuts") {
            app.shortcut_window = Some(shortcut_window::ShortcutWindow::default());
        }
        // `HARMONIA_START_VIEW=settings[:sezione]`: finestra Impostazioni aperta su una sezione.
        if let Ok(view) = std::env::var("HARMONIA_START_VIEW")
            && let Some(rest) = view.strip_prefix("settings")
        {
            let section = rest
                .strip_prefix(':')
                .and_then(settings_window::Section::parse)
                .unwrap_or_default();
            app.settings_window = Some(settings_window::SettingsWindow::new(section));
        }
        if let Ok(view) = std::env::var("HARMONIA_START_VIEW")
            && let Some(rest) = view.strip_prefix("theme-editor")
        {
            app.open_theme_editor(&cc.egui_ctx);
            if let (Some(e), Some(tab)) = (&mut app.theme_editor, rest.strip_prefix(':')) {
                e.open_tab(tab);
            }
        }
        app
    }

    fn open_repo(&mut self, path: &std::path::Path, ctx: &egui::Context) {
        // Solo i repository veri finiscono tra i recenti (un percorso sbagliato apre comunque la vista d'errore).
        if workspace_panel::is_repo(path) {
            self.settings
                .remember_repo(path, dashboard_view::now_unix(), same_path);
            self.save_settings();
        }
        // È già quello aperto: si torna a lui com'era. Una vista nuova perderebbe il messaggio di commit scritto, la
        // selezione e l'esito di una scrittura in corso. Se l'apertura era fallita si riprova.
        match &mut self.repo {
            Some(repo) if same_path(repo.path(), path) && !repo.is_failed() => repo.refresh(ctx),
            _ => {
                if let Some(old) = self.repo.take() {
                    let old_path = old.path().to_path_buf();
                    self.parked.extend(old.into_kept().map(|w| (old_path, w)));
                }
                let kept = self
                    .parked
                    .iter()
                    .position(|(p, _)| same_path(p, path))
                    .map(|i| self.parked.swap_remove(i).1);
                self.repo = Some(repo_view::RepoView::open(
                    path,
                    Arc::clone(&self.backend),
                    Arc::clone(&self.runner),
                    kept,
                    ctx,
                ));
            }
        }
        self.center = Center::Repo;
        // Un repo fuori dal workspace attivo (singolo, recente, aperto o clonato da File) si apre fuori da ogni
        // workspace: niente tema né dashboard di un workspace a cui non appartiene. Per entrare in quello che lo
        // contiene si passa da [`Self::open_recent`].
        let in_ws = self
            .active_ws
            .as_ref()
            .and_then(|id| self.workspaces.get(id))
            .is_some_and(|w| w.contains(path));
        if !in_ws && self.active_ws.is_some() {
            self.leave_workspace(ctx);
        }
    }

    /// Workspace attivo; riapplica il tema se cambia.
    fn set_workspace(&mut self, ws: Option<WorkspaceId>, ctx: &egui::Context) {
        let before = self.workspace_theme();
        self.active_ws = ws;
        if self.workspace_theme() != before {
            self.apply_theme(ctx);
        }
    }

    /// Nessun workspace attivo: la dashboard si chiude e i suoi watcher si fermano.
    fn leave_workspace(&mut self, ctx: &egui::Context) {
        self.dashboard = None;
        self.set_workspace(None, ctx);
    }

    /// Tema del workspace attivo (`None` = temi globali).
    fn workspace_theme(&self) -> Option<String> {
        self.active_ws
            .as_ref()
            .and_then(|id| self.workspaces.get(id))
            .and_then(|w| w.theme.clone())
    }

    /// Torna al repository aperto. Se nel frattempo si è scelto un altro workspace si rientra nel suo (o in
    /// nessuno): altrimenti tema, dashboard e ricerca sarebbero quelli di un workspace che non lo contiene.
    fn show_repo(&mut self, ctx: &egui::Context) {
        let Some(path) = self.repo.as_ref().map(|r| r.path().to_path_buf()) else {
            return;
        };
        let outside = self
            .active_ws
            .as_ref()
            .is_some_and(|id| !self.workspaces.get(id).is_some_and(|w| w.contains(&path)));
        if outside {
            let owner = self
                .workspaces
                .workspaces
                .iter()
                .find(|w| w.contains(&path))
                .map(|w| w.id.clone());
            match owner {
                Some(id) => {
                    self.dashboard = None; // era quella dell'altro workspace
                    self.set_workspace(Some(id), ctx);
                }
                None => self.leave_workspace(ctx),
            }
        }
        self.center = Center::Repo;
    }

    /// Un tema (o la modalità) scelto per tutta l'app non si vede se il workspace attivo ne ha uno suo: lo si dice.
    fn warn_theme_covered(&mut self) {
        if self.theme_editor.as_ref().is_some_and(|e| e.preview().is_some()) {
            self.warn(tr().appearance(), tr().te_covers_theme());
        } else if self.workspace_theme().is_some() {
            self.warn(tr().ws_theme(), tr().set_theme_covered());
        }
    }

    /// Apre un repository recente: dentro il suo workspace, se fa parte di uno (tema e barra laterale).
    fn open_recent(&mut self, path: &std::path::Path, ctx: &egui::Context) {
        let owner = self.workspaces.workspaces.iter().find_map(|ws| {
            ws.repos
                .iter()
                .find(|r| same_path(&r.path, path))
                .map(|r| (ws.id.clone(), r.clone()))
        });
        match owner {
            Some((id, entry)) => self.handle_panel(vec![PanelAction::OpenRepo(id, entry)], ctx),
            None if self.workspaces.single(path).is_some() => {
                self.handle_panel(vec![PanelAction::OpenSingle(path.to_path_buf())], ctx);
            }
            None => self.open_repo(path, ctx),
        }
    }

    fn handle_welcome(&mut self, action: welcome::WelcomeAction, ctx: &egui::Context) {
        use welcome::WelcomeAction as W;
        match action {
            W::Command(command) => self.run_palette_command(command, ctx),
            W::Workspace(id) => self.select_workspace(&id, ctx),
            W::OpenRecent(path) => self.open_recent(&path, ctx),
            W::OpenFolder(path) => open_in_file_manager(&path),
            W::Forget(path) => {
                self.settings.recent_repos.retain(|r| !same_path(&r.path, &path));
                self.save_settings();
            }
            W::ForgetMissing => {
                self.settings
                    .recent_repos
                    .retain(|r| workspace_panel::is_repo(&r.path));
                self.save_settings();
            }
        }
    }

    fn select_workspace(&mut self, id: &WorkspaceId, ctx: &egui::Context) {
        let Some(ws) = self.workspaces.get(id) else { return };
        if self.dashboard.as_ref().is_none_or(|d| &d.workspace != id) {
            // La dashboard precedente si chiude: i suoi watcher si fermano (workspace non attivi in pausa).
            self.dashboard = Some(DashboardView::new(
                ws,
                Arc::clone(&self.backend),
                Arc::clone(&self.runner),
                ctx,
            ));
        }
        self.set_workspace(Some(id.clone()), ctx); // il workspace può avere un tema suo
        self.center = Center::Dashboard;
        self.remember_workspace(id);
    }

    /// Workspace da riaprire al prossimo avvio.
    fn remember_workspace(&mut self, id: &WorkspaceId) {
        if self.settings.last_workspace.as_deref() != Some(id.0.as_str()) {
            self.settings.last_workspace = Some(id.0.clone());
            self.save_settings();
        }
    }

    fn save_workspaces(&mut self) {
        let saved = self.workspaces.save(&self.dirs.workspaces_file());
        if let Err(error) = &saved
            && !self.workspaces_failed
        {
            self.toasts
                .push(toast::Kind::Error, tr().workspaces_not_saved(), error.to_string());
        }
        self.workspaces_failed = saved.is_err();
    }

    fn handle_panel(&mut self, actions: Vec<PanelAction>, ctx: &egui::Context) {
        for action in actions {
            match action {
                PanelAction::Select(id) => self.select_workspace(&id, ctx),
                PanelAction::OpenRepo(id, entry) => {
                    // La dashboard di un altro workspace non vale più: tenerla farebbe agire ricerca, timeline e
                    // operazioni di massa sui repo sbagliati. Si ricrea quando si torna in dashboard.
                    if self.dashboard.as_ref().is_some_and(|d| d.workspace != id) {
                        self.dashboard = None;
                    }
                    self.remember_workspace(&id);
                    self.set_workspace(Some(id), ctx);
                    self.open_repo(&entry.path, ctx);
                }
                PanelAction::OpenSingle(path) => {
                    self.leave_workspace(ctx);
                    self.open_repo(&path, ctx);
                }
                PanelAction::Clone(id, entries) => {
                    if self.fetch.as_ref().is_some_and(BulkRun::is_running) {
                        self.warn(tr().network_busy(), tr().clone_postponed());
                    } else {
                        let identity = self.workspaces.get(&id).and_then(|w| w.identity.clone());
                        let op =
                            harmonia_workspace::coordinated::clone_op(Arc::clone(&self.backend), identity);
                        self.fetch = Some(BulkRun::start(
                            &self.runner,
                            tr().clone_label().into(),
                            entries,
                            true,
                            op,
                            ctx,
                        ));
                    }
                }
                PanelAction::Identity(id) => {
                    self.select_workspace(&id, ctx);
                    self.open_bulk(bulk_dialog::BulkKind::Identity);
                }
                PanelAction::OpenTerminal(target) => self.open_terminal(&target, ctx),
                PanelAction::EditTools(target) => self.open_tools(target),
                PanelAction::ForgetIdentity(id) => {
                    if let Some(ws) = self.workspaces.get_mut(&id) {
                        ws.identity = None;
                    }
                    self.save_workspaces();
                }
                PanelAction::SetTheme(id, theme) => {
                    if let Some(ws) = self.workspaces.get_mut(&id) {
                        ws.theme = theme;
                    }
                    self.save_workspaces();
                    self.apply_theme(ctx);
                }
                PanelAction::Changed => {
                    self.save_workspaces();
                    // Layout dei workspace eliminati: non servono più.
                    let before = self.settings.layouts.len();
                    let workspaces = &self.workspaces;
                    self.settings.layouts.retain(|k, _| {
                        k == layout::GLOBAL || workspaces.get(&WorkspaceId(k.clone())).is_some()
                    });
                    if self.settings.layouts.len() != before {
                        self.save_settings();
                    }
                    match self.active_ws.as_ref().and_then(|id| self.workspaces.get(id)) {
                        Some(ws) => {
                            if let Some(d) = &mut self.dashboard {
                                d.sync(ws, ctx);
                            }
                        }
                        None => {
                            // Workspace attivo eliminato: anche il suo tema non vale più.
                            self.leave_workspace(ctx);
                            if self.center == Center::Dashboard {
                                self.center = Center::Welcome;
                            }
                        }
                    }
                }
            }
        }
    }

    /// Un'operazione di rete o di massa è in corso: se ne avvia una alla volta.
    fn net_busy(&self) -> bool {
        self.fetch.as_ref().is_some_and(BulkRun::is_running)
    }

    /// Avviso a comparsa: `detail` dice perché `title` non è partito.
    fn warn(&mut self, title: &str, detail: &str) {
        self.toasts.push(toast::Kind::Warning, title, detail);
    }

    /// Avviso per un'operazione non avviata perché un'altra è in corso (la finestra resta aperta).
    fn warn_net_busy(&mut self) {
        self.warn(tr().network_busy(), tr().network_busy_retry());
    }

    fn net_dialog(&mut self, ctx: &egui::Context, theme: &harmonia_theme::Theme) {
        let busy = self.net_busy();
        let Some(dialog) = &mut self.net_dialog else {
            return;
        };
        let Some(repo) = &self.repo else {
            self.net_dialog = None;
            return;
        };
        let entry = RepoEntry::new(repo.path().to_path_buf());
        let name = entry.name();
        match dialog.show(ctx, theme, &self.backend, &name) {
            net_dialog::Response::None => {}
            net_dialog::Response::Close => self.net_dialog = None,
            net_dialog::Response::Start(_) if busy => self.warn_net_busy(),
            net_dialog::Response::Start(op) => {
                let label = if dialog.is_pull() {
                    tr().pull_of(&name)
                } else {
                    tr().push_of(&name)
                };
                self.fetch = Some(BulkRun::start(&self.runner, label, vec![entry], true, op, ctx));
                self.net_dialog = None;
            }
        }
    }

    /// Il repo si sta ancora aprendo, o non si è aperto: lo si dice, invece di non fare niente.
    fn warn_not_ready(&mut self, title: &str) {
        match self.repo.as_ref().and_then(repo_view::RepoView::not_ready) {
            Some(repo_view::NotReady::Failed(error)) => self.toasts.push(toast::Kind::Error, title, error),
            _ => self.warn(title, tr().repo_reading_status()),
        }
    }

    fn open_net_dialog(&mut self, kind: net_dialog::Kind) {
        let Some(info) = self.repo.as_ref().and_then(repo_view::RepoView::net_info) else {
            // Repo appena aperto: senza branch e remote la finestra direbbe, sbagliando, che non ce ne sono.
            let title = match kind {
                net_dialog::Kind::Pull(_) => "Pull",
                net_dialog::Kind::Push { .. } => "Push",
            };
            self.warn_not_ready(title);
            return;
        };
        self.net_dialog = Some(net_dialog::NetDialog::new(kind, info));
    }

    fn open_bulk(&mut self, kind: bulk_dialog::BulkKind) {
        self.open_bulk_with(kind, None);
    }

    /// Come [`Self::open_bulk`], con `command` già scritto nel campo di «Esegui comando».
    fn open_bulk_with(&mut self, kind: bulk_dialog::BulkKind, command: Option<String>) {
        let Some(d) = &self.dashboard else { return };
        let (targets, scope) = if kind == bulk_dialog::BulkKind::Clone {
            (d.missing_entries(), tr().clone_missing_scope().to_owned())
        } else if let Some(reason) = d.no_targets() {
            self.warn(kind.title(), reason);
            return;
        } else {
            d.targets()
        };
        let recent = self.settings.recent_commands.clone();
        let remotes = match kind {
            bulk_dialog::BulkKind::PullAll | bulk_dialog::BulkKind::PushAll => d.remote_names(),
            _ => Vec::new(),
        };
        let ws = self.active_ws.as_ref().and_then(|id| self.workspaces.get(id));
        let identity = ws.and_then(|w| w.identity.clone());
        // Variabili e comandi propri di ogni repo e comandi del workspace, risolti adesso: l'operazione riceve solo
        // dati.
        let commands = (kind == bulk_dialog::BulkKind::Command).then(|| {
            let setup = targets
                .iter()
                .map(|t| {
                    let setup = harmonia_workspace::coordinated::RepoSetup {
                        env: self.command_env(ws, Some(&t.path)),
                        commands: self
                            .workspaces
                            .repo_tools(&t.path)
                            .map(|tools| tools.commands.clone())
                            .unwrap_or_default(),
                    };
                    (t.path.clone(), setup)
                })
                .filter(|(_, s)| !s.env.is_empty() || !s.commands.is_empty())
                .collect();
            (ws.map(|w| w.tools.commands.clone()).unwrap_or_default(), setup)
        });
        let mut dialog = bulk_dialog::BulkDialog::new(kind, targets, scope, recent)
            .with_remotes(remotes)
            .with_identity(identity);
        if let Some((saved, env)) = commands {
            dialog = dialog.with_commands(saved, env);
        }
        if let Some(line) = command {
            dialog = dialog.with_command(line);
        }
        self.bulk_dialog = Some(dialog);
    }

    fn show_bulk_dialog(&mut self, ctx: &egui::Context, theme: &harmonia_theme::Theme) {
        let Some(dialog) = &mut self.bulk_dialog else {
            return;
        };
        let dashboard = self.dashboard.as_ref();
        let lookup = |p: &std::path::Path| dashboard.and_then(|d| d.snapshot_of(p));
        let Some(result) = dialog.show(ctx, theme, &self.backend, &lookup) else {
            return;
        };
        if result.is_some() && self.net_busy() {
            self.warn_net_busy();
            return;
        }
        self.bulk_dialog = None;
        let Some(launch) = result else { return };
        if let Some(identity) = launch.identity
            && let Some(ws) = self.active_ws.clone().and_then(|id| self.workspaces.get_mut(&id))
        {
            ws.identity = Some(identity);
            self.save_workspaces();
        }
        if let Some(cmd) = launch.command {
            self.settings.recent_commands.retain(|c| c != &cmd);
            self.settings.recent_commands.insert(0, cmd);
            self.settings.recent_commands.truncate(10);
            self.save_settings();
        }
        self.fetch = Some(BulkRun::start(
            &self.runner,
            launch.label,
            launch.repos,
            launch.exclusive,
            launch.op,
            ctx,
        ));
    }

    /// Nome da mostrare e repo su cui agisce il Fetch della toolbar: in dashboard quelli delle operazioni di massa
    /// (selezionati, o visibili se non c'è una selezione), altrimenti il repo aperto.
    fn fetch_targets(&self) -> Option<(String, Vec<RepoEntry>)> {
        match self.center {
            Center::Dashboard => {
                let d = self.dashboard.as_ref()?;
                let name = self
                    .active_ws
                    .as_ref()
                    .and_then(|id| self.workspaces.get(id))
                    .map_or("", |w| &w.name);
                let (repos, _) = d.targets();
                if repos.is_empty() {
                    return None;
                }
                let name = if repos.len() == d.repo_count() {
                    name.to_owned()
                } else {
                    format!("{name} · {}", tr().n_repos(repos.len()))
                };
                Some((name, repos))
            }
            Center::Repo => {
                let repo = self.repo.as_ref()?;
                let entry = RepoEntry::new(repo.path().to_path_buf());
                Some((entry.name(), vec![entry]))
            }
            Center::Welcome => None,
        }
    }

    /// C'è almeno un repo su cui fare fetch. Si chiede a ogni frame: non costruisce l'elenco.
    fn can_fetch(&self) -> bool {
        match self.center {
            Center::Dashboard => self.dashboard.as_ref().is_some_and(|d| d.no_targets().is_none()),
            Center::Repo => self.repo.as_ref().is_some_and(repo_view::RepoView::is_open),
            Center::Welcome => false,
        }
    }

    /// Fetch da tutti i remote dei repo in [`Self::fetch_targets`].
    fn start_fetch(&mut self, ctx: &egui::Context) {
        if self.net_busy() {
            self.warn_net_busy();
            return;
        }
        if let Some((name, repos)) = self.fetch_targets() {
            let op = harmonia_workspace::ops::fetch_text_op(Arc::clone(&self.backend));
            let label = tr().fetch_of(&name);
            self.fetch = Some(BulkRun::start(&self.runner, label, repos, true, op, ctx));
        }
    }

    fn fetch_remote_choices(&self) -> Vec<String> {
        match self.center {
            Center::Dashboard => self
                .dashboard
                .as_ref()
                .map(DashboardView::remote_names)
                .unwrap_or_default(),
            Center::Repo => self
                .repo
                .as_ref()
                .map(repo_view::RepoView::remote_names)
                .unwrap_or_default(),
            Center::Welcome => Vec::new(),
        }
    }

    fn start_fetch_remote(&mut self, remote: String, ctx: &egui::Context) {
        if self.net_busy() {
            self.warn_net_busy();
            return;
        }
        let Some((scope, repos)) = self.fetch_targets() else {
            // Nessun repo visibile con il filtro attuale.
            let reason = self.dashboard.as_ref().and_then(DashboardView::no_targets);
            self.warn(tr().fetch_from_menu(), reason.unwrap_or(tr().need_repo()));
            return;
        };
        let label = tr().fetch_remote_of(&remote, &scope);
        let op = harmonia_workspace::ops::fetch_remote_text_op(Arc::clone(&self.backend), remote);
        self.fetch = Some(BulkRun::start(&self.runner, label, repos, true, op, ctx));
    }

    /// Installa i temi. Priorità: anteprima dell'editor, tema del workspace attivo, temi globali. Poi applica le
    /// preferenze personali (densità, font, icone).
    fn apply_theme(&mut self, ctx: &egui::Context) {
        let a = self.settings.appearance.clone();
        harmonia_i18n::set_lang(harmonia_i18n::Lang::from_setting(a.language.as_deref()));
        let fixed = |t: Arc<harmonia_theme::Theme>| {
            let preference = match t.kind {
                ThemeKind::Light => egui::ThemePreference::Light,
                ThemeKind::Dark => egui::ThemePreference::Dark,
            };
            (Arc::clone(&t), t, preference)
        };
        let ws_theme = self.workspace_theme();
        let preview = self
            .theme_editor
            .as_ref()
            .and_then(theme_editor::ThemeEditor::preview);
        let (mut light, mut dark, preference) = if let Some(t) = preview {
            fixed(t)
        } else if let Some(id) = self.palette_preview.clone().or(ws_theme) {
            let (t, diags) = self.themes.resolve(&id, ThemeKind::Dark);
            log_diagnostics(&diags);
            fixed(t)
        } else {
            let (light, mut diags) = self.themes.resolve(&a.light_theme, ThemeKind::Light);
            let (dark, dark_diags) = self.themes.resolve(&a.dark_theme, ThemeKind::Dark);
            diags.extend(dark_diags);
            log_diagnostics(&diags);
            let preference = match a.mode {
                ThemeMode::System => egui::ThemePreference::System,
                ThemeMode::Light => egui::ThemePreference::Light,
                ThemeMode::Dark => egui::ThemePreference::Dark,
            };
            (light, dark, preference)
        };
        // Densità personale: vale anche nell'anteprima dell'editor (che lo segnala), come per i font.
        if let Some(d) = a.density.as_deref().and_then(harmonia_theme::Density::parse) {
            for t in [&mut light, &mut dark] {
                if t.typography.density != d {
                    Arc::make_mut(t).typography.density = d;
                }
            }
        }
        // Font: impostazione personale, altrimenti quello indicato dal tema in uso.
        self.system_theme_applied = (preference == egui::ThemePreference::System).then(|| system_theme(ctx));
        let shown = match (preference, self.system_theme_applied) {
            (egui::ThemePreference::Light, _) | (_, Some(egui::Theme::Light)) => &light,
            _ => &dark,
        };
        let from_theme = |f: &str| (f != "default").then(|| f.to_owned());
        let choice = fonts::FontChoice {
            ui: a
                .ui_font
                .clone()
                .or_else(|| from_theme(&shown.typography.ui_font)),
            mono: a
                .mono_font
                .clone()
                .or_else(|| from_theme(&shown.typography.mono_font)),
            icons: a.icons,
        };
        if self.fonts_applied.as_ref() != Some(&choice) {
            let started = Instant::now();
            let (defs, problems) = fonts::build(&self.dirs.fonts(), &choice);
            for p in &problems {
                tracing::warn!("{p}");
            }
            ctx.set_fonts(defs);
            icons::set(choice.icons);
            tracing::info!(elapsed = ?started.elapsed(), ?choice, "font installati");
            self.font_problems = problems;
            self.fonts_applied = Some(choice);
        }
        harmonia_theme::install(ctx, light, dark, preference);
    }

    /// Applica le impostazioni che non riguardano il tema: preferenze lette dalle viste, timeout di rete,
    /// ricerca dei repository, zoom.
    fn apply_settings(&mut self, ctx: &egui::Context) {
        prefs::set(prefs::Prefs::from_settings(&self.settings));
        harmonia_workspace::ops::set_network_timeout(Duration::from_secs(self.settings.network.timeout_secs));
        self.panel.scan_depth = self.settings.bulk.scan_depth;
        self.panel.clone_dir = self.settings.bulk.clone_dir.clone();
        let zoom = self
            .settings
            .appearance
            .zoom
            .clamp(*ZOOM_RANGE.start(), *ZOOM_RANGE.end());
        if (zoom - self.zoom_applied).abs() > f32::EPSILON {
            ctx.set_zoom_factor(zoom);
            self.zoom_applied = zoom;
        }
    }

    /// Il sistema è passato da chiaro a scuro (o viceversa) e l'app lo segue: i colori cambiano da soli, i font
    /// indicati dal tema no.
    fn sync_system_theme(&mut self, ctx: &egui::Context) {
        if self
            .system_theme_applied
            .is_some_and(|applied| applied != system_theme(ctx))
        {
            self.apply_theme(ctx);
        }
    }

    /// Zoom cambiato da tastiera (Ctrl +/−, gestito da egui): lo si riporta nei limiti e lo si salva.
    fn sync_zoom(&mut self, ctx: &egui::Context) {
        let wanted = (ctx.zoom_factor() * 100.0).round() / 100.0;
        let current = wanted.clamp(*ZOOM_RANGE.start(), *ZOOM_RANGE.end());
        if (current - wanted).abs() > 0.001 {
            ctx.set_zoom_factor(current);
        }
        if (current - self.zoom_applied).abs() > 0.001 {
            self.zoom_applied = current;
            self.settings.appearance.zoom = current;
            self.save_settings();
        }
    }

    /// La dimensione minima della finestra segue lo zoom, così l'interfaccia ha sempre almeno
    /// [`MIN_WINDOW_SIZE`] punti; mai oltre il 90% del monitor, che con lo zoom alto su uno schermo piccolo non
    /// basterebbe. Il comando è in punti (egui lo converte con lo zoom corrente): si ripete solo quando cambiano
    /// lo zoom o il monitor.
    fn sync_min_size(&mut self, ctx: &egui::Context) {
        let mut size = egui::Vec2::from(MIN_WINDOW_SIZE);
        if let Some(monitor) = ctx.input(|i| i.viewport().monitor_size) {
            size = size.min(monitor * 0.9);
        }
        let now = (size.round(), ctx.zoom_factor());
        if self.min_size_sent != Some(now) {
            self.min_size_sent = Some(now);
            ctx.send_viewport_cmd(egui::ViewportCommand::MinInnerSize(now.0));
        }
    }

    fn show_settings_window(&mut self, ctx: &egui::Context) {
        let theme_covered = self.workspace_theme().is_some();
        let Some(window) = &mut self.settings_window else {
            return;
        };
        let theme = harmonia_theme::current(ctx);
        let before = self.settings.clone();
        let env = settings_window::Env {
            theme_covered,
            dirs: &self.dirs,
            themes: &self.themes,
            font_problems: &self.font_problems,
            backend: &self.backend,
            repo: self.repo.as_ref().and_then(repo_view::RepoView::handle),
            global_env: &self.workspaces.global_env,
        };
        let mut events = Vec::new();
        let open = window.show(ctx, &theme, &mut self.settings, &env, &mut events);
        if !open {
            self.settings_window = None;
        }
        if self.settings != before {
            if self.settings.appearance != before.appearance {
                self.apply_theme(ctx);
            }
            if self.settings.shortcuts != before.shortcuts {
                self.keymap = shortcuts::Keymap::new(&self.settings.shortcuts);
            }
            self.apply_settings(ctx);
            self.save_settings();
        }
        for event in events {
            match event {
                settings_window::Event::OpenThemeEditor => self.open_theme_editor(ctx),
                settings_window::Event::CheckUpdates => self.updater.check_now(ctx),
                settings_window::Event::EditGlobalEnv => self.open_tools(tools_window::Target::Global),
            }
        }
    }

    fn reload_themes(&mut self, ctx: &egui::Context) {
        let started = Instant::now();
        self.themes = ThemeSet::with_user_dir(&self.dirs.themes());
        log_diagnostics(self.themes.load_diagnostics());
        self.theme_names = theme_names(&self.themes);
        self.apply_theme(ctx);
        tracing::info!(elapsed = ?started.elapsed(), "temi ricaricati");
    }

    /// Co-autori salvati: valgono per tutti i repository.
    fn change_co_authors(&mut self, change: working_copy_view::CoAuthorChange, ctx: &egui::Context) {
        let list = &mut self.settings.git.co_authors;
        match change {
            working_copy_view::CoAuthorChange::Save(author) => list.push(author),
            working_copy_view::CoAuthorChange::Forget(author) => list.retain(|a| a != &author),
        }
        self.apply_settings(ctx);
        self.save_settings();
    }

    /// Salva lo stato e installa l'aggiornamento scaricato. Su Windows il processo termina dentro
    /// `install` (l'installer riapre l'app); altrove si riapre la nuova versione e si chiude questa.
    fn install_update(&mut self, downloaded: harmonia_update::Downloaded, ctx: &egui::Context) {
        if let Some((k, l)) = layout::take_dirty(ctx) {
            self.settings.layouts.insert(k, l);
        }
        self.save_settings();
        self.save_workspaces();
        let installed = downloaded.install().map_err(|e| e.to_string()).and_then(|()| {
            harmonia_update::relaunch().map_err(|e| tr().update_relaunch_failed(&e.to_string()))
        });
        match installed {
            Ok(()) => {
                self.exit_confirmed = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            Err(error) => self.updater.install_failed(error),
        }
    }

    fn show_updater(&mut self, ctx: &egui::Context) {
        let theme = harmonia_theme::current(ctx);
        let (event, changed) = self.updater.show(ctx, &theme, &mut self.settings.updates);
        if changed {
            self.save_settings();
        }
        if let Some(updater::Event::Install(downloaded)) = event {
            if self.unsaved().is_empty() {
                self.install_update(downloaded, ctx);
            } else {
                self.exit_request = Some(ExitRequest::Install(Box::new(downloaded)));
            }
        }
    }

    fn save_settings(&mut self) {
        let saved = self.settings.save(&self.dirs.settings_file());
        if let Err(error) = &saved
            && !self.settings_failed
        {
            self.toasts
                .push(toast::Kind::Error, tr().settings_not_saved(), error.to_string());
        }
        self.settings_failed = saved.is_err();
    }

    /// Cosa si perde o si interrompe uscendo adesso, una riga per voce.
    fn unsaved(&self) -> Vec<String> {
        let name = |p: &std::path::Path| RepoEntry::new(p.to_path_buf()).name();
        let mut lines = Vec::new();
        let open = self.repo.iter().map(|r| (r.path(), r.has_unsaved(), r.is_busy()));
        let parked = self
            .parked
            .iter()
            .map(|(p, w)| (p.as_path(), w.has_draft(), w.is_busy()));
        for (path, text, busy) in open.chain(parked) {
            if text {
                lines.push(tr().quit_unsaved(&name(path)));
            }
            if busy {
                lines.push(tr().quit_writing(&name(path)));
            }
        }
        if self
            .theme_editor
            .as_ref()
            .is_some_and(theme_editor::ThemeEditor::dirty)
        {
            lines.push(tr().quit_theme().to_owned());
        }
        if self
            .settings_window
            .as_ref()
            .is_some_and(settings_window::SettingsWindow::git_unsaved)
        {
            lines.push(tr().quit_git_settings().to_owned());
        }
        lines.extend(self.command_runs.quit_lines());
        lines
    }

    /// Chiusura della finestra chiesta (menu, scorciatoia, pulsante di sistema): se c'è qualcosa da perdere si ferma e
    /// si chiede conferma.
    fn guard_close(&mut self, ctx: &egui::Context) {
        if self.exit_confirmed || !ctx.input(|i| i.viewport().close_requested()) || self.unsaved().is_empty()
        {
            return;
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        // Chiusa dalla barra delle applicazioni mentre era ridotta a icona: la domanda va vista.
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        self.exit_request.get_or_insert(ExitRequest::Quit);
    }

    fn show_exit_dialog(&mut self, ctx: &egui::Context) {
        if self.exit_request.is_none() {
            return;
        }
        let lines = self.unsaved();
        let answer = ask(ctx, "exit-confirm", 440.0, |ui| {
            ui.heading(tr().quit_title());
            ui.label(tr().quit_lost());
            for line in &lines {
                ui.label(format!("• {line}"));
            }
            ui.add_space(8.0);
            answer_row(ui, tr().back(), |ui| ui.button(tr().quit_anyway()).clicked())
        });
        // Scritture finite intanto e niente altro in sospeso: non c'è più niente da chiedere.
        if answer == Some(Answer::Confirm) || lines.is_empty() {
            match self.exit_request.take() {
                Some(ExitRequest::Install(downloaded)) => self.install_update(*downloaded, ctx),
                _ => {
                    self.exit_confirmed = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        } else if answer == Some(Answer::Cancel)
            && let Some(ExitRequest::Install(downloaded)) = self.exit_request.take()
        {
            self.updater.postpone(*downloaded);
        }
    }

    /// Scrittura fallita su un repo: va nel report delle operazioni, o in un avviso se ce n'è già uno in attesa.
    fn report_failed_write(&mut self, path: &std::path::Path, f: working_copy_view::FailedWrite) {
        if self.pending_report.is_some() {
            // C'è già un report in attesa: questo errore non lo sostituisce (andrebbe perso), resta in un avviso.
            self.toasts.push(toast::Kind::Error, f.label, f.error);
        } else {
            let entry = RepoEntry::new(path.to_path_buf());
            self.pending_report = Some(BulkRun::failed(f.label, entry, f.error, f.failures, f.elapsed));
        }
    }

    /// Scritture lasciate in corso nei repo messi da parte: se ne ritira l'esito.
    fn poll_parked(&mut self) {
        if self.parked.is_empty() {
            return;
        }
        let mut failed = Vec::new();
        self.parked.retain_mut(|(path, working)| {
            working.poll();
            failed.extend(working.take_failed().map(|f| (path.clone(), f)));
            working.worth_keeping()
        });
        for (path, f) in failed {
            self.report_failed_write(&path, f);
        }
    }

    fn toolbar(&mut self, ui: &mut egui::Ui) {
        layout::wrapped(ui, |ui| {
            let state = self.command_state();
            let busy = state.net_busy;
            let fired = self.fired;
            let ctx = ui.ctx().clone();
            let keys = self.keymap.clone();
            // Tooltip con la scorciatoia; `run` = clic o scorciatoia, solo se il pulsante è abilitato.
            let tip = |text: &str, a: shortcuts::Action| match keys.hint(&ctx, a) {
                h if h.is_empty() => text.to_owned(),
                h => format!("{text} ({h})"),
            };
            let run =
                |r: &egui::Response, a: shortcuts::Action| r.clicked() || (r.enabled() && fired == Some(a));
            // Pulsante con icona: `true` se va eseguito. `why_not`: perché è disabilitato.
            let button = |ui: &mut egui::Ui,
                          enabled: bool,
                          icon: icons::Icon,
                          label: &str,
                          hint: &str,
                          why_not: &str,
                          action: shortcuts::Action| {
                let r = ui
                    .add_enabled(enabled, egui::Button::new(icons::label(icon, label)))
                    .on_hover_text(tip(hint, action))
                    .on_disabled_hover_text(why_not);
                run(&r, action)
            };
            let fetch_label = if self.center == Center::Dashboard {
                "Fetch All"
            } else {
                "Fetch"
            };
            let can_fetch = state.can_fetch;
            // Tooltip dei pulsanti disabilitati: perché non si possono usare adesso.
            let blocked = |hint: &'static str| if busy { tr().network_busy() } else { hint };
            let no_fetch = match &self.dashboard {
                Some(d) if !busy && !can_fetch && self.center == Center::Dashboard => {
                    d.no_targets().unwrap_or(tr().fetch_hint())
                }
                _ => blocked(tr().fetch_hint()),
            };
            // Nessun repo su cui agire: come Fetch All.
            let no_targets = self.dashboard.as_ref().and_then(DashboardView::no_targets);
            let mut fetch_remote: Option<String> = None;
            let fetch_button = ui
                .horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 1.0;
                    let r = ui.visuals().widgets.inactive.corner_radius;
                    let left = egui::CornerRadius { ne: 0, se: 0, ..r };
                    let right = egui::CornerRadius { nw: 0, sw: 0, ..r };
                    let main = ui
                        .add_enabled(
                            can_fetch,
                            egui::Button::new(icons::label(icons::Icon::Fetch, fetch_label))
                                .corner_radius(left),
                        )
                        .on_hover_text(tip(tr().fetch_hint(), shortcuts::Action::Fetch))
                        .on_disabled_hover_text(no_fetch);
                    ui.add_enabled_ui(can_fetch, |ui| {
                        let arrow = egui::Button::new(icons::Icon::Dropdown.rich()).corner_radius(right);
                        egui::containers::menu::MenuButton::from_button(arrow)
                            .ui(ui, |ui| {
                                ui.label(RichText::new(tr().fetch_from_menu()).small());
                                if menu_item(ui, tr().fetch_all_remotes(), None, None) {
                                    fetch_remote = Some(String::new());
                                }
                                ui.separator();
                                if let Some(remote) = menu_bar::remote_items(ui, &self.fetch_remote_choices())
                                {
                                    fetch_remote = Some(remote);
                                }
                            })
                            .0
                            .on_hover_text(tr().fetch_pick_remote())
                            .on_disabled_hover_text(no_fetch);
                    });
                    main
                })
                .inner;
            if run(&fetch_button, shortcuts::Action::Fetch) {
                self.start_fetch(ui.ctx());
            }
            match fetch_remote {
                Some(r) if r.is_empty() => self.start_fetch(ui.ctx()),
                Some(r) => self.start_fetch_remote(r, &ui.ctx().clone()),
                None => {}
            }
            // In dashboard Pull e Push sono operazioni di massa con anteprima; nel repo agiscono su quello aperto.
            if state.in_dashboard {
                if button(
                    ui,
                    state.can_bulk,
                    icons::Icon::Pull,
                    "Pull All",
                    tr().pull_all_hint(),
                    blocked(no_targets.unwrap_or(tr().pull_all_hint())),
                    shortcuts::Action::Pull,
                ) {
                    self.open_bulk(bulk_dialog::BulkKind::PullAll);
                }
                if button(
                    ui,
                    state.can_bulk,
                    icons::Icon::Push,
                    "Push All",
                    tr().push_all_hint(),
                    blocked(no_targets.unwrap_or(tr().push_all_hint())),
                    shortcuts::Action::Push,
                ) {
                    self.open_bulk(bulk_dialog::BulkKind::PushAll);
                }
            } else {
                if button(
                    ui,
                    state.can_net,
                    icons::Icon::Pull,
                    "Pull",
                    tr().pull_hint(),
                    blocked(tr().pull_hint()),
                    shortcuts::Action::Pull,
                ) {
                    self.open_net_dialog(net_dialog::Kind::Pull(prefs::get().pull_mode));
                }
                if button(
                    ui,
                    state.can_net,
                    icons::Icon::Push,
                    "Push",
                    tr().push_hint(),
                    blocked(tr().push_hint()),
                    shortcuts::Action::Push,
                ) {
                    self.open_net_dialog(net_dialog::Kind::Push { force: false });
                }
            }
            // Come la voce del menu: niente stash mentre gira un'altra scrittura sul repo.
            let no_stash = match &self.repo {
                Some(repo) if state.in_repo && repo.is_busy() => tr().wc_busy(),
                Some(repo) if state.in_repo => repo.stash_blocked().unwrap_or(tr().stash_hint()),
                _ => tr().stash_hint(),
            };
            if button(
                ui,
                state.can_stash,
                icons::Icon::Stash,
                "Stash",
                tr().stash_hint(),
                no_stash,
                shortcuts::Action::Stash,
            ) && let Some(repo) = &mut self.repo
            {
                repo.open_stash_dialog();
            }
            self.commands_button(ui, &state);
            ui.separator();
            ui.add_enabled_ui(state.can_bulk, |ui| {
                ui.menu_button(icons::label(icons::Icon::Bulk, tr().bulk_ops()), |ui| {
                    for kind in bulk_dialog::BulkKind::MENU {
                        if menu_item(ui, kind.title(), None, None) {
                            self.open_bulk(kind);
                        }
                    }
                })
                .response
                .on_disabled_hover_text(blocked(match no_targets {
                    Some(reason) if state.in_dashboard => reason,
                    _ => tr().bulk_ops_hint(),
                }));
            });
            ui.separator();
            let can_refresh = self.center != Center::Welcome;
            if button(
                ui,
                can_refresh,
                icons::Icon::Refresh,
                tr().refresh(),
                tr().refresh_hint(),
                tr().refresh_hint(),
                shortcuts::Action::Refresh,
            ) {
                match self.center {
                    Center::Repo => {
                        // Se l'apertura era fallita si riprova.
                        if let Some(path) = self.repo.as_ref().map(|r| r.path().to_path_buf()) {
                            self.open_repo(&path, ui.ctx());
                        }
                    }
                    Center::Dashboard => {
                        if let Some(d) = &mut self.dashboard {
                            d.refresh_all(ui.ctx());
                        }
                    }
                    Center::Welcome => {}
                }
            }
        });
    }

    /// Pulsante «Comandi» della toolbar: i comandi configurati del repository in vista o, in dashboard, quelli del
    /// workspace da lanciare su tutti i repo. Le voci sono le stesse del menu Repository.
    fn commands_button(&mut self, ui: &mut egui::Ui, state: &command_state::CommandState) {
        let (enabled, why_not) = if state.in_dashboard {
            let reason = self.dashboard.as_ref().and_then(DashboardView::no_targets);
            let why = if state.net_busy {
                tr().network_busy()
            } else {
                reason.unwrap_or(tr().tools_toolbar_hint())
            };
            (state.can_bulk, why)
        } else {
            (state.in_repo, tr().tools_toolbar_hint())
        };
        let mut chosen = None;
        ui.add_enabled_ui(enabled, |ui| {
            ui.menu_button(icons::label(icons::Icon::Terminal, tr().tools_run_menu()), |ui| {
                // Le voci si costruiscono solo a menu aperto.
                let scope = if state.in_dashboard {
                    let ws = self.active_ws.as_ref().and_then(|id| self.workspaces.get(id));
                    ws.map(|w| menu_bar::CommandScope::Workspace {
                        id: w.id.clone(),
                        commands: w.tools.commands.clone(),
                    })
                } else {
                    self.repo.as_ref().map(|r| menu_bar::CommandScope::Repo {
                        path: r.path().to_path_buf(),
                        commands: self.repo_commands(),
                        running: self.repo_command_running(),
                    })
                };
                if let Some(scope) = scope {
                    menu_bar::command_items(ui, &mut chosen, scope);
                }
            })
            .response
            .on_hover_text(tr().tools_toolbar_hint())
            .on_disabled_hover_text(why_not);
        });
        if let Some(command) = chosen {
            self.run_palette_command(command, &ui.ctx().clone());
        }
    }

    /// Layout dei pannelli: carica quello del workspace attivo quando cambia; salva le modifiche a mouse
    /// rilasciato (al più una volta al secondo), al cambio di workspace e alla chiusura.
    fn sync_layout(&mut self, ctx: &egui::Context) {
        let key = self
            .active_ws
            .as_ref()
            .map_or_else(|| layout::GLOBAL.to_owned(), |id| id.0.clone());
        let switching = self.layout_key.as_deref() != Some(key.as_str());
        let closing = ctx.input(|i| i.viewport().close_requested());
        let idle = !ctx.input(|i| i.pointer.any_down());
        if (switching || closing || (idle && self.layout_saved.elapsed() >= Duration::from_secs(1)))
            && let Some((k, l)) = layout::take_dirty(ctx)
        {
            self.settings.layouts.insert(k, l);
            self.save_settings();
            self.layout_saved = Instant::now();
        }
        if switching {
            let saved = self.settings.layouts.get(&key).cloned().unwrap_or_default();
            layout::load(ctx, &key, saved);
            self.layout_key = Some(key);
        }
    }

    fn handle_shortcut(&mut self, action: shortcuts::Action, ctx: &egui::Context) {
        use shortcuts::Action as A;
        match action {
            // Con un'operazione di rete in corso i pulsanti sono disabilitati: senza avviso scorciatoia e palette
            // non farebbero niente.
            A::Fetch | A::Pull | A::Push if self.net_busy() && self.center != Center::Welcome => {
                self.warn_net_busy();
            }
            A::Fetch | A::Pull | A::Push
                if self.center == Center::Dashboard
                    && self.dashboard.as_ref().is_some_and(|d| d.no_targets().is_some()) =>
            {
                if let Some(reason) = self.dashboard.as_ref().and_then(DashboardView::no_targets) {
                    self.warn(action.label(), reason);
                }
            }
            // Senza il repository o il workspace su cui agire: lo si dice, invece di non fare niente.
            A::Fetch | A::Pull | A::Push | A::Refresh if self.center == Center::Welcome => {
                self.warn(action.label(), tr().need_repo());
            }
            A::Commit | A::Stash if self.center != Center::Repo || self.repo.is_none() => {
                self.warn(action.label(), tr().need_repo());
            }
            A::History | A::WorkingCopy | A::Undo | A::Reflog if self.repo.is_none() => {
                self.warn(action.label(), tr().need_repo());
            }
            // Repo ancora in apertura, o non apribile: i pulsanti sono disabilitati.
            A::Fetch | A::Pull | A::Push
                if self.center == Center::Repo && self.repo.as_ref().is_some_and(|r| !r.is_open()) =>
            {
                self.warn_not_ready(action.label());
            }
            A::Commit | A::Stash if self.repo.as_ref().is_some_and(|r| r.not_ready().is_some()) => {
                self.warn_not_ready(action.label());
            }
            A::Undo | A::Reflog if self.repo.as_ref().is_some_and(|r| !r.is_open()) => {
                self.warn_not_ready(action.label());
            }
            A::Dashboard | A::Search | A::Timeline if self.active_ws.is_none() => {
                self.warn(action.label(), tr().need_workspace());
            }
            // Un'altra scrittura sul repo è in corso: come per le voci del menu, che sono disabilitate.
            A::Undo if self.repo.as_ref().is_some_and(repo_view::RepoView::is_busy) => {
                self.warn(tr().action_undo(), tr().wc_busy());
            }
            A::Stash
                if self.center == Center::Repo
                    && self.repo.as_ref().is_some_and(repo_view::RepoView::is_busy) =>
            {
                self.warn("Stash", tr().wc_busy());
            }
            // Il pulsante è disabilitato senza modifiche: senza avviso la scorciatoia non farebbe niente.
            A::Stash
                if self.center == Center::Repo
                    && self
                        .repo
                        .as_ref()
                        .is_some_and(|r| r.has_status() && !r.can_stash()) =>
            {
                let reason = self.repo.as_ref().and_then(repo_view::RepoView::stash_blocked);
                self.warn("Stash", reason.unwrap_or(tr().stash_nothing()));
            }
            // Azioni della toolbar: le esegue il pulsante, che conosce le condizioni per abilitarle.
            A::Refresh | A::Fetch | A::Pull | A::Push | A::Stash => self.fired = Some(action),
            A::Commit => {
                if self.center == Center::Repo
                    && let Some(repo) = &mut self.repo
                {
                    repo.request_commit();
                }
            }
            A::Dashboard => {
                if let Some(id) = self.active_ws.clone() {
                    self.select_workspace(&id, ctx);
                }
            }
            A::History | A::WorkingCopy => {
                if let Some(repo) = &mut self.repo {
                    repo.show_working_copy(action == A::WorkingCopy);
                    self.show_repo(ctx);
                }
            }
            A::Search | A::Timeline => {
                // Sempre la dashboard del workspace attivo (ricreata se serve).
                if let Some(id) = self.active_ws.clone() {
                    self.select_workspace(&id, ctx);
                    if let Some(d) = &mut self.dashboard {
                        d.show_tab(action == A::Search);
                    }
                }
            }
            A::Palette => {
                if self.palette.is_some() {
                    self.close_palette(ctx);
                } else {
                    self.open_palette(ctx);
                }
            }
            A::Settings => self.open_settings(ctx),
            A::OpenRepo => self.open_repo_dialog(),
            A::Undo | A::Reflog => {
                self.show_repo(ctx);
                if let Some(repo) = &mut self.repo {
                    if action == A::Undo {
                        repo.open_undo();
                    } else {
                        repo.open_reflog(ctx);
                    }
                }
            }
            A::Terminal => self.open_terminal_here(ctx),
            A::Quit => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
        }
    }

    fn open_palette(&mut self, ctx: &egui::Context) {
        let items = self.palette_items(ctx);
        self.palette = Some(command_palette::CommandPalette::new(items, &self.palette_recent));
    }

    fn close_palette(&mut self, ctx: &egui::Context) {
        self.palette = None;
        if self.palette_preview.take().is_some() {
            self.apply_theme(ctx);
        }
    }

    /// Comandi eseguibili nel contesto corrente, nell'ordine in cui compaiono a ricerca vuota.
    fn palette_items(&self, ctx: &egui::Context) -> Vec<command_palette::Item> {
        use command_palette::{Command as C, Item};
        use shortcuts::Action as A;
        let state = self.command_state();
        let mut items = Vec::new();
        for action in A::ALL {
            let available = match action {
                A::Refresh => self.center != Center::Welcome,
                A::Fetch | A::Pull | A::Push => state.can_fetch,
                A::Stash => state.can_stash,
                A::Commit => state.in_repo,
                A::Dashboard => self.active_ws.is_some(),
                A::History | A::WorkingCopy => self.repo.is_some(),
                A::Reflog => state.repo_open,
                A::Undo => state.can_undo,
                A::Search | A::Timeline => self.active_ws.is_some(),
                // Il terminale ha voci proprie più sotto, per il repo e per il workspace.
                A::Palette | A::Terminal => false,
                A::Settings | A::OpenRepo | A::Quit => true,
            };
            if available {
                let label = match action {
                    A::Fetch if state.in_dashboard => "Fetch All",
                    A::Pull if state.in_dashboard => "Pull All…",
                    A::Push if state.in_dashboard => "Push All…",
                    A::Pull => "Pull…",
                    A::Push => "Push…",
                    A::Stash => "Stash…",
                    A::Undo => tr().menu_undo(),
                    other => other.label(),
                };
                items.push(Item::new(C::Action(action), label, self.keymap.hint(ctx, action)));
            }
        }
        if state.can_bulk {
            for kind in bulk_dialog::BulkKind::MENU {
                items.push(Item::new(C::Bulk(kind), tr().palette_bulk_item(kind.title()), ""));
            }
        }
        for ws in &self.workspaces.workspaces {
            items.push(Item::new(
                C::Workspace(ws.id.clone()),
                tr().palette_workspace_item(&ws.name),
                tr().n_repos(ws.repos.len()),
            ));
        }
        // Recenti che esistono ancora (una `stat` per voce, solo all'apertura della palette).
        for recent in &self.settings.recent_repos {
            if !workspace_panel::is_repo(&recent.path) {
                continue;
            }
            let name = recent.path.file_name().map_or_else(
                || recent.path.display().to_string(),
                |n| n.to_string_lossy().into_owned(),
            );
            items.push(Item::new(
                C::RecentRepo(recent.path.clone()),
                tr().palette_recent_item(&name),
                dashboard_view::ago_unix(recent.opened),
            ));
        }
        for ws in &self.workspaces.workspaces {
            for entry in &ws.repos {
                items.push(Item::new(
                    C::Repo(ws.id.clone(), entry.clone()),
                    tr().palette_repo_item(&entry.name()),
                    ws.name.clone(),
                ));
            }
        }
        for single in &self.workspaces.singles {
            items.push(Item::new(
                C::SingleRepo(single.path.clone()),
                tr().palette_repo_item(&single.name()),
                "",
            ));
        }
        for source in self.themes.iter() {
            let Some(kind) = self.themes.kind_of(&source.id) else {
                continue;
            };
            let hint = match kind {
                ThemeKind::Light => tr().palette_light(),
                ThemeKind::Dark => tr().palette_dark(),
            };
            items.push(Item::new(
                C::Theme {
                    id: source.id.clone(),
                    kind,
                },
                tr().palette_theme_item(&source.name),
                hint,
            ));
        }
        if state.can_write {
            items.push(Item::new(C::NewBranch, tr().menu_new_branch(), ""));
            if state.can_tag {
                items.push(Item::new(C::NewTag, tr().menu_new_tag(), ""));
            }
            items.push(Item::new(C::AddRemote, tr().remote_add(), ""));
        }
        if state.can_fetch {
            for remote in self.fetch_remote_choices() {
                let label = format!("{}: {remote}", tr().fetch_from_menu());
                items.push(Item::new(C::FetchRemote(remote), label, ""));
            }
        }
        if state.in_repo && state.repo_open {
            items.push(Item::new(C::Compare, tr().menu_compare(), ""));
            items.push(Item::new(C::EditGitignore, tr().menu_edit_gitignore(), ""));
            if state.can_write {
                items.push(Item::new(C::ApplyPatch, tr().menu_apply_patch(), ""));
            }
        }
        if !state.net_busy {
            items.push(Item::new(C::CloneDialog, tr().menu_clone_repo(), ""));
        }
        items.push(Item::new(
            C::Panel(workspace_panel::PanelRequest::NewWorkspace),
            tr().menu_new_workspace(),
            "",
        ));
        items.push(Item::new(
            C::Panel(workspace_panel::PanelRequest::AddSingle),
            tr().single_add(),
            "",
        ));
        if let Some(ws) = self.active_ws.as_ref().and_then(|id| self.workspaces.get(id)) {
            self.palette_workspace_items(ws, &mut items);
        }
        if let Some(repo) = &self.repo {
            items.push(Item::new(C::OpenRepoFolder, tr().menu_open_folder(), ""));
            items.push(Item::new(
                C::OpenTerminal(TerminalTarget::Repo(repo.path().to_path_buf())),
                tr().menu_open_terminal(),
                RepoEntry::new(repo.path().to_path_buf()).name(),
            ));
            if !self.repo_command_running() {
                for command in self.repo_commands() {
                    let label = tr().tools_palette_run(&command.name);
                    let hint = command.command.clone();
                    items.push(Item::new(C::Run(command), label, hint));
                }
                items.push(Item::new(C::RunFree, tr().tools_free_command(), ""));
            }
            let target = tools_window::Target::Repo(repo.path().to_path_buf());
            let name = RepoEntry::new(repo.path().to_path_buf()).name();
            items.push(Item::new(C::EditTools(target), tr().tools_menu(), name));
        }
        for (mode, label) in menu_bar::theme_modes() {
            items.push(Item::new(
                C::Mode(mode),
                format!("{}: {label}", tr().menu_mode()),
                "",
            ));
        }
        use egui::gui_zoom::kb_shortcuts as zoom;
        for (step, label, keys) in [
            (menu_bar::Zoom::In, tr().menu_zoom_in(), zoom::ZOOM_IN),
            (menu_bar::Zoom::Out, tr().menu_zoom_out(), zoom::ZOOM_OUT),
            (menu_bar::Zoom::Reset, tr().menu_zoom_reset(), zoom::ZOOM_RESET),
        ] {
            items.push(Item::new(C::Zoom(step), label, shortcuts::display(ctx, &keys)));
        }
        items.push(Item::new(C::ShortcutWindow, tr().palette_shortcuts(), ""));
        items.push(Item::new(C::ThemeEditor, tr().palette_theme_editor(), ""));
        items.push(Item::new(C::ThemesFolder, tr().palette_open_themes_folder(), ""));
        items.push(Item::new(C::FontsFolder, tr().palette_open_fonts_folder(), ""));
        items.push(Item::new(C::OpenLogs, tr().menu_open_logs(), ""));
        items.push(Item::new(C::CheckUpdates, tr().menu_check_updates(), ""));
        items.push(Item::new(C::About, tr().menu_about(), ""));
        items
    }

    /// Gestione del workspace attivo, come nel menu Workspace.
    fn palette_workspace_items(
        &self,
        ws: &harmonia_workspace::Workspace,
        items: &mut Vec<command_palette::Item>,
    ) {
        use command_palette::{Command as C, Item};
        use workspace_panel::PanelRequest as P;
        let id = || ws.id.clone();
        let mut add = |command: C, label: &str| {
            items.push(Item::new(
                command,
                tr().palette_workspace_item(label),
                ws.name.clone(),
            ));
        };
        add(C::Panel(P::AddFolder(id())), tr().ws_add_folder());
        add(C::Panel(P::AddUrls(id())), tr().ws_add_url());
        add(C::Panel(P::Import(id())), tr().ws_import_manifest());
        add(C::Panel(P::Rename(id())), tr().ws_rename_menu());
        add(C::Panel(P::SetFolder(id())), tr().ws_set_folder_menu());
        if terminal::blocked(ws).is_none() {
            add(
                C::OpenTerminal(TerminalTarget::Workspace(id())),
                tr().menu_open_terminal(),
            );
        }
        add(
            C::EditTools(tools_window::Target::Workspace(id())),
            tr().tools_menu(),
        );
        if self.command_state().can_bulk {
            for command in &ws.tools.commands {
                add(
                    C::RunOnAll(command.command.clone()),
                    &tr().tools_palette_run_all(&command.name),
                );
            }
        }
        let identity = tr().ws_identity();
        add(
            C::WorkspaceIdentity(id()),
            &format!("{identity}: {}", tr().ws_identity_apply()),
        );
        if ws.identity.is_some() {
            add(
                C::ForgetWorkspaceIdentity(id()),
                &format!("{identity}: {}", tr().ws_identity_forget()),
            );
        }
        add(C::WorkspaceTheme(id(), None), tr().ws_global_theme());
        for (theme_id, name) in &self.theme_names {
            add(
                C::WorkspaceTheme(id(), Some(theme_id.clone())),
                &tr().theme_status(name),
            );
        }
        add(C::Panel(P::Delete(id())), tr().ws_delete_menu());
    }

    fn show_palette(&mut self, ctx: &egui::Context) {
        let Some(palette) = &mut self.palette else {
            return;
        };
        let theme = harmonia_theme::current(ctx);
        let outcome = palette.show(ctx, &theme);
        let preview = palette.preview_theme().map(str::to_owned);
        match outcome {
            None => {
                if preview != self.palette_preview {
                    self.palette_preview = preview;
                    self.apply_theme(ctx);
                }
            }
            Some(command_palette::Outcome::Closed) => self.close_palette(ctx),
            Some(command_palette::Outcome::Run(command, label)) => {
                command_palette::remember(&mut self.palette_recent, &label);
                self.palette = None;
                self.palette_preview = None;
                self.run_palette_command(command, ctx);
                self.apply_theme(ctx);
            }
        }
    }

    fn run_palette_command(&mut self, command: command_palette::Command, ctx: &egui::Context) {
        use command_palette::Command as C;
        match command {
            // Le azioni della toolbar passano dai pulsanti (stesso frame), che ne controllano le condizioni.
            C::Action(action) => self.handle_shortcut(action, ctx),
            C::Bulk(kind) => self.open_bulk(kind),
            C::Workspace(id) => self.select_workspace(&id, ctx),
            C::Repo(id, entry) => self.handle_panel(vec![PanelAction::OpenRepo(id, entry)], ctx),
            C::RecentRepo(path) => self.open_recent(&path, ctx),
            C::SingleRepo(path) => self.handle_panel(vec![PanelAction::OpenSingle(path)], ctx),
            C::Theme { id, kind } => {
                self.choose_theme(id, kind, ctx);
                self.apply_theme(ctx);
                self.warn_theme_covered();
            }
            C::ShortcutWindow => {
                if self.shortcut_window.is_some() {
                    bring_to_front(ctx, shortcut_window::ShortcutWindow::window_id());
                } else {
                    self.shortcut_window = Some(shortcut_window::ShortcutWindow::default());
                }
            }
            C::ThemeEditor => self.open_theme_editor(ctx),
            C::ThemesFolder => open_in_file_manager(&self.dirs.themes()),
            C::FontsFolder => open_in_file_manager(&self.dirs.fonts()),
            C::Settings => self.open_settings(ctx),
            C::OpenRepoDialog => self.open_repo_dialog(),
            C::CloneDialog => {
                self.app_dialog = Some(menu_bar::AppDialog::Clone {
                    url: String::new(),
                    parent: self.settings.bulk.clone_dir.clone().unwrap_or_default(),
                });
            }
            C::Panel(request) => {
                self.sidebar_visible = true;
                self.panel.request(request, &self.workspaces);
            }
            C::WorkspaceIdentity(id) => self.handle_panel(vec![PanelAction::Identity(id)], ctx),
            C::ForgetWorkspaceIdentity(id) => self.handle_panel(vec![PanelAction::ForgetIdentity(id)], ctx),
            C::WorkspaceTheme(id, theme) => self.handle_panel(vec![PanelAction::SetTheme(id, theme)], ctx),
            C::Mode(mode) => {
                self.settings.appearance.mode = mode;
                self.save_settings();
                self.apply_theme(ctx);
                self.warn_theme_covered();
            }
            C::Zoom(step) => match step {
                menu_bar::Zoom::In => egui::gui_zoom::zoom_in(ctx),
                menu_bar::Zoom::Out => egui::gui_zoom::zoom_out(ctx),
                menu_bar::Zoom::Reset => ctx.set_zoom_factor(1.0),
            },
            C::NewBranch => {
                if let Some(repo) = &mut self.repo {
                    repo.open_new_branch();
                }
            }
            C::NewTag => {
                if let Some(repo) = &mut self.repo {
                    repo.open_new_tag();
                }
            }
            C::AddRemote => {
                if let Some(repo) = &mut self.repo {
                    repo.open_add_remote();
                }
            }
            C::FetchRemote(remote) => self.start_fetch_remote(remote, ctx),
            C::Compare => {
                if let Some(repo) = &mut self.repo {
                    repo.open_compare();
                }
            }
            C::ApplyPatch => {
                if let Some(repo) = &mut self.repo {
                    repo.apply_patch(ctx);
                }
            }
            C::EditGitignore => {
                if let Some(repo) = &mut self.repo {
                    repo.open_gitignore();
                }
            }
            C::OpenRepoFolder => {
                if let Some(repo) = &self.repo {
                    open_in_file_manager(repo.path());
                }
            }
            C::OpenTerminal(target) => self.open_terminal(&target, ctx),
            C::Run(c) => self.run_repo_command(c.name, c.command, ctx),
            C::RunFree => self.open_free_command(),
            C::EditTools(target) => self.open_tools(target),
            C::RunOnAll(line) => self.open_bulk_with(bulk_dialog::BulkKind::Command, Some(line)),
            C::OpenLogs => open_in_file_manager(&self.dirs.logs),
            C::About => self.app_dialog = Some(menu_bar::AppDialog::About),
            C::CheckUpdates => self.updater.check_now(ctx),
        }
    }

    /// Rende `id` il tema dell'app per il suo tipo e salva. Deve vedersi: si passa alla sua modalità, salvo che il
    /// sistema la segua già.
    fn choose_theme(&mut self, id: String, kind: ThemeKind, ctx: &egui::Context) {
        let system = ctx.input(|i| i.raw.system_theme);
        let a = &mut self.settings.appearance;
        // Se un tema modificato è passato da chiaro a scuro (o viceversa), non può restare anche nell'altro posto.
        let wanted = match kind {
            ThemeKind::Light => {
                if a.dark_theme == id {
                    a.dark_theme = harmonia_theme::BASE_DARK.to_owned();
                }
                a.light_theme = id;
                (ThemeMode::Light, egui::Theme::Light)
            }
            ThemeKind::Dark => {
                if a.light_theme == id {
                    a.light_theme = harmonia_theme::BASE_LIGHT.to_owned();
                }
                a.dark_theme = id;
                (ThemeMode::Dark, egui::Theme::Dark)
            }
        };
        if !(a.mode == ThemeMode::System && system == Some(wanted.1)) {
            a.mode = wanted.0;
        }
        self.save_settings();
    }

    fn open_settings(&mut self, ctx: &egui::Context) {
        if self.settings_window.is_some() {
            bring_to_front(ctx, settings_window::SettingsWindow::window_id());
        } else {
            self.settings_window = Some(settings_window::SettingsWindow::new(
                settings_window::Section::default(),
            ));
        }
    }

    fn open_repo_dialog(&mut self) {
        let path = self.proposed_repo_path();
        self.app_dialog = Some(menu_bar::AppDialog::OpenRepo { path });
    }

    /// Cartella proposta da «Apri repository»: quella che contiene il repo aperto.
    fn proposed_repo_path(&self) -> String {
        self.repo
            .as_ref()
            .and_then(|r| r.path().parent())
            .map(|p| p.display().to_string())
            .unwrap_or_default()
    }

    fn show_shortcut_window(&mut self, ctx: &egui::Context) {
        let Some(window) = &mut self.shortcut_window else {
            return;
        };
        let theme = harmonia_theme::current(ctx);
        let before = self.settings.shortcuts.clone();
        let open = window.show(ctx, &theme, &mut self.settings.shortcuts);
        if self.settings.shortcuts != before {
            self.keymap = shortcuts::Keymap::new(&self.settings.shortcuts);
            self.save_settings();
        }
        if !open {
            self.shortcut_window = None;
        }
    }

    fn open_theme_editor(&mut self, ctx: &egui::Context) {
        // Già aperto: può contenere modifiche non salvate, non si ricrea.
        if self.theme_editor.is_some() {
            bring_to_front(ctx, theme_editor::ThemeEditor::window_id());
            return;
        }
        let active = harmonia_theme::current(ctx).id.clone();
        self.theme_editor = Some(theme_editor::ThemeEditor::new(
            self.dirs.themes(),
            self.dirs.fonts(),
            &self.themes,
            &active,
        ));
        self.apply_theme(ctx);
    }

    fn show_theme_editor(&mut self, ctx: &egui::Context) {
        let Some(editor) = &mut self.theme_editor else {
            return;
        };
        let theme = harmonia_theme::current(ctx);
        let a = &self.settings.appearance;
        editor.set_fonts_overridden(a.ui_font.is_some() || a.mono_font.is_some());
        editor.set_density_overridden(a.density.is_some());
        match editor.show(ctx, &self.themes, &theme) {
            None => {}
            Some(theme_editor::EditorEvent::PreviewChanged) => self.apply_theme(ctx),
            Some(theme_editor::EditorEvent::Saved { id, kind }) => {
                self.choose_theme(id, kind, ctx);
                self.reload_themes(ctx);
                self.warn_theme_covered();
            }
            Some(theme_editor::EditorEvent::Deleted(id)) => {
                let a = &mut self.settings.appearance;
                if a.light_theme == id {
                    a.light_theme = harmonia_theme::BASE_LIGHT.to_owned();
                }
                if a.dark_theme == id {
                    a.dark_theme = harmonia_theme::BASE_DARK.to_owned();
                }
                // Anche i workspace che lo usavano: tornano al tema globale.
                let mut changed = false;
                for ws in &mut self.workspaces.workspaces {
                    if ws.theme.as_deref() == Some(id.as_str()) {
                        ws.theme = None;
                        changed = true;
                    }
                }
                if changed {
                    self.save_workspaces();
                }
                self.save_settings();
                self.reload_themes(ctx);
            }
            Some(theme_editor::EditorEvent::Closed) => {
                self.theme_editor = None;
                self.apply_theme(ctx);
            }
        }
    }
}

fn settings_workers(settings: &Settings) -> usize {
    settings
        .jobs
        .max_concurrency
        .unwrap_or_else(harmonia_workspace::jobs::default_workers)
}

/// Tema chiaro o scuro del sistema; se non si conosce, quello che egui userebbe al suo posto.
fn system_theme(ctx: &egui::Context) -> egui::Theme {
    ctx.input(|i| i.raw.system_theme)
        .unwrap_or_else(|| ctx.options(|o| o.fallback_theme))
}

fn theme_names(set: &ThemeSet) -> Vec<(String, String)> {
    set.iter().map(|s| (s.id.clone(), s.name.clone())).collect()
}

/// Ultimo percorso che non si è riusciti ad aprire: lo chiedono viste senza accesso agli avvisi, lo mostra l'app.
static OPEN_FAILED: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// Segnala che `path` non si è potuto aprire: un avviso compare nello stesso frame.
pub(crate) fn report_open_failure(path: &std::path::Path, error: &dyn std::fmt::Display) {
    tracing::warn!(%error, path = %path.display(), "impossibile aprire il percorso");
    *sync::lock(&OPEN_FAILED) = Some(format!("{}: {error}", path.display()));
}

/// Apre una cartella, o un file con la sua applicazione.
pub(crate) fn open_in_file_manager(path: &std::path::Path) {
    // Con i separatori del sistema: Esplora file non accetta `/`.
    let path: std::path::PathBuf = path.components().collect();
    // Se il percorso non c'è Esplora file apre Documenti, senza errori.
    if !path.exists() {
        report_open_failure(&path, &tr().open_missing());
        return;
    }
    if let Err(error) = open_command(&path).spawn() {
        report_open_failure(&path, &error);
    }
}

/// Tra virgolette: Esplora file tratta la virgola come separatore di argomenti.
#[cfg(windows)]
fn open_command(path: &std::path::Path) -> std::process::Command {
    use std::os::windows::process::CommandExt;
    let mut command = std::process::Command::new("explorer");
    command.raw_arg(format!("\"{}\"", path.display()));
    command
}

#[cfg(not(windows))]
fn open_command(path: &std::path::Path) -> std::process::Command {
    let program = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let mut command = std::process::Command::new(program);
    command.arg(path);
    command
}

/// Sistema e versione di git nel log: le prime informazioni da chiedere in una segnalazione. `git --version` gira
/// su un thread a parte per non ritardare il primo frame.
fn log_environment() {
    let spawned = std::thread::Builder::new().name("env-info".into()).spawn(|| {
        let git = harmonia_git::git_version().unwrap_or_else(|e| format!("non disponibile ({e})"));
        tracing::info!(os = std::env::consts::OS, arch = std::env::consts::ARCH, %git, "ambiente");
    });
    if let Err(error) = spawned {
        tracing::warn!(%error, "impossibile leggere la versione di git");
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

impl HarmoniaApp {
    fn bench_step(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        let (Some(bench), Some(history)) =
            (&mut self.bench, self.repo.as_mut().and_then(|r| r.history_mut()))
        else {
            return;
        };
        if let Some(cpu) = frame.info().cpu_usage {
            if cpu > 0.008 {
                tracing::info!(
                    frame = bench.loading.len() + bench.loaded.len(),
                    ms = cpu * 1000.0,
                    loading = history.is_loading(),
                    "frame lento"
                );
            }
            if history.is_loading() {
                bench.loading.push(cpu)
            } else {
                bench.loaded.push(cpu)
            }
        }
        // Salto "primo" di righe: ogni frame mostra righe mai disegnate (caso peggiore per la cache del testo).
        bench.offset += 7919.0;
        history.bench_offset = Some(bench.offset);
        if bench.loaded.len() >= ScrollBench::FRAMES {
            ScrollBench::report("durante il caricamento", &mut bench.loading);
            ScrollBench::report("a caricamento finito", &mut bench.loaded);
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            self.bench = None;
            return;
        }
        ctx.request_repaint();
    }
}

impl eframe::App for HarmoniaApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        text_menu::deliver(ctx);
        self.guard_close(ctx);
        self.sync_layout(ctx);
        let capturing = self
            .shortcut_window
            .as_ref()
            .is_some_and(shortcut_window::ShortcutWindow::is_capturing)
            || self
                .settings_window
                .as_ref()
                .is_some_and(settings_window::SettingsWindow::is_capturing);
        // Con una finestra modale aperta le scorciatoie non agiscono sulla vista dietro (un Fetch partito sotto la
        // finestra di Pull, un commit…): resta solo quella della palette, per chiuderla.
        let modal_open = ctx.memory(|m| m.top_modal_layer().is_some());
        if !capturing
            && (!modal_open || self.palette.is_some())
            && let Some(action) = self.keymap.consume(ctx)
            && (!modal_open || action == shortcuts::Action::Palette)
        {
            self.handle_shortcut(action, ctx);
        }
        if self.themes_changed.swap(false, Ordering::AcqRel) {
            self.reload_themes(ctx);
        }
        self.updater
            .auto_check(ctx, &self.settings.updates, self.launch.started);
        if self.updater.poll(&mut self.settings.updates, &mut self.toasts) {
            self.save_settings();
        }
        if let Some(repo) = &mut self.repo {
            repo.poll(ctx);
            let failed = repo.take_failed_write();
            // Un checkout rifiutato si vede già nella sua finestra, che però compare solo nella vista del repo.
            let already_shown = self.center == Center::Repo && repo.shows_refused_checkout();
            if let Some(f) = failed.filter(|_| !already_shown) {
                let path = repo.path().to_path_buf();
                self.report_failed_write(&path, f);
            }
        }
        self.poll_parked();
        self.poll_command_runs();
        let mut actions = self.panel.poll(&mut self.workspaces);
        // Una ricerca di repository può finire mentre si lavora in un repo: non lo si lascia. L'esito è nel pannello.
        if self.center == Center::Repo {
            actions.retain(|a| !matches!(a, PanelAction::Select(_)));
        }
        self.handle_panel(actions, ctx);
        if let Some(d) = &mut self.dashboard {
            d.poll(ctx);
        }
        // Repo appena aggiornati da un fetch: ahead/behind e ref sono cambiati.
        let fetched = self
            .fetch
            .as_mut()
            .map(BulkRun::take_completed)
            .unwrap_or_default();
        // Repo clonato da File → Clona: si apre da solo, ma senza togliere l'utente da un altro repo o da una finestra.
        // In quel caso lo propone la notifica.
        let cloned = self
            .open_after_clone
            .take_if(|p| fetched.iter().any(|f| same_path(p, f)))
            .filter(|p| workspace_panel::is_repo(p));
        let stay = self.center == Center::Repo || modal_open;
        let notice = self.fetch.as_mut().and_then(BulkRun::take_notice);
        match (cloned, notice) {
            (Some(path), notice) if stay => {
                let title = notice.map_or_else(|| tr().clone_label().to_owned(), |(_, title, _)| title);
                self.toasts.push_open(title, tr().clone_open_hint(), path);
            }
            (cloned, notice) => {
                if let Some((kind, title, detail)) = notice {
                    self.toasts.push(kind, title, detail);
                }
                if let Some(path) = cloned {
                    self.open_recent(&path, ctx);
                }
            }
        }
        // Solo dopo aver ritirato repo aggiornati e notifica dell'operazione precedente: sostituirla prima li perderebbe.
        if self.pending_report.is_some() && !self.net_busy() {
            if let Some((label, error)) = self.fetch.as_ref().and_then(BulkRun::unread_error) {
                self.toasts.push(toast::Kind::Error, label, error);
            }
            self.fetch = self.pending_report.take();
        }
        self.sync_system_theme(ctx);
        self.sync_zoom(ctx);
        self.sync_min_size(ctx);
        for path in fetched {
            if let Some(d) = &mut self.dashboard {
                d.refresh_repo(&path, ctx);
            }
            if let Some(repo) = &mut self.repo
                && same_path(repo.path(), &path)
            {
                repo.refresh(ctx);
                repo.reload_history(ctx);
            }
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        self.bench_step(ui.ctx(), frame);
        // Prima della toolbar: un'azione scelta qui la eseguono i pulsanti in questo stesso frame.
        self.show_palette(&ui.ctx().clone());
        let bulk_theme = harmonia_theme::current(ui.ctx());
        self.net_dialog(&ui.ctx().clone(), &bulk_theme);
        self.show_bulk_dialog(&ui.ctx().clone(), &bulk_theme);
        self.show_command_dialog(&ui.ctx().clone(), &bulk_theme);
        self.show_theme_editor(&ui.ctx().clone());
        self.show_shortcut_window(&ui.ctx().clone());
        self.show_settings_window(&ui.ctx().clone());
        self.show_app_dialog(&ui.ctx().clone());
        self.show_updater(&ui.ctx().clone());
        self.show_exit_dialog(&ui.ctx().clone());
        let theme = harmonia_theme::current(ui.ctx());
        let tokens = &theme.ui;
        let panel_frame = Frame::new()
            .fill(tokens.panel_bg)
            .inner_margin(Margin::symmetric(8, 6));

        egui::Panel::top("menu_bar")
            .frame(
                Frame::new()
                    .fill(tokens.panel_bg)
                    .inner_margin(Margin::symmetric(6, 2)),
            )
            .show(ui, |ui| self.menu_bar(ui));

        egui::Panel::top("toolbar")
            .frame(panel_frame)
            .show(ui, |ui| self.toolbar(ui));

        egui::Panel::bottom("status_bar")
            .frame(panel_frame)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    if let Some(run) = &mut self.fetch
                        && run.in_status_bar()
                    {
                        if run.is_running() {
                            ui.spinner();
                        }
                        // Il nome dell'operazione può contenere un comando intero: si accorcia, così «Annulla» e il
                        // resto della barra restano in vista.
                        let status = run.status_text();
                        let text = RichText::new(&status).color(tokens.text).small();
                        let report = ui
                            .scope(|ui| {
                                ui.set_max_width((ui.available_width() * 0.5).max(80.0));
                                ui.add(egui::Button::new(text).frame(false).truncate())
                            })
                            .inner;
                        if report
                            .on_hover_text(format!("{status}\n\n{}", tr().show_report()))
                            .clicked()
                        {
                            run.visible = true;
                        }
                        if run.is_running() && ui.small_button(tr().cancel()).clicked() {
                            run.cancel();
                        }
                        ui.separator();
                    }
                    self.command_status(ui, &theme);
                    match (self.center, &self.repo, &self.dashboard) {
                        (Center::Repo, Some(repo), _) => repo.status_bar(ui, &theme),
                        (Center::Dashboard, _, Some(d)) => {
                            ui.label(RichText::new(d.summary()).color(tokens.text_muted).small());
                        }
                        _ => {
                            ui.label(RichText::new(tr().ready()).color(tokens.text_muted).small());
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        // Il nome del tema è la voce meno importante: se non ci sta non si mostra.
                        let name = egui::WidgetText::from(
                            RichText::new(tr().theme_status(&theme.name))
                                .color(tokens.text_muted)
                                .small(),
                        )
                        .into_galley(
                            ui,
                            Some(egui::TextWrapMode::Extend),
                            f32::INFINITY,
                            egui::TextStyle::Small,
                        );
                        if name.size().x <= ui.available_width() {
                            ui.label(name);
                        }
                        // Layout da destra: la voce degli aggiornamenti sta a sinistra del tema.
                        self.updater.status_bar(ui, &theme);
                    });
                });
            });

        let mut sidebar_visible = self.sidebar_visible;
        let sidebar_panel = crate::layout::left(ui, "sidebar", 220.0)
            .frame(panel_frame)
            .resizable(true)
            .size_range(crate::layout::side_range(ui.available_width(), 160.0, 480.0, 0.3))
            .show_collapsible(ui, &mut sidebar_visible, |ui| {
                let active_repo = if self.center == Center::Repo {
                    self.repo.as_ref().map(|r| r.path().to_path_buf())
                } else {
                    None
                };
                let split = self.center == Center::Repo && self.repo.is_some();
                let mut workspaces = |ui: &mut egui::Ui, id: &str| {
                    egui::ScrollArea::vertical()
                        .id_salt(id)
                        .auto_shrink(false)
                        .show(ui, |ui| {
                            self.panel.show(
                                ui,
                                &theme,
                                &self.theme_names,
                                &mut self.workspaces,
                                self.active_ws.as_ref(),
                                active_repo.as_deref(),
                            )
                        })
                        .inner
                };
                let actions = if split {
                    let max = (ui.available_height() - 80.0).max(60.0);
                    let top = crate::layout::top(ui, "sidebar_ws", 220.0)
                        .frame(Frame::new())
                        .resizable(true)
                        .size_range(60.0..=max)
                        .show(ui, |ui| workspaces(ui, "sidebar-ws"));
                    crate::layout::remember_height(ui.ctx(), "sidebar_ws", &top);
                    top.inner
                } else {
                    workspaces(ui, "sidebar-ws-full")
                };
                self.handle_panel(actions, ui.ctx());
                if split && let Some(repo) = &mut self.repo {
                    ui.add_space(4.0);
                    // Scorrimento e sezioni aperte sono di ogni repo.
                    ui.push_id(repo.path().to_path_buf(), |ui| repo.sidebar(ui, &theme));
                }
            });
        if let Some(panel) = &sidebar_panel {
            crate::layout::remember_width(ui.ctx(), "sidebar", panel);
        }
        self.sidebar_visible = sidebar_visible;
        // Fuori dal pannello: con la barra laterale nascosta le richieste andrebbero perse.
        if let Some(path) = self.repo.as_mut().and_then(|r| r.take_open_request()) {
            self.open_recent(&path, ui.ctx());
        }
        if let Some(change) = self.repo.as_mut().and_then(|r| r.take_co_author_change()) {
            self.change_co_authors(change, ui.ctx());
        }

        let central = egui::CentralPanel::default()
            .frame(Frame::new().fill(tokens.window_bg))
            .show(ui, |ui| {
                if let Some(run) = &mut self.fetch
                    && run.visible
                {
                    let bulk_report_panel = crate::layout::bottom(ui, "bulk_report", 180.0)
                        .resizable(true)
                        .frame(Frame::new().fill(tokens.panel_bg).inner_margin(Margin::same(8)))
                        .show(ui, |ui| {
                            ui.set_min_height(ui.available_height());
                            run.show(ui, &theme);
                        });
                    crate::layout::remember_height(ui.ctx(), "bulk_report", &bulk_report_panel);
                }
                self.show_command_output(ui, &theme);
                if self.center == Center::Repo
                    && let Some(repo) = &mut self.repo
                {
                    repo.show_bottom(ui, &theme);
                }
                Frame::new().inner_margin(Margin::same(16)).show(ui, |ui| {
                    match self.center {
                        Center::Repo => {
                            if let Some(repo) = &mut self.repo {
                                repo.show_center(ui, &theme);
                                return;
                            }
                        }
                        Center::Dashboard => {
                            let name = self
                                .active_ws
                                .as_ref()
                                .and_then(|id| self.workspaces.get(id))
                                .map(|w| w.name.clone());
                            if let (Some(d), Some(name)) = (&mut self.dashboard, name) {
                                match d.show(ui, &theme, &name) {
                                    Some(DashboardAction::OpenRepo(entry)) => {
                                        self.open_repo(&entry.path, ui.ctx())
                                    }
                                    Some(DashboardAction::CloneMissing) => {
                                        self.open_bulk(bulk_dialog::BulkKind::Clone)
                                    }
                                    Some(DashboardAction::OpenCommit(entry, id)) => {
                                        self.open_repo(&entry.path, ui.ctx());
                                        if let Some(repo) = &mut self.repo {
                                            repo.reveal(id);
                                        }
                                    }
                                    None => {}
                                }
                                return;
                            }
                        }
                        Center::Welcome => {}
                    }
                    let open_hint = self.keymap.hint(ui.ctx(), shortcuts::Action::OpenRepo);
                    if let Some(action) = self.welcome.show(
                        ui,
                        &theme,
                        &self.settings.recent_repos,
                        &self.workspaces,
                        self.active_ws.as_ref(),
                        &open_hint,
                        self.net_busy(),
                    ) {
                        self.handle_welcome(action, ui.ctx());
                    }
                });
            });
        let open_failed = sync::lock(&OPEN_FAILED).take();
        if let Some(detail) = open_failed {
            self.toasts.push(toast::Kind::Error, tr().open_failed(), detail);
        }
        if let Some(path) = self.toasts.show(ui.ctx(), &theme, central.response.rect) {
            self.open_recent(&path, ui.ctx());
        }

        self.fired = None;
        self.frames += 1;
        if self.frames == 1 {
            tracing::info!(elapsed = ?self.launch.started.elapsed(), "primo frame");
            if self.launch.exit_after_first_frame {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }
}
