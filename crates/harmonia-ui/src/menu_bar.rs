//! Barra dei menu (File, Modifica, Visualizza, Repository, Workspace, Aiuto) e finestre aperte da lì.
//!
//! Le voci non hanno logica propria: producono un [`Command`] della command palette, eseguito da
//! `run_palette_command`, così menu, palette e scorciatoie fanno esattamente la stessa cosa.

use std::path::PathBuf;

use egui::RichText;
use harmonia_i18n::tr;
use harmonia_store::ThemeMode;
use harmonia_workspace::{CustomCommand, RepoEntry, manifest};

use crate::HarmoniaApp;
use crate::browse::{self, Pick};
use crate::command_palette::Command as C;
use crate::shortcuts::Action;
use crate::terminal::TerminalTarget;
use crate::tools_window::Target;
use crate::widgets::{Answer, closes, first_field, menu_item, modal, submit_row};
use crate::workspace_panel::{IdentityChoice, PanelRequest, identity_menu, theme_menu};

/// Passo dello zoom dell'interfaccia.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Zoom {
    In,
    Out,
    Reset,
}

/// Finestre aperte dalla barra dei menu.
#[derive(Debug)]
pub enum AppDialog {
    OpenRepo { path: String },
    Clone { url: String, parent: String },
    About,
}

/// Modalità del tema con il loro nome, nell'ordine in cui si propongono.
pub(crate) fn theme_modes() -> [(ThemeMode, &'static str); 3] {
    [
        (ThemeMode::System, tr().mode_system()),
        (ThemeMode::Light, tr().mode_light()),
        (ThemeMode::Dark, tr().mode_dark()),
    ]
}

/// Voce di menu: esegue `command` se cliccata.
fn item<'a>(
    ui: &mut egui::Ui,
    chosen: &mut Option<C>,
    label: impl egui::IntoAtoms<'a>,
    hint: &str,
    enabled: bool,
    command: C,
) {
    if ui
        .add_enabled(enabled, egui::Button::new(label).shortcut_text(hint))
        .clicked()
    {
        *chosen = Some(command);
        ui.close();
    }
}

/// Voci per il fetch da un remote; restituisce quello scelto.
pub(crate) fn remote_items(ui: &mut egui::Ui, remotes: &[String]) -> Option<String> {
    if remotes.is_empty() {
        ui.label(RichText::new(tr().push_no_remote()).small());
    }
    let mut chosen = None;
    for remote in remotes {
        if menu_item(ui, remote, None, None) {
            chosen = Some(remote.clone());
        }
    }
    chosen
}

fn fetch_from_menu(ui: &mut egui::Ui, chosen: &mut Option<C>, enabled: bool, remotes: &[String]) {
    ui.add_enabled_ui(enabled, |ui| {
        ui.menu_button(tr().fetch_from_menu(), |ui| {
            if let Some(remote) = remote_items(ui, remotes) {
                *chosen = Some(C::FetchRemote(remote));
            }
        });
    });
}

/// Di chi sono i comandi offerti da [`command_items`].
pub(crate) enum CommandScope {
    /// Repository aperto: i comandi si lanciano lì; `running` se uno è già in corso.
    Repo {
        path: PathBuf,
        commands: Vec<CustomCommand>,
        running: bool,
    },
    /// Workspace attivo: i comandi si lanciano su tutti i repo, passando dalla finestra di massa.
    Workspace {
        id: harmonia_workspace::WorkspaceId,
        commands: Vec<CustomCommand>,
    },
}

/// Voci per lanciare i comandi configurati, un comando scritto al momento e la gestione di comandi e variabili.
/// Per un repository con un comando in corso, quelle che lanciano sono spente con il motivo. Usate dal menu
/// Repository e dal pulsante «Comandi» della toolbar.
pub(crate) fn command_items(ui: &mut egui::Ui, chosen: &mut Option<C>, scope: CommandScope) {
    let (commands, busy) = match &scope {
        CommandScope::Repo {
            commands, running, ..
        } => (commands.as_slice(), running.then(|| tr().tools_busy())),
        CommandScope::Workspace { commands, .. } => (commands.as_slice(), None),
    };
    if commands.is_empty() {
        ui.label(RichText::new(tr().tools_none()).small());
    }
    for command in commands {
        if menu_item(ui, &command.name, busy, Some(&command.command)) {
            *chosen = Some(match scope {
                CommandScope::Repo { .. } => C::Run(command.clone()),
                CommandScope::Workspace { .. } => C::RunOnAll(command.command.clone()),
            });
        }
    }
    ui.separator();
    match scope {
        CommandScope::Repo { path, .. } => {
            if menu_item(ui, tr().tools_free_command(), busy, None) {
                *chosen = Some(C::RunFree);
            }
            if menu_item(ui, tr().tools_menu(), None, None) {
                *chosen = Some(C::EditTools(Target::Repo(path)));
            }
        }
        CommandScope::Workspace { id, .. } => {
            let free = format!("{}…", crate::bulk_dialog::BulkKind::Command.title());
            if menu_item(ui, free, None, None) {
                *chosen = Some(C::Bulk(crate::bulk_dialog::BulkKind::Command));
            }
            if menu_item(ui, tr().tools_menu(), None, None) {
                *chosen = Some(C::EditTools(Target::Workspace(id)));
            }
        }
    }
}

