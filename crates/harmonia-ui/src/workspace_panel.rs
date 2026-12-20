//! Sezione WORKSPACES della barra laterale e relative finestre (crea, importa, rinomina, elimina).
//!
//! Scansione delle cartelle e lettura dei manifest girano in background; il risultato modifica la lista dei
//! workspace, che l'app salva su disco.

use harmonia_i18n::tr;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use egui::{RichText, collapsing_header::CollapsingState};
use harmonia_core::repo::Cancel;
use harmonia_theme::Theme;
use harmonia_workspace::model::{Identity, same_path};
use harmonia_workspace::{RepoEntry, Workspace, WorkspaceId, WorkspaceList, manifest, scan};

use crate::browse::Pick;
use crate::task::Task;
use crate::terminal::TerminalTarget;
use crate::text_menu::TextMenuExt;
use crate::tools_window;
use crate::widgets::{Answer, answer_row, closes, first_field, menu_item, modal, small_label, submit_row};

/// Esito dell'ultima ricerca o rimozione. Sparisce da solo: più tardi non dice più niente di attuale.
#[derive(Debug)]
struct Message {
    text: String,
    error: bool,
    since: Instant,
}

impl Message {
    fn new(text: String, error: bool) -> Self {
        Self {
            text,
            error,
            since: Instant::now(),
        }
    }

    /// Quanto resta ancora in vista; gli errori di più, perché c'è da leggere il motivo.
    fn left(&self) -> Option<Duration> {
        let life = Duration::from_secs(if self.error { 30 } else { 10 });
        life.checked_sub(self.since.elapsed()).filter(|d| !d.is_zero())
    }
}

/// Cosa l'app deve fare dopo un'interazione con il pannello.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PanelAction {
    /// Mostrare la dashboard del workspace.
    Select(WorkspaceId),
    /// Aprire un repo del workspace.
    OpenRepo(WorkspaceId, RepoEntry),
    /// La lista è cambiata: salvarla e riallineare la dashboard.
    Changed,
    /// Clonare questi repo (appena aggiunti al workspace).
    Clone(WorkspaceId, Vec<RepoEntry>),
    /// Tema del workspace (`None` = tema globale).
    SetTheme(WorkspaceId, Option<String>),
    /// Aprire un repo singolo della barra laterale.
    OpenSingle(PathBuf),
    /// Aprire «Imposta identità git» sui repo del workspace.
    Identity(WorkspaceId),
    /// Togliere l'identità ricordata dal workspace.
    ForgetIdentity(WorkspaceId),
    /// Aprire comandi e variabili di un workspace o di un repository.
    EditTools(tools_window::Target),
    /// Aprire un terminale in un workspace o in un repository.
    OpenTerminal(TerminalTarget),
}

#[derive(Debug)]
enum Dialog {
    AddUrls {
        ws: WorkspaceId,
        folder: String,
        urls: String,
    },
    New {
        name: String,
        folder: String,
        manifest: String,
    },
    AddFolder {
        ws: WorkspaceId,
        folder: String,
    },
    Import {
        ws: WorkspaceId,
        manifest: String,
    },
    Rename {
        ws: WorkspaceId,
        name: String,
    },
    SetFolder {
        ws: WorkspaceId,
        folder: String,
        error: Option<String>,
    },
    Delete {
        ws: WorkspaceId,
    },
    AddSingle {
        path: String,
        error: Option<String>,
    },
}

impl Dialog {
    /// C'è del testo scritto dall'utente (quello proposto non conta).
    fn dirty(&self, list: &WorkspaceList) -> bool {
        let typed = |s: &str| !s.trim().is_empty();
        match self {
            Self::AddUrls { urls, .. } => typed(urls),
            Self::New {
                name,
                folder,
                manifest,
            } => typed(name) || typed(folder) || typed(manifest),
            Self::AddFolder { folder, .. } => typed(folder),
            Self::Import { manifest, .. } => typed(manifest),
            Self::Rename { ws, name } => list.get(ws).is_some_and(|w| &w.name != name),
            Self::SetFolder { ws, folder, .. } => list
                .get(ws)
                .is_some_and(|w| folder_text(w.folder.as_deref()) != *folder),
            Self::AddSingle { path, .. } => typed(path),
            Self::Delete { .. } => false,
        }
    }
}

