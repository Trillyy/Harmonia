//! Barra dei menu (File, Modifica, Visualizza, Repository, Workspace, Aiuto) e finestre aperte da lì.
//!
//! Le voci non hanno logica propria: producono un [`Command`] della command palette, eseguito da
//! `run_palette_command`, così menu, palette e scorciatoie fanno esattamente la stessa cosa.

use std::path::PathBuf;

use egui::RichText;
use harmonia_i18n::tr;
use harmonia_store::ThemeMode;
use harmonia_workspace::{RepoEntry, manifest};

use crate::browse::{self, Pick};
use crate::command_palette::Command as C;
use crate::shortcuts::Action;
use crate::text_menu::TextMenuExt;
use crate::workspace_panel::PanelRequest;
use crate::{Center, HarmoniaApp};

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

fn fetch_from_menu(ui: &mut egui::Ui, chosen: &mut Option<C>, enabled: bool, remotes: &[String]) {
    ui.add_enabled_ui(enabled, |ui| {
        ui.menu_button(tr().fetch_from_menu(), |ui| {
            if remotes.is_empty() {
                ui.label(RichText::new(tr().push_no_remote()).small());
            }
            for remote in remotes {
                if ui.button(remote).clicked() {
                    *chosen = Some(C::FetchRemote(remote.clone()));
                    ui.close();
                }
            }
        });
    });
}

