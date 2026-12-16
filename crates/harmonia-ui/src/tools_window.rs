//! Finestra «Comandi e variabili» di un workspace o di un repository.
//!
//! Modifica una copia degli strumenti e la restituisce solo con «Salva»; per un repository in un workspace mostra
//! anche, non modificabili, comandi e variabili ereditati dal workspace e quali il repo sostituisce.

use std::path::PathBuf;

use egui::RichText;
use harmonia_i18n::tr;
use harmonia_theme::Theme;
use harmonia_workspace::tools::{check_command_name, check_var_name};
use harmonia_workspace::{CustomCommand, EnvVar, Tools, WorkspaceId};

use crate::widgets::{close_button, closes, confirm_discard, modal, small_label, submit_row, text_field};

/// Di chi sono comandi e variabili.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Workspace(WorkspaceId),
    Repo(PathBuf),
}

/// Esito della finestra in questo frame.
#[derive(Debug)]
pub enum Response {
    Open,
    Close,
    Save(Target, Tools),
}

#[derive(Debug)]
pub struct ToolsWindow {
    target: Target,
    title: String,
    original: Tools,
    draft: Tools,
    /// Nome del workspace e i suoi strumenti, per un repository che ne fa parte.
    inherited: Option<(String, Tools)>,
    asking_discard: bool,
}

const NAME_WIDTH: f32 = 150.0;
const WIDTH: f32 = 620.0;

impl ToolsWindow {
    /// `name` è quello del workspace o del repository; `inherited` gli strumenti del workspace che contiene il repo.
    pub fn new(target: Target, name: &str, current: Tools, inherited: Option<(String, Tools)>) -> Self {
        Self {
            target,
            title: tr().tools_title_of(name),
            draft: current.clone(),
            original: current,
            inherited,
            asking_discard: false,
        }
    }

    pub fn show(&mut self, ctx: &egui::Context, theme: &Theme) -> Response {
        let error = theme.ui.error;
        let muted = theme.ui.text_muted;
        let dirty = cleaned(&self.draft) != self.original;
        let modal = modal(ctx, "tools-window", WIDTH, |ui| {
            ui.heading(&self.title);
            if matches!(self.target, Target::Repo(_)) {
                small_label(ui, tr().tools_repo_note(), muted);
            }
            ui.add_space(6.0);
            let height = crate::layout::modal_list_height(ui, 460.0, 48.0);
            let mut valid = true;
            egui::ScrollArea::vertical()
                .max_height(height)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    let inherited = self.inherited.as_ref();
                    valid &= env_section(ui, &mut self.draft.env, inherited, error, muted);
                    ui.add_space(10.0);
                    valid &= commands_section(ui, &mut self.draft.commands, inherited, error, muted);
                });
            ui.add_space(8.0);
            submit_row(ui, tr().tools_save(), valid && dirty, false)
        });
        if self.asking_discard {
            if confirm_discard(
                ctx,
                "tools-discard",
                tr().tools_discard(),
                &mut self.asking_discard,
            ) {
                return Response::Close;
            }
            return Response::Open;
        }
        if modal.should_close() && modal.inner.is_none() && dirty {
            self.asking_discard = true;
            return Response::Open;
        }
        if !closes(&modal, || dirty) {
            return Response::Open;
        }
        match modal.inner {
            Some(crate::widgets::Answer::Confirm) => {
                Response::Save(self.target.clone(), cleaned(&self.draft))
            }
            _ => Response::Close,
        }
    }
}

/// Strumenti da salvare: senza le righe lasciate vuote e senza spazi attorno ai nomi.
fn cleaned(tools: &Tools) -> Tools {
    Tools {
        env: tools
            .env
            .iter()
            .filter(|v| !(v.name.trim().is_empty() && v.value.is_empty()))
            .map(|v| EnvVar {
                name: v.name.trim().to_owned(),
                value: v.value.clone(),
            })
            .collect(),
        commands: tools
            .commands
            .iter()
            .filter(|c| !(c.name.trim().is_empty() && c.command.trim().is_empty()))
            .map(|c| CustomCommand {
                name: c.name.trim().to_owned(),
                command: c.command.trim().to_owned(),
            })
            .collect(),
    }
}

fn heading(ui: &mut egui::Ui, title: &str, note: &str, muted: egui::Color32) {
    ui.label(RichText::new(title).strong());
    small_label(ui, note, muted);
    ui.add_space(4.0);
}

/// Voci ereditate dal workspace, in grigio; quelle che il repo sostituisce lo dicono.
fn inherited_rows<'a>(
    ui: &mut egui::Ui,
    workspace: &str,
    rows: impl Iterator<Item = (&'a str, &'a str, bool)>,
    muted: egui::Color32,
) {
    let rows: Vec<_> = rows.collect();
    if rows.is_empty() {
        return;
    }
    small_label(ui, tr().tools_inherited(workspace), muted);
    for (name, value, overridden) in rows {
        let mut text = RichText::new(format!("{name} = {value}"))
            .monospace()
            .color(muted);
        if overridden {
            text = text.strikethrough();
        }
        let label = ui.add(egui::Label::new(text).truncate());
        if overridden {
            label.on_hover_text(tr().tools_overridden());
        }
    }
    ui.add_space(4.0);
}