fn folder_text(folder: Option<&std::path::Path>) -> String {
    folder.map(|p| p.display().to_string()).unwrap_or_default()
}

/// Modifica a un repo singolo chiesta dal suo menu: applicata dopo il ciclo, che tiene in prestito la lista.
enum SingleEdit {
    MoveTo(PathBuf, WorkspaceId),
    Convert(PathBuf),
    Remove(PathBuf),
}

/// Sezione del pannello, aperta finché non la si chiude (stato nella memoria di egui).
fn section(ui: &egui::Ui, id: &str) -> CollapsingState {
    CollapsingState::load_with_default_open(ui.ctx(), ui.make_persistent_id(id), true)
}

/// Sottomenu con il tema del workspace, `current` (`None` = tema globale); restituisce quello scelto.
pub(crate) fn theme_menu(
    ui: &mut egui::Ui,
    themes: &[(String, String)],
    current: Option<&str>,
) -> Option<Option<String>> {
    let mut chosen = None;
    ui.menu_button(tr().ws_theme(), |ui| {
        if ui.radio(current.is_none(), tr().ws_global_theme()).clicked() {
            chosen = Some(None);
        }
        ui.separator();
        for (id, name) in themes {
            if ui.radio(current == Some(id.as_str()), name).clicked() {
                chosen = Some(Some(id.clone()));
            }
        }
        if chosen.is_some() {
            ui.close();
        }
    });
    chosen
}

/// Scelta in [`identity_menu`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum IdentityChoice {
    Apply,
    Forget,
}

/// Sottomenu con l'identità git ricordata dal workspace, `current`.
pub(crate) fn identity_menu(ui: &mut egui::Ui, current: Option<&Identity>) -> Option<IdentityChoice> {
    let mut chosen = None;
    ui.menu_button(tr().ws_identity(), |ui| {
        let text = current.map_or_else(|| tr().ws_identity_none().to_owned(), ToString::to_string);
        let muted = harmonia_theme::current(ui.ctx()).ui.text_muted;
        small_label(ui, text, muted);
        ui.separator();
        if menu_item(ui, tr().ws_identity_apply(), None, None) {
            chosen = Some(IdentityChoice::Apply);
        }
        let help = tr().ws_identity_forget_help();
        if current.is_some() && menu_item(ui, tr().ws_identity_forget(), None, Some(help)) {
            chosen = Some(IdentityChoice::Forget);
        }
    });
    chosen
}

/// Repository git (working tree o bare)?
pub(crate) fn is_repo(path: &std::path::Path) -> bool {
    path.join(".git").exists() || (path.join("HEAD").is_file() && path.join("objects").is_dir())
}

/// Percorso scritto dall'utente, reso assoluto: salvato relativo dipenderebbe dalla cartella da cui parte l'app.
pub(crate) fn typed_path(text: &str) -> PathBuf {
    let path = PathBuf::from(text.trim());
    std::path::absolute(&path).unwrap_or(path)
}

/// Esempio nell'elenco degli URL da clonare.
const URLS_HINT: &str = "git@github.com:acme/orders.git\nhttps://github.com/acme/payments.git";

/// Sul pulsante disabilitato perché una ricerca è già in corso, lo dice.
fn wait_hint(button: egui::Response, wait: bool) -> egui::Response {
    if wait {
        button.on_disabled_hover_text(tr().ws_scan_busy())
    } else {
        button
    }
}

/// Conferma e «Annulla», con il motivo se la conferma è spenta perché c'è un'altra ricerca in corso (`wait`).
fn wait_row(ui: &mut egui::Ui, label: &str, wait: bool, ok: bool, enter: bool) -> Option<Answer> {
    answer_row(ui, tr().cancel(), |ui| {
        let button = ui.add_enabled(ok, egui::Button::new(label));
        wait_hint(button, wait).clicked() || (ok && enter)
    })
}

/// Dove mettere i repo trovati.
#[derive(Debug, Clone)]
enum Target {
    New(String),
    Existing(WorkspaceId),
}

#[derive(Debug)]
struct ImportResult {
    target: Target,
    repos: Vec<RepoEntry>,
    /// Repo del manifest non ancora presenti sul disco.
    to_clone: usize,
    manifest_name: Option<String>,
    unreadable: usize,
}

