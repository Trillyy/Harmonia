//! Schermata iniziale: azioni per cominciare, workspace esistenti e repository aperti di recente.
//!
//! Nessuna lettura Git: i recenti sono l'elenco salvato nelle impostazioni. Che la cartella esista ancora si
//! controlla (una `stat` per voce) solo quando la schermata ricompare o l'elenco cambia, non a ogni frame.

use std::path::{Path, PathBuf};

use egui::{RichText, Sense};
use harmonia_i18n::tr;
use harmonia_store::RecentRepo;
use harmonia_theme::Theme;
use harmonia_workspace::{WorkspaceId, WorkspaceList};

use crate::command_palette::Command;
use crate::icons::{self, Icon};
use crate::workspace_panel::PanelRequest;

const MAX_WIDTH: f32 = 680.0;

#[derive(Debug, Clone)]
pub enum WelcomeAction {
    Command(Command),
    Workspace(WorkspaceId),
    OpenRecent(PathBuf),
    OpenFolder(PathBuf),
    Forget(PathBuf),
    ForgetMissing,
}

#[derive(Debug, Default)]
pub struct Welcome {
    /// Percorsi controllati e, per ciascuno, se il repository c'è ancora.
    checked: Vec<(PathBuf, bool)>,
    /// Passata in cui la schermata è stata disegnata l'ultima volta.
    last_pass: u64,
    home: Option<PathBuf>,
}

impl Welcome {
    pub fn new() -> Self {
        let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
            .map(PathBuf::from)
            .filter(|p| !p.as_os_str().is_empty());
        Self {
            home,
            ..Self::default()
        }
    }

    /// `~` al posto della cartella utente, per accorciare i percorsi mostrati.
    fn short(&self, path: &Path) -> String {
        if let Some(home) = &self.home
            && let Ok(rest) = path.strip_prefix(home)
        {
            return Path::new("~").join(rest).display().to_string();
        }
        path.display().to_string()
    }

    fn refresh(&mut self, ctx: &egui::Context, recent: &[RecentRepo]) {
        let pass = ctx.cumulative_pass_nr();
        let reappeared = pass > self.last_pass + 1;
        self.last_pass = pass;
        let same_list = self.checked.len() == recent.len()
            && self.checked.iter().zip(recent).all(|((p, _), r)| *p == r.path);
        if reappeared || !same_list {
            self.checked = recent
                .iter()
                .map(|r| (r.path.clone(), crate::workspace_panel::is_repo(&r.path)))
                .collect();
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        theme: &Theme,
        recent: &[RecentRepo],
        workspaces: &WorkspaceList,
        active_ws: Option<&WorkspaceId>,
        open_hint: &str,
        net_busy: bool,
    ) -> Option<WelcomeAction> {
        self.refresh(ui.ctx(), recent);
        let mut action = None;
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            let width = ui.available_width().min(MAX_WIDTH);
            let margin = ((ui.available_width() - width) / 2.0).max(0.0);
            ui.horizontal(|ui| {
                ui.add_space(margin);
                ui.vertical(|ui| {
                    ui.set_width(width);
                    ui.add_space(24.0);
                    self.contents(
                        ui,
                        theme,
                        recent,
                        workspaces,
                        active_ws,
                        open_hint,
                        net_busy,
                        &mut action,
                    );
                    ui.add_space(24.0);
                });
            });
        });
        action
    }

    #[allow(clippy::too_many_arguments)]
    fn contents(
        &self,
        ui: &mut egui::Ui,
        theme: &Theme,
        recent: &[RecentRepo],
        workspaces: &WorkspaceList,
        active_ws: Option<&WorkspaceId>,
        open_hint: &str,
        net_busy: bool,
        action: &mut Option<WelcomeAction>,
    ) {
        let tokens = &theme.ui;
        let size = theme.typography.size;
        ui.label(
            RichText::new("Harmonia")
                .size(size * 2.0)
                .strong()
                .color(tokens.text_strong),
        );
        ui.label(RichText::new(tr().tagline()).color(tokens.text_muted));
        ui.add_space(20.0);

        section(ui, theme, tr().welcome_start());
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
            let import = match active_ws {
                Some(id) => PanelRequest::Import(id.clone()),
                // Senza workspace: la finestra "Nuovo workspace" accetta anche un manifest.
                None => PanelRequest::NewWorkspace,
            };
            let buttons = [
                (
                    Icon::Open,
                    tr().menu_open_repo(),
                    open_hint,
                    Command::OpenRepoDialog,
                ),
                (Icon::Fetch, tr().menu_clone_repo(), "", Command::CloneDialog),
                (
                    Icon::Workspace,
                    tr().menu_new_workspace(),
                    "",
                    Command::Panel(PanelRequest::NewWorkspace),
                ),
                (
                    Icon::List,
                    tr().menu_import_manifest(),
                    "",
                    Command::Panel(import),
                ),
            ];
            for (icon, label, hint, command) in buttons {
                let button = egui::Button::new(icons::label(icon, label))
                    .shortcut_text(RichText::new(hint).color(tokens.text_muted))
                    .min_size(egui::vec2(0.0, size * 2.2));
                // Come la voce del menu: una sola operazione di rete alla volta.
                let enabled = !(net_busy && matches!(command, Command::CloneDialog));
                if ui
                    .add_enabled(enabled, button)
                    .on_disabled_hover_text(tr().network_busy())
                    .clicked()
                {
                    *action = Some(WelcomeAction::Command(command));
                }
            }
        });

        if !workspaces.workspaces.is_empty() {
            ui.add_space(24.0);
            section(ui, theme, tr().welcome_workspaces());
            for ws in &workspaces.workspaces {
                let response = row(ui, theme, &ws.name, &tr().n_repos(ws.repos.len()), "", true);
                if response.clicked() {
                    *action = Some(WelcomeAction::Workspace(ws.id.clone()));
                }
            }
        }

        ui.add_space(24.0);
        section(ui, theme, tr().welcome_recent());
        if recent.is_empty() {
            ui.label(RichText::new(tr().welcome_no_recent()).color(tokens.text_muted));
            ui.label(RichText::new(tr().welcome()).color(tokens.text_muted));
            return;
        }
        for (entry, (_, exists)) in recent.iter().zip(&self.checked) {
            let name = entry.path.file_name().map_or_else(
                || entry.path.display().to_string(),
                |n| n.to_string_lossy().into_owned(),
            );
            let when = if *exists {
                crate::dashboard_view::ago_unix(entry.opened)
            } else {
                tr().welcome_missing().to_owned()
            };
            let response = row(ui, theme, &name, &self.short(&entry.path), &when, *exists);
            let response = if *exists {
                response.on_hover_text(entry.path.display().to_string())
            } else {
                response.on_hover_text(tr().welcome_missing_hint())
            };
            if *exists && response.clicked() {
                *action = Some(WelcomeAction::OpenRecent(entry.path.clone()));
            }
            response.context_menu(|ui| {
                if *exists && ui.button(tr().welcome_open_folder()).clicked() {
                    *action = Some(WelcomeAction::OpenFolder(entry.path.clone()));
                    ui.close();
                }
                if ui.button(tr().welcome_forget()).clicked() {
                    *action = Some(WelcomeAction::Forget(entry.path.clone()));
                    ui.close();
                }
            });
        }
        if self.checked.iter().any(|(_, exists)| !exists) {
            ui.add_space(6.0);
            if ui.small_button(tr().welcome_forget_missing()).clicked() {
                *action = Some(WelcomeAction::ForgetMissing);
            }
        }
    }
}