impl HarmoniaApp {
    pub(crate) fn menu_bar(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let keys = self.keymap.clone();
        let hint = |a: Action| keys.hint(&ctx, a);
        let in_repo = self.center == Center::Repo && self.repo.is_some();
        // Finché il repo non è aperto (o se l'apertura è fallita) questi comandi non avrebbero su cosa agire.
        let repo_open = self
            .repo
            .as_ref()
            .is_some_and(crate::repo_view::RepoView::is_open);
        let repo_busy = self
            .repo
            .as_ref()
            .is_some_and(crate::repo_view::RepoView::is_busy);
        let net_busy = self
            .fetch
            .as_ref()
            .is_some_and(crate::bulk_view::BulkRun::is_running);
        let ws = self.active_ws.clone();
        let in_dashboard = self.center == Center::Dashboard && self.dashboard.is_some();
        // Come i pulsanti della toolbar: serve almeno un repo su cui agire.
        let can_bulk = in_dashboard && !net_busy && self.can_fetch();
        let mut chosen: Option<C> = None;
        let remote_choices = if egui::Popup::is_any_open(&ctx) {
            self.fetch_remote_choices()
        } else {
            Vec::new()
        };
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
                    crate::icons::label(crate::icons::Icon::Open, tr().menu_open_repo()),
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
                item(ui, c, tr().menu_clone_repo(), "", !net_busy, C::CloneDialog);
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
                    crate::icons::label(crate::icons::Icon::Appearance, tr().menu_settings()),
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
                    for (m, label) in [
                        (ThemeMode::System, tr().mode_system()),
                        (ThemeMode::Light, tr().mode_light()),
                        (ThemeMode::Dark, tr().mode_dark()),
                    ] {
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
                    &ctx.format_shortcut(&egui::gui_zoom::kb_shortcuts::ZOOM_IN),
                    true,
                    C::Zoom(Zoom::In),
                );
                item(
                    ui,
                    c,
                    tr().menu_zoom_out(),
                    &ctx.format_shortcut(&egui::gui_zoom::kb_shortcuts::ZOOM_OUT),
                    true,
                    C::Zoom(Zoom::Out),
                );
                item(
                    ui,
                    c,
                    tr().menu_zoom_reset(),
                    &ctx.format_shortcut(&egui::gui_zoom::kb_shortcuts::ZOOM_RESET),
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
                let ok = in_repo && repo_open && !repo_busy;
                item(
                    ui,
                    c,
                    "Fetch",
                    &hint(Action::Fetch),
                    in_repo && !net_busy,
                    C::Action(Action::Fetch),
                );
                fetch_from_menu(ui, c, in_repo && !net_busy, &remote_choices);
                item(
                    ui,
                    c,
                    "Pull…",
                    &hint(Action::Pull),
                    in_repo && !net_busy,
                    C::Action(Action::Pull),
                );
                item(
                    ui,
                    c,
                    "Push…",
                    &hint(Action::Push),
                    in_repo && !net_busy,
                    C::Action(Action::Push),
                );
                item(
                    ui,
                    c,
                    "Stash…",
                    &hint(Action::Stash),
                    // Come il pulsante della toolbar, che esegue l'azione: serve qualcosa da mettere da parte.
                    ok && self
                        .repo
                        .as_ref()
                        .is_some_and(crate::repo_view::RepoView::can_stash),
                    C::Action(Action::Stash),
                );
                ui.separator();
                item(ui, c, tr().menu_new_branch(), "", ok, C::NewBranch);
                let can_tag = self
                    .repo
                    .as_ref()
                    .is_some_and(crate::repo_view::RepoView::can_tag);
                item(ui, c, tr().menu_new_tag(), "", ok && can_tag, C::NewTag);
                item(ui, c, tr().remote_add(), "", ok, C::AddRemote);
                ui.separator();
                item(
                    ui,
                    c,
                    tr().menu_undo(),
                    &hint(Action::Undo),
                    repo_open && !repo_busy,
                    C::Action(Action::Undo),
                );
                item(
                    ui,
                    c,
                    "Reflog",
                    &hint(Action::Reflog),
                    repo_open,
                    C::Action(Action::Reflog),
                );
                ui.separator();
                item(ui, c, tr().menu_compare(), "", in_repo && repo_open, C::Compare);
                item(
                    ui,
                    c,
                    tr().menu_edit_gitignore(),
                    "",
                    in_repo && repo_open,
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
                    can_bulk,
                    C::Action(Action::Fetch),
                );
                fetch_from_menu(ui, c, can_bulk, &remote_choices);
                item(
                    ui,
                    c,
                    "Pull All…",
                    &hint(Action::Pull),
                    can_bulk,
                    C::Action(Action::Pull),
                );
                item(
                    ui,
                    c,
                    "Push All…",
                    &hint(Action::Push),
                    can_bulk,
                    C::Action(Action::Push),
                );
                ui.add_enabled_ui(can_bulk, |ui| {
                    ui.menu_button(tr().menu_bulk(), |ui| {
                        for kind in crate::bulk_dialog::BulkKind::MENU {
                            if ui.button(kind.title()).clicked() {
                                chosen = Some(C::Bulk(kind));
                                ui.close();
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
                let current = self.workspaces.get(&id).and_then(|w| w.theme.clone());
                ui.menu_button(tr().ws_theme(), |ui| {
                    if ui.radio(current.is_none(), tr().ws_global_theme()).clicked() {
                        chosen = Some(C::WorkspaceTheme(id.clone(), None));
                        ui.close();
                    }
                    ui.separator();
                    for (theme_id, name) in &self.theme_names {
                        if ui.radio(current.as_deref() == Some(theme_id), name).clicked() {
                            chosen = Some(C::WorkspaceTheme(id.clone(), Some(theme_id.clone())));
                            ui.close();
                        }
                    }
                });
                let identity = self.workspaces.get(&id).and_then(|w| w.identity.clone());
                ui.menu_button(tr().ws_identity(), |ui| {
                    let c = &mut chosen;
                    let current = identity
                        .as_ref()
                        .map_or_else(|| tr().ws_identity_none().to_owned(), ToString::to_string);
                    ui.label(RichText::new(current).small());
                    ui.separator();
                    item(
                        ui,
                        c,
                        tr().ws_identity_apply(),
                        "",
                        true,
                        C::WorkspaceIdentity(id.clone()),
                    );
                    if identity.is_some() {
                        item(
                            ui,
                            c,
                            tr().ws_identity_forget(),
                            "",
                            true,
                            C::ForgetWorkspaceIdentity(id.clone()),
                        );
                    }
                });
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
        let mut close = false;
        let mut open_path: Option<PathBuf> = None;
        let mut clone: Option<RepoEntry> = None;
        let mut busy_warning = false;
        let modal = egui::Modal::new(egui::Id::unique("app-dialog")).show(ctx, |ui| {
            ui.set_width(480.0);
            match dialog {
                AppDialog::OpenRepo { path } => {
                    ui.heading(tr().open_repo_title());
                    ui.label(tr().open_repo_path());
                    let row = browse::path_row(ui, path, tr().repo_path_hint(), Pick::Folder, 480.0);
                    crate::text_menu::focus_on_open(&row.field);
                    let enter = row.submitted;
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        let ok = !path.trim().is_empty();
                        if ui.add_enabled(ok, egui::Button::new(tr().open())).clicked() || (ok && enter) {
                            open_path = Some(crate::workspace_panel::typed_path(path));
                            close = true;
                        }
                        if ui.button(tr().cancel()).clicked() {
                            close = true;
                        }
                    });
                }
                AppDialog::Clone { url, parent } => {
                    ui.heading(tr().clone_title());
                    ui.label(tr().clone_url());
                    let url_edit = ui
                        .add(
                            egui::TextEdit::singleline(url)
                                .hint_text("git@github.com:acme/orders.git")
                                .desired_width(470.0),
                        )
                        .text_menu();
                    crate::text_menu::focus_on_open(&url_edit);
                    ui.label(tr().clone_parent());
                    let enter = crate::text_menu::submitted(&url_edit)
                        | browse::path_row(ui, parent, tr().ws_destination_hint(), Pick::Folder, 480.0)
                            .submitted;
                    let target = manifest::dir_from_url(url.trim())
                        .filter(|_| !parent.trim().is_empty())
                        .map(|name| crate::workspace_panel::typed_path(parent).join(name));
                    if let Some(t) = &target {
                        ui.label(RichText::new(tr().clone_into(t.display())).small());
                    }
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if (ui
                            .add_enabled(target.is_some(), egui::Button::new(tr().clone_button()))
                            .clicked()
                            || enter)
                            && let Some(t) = target
                        {
                            if busy {
                                // Una sola operazione di rete alla volta: la finestra resta aperta per riprovare.
                                busy_warning = true;
                            } else {
                                let mut entry = RepoEntry::new(t);
                                entry.url = Some(url.trim().to_owned());
                                clone = Some(entry);
                                close = true;
                            }
                        }
                        if ui.button(tr().cancel()).clicked() {
                            close = true;
                        }
                    });
                }
                AppDialog::About => {
                    ui.heading("Harmonia");
                    ui.label(tr().about_version(env!("CARGO_PKG_VERSION")));
                    ui.label(tr().about_text());
                    ui.label(RichText::new(tr().about_license()).small());
                    ui.add_space(8.0);
                    if ui.button(tr().report_close()).clicked() {
                        close = true;
                    }
                }
            }
        });
        // Esc o clic fuori: si chiude solo se non c'è niente da perdere (le cartelle proposte non contano).
        let dirty = match dialog {
            AppDialog::OpenRepo { path } => *path != proposed_path,
            AppDialog::Clone { url, .. } => !url.trim().is_empty(),
            AppDialog::About => false,
        };
        if modal.should_close() && !dirty {
            close = true;
        }
        if close {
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
