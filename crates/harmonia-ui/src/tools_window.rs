//! Finestra «Comandi e variabili» di un workspace o di un repository, e delle variabili globali.
//!
//! Modifica una copia degli strumenti e la restituisce solo con «Salva»; mostra anche, non modificabili, comandi e
//! variabili ereditati dai livelli più generali (variabili globali, workspace) e quali vengono sostituiti.

use std::path::PathBuf;

use egui::RichText;
use harmonia_i18n::tr;
use harmonia_theme::Theme;
use harmonia_workspace::tools::{check_command_name, check_var_name, same_var};
use harmonia_workspace::{CustomCommand, EnvVar, Tools, WorkspaceId};

use crate::widgets::{
    close_button, closes, confirm_discard, modal, move_buttons, small_label, submit_row, text_field,
};

/// Di chi sono comandi e variabili.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// Variabili globali, valide per ogni comando: la finestra non mostra i comandi.
    Global,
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
    /// Livelli ereditati, dal più generale: intestazione da mostrare e strumenti.
    inherited: Vec<(String, Tools)>,
    asking_discard: bool,
}

const NAME_WIDTH: f32 = 150.0;
const WIDTH: f32 = 620.0;

impl ToolsWindow {
    /// `title` è il titolo della finestra; `inherited` i livelli più generali (intestazione e strumenti), dal primo
    /// all'ultimo, mostrati in sola lettura.
    pub fn new(target: Target, title: String, current: Tools, inherited: Vec<(String, Tools)>) -> Self {
        Self {
            target,
            title,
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
            let note = match self.target {
                Target::Repo(_) => Some(tr().tools_repo_note()),
                Target::Global => Some(tr().tools_global_note()),
                Target::Workspace(_) => None,
            };
            if let Some(note) = note {
                small_label(ui, note, muted);
            }
            let global = self.target == Target::Global;
            ui.add_space(6.0);
            let height = crate::layout::modal_list_height(ui, 460.0, 48.0);
            let mut valid = true;
            egui::ScrollArea::vertical()
                .max_height(height)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    let inherited = &self.inherited;
                    valid &= env_section(ui, &mut self.draft.env, inherited, error, muted);
                    if !global {
                        ui.add_space(10.0);
                        valid &= commands_section(ui, &mut self.draft.commands, inherited, error, muted);
                    }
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

/// Voci ereditate da un livello più generale, in grigio; quelle sostituite più avanti lo dicono.
fn inherited_rows<'a>(
    ui: &mut egui::Ui,
    heading: &str,
    rows: impl Iterator<Item = (&'a str, &'a str, bool)>,
    muted: egui::Color32,
) {
    let rows: Vec<_> = rows.collect();
    if rows.is_empty() {
        return;
    }
    small_label(ui, heading, muted);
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
/// Spazio per le frecce ▲▼ in testa a ogni riga.
const MOVE_WIDTH: f32 = 52.0;

/// Larghezza del campo del valore: la stessa per tutte le righe, ricavata dalla larghezza della finestra. Calcolata
/// dallo spazio rimasto in ogni riga, una riga che sborda anche di poco allargherebbe la successiva e le × non
/// sarebbero più in colonna.
fn value_width(ui: &egui::Ui) -> f32 {
    let spacing = ui.spacing();
    let used = MOVE_WIDTH
        + NAME_WIDTH
        + CLOSE_WIDTH
        + 3.0 * spacing.item_spacing.x
        + spacing.scroll.allocated_width();
    (WIDTH - used).max(120.0)
}

/// Cosa fare di una riga dopo il frame.
enum RowAction {
    Remove(usize),
    /// Scambiare le righe `j - 1` e `j`.
    Swap(usize),
}

/// Una riga modificabile, la `i` di `count`: frecce per spostarla, nome, valore e ×.
fn edit_row(
    ui: &mut egui::Ui,
    (i, count): (usize, usize),
    name: &mut String,
    value: &mut String,
    hints: [&str; 2],
) -> Option<RowAction> {
    ui.horizontal(|ui| {
        // Larghezza fissa: i campi restano in colonna anche se i pulsanti misurano un po' meno.
        let swap = ui
            .allocate_ui_with_layout(
                egui::vec2(MOVE_WIDTH, ui.spacing().interact_size.y),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.set_min_width(MOVE_WIDTH);
                    move_buttons(ui, i, count, [tr().tools_move_up(), tr().tools_move_down()])
                },
            )
            .inner;
        text_field(ui, name, hints[0], NAME_WIDTH);
        text_field(ui, value, hints[1], value_width(ui));
        let remove = close_button(ui, tr().tools_remove());
        if remove {
            Some(RowAction::Remove(i))
        } else {
            swap.map(RowAction::Swap)
        }
    })
    .inner
}

/// Applica l'azione di una riga a `list`.
fn apply<T>(list: &mut Vec<T>, action: Option<RowAction>) {
    match action {
        Some(RowAction::Remove(i)) => {
            list.remove(i);
        }
        Some(RowAction::Swap(j)) => list.swap(j - 1, j),
        None => {}
    }
}

/// Sezione delle variabili; `false` se qualcuna non è valida.
fn env_section(
    ui: &mut egui::Ui,
    env: &mut Vec<EnvVar>,
    inherited: &[(String, Tools)],
    error: egui::Color32,
    muted: egui::Color32,
) -> bool {
    heading(ui, tr().tools_env_heading(), tr().tools_env_note(), muted);
    for (i, (title, tools)) in inherited.iter().enumerate() {
        // Sostituita se la ridefinisce un livello successivo o quello che si sta modificando.
        let later = &inherited[i + 1..];
        let rows = tools.env.iter().map(|v| {
            // Stesso confronto dell'esecuzione: su Windows `path` sostituisce `PATH`.
            let overridden = env.iter().any(|own| same_var(own.name.trim(), &v.name))
                || later
                    .iter()
                    .any(|(_, t)| t.env.iter().any(|o| same_var(&o.name, &v.name)));
            (v.name.as_str(), v.value.as_str(), overridden)
        });
        inherited_rows(ui, title, rows, muted);
    }
    let mut valid = true;
    let mut action = None;
    let count = env.len();
    for (i, var) in env.iter_mut().enumerate() {
        ui.push_id(("env", i), |ui| {
            let hints = [tr().tools_var_name_hint(), tr().tools_value_hint()];
            if let Some(a) = edit_row(ui, (i, count), &mut var.name, &mut var.value, hints) {
                action = Some(a);
            }
            let empty = var.name.trim().is_empty() && var.value.is_empty();
            if !empty && let Some(why) = check_var_name(&var.name) {
                small_label(ui, why, error);
                valid = false;
            }
        });
    }
    apply(env, action);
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
    inherited: &[(String, Tools)],
    error: egui::Color32,
    muted: egui::Color32,
) -> bool {
    heading(
        ui,
        tr().tools_commands_heading(),
        tr().tools_commands_note(),
        muted,
    );
    for (i, (title, tools)) in inherited.iter().enumerate() {
        let later = &inherited[i + 1..];
        let rows = tools.commands.iter().map(|c| {
            let overridden = commands.iter().any(|own| own.name.trim() == c.name)
                || later
                    .iter()
                    .any(|(_, t)| t.commands.iter().any(|o| o.name == c.name));
            (c.name.as_str(), c.command.as_str(), overridden)
        });
        inherited_rows(ui, title, rows, muted);
    }
    let names: Vec<String> = commands.iter().map(|c| c.name.clone()).collect();
    let mut valid = true;
    let mut action = None;
    let count = commands.len();
    for (i, command) in commands.iter_mut().enumerate() {
        ui.push_id(("command", i), |ui| {
            let hints = [tr().tools_command_name_hint(), tr().bulk_command_hint()];
            if let Some(a) = edit_row(ui, (i, count), &mut command.name, &mut command.command, hints) {
                action = Some(a);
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
    apply(commands, action);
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