fn section(ui: &mut egui::Ui, theme: &Theme, title: &str) {
    ui.label(
        RichText::new(title.to_uppercase())
            .color(theme.ui.text_muted)
            .small()
            .strong(),
    );
    ui.add_space(4.0);
}

/// Riga cliccabile su due righe di testo (titolo e sottotitolo) con un'informazione a destra.
fn row(
    ui: &mut egui::Ui,
    theme: &Theme,
    title: &str,
    subtitle: &str,
    right: &str,
    enabled: bool,
) -> egui::Response {
    // Testo disegnato a mano: con i widget la prima riga prendeva l'altezza di un controllo interattivo e il
    // sottotitolo finiva oltre il bordo della riga. Qui l'altezza viene dai testi stessi.
    const PAD: egui::Vec2 = egui::vec2(10.0, 7.0);
    const LINE_GAP: f32 = 3.0;
    let tokens = &theme.ui;
    let (title_color, sub_color, right_color) = if enabled {
        (tokens.text_strong, tokens.text_muted, tokens.text_muted)
    } else {
        (tokens.text_muted, tokens.text_muted, tokens.warning)
    };
    let width = ui.available_width();
    let inner = (width - 2.0 * PAD.x).max(0.0);
    let galley = |ui: &egui::Ui, text: RichText, max: f32| {
        egui::WidgetText::from(text).into_galley(
            ui,
            Some(egui::TextWrapMode::Truncate),
            max,
            egui::TextStyle::Body,
        )
    };
    let right = galley(ui, RichText::new(right).small().color(right_color), inner);
    let title = galley(
        ui,
        RichText::new(title).strong().color(title_color),
        (inner - right.size().x - 12.0).max(0.0),
    );
    let subtitle = galley(ui, RichText::new(subtitle).small().color(sub_color), inner);

    let height = (PAD.y * 2.0 + title.size().y + LINE_GAP + subtitle.size().y).ceil();
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, height), Sense::click());
    let painter = ui.painter();
    if enabled && response.hovered() {
        painter.rect_filled(
            rect,
            ui.visuals().widgets.hovered.corner_radius,
            tokens.surface_hover_bg,
        );
    }
    let top = rect.left_top() + PAD;
    let right_pos = egui::pos2(
        rect.right() - PAD.x - right.size().x,
        top.y + (title.size().y - right.size().y) / 2.0,
    );
    let sub_pos = egui::pos2(top.x, top.y + title.size().y + LINE_GAP);
    painter.galley(top, title, title_color);
    painter.galley(right_pos, right, right_color);
    painter.galley(sub_pos, subtitle, sub_color);
    if enabled {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}
