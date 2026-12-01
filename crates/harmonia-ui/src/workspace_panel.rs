//! Sezione WORKSPACES della barra laterale e relative finestre (crea, importa, rinomina, elimina).
//!
//! Scansione delle cartelle e lettura dei manifest girano in background; il risultato modifica la lista dei
//! workspace, che l'app salva su disco.

use std::path::PathBuf;

use egui::{RichText, collapsing_header::CollapsingState};
use harmonia_core::repo::Cancel;
use harmonia_theme::Theme;
use harmonia_workspace::model::same_path;
use harmonia_workspace::{RepoEntry, Workspace, WorkspaceId, WorkspaceList, manifest, scan};

use crate::task::Task;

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
    Delete {
        ws: WorkspaceId,
    },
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

#[derive(Debug, Default)]
pub struct WorkspacePanel {
    dialog: Option<Dialog>,
    job: Option<Task<Result<ImportResult, String>>>,
    message: Option<(String, bool)>,
}

fn run_import(target: Target, folder: String, manifest_path: String) -> Result<ImportResult, String> {
    let mut result = ImportResult {
        target,
        repos: Vec::new(),
        to_clone: 0,
        manifest_name: None,
        unreadable: 0,
    };
    let manifest_path = manifest_path.trim();
    if !manifest_path.is_empty() {
        let m = manifest::load(manifest_path.as_ref()).map_err(|e| e.to_string())?;
        result.to_clone = m.repos.iter().filter(|r| !r.present).count();
        result.manifest_name = Some(m.name.clone());
        result.repos.extend(m.repos.into_iter().map(|r| r.entry));
    }
    let folder = folder.trim();
    if !folder.is_empty() {
        let root = std::path::absolute(folder).unwrap_or_else(|_| PathBuf::from(folder));
        if !root.is_dir() {
            return Err(format!("{folder} non è una cartella"));
        }
        let found = scan::find_repos(&root, scan::DEFAULT_DEPTH, &Cancel::default());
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
        self.job = Some(Task::spawn("workspace-import", ctx, move || {
            run_import(target, folder, manifest)
        }));
    }

    /// Applica i risultati dei lavori in background alla lista.
    pub fn poll(&mut self, list: &mut WorkspaceList) -> Vec<PanelAction> {
        let Some(result) = self.job.as_ref().and_then(Task::take) else {
            return Vec::new();
        };
        self.job = None;
        let r = match result {
            Ok(r) => r,
            Err(e) => {
                self.message = Some((e, true));
                return Vec::new();
            }
        };
        let found = r.repos.len();
        let (id, added) = match r.target {
            Target::New(name) => {
                let name = if name.trim().is_empty() {
                    r.manifest_name.unwrap_or_else(|| "Nuovo workspace".into())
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
        let mut text = format!("{added} repo aggiunti");
        if found > added {
            text.push_str(&format!(", {} già presenti", found - added));
        }
        if r.to_clone > 0 {
            text.push_str(&format!(", {} da clonare", r.to_clone));
        }
        if r.unreadable > 0 {
            text.push_str(&format!(", {} cartelle illeggibili", r.unreadable));
        }
        self.message = Some((text, false));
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
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(crate::icons::label(crate::icons::Icon::Workspace, "WORKSPACES"))
                    .color(muted)
                    .small()
                    .strong(),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .small_button(match crate::icons::Icon::Add.text() {
                        "" => "+",
                        i => i,
                    })
                    .on_hover_text("Nuovo workspace")
                    .clicked()
                {
                    self.dialog = Some(Dialog::New {
                        name: String::new(),
                        folder: String::new(),
                        manifest: String::new(),
                    });
                }
            });
        });
        if self.job.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(RichText::new("Ricerca dei repository…").color(muted).small());
            });
        }
        if let Some((text, error)) = &self.message {
            let color = if *error { theme.ui.error } else { theme.status.ok };
            ui.label(RichText::new(text).color(color).small());
        }
        if list.workspaces.is_empty() {
            ui.label(RichText::new("Nessun workspace").color(muted));
        }

        // Rimozione chiesta dal menu di un repo: applicata dopo il ciclo, che tiene in prestito la lista.
        let mut remove: Option<(WorkspaceId, PathBuf)> = None;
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
                        if ui.button("Aggiungi repo da cartella…").clicked() {
                            self.dialog = Some(Dialog::AddFolder {
                                ws: ws.id.clone(),
                                folder: String::new(),
                            });
                            ui.close();
                        }
                        if ui.button("Aggiungi da URL…").clicked() {
                            self.dialog = Some(Dialog::AddUrls {
                                ws: ws.id.clone(),
                                folder: String::new(),
                                urls: String::new(),
                            });
                            ui.close();
                        }
                        if ui.button("Importa da manifest…").clicked() {
                            self.dialog = Some(Dialog::Import {
                                ws: ws.id.clone(),
                                manifest: String::new(),
                            });
                            ui.close();
                        }
                        if ui.button("Rinomina…").clicked() {
                            self.dialog = Some(Dialog::Rename {
                                ws: ws.id.clone(),
                                name: ws.name.clone(),
                            });
                            ui.close();
                        }
                        ui.menu_button("Tema del workspace", |ui| {
                            let mut chosen = None;
                            if ui.radio(ws.theme.is_none(), "Tema globale").clicked() {
                                chosen = Some(None);
                            }
                            ui.separator();
                            for (id, name) in themes {
                                if ui.radio(ws.theme.as_deref() == Some(id), name).clicked() {
                                    chosen = Some(Some(id.clone()));
                                }
                            }
                            if let Some(t) = chosen {
                                actions.push(PanelAction::SetTheme(ws.id.clone(), t));
                                ui.close();
                            }
                        });
                        ui.separator();
                        if ui.button("Elimina workspace…").clicked() {
                            self.dialog = Some(Dialog::Delete { ws: ws.id.clone() });
                            ui.close();
                        }
                    });
                })
                .body(|ui| {
                    if ws.repos.is_empty() {
                        ui.label(RichText::new("vuoto: tasto destro sul nome").color(muted).small());
                    }
                    for repo in &ws.repos {
                        let is_open = active_repo.is_some_and(|p| same_path(p, &repo.path));
                        let response = ui
                            .selectable_label(is_open, repo.name())
                            .on_hover_text(repo.path.display().to_string());
                        if response.clicked() {
                            actions.push(PanelAction::OpenRepo(ws.id.clone(), repo.clone()));
                        }
                        response.context_menu(|ui| {
                            if ui.button("Rimuovi dal workspace").clicked() {
                                remove = Some((ws.id.clone(), repo.path.clone()));
                                ui.close();
                            }
                        });
                    }
                });
        }
        if let Some((ws, path)) = remove
            && let Some(ws) = list.get_mut(&ws)
            && ws.remove_repo(&path)
        {
            self.message = Some((format!("{} rimosso dal workspace", path.display()), false));
            actions.push(PanelAction::Changed);
        }

        actions.extend(self.dialogs(ui.ctx(), list));
        actions
    }

    fn dialogs(&mut self, ctx: &egui::Context, list: &mut WorkspaceList) -> Vec<PanelAction> {
        let Some(dialog) = &mut self.dialog else {
            return Vec::new();
        };
        let mut close = false;
        let mut actions = Vec::new();
        let mut start: Option<(Target, String, String)> = None;
        let path_field = |ui: &mut egui::Ui, label: &str, value: &mut String, hint: &str| {
            ui.label(label);
            ui.add(
                egui::TextEdit::singleline(value)
                    .hint_text(hint)
                    .desired_width(420.0),
            );
        };
        let modal = egui::Modal::new(egui::Id::unique("workspace-dialog")).show(ctx, |ui| {
            ui.set_width(440.0);
            match dialog {
                Dialog::New {
                    name,
                    folder,
                    manifest,
                } => {
                    ui.heading("Nuovo workspace");
                    path_field(ui, "Nome", name, "es. ecommerce-platform (dal manifest se vuoto)");
                    path_field(
                        ui,
                        "Cartella da scansionare (opzionale)",
                        folder,
                        "C:\\percorso\\dei\\microservizi",
                    );
                    path_field(
                        ui,
                        "Manifest harmonia.toml (opzionale)",
                        manifest,
                        "C:\\percorso\\harmonia.toml",
                    );
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        let ok = !name.trim().is_empty() || !manifest.trim().is_empty();
                        if ui.add_enabled(ok, egui::Button::new("Crea")).clicked() {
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
                            close = true;
                        }
                        if ui.button("Annulla").clicked() {
                            close = true;
                        }
                    });
                }
                Dialog::AddFolder { ws, folder } => {
                    ui.heading("Aggiungi repository da cartella");
                    ui.label(
                        RichText::new(format!(
                            "Ricerca fino a {} livelli; salta node_modules, target, cartelle nascoste.",
                            scan::DEFAULT_DEPTH
                        ))
                        .small(),
                    );
                    path_field(ui, "Cartella", folder, "C:\\percorso\\dei\\repository");
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(!folder.trim().is_empty(), egui::Button::new("Cerca e aggiungi"))
                            .clicked()
                        {
                            start = Some((Target::Existing(ws.clone()), folder.clone(), String::new()));
                            close = true;
                        }
                        if ui.button("Annulla").clicked() {
                            close = true;
                        }
                    });
                }
                Dialog::AddUrls { ws, folder, urls } => {
                    ui.heading("Aggiungi e clona da URL");
                    path_field(
                        ui,
                        "Cartella di destinazione",
                        folder,
                        "C:\\percorso\\dei\\servizi",
                    );
                    ui.label("Un URL per riga (HTTPS o SSH):");
                    ui.add(
                        egui::TextEdit::multiline(urls)
                            .hint_text("git@github.com:acme/orders.git\nhttps://github.com/acme/payments.git")
                            .desired_rows(6)
                            .desired_width(420.0)
                            .font(egui::TextStyle::Monospace),
                    );
                    let entries: Vec<RepoEntry> = urls
                        .lines()
                        .map(str::trim)
                        .filter(|u| !u.is_empty())
                        .filter_map(|url| {
                            let name = manifest::dir_from_url(url)?;
                            let mut e = RepoEntry::new(PathBuf::from(folder.trim()).join(name));
                            e.url = Some(url.to_owned());
                            Some(e)
                        })
                        .collect();
                    ui.label(
                        RichText::new(format!("{} da clonare in {}", entries.len(), folder.trim())).small(),
                    );
                    ui.horizontal(|ui| {
                        let ok = !entries.is_empty() && !folder.trim().is_empty();
                        if ui
                            .add_enabled(ok, egui::Button::new("Aggiungi e clona"))
                            .clicked()
                            && let Some(w) = list.get_mut(ws)
                        {
                            w.add_repos(entries.clone());
                            actions.push(PanelAction::Changed);
                            actions.push(PanelAction::Select(ws.clone()));
                            actions.push(PanelAction::Clone(ws.clone(), entries));
                            close = true;
                        }
                        if ui.button("Annulla").clicked() {
                            close = true;
                        }
                    });
                }
                Dialog::Import { ws, manifest } => {
                    ui.heading("Importa da manifest");
                    path_field(ui, "File harmonia.toml", manifest, "C:\\percorso\\harmonia.toml");
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(!manifest.trim().is_empty(), egui::Button::new("Importa"))
                            .clicked()
                        {
                            start = Some((Target::Existing(ws.clone()), String::new(), manifest.clone()));
                            close = true;
                        }
                        if ui.button("Annulla").clicked() {
                            close = true;
                        }
                    });
                }
                Dialog::Rename { ws, name } => {
                    ui.heading("Rinomina workspace");
                    let edit = ui.add(egui::TextEdit::singleline(name).desired_width(420.0));
                    let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    ui.horizontal(|ui| {
                        if (ui
                            .add_enabled(!name.trim().is_empty(), egui::Button::new("Rinomina"))
                            .clicked()
                            || enter)
                            && let Some(w) = list.get_mut(ws)
                        {
                            w.name = name.trim().to_owned();
                            actions.push(PanelAction::Changed);
                            close = true;
                        }
                        if ui.button("Annulla").clicked() {
                            close = true;
                        }
                    });
                }
                Dialog::Delete { ws } => {
                    let name = list.get(ws).map_or_else(String::new, |w| w.name.clone());
                    ui.heading("Elimina workspace");
                    ui.label(format!("Eliminare il workspace «{name}»?"));
                    ui.label(RichText::new("I repository sul disco non vengono toccati.").small());
                    ui.horizontal(|ui| {
                        if ui.button("Elimina").clicked() {
                            list.workspaces.retain(|w| &w.id != ws);
                            actions.push(PanelAction::Changed);
                            close = true;
                        }
                        if ui.button("Annulla").clicked() {
                            close = true;
                        }
                    });
                }
            }
        });
        if modal.should_close() {
            close = true;
        }
        if let Some((target, folder, manifest)) = start {
            self.start(target, folder, manifest, ctx);
        }
        if close {
            self.dialog = None;
        }
        actions
    }
}