/// Logo dell'applicazione per la finestra «Informazioni», o `None` se l'immagine non si decodifica.
///
/// Si decodifica alla prima apertura e la texture resta nella memoria di egui: le aperture successive non
/// rifanno il lavoro.
fn about_logo(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    let id = egui::Id::unique("about-logo");
    if let Some(logo) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)) {
        return Some(logo);
    }
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../../../app/icons/128x128.png"))
        .inspect_err(|e| tracing::warn!("logo non decodificabile: {e}"))
        .ok()?;
    let size = [
        usize::try_from(icon.width).ok()?,
        usize::try_from(icon.height).ok()?,
    ];
    let image = egui::ColorImage::from_rgba_unmultiplied(size, &icon.rgba);
    let logo = ctx.load_texture("about-logo", image, egui::TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(id, logo.clone()));
    Some(logo)
}

impl HarmoniaApp {
    pub(crate) fn menu_bar(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let keys = self.keymap.clone();
        let hint = |a: Action| keys.hint(&ctx, a);
        let state = self.command_state();
        let ws = self.active_ws.clone();
        let mut chosen: Option<C> = None;
        // Solo a menu aperto: con i menu chiusi non servono.
        let menu_open = egui::Popup::is_any_open(&ctx);
        let remote_choices = if menu_open {
            self.fetch_remote_choices()
        } else {
            Vec::new()
        };
        let repo_commands = if menu_open {
            self.repo_commands()
        } else {
            Vec::new()
        };
        let command_running = self.repo_command_running();
        let open_repo = self.repo.as_ref().map(|r| r.path().to_path_buf());
        egui::MenuBar::new().ui(ui, |ui| {
            ui.menu_button(tr().menu_file(), |ui| {
                let c = &mut chosen;
                item(
                    ui,
                    c,
                    tr().menu_new_workspace(),
                    "",
                    true,
                    C::Panel(PanelRequest::NewWorkspace),
                );
                item(
                    ui,
                    c,
                    tr().menu_open_repo(),
                    &hint(Action::OpenRepo),
                    true,
                    C::OpenRepoDialog,
                );
                item(
                    ui,
                    c,
                    tr().single_add(),
                    "",
                    true,
                    C::Panel(PanelRequest::AddSingle),
                );
                item(ui, c, tr().menu_clone_repo(), "", !state.net_busy, C::CloneDialog);
                match &ws {
                    Some(id) => item(
                        ui,
                        c,
                        tr().menu_import_manifest(),
                        "",
                        true,
                        C::Panel(PanelRequest::Import(id.clone())),
                    ),
                    // Senza workspace: la finestra "Nuovo workspace" accetta anche un manifest.
                    None => item(
                        ui,
                        c,
                        tr().menu_import_manifest(),
                        "",
                        true,
                        C::Panel(PanelRequest::NewWorkspace),
                    ),
                }
                ui.separator();
                item(
                    ui,
                    c,
                    tr().menu_quit(),
                    &hint(Action::Quit),
                    true,
                    C::Action(Action::Quit),
                );
            });
            ui.menu_button(tr().menu_edit(), |ui| {
                let c = &mut chosen;
                item(
                    ui,
                    c,
                    tr().action_search(),
                    &hint(Action::Search),
                    ws.is_some(),
                    C::Action(Action::Search),
                );
                item(
                    ui,
                    c,
                    tr().action_palette(),
                    &hint(Action::Palette),
                    true,
                    C::Action(Action::Palette),
                );
                ui.separator();
                item(
                    ui,
                    c,
                    tr().menu_settings(),
                    &hint(Action::Settings),
                    true,
                    C::Settings,
                );
            });
            ui.menu_button(tr().menu_view(), |ui| {
                let c = &mut chosen;
                item(
                    ui,
                    c,
                    "Dashboard",
                    &hint(Action::Dashboard),
                    ws.is_some(),
                    C::Action(Action::Dashboard),
                );
                item(
                    ui,
                    c,
                    "History",
                    &hint(Action::History),
                    self.repo.is_some(),
                    C::Action(Action::History),
                );
                item(
                    ui,
                    c,
                    "Working copy",
                    &hint(Action::WorkingCopy),
                    self.repo.is_some(),
                    C::Action(Action::WorkingCopy),
                );
                item(
                    ui,
                    c,
                    "Timeline",
                    &hint(Action::Timeline),
                    ws.is_some(),
                    C::Action(Action::Timeline),
                );
                ui.separator();
                ui.menu_button(tr().menu_mode(), |ui| {
                    let mode = self.settings.appearance.mode;
                    for (m, label) in theme_modes() {
                        if ui.radio(mode == m, label).clicked() {
                            chosen = Some(C::Mode(m));
                            ui.close();
                        }
                    }
                });
                let c = &mut chosen;
                item(
                    ui,
                    c,
                    tr().menu_zoom_in(),
                    &crate::shortcuts::display(&ctx, &egui::gui_zoom::kb_shortcuts::ZOOM_IN),
                    true,
                    C::Zoom(Zoom::In),
                );
                item(
                    ui,
                    c,
                    tr().menu_zoom_out(),
                    &crate::shortcuts::display(&ctx, &egui::gui_zoom::kb_shortcuts::ZOOM_OUT),
                    true,
                    C::Zoom(Zoom::Out),
                );
                item(
                    ui,
                    c,
                    tr().menu_zoom_reset(),
                    &crate::shortcuts::display(&ctx, &egui::gui_zoom::kb_shortcuts::ZOOM_RESET),
                    true,
                    C::Zoom(Zoom::Reset),
                );
                ui.separator();
                if ui
                    .checkbox(&mut self.sidebar_visible, tr().menu_sidebar())
                    .clicked()
                {
                    ui.close();
                }
            });
            ui.menu_button(tr().menu_repository(), |ui| {
                let c = &mut chosen;
                let (ok, net) = (state.can_write, state.can_net);
                let repo_shown = state.in_repo && state.repo_open;
                item(
                    ui,
                    c,
                    "Fetch",
                    &hint(Action::Fetch),
                    net,
                    C::Action(Action::Fetch),
                );
                fetch_from_menu(ui, c, net, &remote_choices);
                item(ui, c, "Pull…", &hint(Action::Pull), net, C::Action(Action::Pull));
                item(ui, c, "Push…", &hint(Action::Push), net, C::Action(Action::Push));
                item(
                    ui,
                    c,
                    "Stash…",
                    &hint(Action::Stash),
                    state.can_stash,
                    C::Action(Action::Stash),
                );
                ui.separator();
                item(ui, c, tr().menu_new_branch(), "", ok, C::NewBranch);
                item(ui, c, tr().menu_new_tag(), "", state.can_tag, C::NewTag);
                item(ui, c, tr().remote_add(), "", ok, C::AddRemote);
                ui.separator();
                item(
                    ui,
                    c,
                    tr().menu_undo(),
                    &hint(Action::Undo),
                    state.can_undo,
                    C::Action(Action::Undo),
                );
                item(
                    ui,
                    c,
                    "Reflog",
                    &hint(Action::Reflog),
                    state.repo_open,
                    C::Action(Action::Reflog),
                );
                ui.separator();
                item(ui, c, tr().menu_compare(), "", repo_shown, C::Compare);
                item(
                    ui,
                    c,
                    tr().menu_edit_gitignore(),
                    "",
                    repo_shown,
                    C::EditGitignore,
                );
                item(ui, c, tr().menu_apply_patch(), "", ok, C::ApplyPatch);
                ui.separator();
                item(
                    ui,
                    c,
                    tr().menu_open_folder(),
                    "",
                    self.repo.is_some(),
                    C::OpenRepoFolder,
                );
                if let Some(path) = open_repo {
                    item(
                        ui,
                        c,
                        tr().menu_open_terminal(),
                        &hint(Action::Terminal),
                        true,
                        C::OpenTerminal(TerminalTarget::Repo(path.clone())),
                    );
                    ui.separator();
                    ui.menu_button(tr().tools_run_menu(), |ui| {
                        let scope = CommandScope::Repo {
                            path,
                            commands: repo_commands,
                            running: command_running,
                        };
                        command_items(ui, c, scope);
                    });
                }
            });
            ui.menu_button(tr().menu_workspace(), |ui| {
                let Some(id) = ws.clone() else {
                    ui.label(RichText::new(tr().ws_none()).small());
                    return;
                };
                let c = &mut chosen;
                item(
                    ui,
                    c,
                    "Fetch All",
                    &hint(Action::Fetch),
                    state.can_bulk,
                    C::Action(Action::Fetch),
                );
                fetch_from_menu(ui, c, state.can_bulk, &remote_choices);
                item(
                    ui,
                    c,
                    "Pull All…",
                    &hint(Action::Pull),
                    state.can_bulk,
                    C::Action(Action::Pull),
                );
                item(
                    ui,
                    c,
                    "Push All…",
                    &hint(Action::Push),
                    state.can_bulk,
                    C::Action(Action::Push),
                );
                let saved = self
                    .workspaces
                    .get(&id)
                    .map(|w| w.tools.commands.as_slice())
                    .unwrap_or_default();
                ui.add_enabled_ui(state.can_bulk, |ui| {
                    ui.menu_button(tr().menu_bulk(), |ui| {
                        for kind in crate::bulk_dialog::BulkKind::MENU {
                            if menu_item(ui, kind.title(), None, None) {
                                chosen = Some(C::Bulk(kind));
                            }
                        }
                        if !saved.is_empty() {
                            ui.separator();
                        }
                        for command in saved {
                            let label = tr().tools_palette_run_all(&command.name);
                            if menu_item(ui, label, None, Some(&command.command)) {
                                chosen = Some(C::RunOnAll(command.command.clone()));
                            }
                        }
                    });
                });
                ui.separator();
                let c = &mut chosen;
                item(
                    ui,
                    c,
                    tr().ws_add_folder(),
                    "",
                    true,
                    C::Panel(PanelRequest::AddFolder(id.clone())),
                );
                item(
                    ui,
                    c,
                    tr().ws_add_url(),
                    "",
                    true,
                    C::Panel(PanelRequest::AddUrls(id.clone())),
                );
                item(
                    ui,
                    c,
                    tr().ws_import_manifest(),
                    "",
                    true,
                    C::Panel(PanelRequest::Import(id.clone())),
                );
                item(
                    ui,
                    c,
                    tr().ws_rename_menu(),
                    "",
                    true,
                    C::Panel(PanelRequest::Rename(id.clone())),
                );
                item(
                    ui,
                    c,
                    tr().ws_set_folder_menu(),
                    "",
                    true,
                    C::Panel(PanelRequest::SetFolder(id.clone())),
                );
                let blocked = self.workspaces.get(&id).and_then(crate::terminal::blocked);
                if menu_item(ui, tr().menu_open_terminal(), blocked, None) {
                    *c = Some(C::OpenTerminal(TerminalTarget::Workspace(id.clone())));
                }
                item(
                    ui,
                    c,
                    tr().tools_menu(),
                    "",
                    true,
                    C::EditTools(Target::Workspace(id.clone())),
                );
                let shown = self.workspaces.get(&id);
                let theme = shown.and_then(|w| w.theme.as_deref());
                if let Some(theme) = theme_menu(ui, &self.theme_names, theme) {
                    chosen = Some(C::WorkspaceTheme(id.clone(), theme));
                }
                match identity_menu(ui, shown.and_then(|w| w.identity.as_ref())) {
                    Some(IdentityChoice::Apply) => chosen = Some(C::WorkspaceIdentity(id.clone())),
                    Some(IdentityChoice::Forget) => chosen = Some(C::ForgetWorkspaceIdentity(id.clone())),
                    None => {}
                }
                ui.separator();
                let c = &mut chosen;
                item(
                    ui,
                    c,
                    tr().ws_delete_menu(),
                    "",
                    true,
                    C::Panel(PanelRequest::Delete(id)),
                );
            });
            ui.menu_button(tr().menu_help(), |ui| {
                let c = &mut chosen;
                item(ui, c, tr().palette_shortcuts(), "", true, C::ShortcutWindow);
                item(ui, c, tr().menu_open_logs(), "", true, C::OpenLogs);
                ui.separator();
                item(ui, c, tr().menu_check_updates(), "", true, C::CheckUpdates);
                item(ui, c, tr().menu_about(), "", true, C::About);
            });
        });
        if let Some(command) = chosen {
            self.run_palette_command(command, &ctx);
        }
    }