#[derive(Debug)]
pub struct WorkspacePanel {
    dialog: Option<Dialog>,
    job: Option<Task<Result<ImportResult, String>>>,
    message: Option<Message>,
    /// Livelli di sottocartelle esaminati dalla ricerca dei repository (impostazioni).
    pub scan_depth: usize,
    /// Cartella proposta per i clone (impostazioni).
    pub clone_dir: Option<String>,
}

impl Default for WorkspacePanel {
    fn default() -> Self {
        Self {
            dialog: None,
            job: None,
            message: None,
            scan_depth: scan::DEFAULT_DEPTH,
            clone_dir: None,
        }
    }
}

/// Finestre del pannello aperte da fuori (barra dei menu).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PanelRequest {
    NewWorkspace,
    AddFolder(WorkspaceId),
    AddUrls(WorkspaceId),
    Import(WorkspaceId),
    Rename(WorkspaceId),
    SetFolder(WorkspaceId),
    Delete(WorkspaceId),
    AddSingle,
}

fn run_import(
    target: Target,
    folder: String,
    manifest_path: String,
    depth: usize,
) -> Result<ImportResult, String> {
    let mut result = ImportResult {
        target,
        repos: Vec::new(),
        to_clone: 0,
        manifest_name: None,
        unreadable: 0,
    };
    let manifest_path = manifest_path.trim();
    if !manifest_path.is_empty() {
        let m = manifest::load(&typed_path(manifest_path)).map_err(|e| e.to_string())?;
        result.to_clone = m.repos.iter().filter(|r| !r.present).count();
        result.manifest_name = Some(m.name.clone());
        result.repos.extend(m.repos.into_iter().map(|r| r.entry));
    }
    let folder = folder.trim();
    if !folder.is_empty() {
        let root = typed_path(folder);
        if !root.is_dir() {
            return Err(tr().ws_not_a_folder(folder));
        }
        let found = scan::find_repos(&root, depth, &Cancel::default());
        result.unreadable = found.unreadable.len();
        for path in found.repos {
            if !result.repos.iter().any(|r| same_path(&r.path, &path)) {
                result.repos.push(RepoEntry::new(path));
            }
        }
    }
    Ok(result)
}

impl WorkspacePanel {
    fn start(&mut self, target: Target, folder: String, manifest: String, ctx: &egui::Context) {
        self.message = None;
        let depth = self.scan_depth;
        self.job = Some(Task::spawn("workspace-import", ctx, move || {
            run_import(target, folder, manifest, depth)
        }));
    }

    /// Apre una finestra del pannello (dalla barra dei menu).
    pub fn request(&mut self, request: PanelRequest, list: &WorkspaceList) {
        let clone_dir = self.clone_dir.clone().unwrap_or_default();
        self.dialog = Some(match request {
            PanelRequest::NewWorkspace => Dialog::New {
                name: String::new(),
                folder: String::new(),
                manifest: String::new(),
            },
            PanelRequest::AddFolder(ws) => Dialog::AddFolder {
                ws,
                folder: String::new(),
            },
            PanelRequest::AddUrls(ws) => Dialog::AddUrls {
                ws,
                folder: clone_dir,
                urls: String::new(),
            },
            PanelRequest::Import(ws) => Dialog::Import {
                ws,
                manifest: String::new(),
            },
            PanelRequest::Rename(ws) => {
                let name = list.get(&ws).map(|w| w.name.clone()).unwrap_or_default();
                Dialog::Rename { ws, name }
            }
            PanelRequest::SetFolder(ws) => Dialog::SetFolder {
                folder: folder_text(list.get(&ws).and_then(|w| w.folder.as_deref())),
                ws,
                error: None,
            },
            PanelRequest::Delete(ws) => Dialog::Delete { ws },
            PanelRequest::AddSingle => Dialog::AddSingle {
                path: String::new(),
                error: None,
            },
        });
    }