/// Spazio per la × in fondo a ogni riga.
const CLOSE_WIDTH: f32 = 28.0;

/// Larghezza del campo del valore: la stessa per tutte le righe, ricavata dalla larghezza della finestra. Calcolata
/// dallo spazio rimasto in ogni riga, una riga che sborda anche di poco allargherebbe la successiva e le × non
/// sarebbero più in colonna.
fn value_width(ui: &egui::Ui) -> f32 {
    let spacing = ui.spacing();
    let used = NAME_WIDTH + CLOSE_WIDTH + 2.0 * spacing.item_spacing.x + spacing.scroll.allocated_width();
    (WIDTH - used).max(120.0)
}

/// Una riga modificabile: nome, valore e ×. `true` se va rimossa.
fn edit_row(ui: &mut egui::Ui, name: &mut String, value: &mut String, hints: [&str; 2]) -> bool {
    ui.horizontal(|ui| {
        text_field(ui, name, hints[0], NAME_WIDTH);
        text_field(ui, value, hints[1], value_width(ui));
        close_button(ui, tr().tools_remove())
    })
    .inner
}

/// Sezione delle variabili; `false` se qualcuna non è valida.
fn env_section(
    ui: &mut egui::Ui,
    env: &mut Vec<EnvVar>,
    inherited: Option<&(String, Tools)>,
    error: egui::Color32,
    muted: egui::Color32,
) -> bool {
    heading(ui, tr().tools_env_heading(), tr().tools_env_note(), muted);
    if let Some((ws, tools)) = inherited {
        let rows = tools.env.iter().map(|v| {
            let overridden = env.iter().any(|own| own.name.trim() == v.name);
            (v.name.as_str(), v.value.as_str(), overridden)
        });
        inherited_rows(ui, ws, rows, muted);
    }
    let mut valid = true;
    let mut remove = None;
    for (i, var) in env.iter_mut().enumerate() {
        ui.push_id(("env", i), |ui| {
            if edit_row(
                ui,
                &mut var.name,
                &mut var.value,
                [tr().tools_var_name_hint(), tr().tools_value_hint()],
            ) {
                remove = Some(i);
            }
            let empty = var.name.trim().is_empty() && var.value.is_empty();
            if !empty && let Some(why) = check_var_name(&var.name) {
                small_label(ui, why, error);
                valid = false;
            }
        });
    }
    if let Some(i) = remove {
        env.remove(i);
    }
    if ui
        .button(crate::icons::label(crate::icons::Icon::Add, tr().tools_add_var()))
        .clicked()
    {
        env.push(EnvVar::default());
    }
    valid
}

/// Sezione dei comandi; `false` se qualcuno non è valido.
fn commands_section(
    ui: &mut egui::Ui,
    commands: &mut Vec<CustomCommand>,
    inherited: Option<&(String, Tools)>,
    error: egui::Color32,
    muted: egui::Color32,
) -> bool {
    heading(
        ui,
        tr().tools_commands_heading(),
        tr().tools_commands_note(),
        muted,
    );
    if let Some((ws, tools)) = inherited {
        let rows = tools.commands.iter().map(|c| {
            let overridden = commands.iter().any(|own| own.name.trim() == c.name);
            (c.name.as_str(), c.command.as_str(), overridden)
        });
        inherited_rows(ui, ws, rows, muted);
    }
    let names: Vec<String> = commands.iter().map(|c| c.name.clone()).collect();
    let mut valid = true;
    let mut remove = None;
    for (i, command) in commands.iter_mut().enumerate() {
        ui.push_id(("command", i), |ui| {
            let hints = [tr().tools_command_name_hint(), tr().bulk_command_hint()];
            if edit_row(ui, &mut command.name, &mut command.command, hints) {
                remove = Some(i);
            }
            if command.name.trim().is_empty() && command.command.trim().is_empty() {
                return;
            }
            let others = names
                .iter()
                .enumerate()
                .filter(|&(j, _)| j != i)
                .map(|(_, n)| n.as_str());
            let why = check_command_name(&command.name, others).or_else(|| {
                command
                    .command
                    .trim()
                    .is_empty()
                    .then(|| tr().tools_command_empty())
            });
            if let Some(why) = why {
                small_label(ui, why, error);
                valid = false;
            }
        });
    }
    if let Some(i) = remove {
        commands.remove(i);
    }
    if ui
        .button(crate::icons::label(
            crate::icons::Icon::Add,
            tr().tools_add_command(),
        ))
        .clicked()
    {
        commands.push(CustomCommand::default());
    }
    valid
}