    /// Finestre aperte dal menu: apri repository, clona, informazioni.
    pub(crate) fn show_app_dialog(&mut self, ctx: &egui::Context) {
        if self.app_dialog.is_none() {
            return;
        }
        let busy = self.net_busy();
        let proposed_path = self.proposed_repo_path();
        let Some(dialog) = &mut self.app_dialog else {
            return;
        };
        let mut open_path: Option<PathBuf> = None;
        let mut clone: Option<RepoEntry> = None;
        let mut busy_warning = false;
        let modal = modal(ctx, "app-dialog", 480.0, |ui| {
            match dialog {
                AppDialog::OpenRepo { path } => {
                    ui.heading(tr().open_repo_title());
                    ui.label(tr().open_repo_path());
                    let row = browse::path_row(ui, path, tr().repo_path_hint(), Pick::Folder, 480.0);
                    crate::text_menu::focus_on_open(&row.field);
                    let enter = row.submitted;
                    ui.add_space(8.0);
                    let answer = submit_row(ui, tr().open(), !path.trim().is_empty(), enter);
                    if answer == Some(Answer::Confirm) {
                        open_path = Some(crate::workspace_panel::typed_path(path));
                    }
                    answer
                }
                AppDialog::Clone { url, parent } => {
                    ui.heading(tr().clone_title());
                    ui.label(tr().clone_url());
                    let url_enter = first_field(ui, url, "git@github.com:acme/orders.git", 470.0);
                    ui.label(tr().clone_parent());
                    // `|` e non `||`: il campo va disegnato comunque.
                    let enter = url_enter
                        | browse::path_row(ui, parent, tr().ws_destination_hint(), Pick::Folder, 480.0)
                            .submitted;
                    let target = manifest::dir_from_url(url.trim())
                        .filter(|_| !parent.trim().is_empty())
                        .map(|name| crate::workspace_panel::typed_path(parent).join(name));
                    if let Some(t) = &target {
                        ui.label(RichText::new(tr().clone_into(t.display())).small());
                    }
                    ui.add_space(8.0);
                    let answer = submit_row(ui, tr().clone_button(), target.is_some(), enter);
                    if answer == Some(Answer::Confirm)
                        && let Some(t) = target
                    {
                        if busy {
                            // Una sola operazione di rete alla volta: la finestra resta aperta per riprovare.
                            busy_warning = true;
                            return None;
                        }
                        let mut entry = RepoEntry::new(t);
                        entry.url = Some(url.trim().to_owned());
                        clone = Some(entry);
                    }
                    answer
                }
                AppDialog::About => {
                    ui.horizontal(|ui| {
                        if let Some(logo) = about_logo(ui.ctx()) {
                            ui.add(egui::Image::new(&logo).fit_to_exact_size(egui::vec2(64.0, 64.0)));
                            ui.add_space(8.0);
                        }
                        ui.vertical(|ui| {
                            ui.add_space(8.0);
                            ui.heading("Harmonia");
                            ui.label(tr().about_version(env!("CARGO_PKG_VERSION")));
                        });
                    });
                    ui.add_space(4.0);
                    ui.label(tr().about_text());
                    ui.label(RichText::new(tr().about_license()).small());
                    ui.add_space(8.0);
                    ui.button(tr().report_close()).clicked().then_some(Answer::Cancel)
                }
            }
        });
        // Le cartelle proposte non contano.
        let dirty = || match dialog {
            AppDialog::OpenRepo { path } => *path != proposed_path,
            AppDialog::Clone { url, .. } => !url.trim().is_empty(),
            AppDialog::About => false,
        };
        if closes(&modal, dirty) {
            self.app_dialog = None;
        }
        if busy_warning {
            self.warn_net_busy();
        }
        if let Some(path) = open_path {
            self.open_recent(&path, ctx);
        }
        if let Some(entry) = clone {
            let op = harmonia_workspace::coordinated::clone_op(std::sync::Arc::clone(&self.backend), None);
            self.open_after_clone = Some(entry.path.clone());
            self.fetch = Some(crate::bulk_view::BulkRun::start(
                &self.runner,
                tr().clone_of(&entry.name()),
                vec![entry],
                true,
                op,
                ctx,
            ));
        }
    }
}