    /// Applica i risultati dei lavori in background alla lista.
    pub fn poll(&mut self, list: &mut WorkspaceList) -> Vec<PanelAction> {
        let Some(result) = Task::poll(&mut self.job) else {
            return Vec::new();
        };
        let r = match result {
            Ok(r) => r,
            Err(e) => {
                self.message = Some(Message::new(e, true));
                return Vec::new();
            }
        };
        let found = r.repos.len();
        let (id, added) = match r.target {
            Target::New(name) => {
                let name = if name.trim().is_empty() {
                    r.manifest_name.unwrap_or_else(|| tr().ws_new().into())
                } else {
                    name
                };
                let mut ws = Workspace::new(name);
                let added = ws.add_repos(r.repos);
                let id = ws.id.clone();
                list.workspaces.push(ws);
                (id, added)
            }
            Target::Existing(id) => {
                let Some(ws) = list.get_mut(&id) else {
                    return Vec::new();
                };
                (id, ws.add_repos(r.repos))
            }
        };
        let text = tr().ws_import_result(added, found.saturating_sub(added), r.to_clone, r.unreadable);
        self.message = Some(Message::new(text, false));
        vec![PanelAction::Changed, PanelAction::Select(id)]
    }

    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        theme: &Theme,
        themes: &[(String, String)],
        list: &mut WorkspaceList,
        active_ws: Option<&WorkspaceId>,
        active_repo: Option<&std::path::Path>,
    ) -> Vec<PanelAction> {
        let muted = theme.ui.text_muted;
        let mut actions = Vec::new();
        // Il repo aperto può stare in più workspace: si evidenzia in quello attivo, se ne fa parte.
        let open_in_active = active_ws
            .and_then(|id| list.get(id))
            .is_some_and(|w| active_repo.is_some_and(|p| w.contains(p)));
        // Rimozione chiesta dal menu di un repo: applicata dopo il ciclo, che tiene in prestito la lista.
        let mut remove: Option<(WorkspaceId, PathBuf)> = None;
        // Sezione richiudibile col triangolo accanto al titolo, come quelle della barra del repo.
        section(ui, "sec-workspaces")
            .show_header(ui, |ui| {
                ui.label(crate::icons::text(
                    ui.style(),
                    crate::icons::Icon::Workspace,
                    RichText::new(format!("{}  {}", tr().sec_workspaces(), list.workspaces.len()))
                        .color(muted)
                        .small()
                        .strong(),
                ));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.menu_button(crate::icons::Icon::Add.rich(), |ui| {
                        if menu_item(ui, format!("{}…", tr().ws_new()), None, None) {
                            self.request(PanelRequest::NewWorkspace, list);
                        }
                        if menu_item(ui, tr().single_add(), None, None) {
                            self.request(PanelRequest::AddSingle, list);
                        }
                        // Il repo aperto, se non è già nella barra laterale.
                        if let Some(path) = active_repo
                            && list.single(path).is_none()
                            && !list.workspaces.iter().any(|w| w.contains(path))
                        {
                            let name = RepoEntry::new(path.to_path_buf()).name();
                            if menu_item(ui, tr().single_add_open(&name), None, None) {
                                list.add_single(path.to_path_buf());
                                actions.push(PanelAction::Changed);
                                actions.push(PanelAction::OpenSingle(path.to_path_buf()));
                            }
                        }
                    })
                    .response
                    .on_hover_text(tr().ws_add_hint());
                });
            })
            .body(|ui| {
                if list.workspaces.is_empty() {
                    ui.label(RichText::new(tr().ws_none()).color(muted));
                }
                for ws in &list.workspaces {
                    let id = ui.make_persistent_id(("ws", &ws.id));
                    let selected = active_ws == Some(&ws.id);
                    CollapsingState::load_with_default_open(ui.ctx(), id, selected)
                        .show_header(ui, |ui| {
                            let text = RichText::new(format!("{}  {}", ws.name, ws.repos.len()));
                            let text = if selected {
                                text.strong().color(theme.ui.accent)
                            } else {
                                text.color(theme.ui.text)
                            };
                            let response = ui.selectable_label(selected && active_repo.is_none(), text);
                            if response.clicked() {
                                actions.push(PanelAction::Select(ws.id.clone()));
                            }
                            response.context_menu(|ui| {
                                if menu_item(
                                    ui,
                                    tr().menu_open_terminal(),
                                    crate::terminal::blocked(ws),
                                    None,
                                ) {
                                    actions.push(PanelAction::OpenTerminal(TerminalTarget::Workspace(
                                        ws.id.clone(),
                                    )));
                                }
                                ui.separator();
                                if menu_item(ui, tr().ws_add_folder(), None, None) {
                                    self.request(PanelRequest::AddFolder(ws.id.clone()), list);
                                }
                                if menu_item(ui, tr().ws_add_url(), None, None) {
                                    self.request(PanelRequest::AddUrls(ws.id.clone()), list);
                                }
                                if menu_item(ui, tr().ws_import_manifest(), None, None) {
                                    self.request(PanelRequest::Import(ws.id.clone()), list);
                                }
                                if menu_item(ui, tr().ws_rename_menu(), None, None) {
                                    self.request(PanelRequest::Rename(ws.id.clone()), list);
                                }
                                if menu_item(ui, tr().ws_set_folder_menu(), None, None) {
                                    self.request(PanelRequest::SetFolder(ws.id.clone()), list);
                                }
                                if menu_item(ui, tr().tools_menu(), None, None) {
                                    actions.push(PanelAction::EditTools(tools_window::Target::Workspace(
                                        ws.id.clone(),
                                    )));
                                }
                                if let Some(t) = theme_menu(ui, themes, ws.theme.as_deref()) {
                                    actions.push(PanelAction::SetTheme(ws.id.clone(), t));
                                }
                                match identity_menu(ui, ws.identity.as_ref()) {
                                    Some(IdentityChoice::Apply) => {
                                        actions.push(PanelAction::Identity(ws.id.clone()));
                                    }
                                    Some(IdentityChoice::Forget) => {
                                        actions.push(PanelAction::ForgetIdentity(ws.id.clone()));
                                    }
                                    None => {}
                                }
                                ui.separator();
                                if menu_item(ui, tr().ws_delete_menu(), None, None) {
                                    self.request(PanelRequest::Delete(ws.id.clone()), list);
                                }
                            });
                        })
                        .body(|ui| {
                            if ws.repos.is_empty() {
                                ui.label(RichText::new(tr().ws_empty_hint()).color(muted).small());
                            }
                            for repo in &ws.repos {
                                let is_open = (selected || !open_in_active)
                                    && active_repo.is_some_and(|p| same_path(p, &repo.path));
                                let response = ui
                                    .selectable_label(is_open, repo.name())
                                    .on_hover_text(repo.path.display().to_string());
                                if response.clicked() {
                                    actions.push(PanelAction::OpenRepo(ws.id.clone(), repo.clone()));
                                }
                                response.context_menu(|ui| {
                                    if menu_item(ui, tr().menu_open_terminal(), None, None) {
                                        actions.push(PanelAction::OpenTerminal(TerminalTarget::Repo(
                                            repo.path.clone(),
                                        )));
                                    }
                                    if menu_item(ui, tr().tools_menu(), None, None) {
                                        actions.push(PanelAction::EditTools(tools_window::Target::Repo(
                                            repo.path.clone(),
                                        )));
                                    }
                                    if menu_item(ui, tr().ws_remove_repo(), None, None) {
                                        remove = Some((ws.id.clone(), repo.path.clone()));
                                    }
                                });
                            }
                        });
                }
            });
        // Fuori dalla sezione: l'esito di una ricerca o di una rimozione si vede anche a sezione chiusa.
        if self.job.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(RichText::new(tr().ws_scanning()).color(muted).small());
            });
        }
        if let Some(message) = &self.message {
            if let Some(left) = message.left() {
                let color = if message.error {
                    theme.ui.error
                } else {
                    theme.status.ok
                };
                ui.label(RichText::new(&message.text).color(color).small());
                ui.ctx().request_repaint_after(left);
            } else {
                self.message = None;
            }
        }
        if let Some((ws, path)) = remove
            && let Some(ws) = list.get_mut(&ws)
            && ws.remove_repo(&path)
        {
            self.message = Some(Message::new(tr().ws_repo_removed(path.display()), false));
            actions.push(PanelAction::Changed);
        }

        let mut edit: Option<SingleEdit> = None;
        if !list.singles.is_empty() {
            ui.add_space(8.0);
            section(ui, "sec-singles")
                .show_header(ui, |ui| {
                    ui.label(crate::icons::text(
                        ui.style(),
                        crate::icons::Icon::Branch,
                        RichText::new(format!("{}  {}", tr().single_section(), list.singles.len()))
                            .color(muted)
                            .small()
                            .strong(),
                    ));
                })
                .body(|ui| {
                    for single in &list.singles {
                        // Evidenziato solo fuori da un workspace: lo stesso repo può stare anche in un workspace.
                        let is_open =
                            active_ws.is_none() && active_repo.is_some_and(|p| same_path(p, &single.path));
                        let response = ui
                            .selectable_label(is_open, single.name())
                            .on_hover_text(single.path.display().to_string());
                        if response.clicked() {
                            actions.push(PanelAction::OpenSingle(single.path.clone()));
                        }
                        response.context_menu(|ui| {
                            if menu_item(ui, tr().menu_open_terminal(), None, None) {
                                actions.push(PanelAction::OpenTerminal(TerminalTarget::Repo(
                                    single.path.clone(),
                                )));
                            }
                            ui.add_enabled_ui(!list.workspaces.is_empty(), |ui| {
                                ui.menu_button(tr().single_move_to(), |ui| {
                                    for ws in &list.workspaces {
                                        if menu_item(ui, &ws.name, None, None) {
                                            edit =
                                                Some(SingleEdit::MoveTo(single.path.clone(), ws.id.clone()));
                                        }
                                    }
                                });
                            });
                            if menu_item(ui, tr().single_convert(), None, None) {
                                edit = Some(SingleEdit::Convert(single.path.clone()));
                            }
                            if menu_item(ui, tr().tools_menu(), None, None) {
                                actions.push(PanelAction::EditTools(tools_window::Target::Repo(
                                    single.path.clone(),
                                )));
                            }
                            ui.separator();
                            if menu_item(ui, tr().single_remove(), None, None) {
                                edit = Some(SingleEdit::Remove(single.path.clone()));
                            }
                        });
                    }
                });
        }
        match edit {
            Some(SingleEdit::MoveTo(path, id)) => {
                if let Some(ws) = list.get_mut(&id) {
                    ws.add_repos([RepoEntry::new(path.clone())]);
                    list.remove_single(&path);
                    actions.push(PanelAction::Changed);
                    actions.push(PanelAction::OpenRepo(id, RepoEntry::new(path)));
                }
            }
            Some(SingleEdit::Convert(path)) => {
                if let Some(single) = list.single(&path).cloned() {
                    let mut ws = Workspace::new(single.name());
                    ws.add_repos([single.entry()]);
                    let id = ws.id.clone();
                    list.workspaces.push(ws);
                    list.remove_single(&path);
                    actions.push(PanelAction::Changed);
                    actions.push(PanelAction::Select(id));
                }
            }
            Some(SingleEdit::Remove(path)) if list.remove_single(&path) => {
                self.message = Some(Message::new(tr().single_removed(path.display()), false));
                actions.push(PanelAction::Changed);
            }
            _ => {}
        }

        actions.extend(self.dialogs(ui.ctx(), list));
        actions
    }

    fn dialogs(&mut self, ctx: &egui::Context, list: &mut WorkspaceList) -> Vec<PanelAction> {
        // Una ricerca alla volta: avviandone un'altra si perderebbe il risultato della prima.
        let idle = self.job.is_none();
        let Some(dialog) = &mut self.dialog else {
            return Vec::new();
        };
        let mut actions = Vec::new();
        let mut start: Option<(Target, String, String)> = None;
        let path_field = |ui: &mut egui::Ui, label: &str, value: &mut String, hint: &str, pick: Pick| {
            ui.label(label);
            crate::browse::path_row(ui, value, hint, pick, 430.0)
        };
        // Primo campo della finestra: prende il cursore all'apertura.
        let first_path = |ui: &mut egui::Ui, label: &str, value: &mut String, hint: &str, pick: Pick| {
            let row = path_field(ui, label, value, hint, pick);
            crate::text_menu::focus_on_open(&row.field);
            row.submitted
        };
        let depth = self.scan_depth;
        let error_color = harmonia_theme::current(ctx).ui.error;
        let modal = modal(ctx, "workspace-dialog", 440.0, |ui| {
            match dialog {
                Dialog::New {
                    name,
                    folder,
                    manifest,
                } => {
                    ui.heading(tr().ws_new());
                    // `|` e non `||`: tutti i campi vanno disegnati.
                    ui.label(tr().ws_name());
                    let enter = first_field(ui, name, tr().ws_name_hint(), 420.0)
                        | path_field(
                            ui,
                            tr().ws_scan_folder(),
                            folder,
                            tr().ws_scan_folder_hint(),
                            Pick::Folder,
                        )
                        .submitted
                        | path_field(
                            ui,
                            tr().ws_manifest_optional(),
                            manifest,
                            tr().ws_manifest_hint(),
                            Pick::Manifest,
                        )
                        .submitted;
                    ui.add_space(8.0);
                    let wait = !idle && !(folder.trim().is_empty() && manifest.trim().is_empty());
                    let ok = !wait && !(name.trim().is_empty() && manifest.trim().is_empty());
                    let answer = wait_row(ui, tr().ws_create(), wait, ok, enter);
                    if answer == Some(Answer::Confirm) {
                        if folder.trim().is_empty() && manifest.trim().is_empty() {
                            let ws = Workspace::new(name.trim());
                            actions.push(PanelAction::Select(ws.id.clone()));
                            list.workspaces.push(ws);
                            actions.push(PanelAction::Changed);
                        } else {
                            start = Some((
                                Target::New(name.trim().to_owned()),
                                folder.clone(),
                                manifest.clone(),
                            ));
                        }
                    }
                    answer
                }
                Dialog::AddFolder { ws, folder } => {
                    ui.heading(tr().ws_add_folder_title());
                    ui.label(RichText::new(tr().ws_scan_depth(depth)).small());
                    let enter = first_path(ui, tr().ws_folder(), folder, tr().ws_folder_hint(), Pick::Folder);
                    let ok = idle && !folder.trim().is_empty();
                    let answer = wait_row(ui, tr().ws_search_and_add(), !idle, ok, enter);
                    if answer == Some(Answer::Confirm) {
                        start = Some((Target::Existing(ws.clone()), folder.clone(), String::new()));
                    }
                    answer
                }
                Dialog::AddUrls { ws, folder, urls } => {
                    ui.heading(tr().ws_add_url_title());
                    // Invio solo dalla destinazione: nell'elenco degli URL va a capo.
                    let enter = path_field(
                        ui,
                        tr().ws_destination(),
                        folder,
                        tr().ws_destination_hint(),
                        Pick::Folder,
                    )
                    .submitted;
                    ui.label(tr().ws_urls_label());
                    let list_edit = ui
                        .add(
                            egui::TextEdit::multiline(urls)
                                .hint_text(URLS_HINT)
                                .desired_rows(6)
                                .desired_width(420.0)
                                .font(egui::TextStyle::Monospace),
                        )
                        .text_menu();
                    // La destinazione di solito è già proposta: si comincia dagli URL.
                    crate::text_menu::focus_on_open(&list_edit);
                    let destination = typed_path(folder);
                    let mut entries: Vec<RepoEntry> = Vec::new();
                    // URL da cui non si ricava una cartella, o che finirebbero in una già presa da un altro.
                    let mut skipped: Vec<&str> = Vec::new();
                    for url in urls.lines().map(str::trim).filter(|u| !u.is_empty()) {
                        let entry = manifest::dir_from_url(url)
                            .map(|name| RepoEntry::new(destination.join(name)))
                            .filter(|e| !entries.iter().any(|o| same_path(&o.path, &e.path)));
                        match entry {
                            Some(mut e) => {
                                e.url = Some(url.to_owned());
                                entries.push(e);
                            }
                            None => skipped.push(url),
                        }
                    }
                    ui.label(RichText::new(tr().ws_to_clone_into(entries.len(), folder.trim())).small());
                    if !skipped.is_empty() {
                        small_label(
                            ui,
                            tr().ws_urls_skipped(skipped.len()),
                            harmonia_theme::current(ui.ctx()).ui.warning,
                        )
                        .on_hover_text(skipped.join("\n"));
                    }
                    let ok = !entries.is_empty() && !folder.trim().is_empty();
                    let answer = submit_row(ui, tr().ws_add_and_clone(), ok, enter);
                    if answer == Some(Answer::Confirm)
                        && let Some(w) = list.get_mut(ws)
                    {
                        w.add_repos(entries.clone());
                        actions.push(PanelAction::Changed);
                        actions.push(PanelAction::Select(ws.clone()));
                        actions.push(PanelAction::Clone(ws.clone(), entries));
                    }
                    answer
                }
                Dialog::Import { ws, manifest } => {
                    ui.heading(tr().ws_import_title());
                    let enter = first_path(
                        ui,
                        tr().ws_manifest_file(),
                        manifest,
                        tr().ws_manifest_hint(),
                        Pick::Manifest,
                    );
                    let ok = idle && !manifest.trim().is_empty();
                    let answer = wait_row(ui, tr().ws_import(), !idle, ok, enter);
                    if answer == Some(Answer::Confirm) {
                        start = Some((Target::Existing(ws.clone()), String::new(), manifest.clone()));
                    }
                    answer
                }
                Dialog::Rename { ws, name } => {
                    ui.heading(tr().ws_rename_title());
                    let enter = first_field(ui, name, "", 420.0);
                    let answer = submit_row(ui, tr().ws_rename(), !name.trim().is_empty(), enter);
                    if answer == Some(Answer::Confirm)
                        && let Some(w) = list.get_mut(ws)
                    {
                        w.name = name.trim().to_owned();
                        actions.push(PanelAction::Changed);
                    }
                    answer
                }
                Dialog::SetFolder { ws, folder, error } => {
                    ui.heading(tr().ws_set_folder_title());
                    ui.label(RichText::new(tr().ws_set_folder_note()).small());
                    // Nel campo vuoto si vede la cartella che si userebbe.
                    let common = list.get(ws).and_then(Workspace::common_dir);
                    let hint =
                        common.map_or_else(|| tr().ws_folder_hint().to_owned(), |p| p.display().to_string());
                    let enter = first_path(ui, tr().ws_folder(), folder, &hint, Pick::Folder);
                    if let Some(e) = error {
                        ui.colored_label(error_color, e.as_str());
                    }
                    ui.add_space(8.0);
                    let answer = submit_row(ui, tr().tools_save(), true, enter);
                    if answer == Some(Answer::Confirm) {
                        let chosen = (!folder.trim().is_empty()).then(|| typed_path(folder));
                        if chosen.as_ref().is_some_and(|p| !p.is_dir()) {
                            *error = Some(tr().ws_not_a_folder(folder.trim()));
                            return None;
                        }
                        if let Some(w) = list.get_mut(ws) {
                            w.folder = chosen;
                            actions.push(PanelAction::Changed);
                        }
                    }
                    answer
                }
                Dialog::AddSingle { path, error } => {
                    ui.heading(tr().single_add_title());
                    ui.label(RichText::new(tr().single_add_note()).small());
                    let enter = first_path(
                        ui,
                        tr().single_path(),
                        path,
                        tr().single_path_hint(),
                        Pick::Folder,
                    );
                    if let Some(e) = error {
                        ui.colored_label(error_color, e.as_str());
                    }
                    ui.add_space(8.0);
                    let answer = submit_row(ui, tr().single_add_button(), !path.trim().is_empty(), enter);
                    if answer == Some(Answer::Confirm) {
                        let p = typed_path(path);
                        if is_repo(&p) {
                            list.add_single(p.clone());
                            actions.push(PanelAction::Changed);
                            actions.push(PanelAction::OpenSingle(p));
                        } else {
                            *error = Some(tr().single_not_a_repo(p.display()));
                            return None;
                        }
                    }
                    answer
                }
                Dialog::Delete { ws } => {
                    let name = list.get(ws).map_or_else(String::new, |w| w.name.clone());
                    ui.heading(tr().ws_delete_title());
                    ui.label(tr().ws_delete_confirm(&name));
                    ui.label(RichText::new(tr().ws_delete_note()).small());
                    let answer = submit_row(ui, tr().ws_delete(), true, false);
                    if answer == Some(Answer::Confirm) {
                        list.workspaces.retain(|w| &w.id != ws);
                        actions.push(PanelAction::Changed);
                    }
                    answer
                }
            }
        });
        let close = closes(&modal, || dialog.dirty(list));
        if let Some((target, folder, manifest)) = start {
            self.start(target, folder, manifest, ctx);
        }
        if close {
            self.dialog = None;
        }
        actions
    }
}
