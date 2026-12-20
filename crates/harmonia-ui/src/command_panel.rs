//! Comandi personalizzati lanciati su un repository: esecuzione in background, pannello con l'output in tempo
//! reale, finestre di modifica di comandi e variabili e del comando libero.
//!
//! Le esecuzioni stanno nell'app e non nella vista del repo, che si ricrea cambiando repository: un comando
//! lungo (una build, un server di sviluppo) continua e il suo output si ritrova tornando nel repo. Una alla volta
//! per repository, senza tempo massimo: si fermano con «Annulla», che termina anche i processi avviati.
//! Non passano dalle scritture della vista: non sono comandi git e non devono bloccare commit o fetch.

use std::path::{Path, PathBuf};

use egui::RichText;
use egui::text::LayoutJob;
use harmonia_core::ansi::{self, Parser, Span};
use harmonia_core::repo::Cancel;
use harmonia_i18n::tr;
use harmonia_theme::Theme;
use harmonia_workspace::command::{self, CommandError, CommandResult, Output};
use harmonia_workspace::model::same_path;
use harmonia_workspace::tools::{commands_for, resolve_env};
use harmonia_workspace::{CustomCommand, Tools, Workspace};

use crate::task::Task;
use crate::toast::Kind;
use crate::tools_window::{self, Target, ToolsWindow};
use crate::widgets::{close_button, closes, first_field, menu_item, modal, small_label, submit_row};
use crate::{Center, HarmoniaApp};

/// Un comando lanciato su un repository, in corso o finito.
#[derive(Debug)]
struct Run {
    repo: PathBuf,
    /// Nome del comando, o la riga stessa per un comando libero.
    name: String,
    command: String,
    output: Output,
    cancel: Cancel,
    task: Option<Task<Result<CommandResult, CommandError>>>,
    result: Option<Result<CommandResult, CommandError>>,
    /// Il pannello è aperto (chiuso con ×, si riapre al prossimo lancio).
    visible: bool,
    /// Righe da mostrare, a pezzi con il loro stile, e generazione dell'output da cui sono state ricavate.
    lines: Vec<Vec<Span>>,
    /// Quante delle prime righe sono traccia del comando e non output, mostrate attenuate.
    header_lines: usize,
    lines_of: Option<u64>,
    /// L'utente sta selezionando o copiando: l'output non scorre da solo.
    held: bool,
}

impl Run {
    fn start(
        repo: PathBuf,
        name: String,
        command: String,
        env: Vec<(String, String)>,
        force_color: bool,
        ctx: &egui::Context,
    ) -> Self {
        let repaint = ctx.clone();
        let output = Output::new(move || repaint.request_repaint());
        let cancel = Cancel::default();
        let task = {
            let (dir, line, out, stop) = (repo.clone(), command.clone(), output.clone(), cancel.clone());
            Task::spawn("command", ctx, move || {
                let spec = command::Spec {
                    command: &line,
                    dir: &dir,
                    env: &env,
                    force_color,
                };
                command::run(&spec, None, &stop, &out)
            })
        };
        Self {
            repo,
            name,
            command,
            output,
            cancel,
            task: Some(task),
            result: None,
            visible: true,
            lines: Vec::new(),
            header_lines: 0,
            lines_of: None,
            held: false,
        }
    }

    fn is_running(&self) -> bool {
        self.task.is_some()
    }

    /// Esito in poche parole e se è un errore.
    fn status(&self) -> (String, bool) {
        match &self.result {
            None => (tr().tools_running().to_owned(), false),
            Some(Ok(r)) => match r.exit_code {
                Some(0) => (tr().tools_succeeded().to_owned(), false),
                Some(code) => (tr().out_exit_code(code), true),
                None => (tr().out_killed_by_signal().to_owned(), true),
            },
            Some(Err(CommandError::Cancelled)) => (tr().tools_cancelled().to_owned(), false),
            Some(Err(CommandError::Timeout(s))) => (tr().out_timeout(*s), true),
            Some(Err(CommandError::Spawn(e))) => (tr().out_shell_failed(e), true),
        }
    }

    /// Righe aggiornate all'output corrente; le ricalcola solo se è arrivato qualcosa.
    fn refresh_lines(&mut self) {
        let generation = self.output.generation();
        if self.lines_of == Some(generation) {
            return;
        }
        let mut parser = Parser::default();
        self.lines.clear();
        self.lines
            .extend(self.output.text().lines().map(|l| line_spans(&mut parser, l)));
        self.header_lines = self.output.header_lines();
        self.lines_of = Some(generation);
    }
}

/// Riga da mostrare, a pezzi con il loro stile: di una riga riscritta con `\r` (barre di avanzamento) resta l'ultima
/// versione. Anche le versioni scartate passano dal `parser`, perché i colori che impostano valgono dopo.
fn line_spans(parser: &mut Parser, line: &str) -> Vec<Span> {
    let mut spans = Vec::new();
    for part in line.trim_end_matches('\r').split('\r') {
        spans = parser.line(part);
    }
    spans
}

/// Comandi lanciati sui repository: al più uno in corso per repository.
#[derive(Debug, Default)]
pub struct CommandRuns {
    runs: Vec<Run>,
}

impl CommandRuns {
    fn find(&self, repo: &Path) -> Option<&Run> {
        self.runs.iter().find(|r| same_path(&r.repo, repo))
    }

    fn find_mut(&mut self, repo: &Path) -> Option<&mut Run> {
        self.runs.iter_mut().find(|r| same_path(&r.repo, repo))
    }

    /// Un comando è in corso in `repo`.
    pub fn is_running(&self, repo: &Path) -> bool {
        self.find(repo).is_some_and(Run::is_running)
    }

    /// Lancia `command` in `repo`, al posto dell'esecuzione finita precedente. Non fa niente se un comando è già
    /// in corso lì (le voci che lo lanciano sono spente).
    fn start(
        &mut self,
        repo: &Path,
        name: String,
        command: String,
        env: Vec<(String, String)>,
        force_color: bool,
        ctx: &egui::Context,
    ) {
        if self.is_running(repo) {
            return;
        }
        self.runs.retain(|r| !same_path(&r.repo, repo));
        let run = Run::start(repo.to_path_buf(), name, command, env, force_color, ctx);
        self.runs.push(run);
    }

    /// Ritira gli esiti arrivati: notifiche da mostrare (tipo, titolo, dettaglio).
    fn poll(&mut self) -> Vec<(Kind, String, String)> {
        let mut notices = Vec::new();
        for run in &mut self.runs {
            let Some(result) = Task::poll(&mut run.task) else {
                continue;
            };
            run.result = Some(result);
            let (status, failed) = run.status();
            let notice = match &run.result {
                Some(Err(CommandError::Cancelled)) => continue,
                _ if failed => (Kind::Error, tr().tools_failed(&run.name), status),
                _ => (Kind::Success, tr().tools_done(&run.name), String::new()),
            };
            notices.push(notice);
        }
        notices
    }

    /// Nomi dei comandi in corso, per la status bar.
    fn running(&self) -> impl Iterator<Item = &Run> {
        self.runs.iter().filter(|r| r.is_running())
    }

    /// Righe per la domanda di uscita: i comandi in corso verranno interrotti.
    pub fn quit_lines(&self) -> impl Iterator<Item = String> {
        self.running().map(|r| {
            let repo = harmonia_workspace::RepoEntry::new(r.repo.clone()).name();
            tr().tools_quit_running(&r.name, &repo)
        })
    }

    /// Pannello dell'output di `repo`, se ce n'è uno aperto.
    fn show(&mut self, ui: &mut egui::Ui, theme: &Theme, repo: &Path) -> Option<PanelAction> {
        let run = self.find_mut(repo).filter(|r| r.visible)?;
        run.refresh_lines();
        let mut action = None;
        let panel = crate::layout::bottom(ui, "command_output", 220.0)
            .resizable(true)
            .frame(
                egui::Frame::new()
                    .fill(theme.ui.panel_bg)
                    .inner_margin(egui::Margin::same(8)),
            )
            .show(ui, |ui| {
                ui.set_min_height(ui.available_height());
                let (status, failed) = run.status();
                crate::layout::header_row(
                    ui,
                    "command-output-header",
                    |ui| {
                        if run.is_running() {
                            ui.spinner();
                        }
                        crate::layout::truncated_label(
                            ui,
                            RichText::new(&run.name).strong().color(theme.ui.text_strong),
                            theme.typography.size * 24.0,
                        );
                        let color = if failed {
                            theme.ui.error
                        } else {
                            theme.ui.text_muted
                        };
                        small_label(ui, status, color);
                    },
                    |ui| {
                        if close_button(ui, tr().tools_close_output()) {
                            action = Some(PanelAction::Close);
                        }
                        if run.is_running() {
                            if ui.button(tr().cancel()).clicked() {
                                run.cancel.cancel();
                            }
                        } else if ui.button(tr().tools_rerun()).clicked() {
                            action = Some(PanelAction::Rerun);
                        }
                        if ui.button(tr().tools_copy_output()).clicked() {
                            ui.ctx().copy_text(ansi::strip(&run.output.text()));
                        }
                    },
                );
                ui.separator();
                run.held = output_lines(ui, theme, &run.lines, run.header_lines, run.held);
            });
        crate::layout::remember_height(ui.ctx(), "command_output", &panel);
        action
    }
}

impl Drop for CommandRuns {
    /// All'uscita dall'app ferma i comandi in corso e aspetta un poco che li terminino: altrimenti build e server
    /// resterebbero in vita senza nessuno che li possa fermare.
    fn drop(&mut self) {
        let running: Vec<&Run> = self.running().collect();
        if running.is_empty() {
            return;
        }
        for run in &running {
            run.cancel.cancel();
        }
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        let mut left = running;
        while !left.is_empty() && std::time::Instant::now() < deadline {
            left.retain(|r| r.task.as_ref().is_some_and(|t| t.take().is_none()));
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }
}

/// Righe dell'output: monospazio, solo quelle visibili, in fondo finché l'utente non risale. Le prime `header`
/// (traccia del comando) sono attenuate. Il testo si seleziona col mouse e ogni riga si copia dal menu contestuale.
///
/// Con `held` non segue le righe nuove: egui annulla la selezione appena un suo estremo esce dalla vista, e il menu
/// sparirebbe con la sua riga. Restituisce il valore di `held` per il prossimo frame.
fn output_lines(ui: &mut egui::Ui, theme: &Theme, lines: &[Vec<Span>], header: usize, held: bool) -> bool {
    if lines.is_empty() {
        small_label(ui, tr().tools_no_output(), theme.ui.text_muted);
        return false;
    }
    let mut in_use = false;
    let font = egui::TextStyle::Monospace.resolve(ui.style());
    let row_height = ui.text_style_height(&egui::TextStyle::Monospace);
    egui::ScrollArea::both()
        .id_salt("command-output")
        .auto_shrink([false, false])
        .stick_to_bottom(!held)
        .show_rows(ui, row_height, lines.len(), |ui, range| {
            for (i, spans) in range.clone().zip(&lines[range]) {
                let mut job = LayoutJob::default();
                if spans.is_empty() {
                    // Una riga vuota senza sezioni sarebbe alta zero: sparirebbe e sfaserebbe lo scorrimento.
                    job.append("", 0.0, span_format(theme, ansi::Style::default(), font.clone()));
                }
                for span in spans {
                    let mut format = span_format(theme, span.style, font.clone());
                    if i < header {
                        format.color = theme.ui.text_muted;
                    }
                    job.append(&span.text, 0.0, format);
                }
                let label = ui.add(
                    egui::Label::new(job)
                        .selectable(true)
                        .wrap_mode(egui::TextWrapMode::Extend),
                );
                let menu = label.context_menu(|ui| {
                    if menu_item(ui, tr().tools_copy_line(), None, None) {
                        ui.ctx()
                            .copy_text(spans.iter().map(|s| s.text.as_str()).collect());
                    }
                });
                in_use |= label.is_pointer_button_down_on() || menu.is_some();
            }
        });
    // La selezione può essere di un'altra etichetta dell'app: conta solo se è cominciata qui.
    let selecting = ui
        .ctx()
        .plugin::<egui::text_selection::LabelSelectionState>()
        .lock()
        .has_selection();
    in_use || (held && selecting)
}

/// Aspetto di un pezzo di output colorato, con i colori del terminale del tema. Il grassetto non ha un font suo
/// nel monospazio: schiarisce i colori 0–7 (come i terminali) e rende più forte il colore normale.
fn span_format(theme: &Theme, style: ansi::Style, font_id: egui::FontId) -> egui::TextFormat {
    let mut color = match style.fg {
        Some(i) if style.bold && i < 8 => theme.terminal.ansi(i + 8),
        Some(i) => theme.terminal.ansi(i),
        None if style.bold => theme.ui.text_strong,
        None => theme.ui.text,
    };
    if style.dim {
        color = color.gamma_multiply(0.6);
    }
    egui::TextFormat {
        font_id,
        color,
        italics: style.italic,
        underline: if style.underline {
            egui::Stroke::new(1.0, color)
        } else {
            egui::Stroke::NONE
        },
        ..Default::default()
    }
}

/// Pulsante premuto nel pannello dell'output.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PanelAction {
    Close,
    Rerun,
}

/// Finestre aperte dai comandi.
#[derive(Debug)]
pub enum Dialog {
    Tools(Box<ToolsWindow>),
    /// Comando libero da lanciare nel repository aperto.
    Free(String),
}

impl HarmoniaApp {
    /// Workspace da cui `repo` eredita comandi e variabili: quello attivo se lo contiene, altrimenti il primo che
    /// lo contiene. Lo stesso per la finestra, i menu e l'esecuzione.
    pub(crate) fn context_workspace(&self, repo: &Path) -> Option<&Workspace> {
        self.active_ws
            .as_ref()
            .and_then(|id| self.workspaces.get(id))
            .filter(|w| w.contains(repo))
            .or_else(|| self.workspaces.workspaces.iter().find(|w| w.contains(repo)))
    }

    /// Variabili d'ambiente per un comando in `repo` dentro `workspace`: globali, del workspace, poi del repository.
    /// Senza `repo` (terminale del workspace) solo le prime due.
    pub(crate) fn command_env(
        &self,
        workspace: Option<&Workspace>,
        repo: Option<&Path>,
    ) -> Vec<(String, String)> {
        let global = self.workspaces.global_env.as_slice();
        let ws = workspace.map_or(&[][..], |w| w.tools.env.as_slice());
        let own = repo
            .and_then(|r| self.workspaces.repo_tools(r))
            .map_or(&[][..], |t| t.env.as_slice());
        resolve_env(&[global, ws, own], |name| std::env::var(name).ok())
    }

    /// Comandi disponibili nel repository aperto (propri, poi del workspace attivo che lo contiene).
    pub(crate) fn repo_commands(&self) -> Vec<CustomCommand> {
        let Some(repo) = &self.repo else {
            return Vec::new();
        };
        let path = repo.path();
        let ws = self.context_workspace(path).map(|w| &w.tools);
        commands_for(ws, self.workspaces.repo_tools(path))
            .into_iter()
            .cloned()
            .collect()
    }

    /// Un comando è in corso nel repository aperto.
    pub(crate) fn repo_command_running(&self) -> bool {
        self.repo
            .as_ref()
            .is_some_and(|r| self.command_runs.is_running(r.path()))
    }

    /// Lancia `command` nel repository aperto, con le sue variabili d'ambiente.
    pub(crate) fn run_repo_command(&mut self, name: String, command: String, ctx: &egui::Context) {
        let Some(path) = self.repo.as_ref().map(|r| r.path().to_path_buf()) else {
            return;
        };
        if self.command_runs.is_running(&path) {
            self.warn(&name, tr().tools_busy());
            return;
        }
        let env = self.command_env(self.context_workspace(&path), Some(&path));
        let color = self.settings.commands.force_color;
        self.command_runs.start(&path, name, command, env, color, ctx);
        self.center = Center::Repo;
    }

    /// Apre la finestra per scrivere un comando libero da lanciare nel repository aperto.
    pub(crate) fn open_free_command(&mut self) {
        if self.repo.is_some() {
            self.command_dialog = Some(Dialog::Free(String::new()));
        }
    }

    /// Apre la finestra di comandi e variabili di un workspace o di un repository, o delle variabili globali.
    pub(crate) fn open_tools(&mut self, target: Target) {
        let global = Tools {
            env: self.workspaces.global_env.clone(),
            ..Tools::default()
        };
        let mut inherited = Vec::new();
        if !global.is_empty() && target != Target::Global {
            inherited.push((tr().tools_global_level().to_owned(), global.clone()));
        }
        let window = match &target {
            Target::Global => ToolsWindow::new(
                target.clone(),
                tr().tools_global_title().to_owned(),
                global,
                inherited,
            ),
            Target::Workspace(id) => {
                let Some(ws) = self.workspaces.get(id) else { return };
                ToolsWindow::new(
                    target.clone(),
                    tr().tools_title_of(&ws.name),
                    ws.tools.clone(),
                    inherited,
                )
            }
            Target::Repo(path) => {
                let current = self.workspaces.repo_tools(path).cloned().unwrap_or_default();
                if let Some(w) = self.context_workspace(path) {
                    inherited.push((tr().tools_inherited(&w.name), w.tools.clone()));
                }
                let name = harmonia_workspace::RepoEntry::new(path.clone()).name();
                ToolsWindow::new(target.clone(), tr().tools_title_of(&name), current, inherited)
            }
        };
        self.command_dialog = Some(Dialog::Tools(Box::new(window)));
    }

    fn save_tools(&mut self, target: Target, tools: Tools) {
        match target {
            Target::Global => self.workspaces.global_env = tools.env,
            Target::Workspace(id) => {
                if let Some(ws) = self.workspaces.get_mut(&id) {
                    ws.tools = tools;
                }
            }
            Target::Repo(path) => self.workspaces.set_repo_tools(&path, tools),
        }
        self.save_workspaces();
    }

    /// Finestre dei comandi, se aperte.
    pub(crate) fn show_command_dialog(&mut self, ctx: &egui::Context, theme: &Theme) {
        match &mut self.command_dialog {
            None => {}
            Some(Dialog::Tools(window)) => match window.show(ctx, theme) {
                tools_window::Response::Open => {}
                tools_window::Response::Close => self.command_dialog = None,
                tools_window::Response::Save(target, tools) => {
                    self.command_dialog = None;
                    self.save_tools(target, tools);
                }
            },
            Some(Dialog::Free(line)) => {
                let modal = modal(ctx, "free-command", 460.0, |ui| {
                    ui.heading(tr().tools_free_title());
                    let enter = first_field(ui, line, tr().bulk_command_hint(), 440.0);
                    ui.add_space(8.0);
                    submit_row(ui, tr().tools_run(), !line.trim().is_empty(), enter)
                });
                if !closes(&modal, || !line.trim().is_empty()) {
                    return;
                }
                let line = line.trim().to_owned();
                self.command_dialog = None;
                if modal.inner == Some(crate::widgets::Answer::Confirm) {
                    self.run_repo_command(line.clone(), line, ctx);
                }
            }
        }
    }

    /// Ritira gli esiti dei comandi finiti e li notifica.
    pub(crate) fn poll_command_runs(&mut self) {
        for (kind, title, detail) in self.command_runs.poll() {
            self.toasts.push(kind, title, detail);
        }
    }

    /// Pannello dell'output del repository in vista.
    pub(crate) fn show_command_output(&mut self, ui: &mut egui::Ui, theme: &Theme) {
        if self.center != Center::Repo {
            return;
        }
        let Some(path) = self.repo.as_ref().map(|r| r.path().to_path_buf()) else {
            return;
        };
        match self.command_runs.show(ui, theme, &path) {
            None => {}
            Some(PanelAction::Close) => {
                if let Some(run) = self.command_runs.find_mut(&path) {
                    run.visible = false;
                }
            }
            Some(PanelAction::Rerun) => {
                if let Some(run) = self.command_runs.find(&path) {
                    let (name, line) = (run.name.clone(), run.command.clone());
                    // Variabili di adesso: possono essere cambiate dopo il primo lancio.
                    let env = self.command_env(self.context_workspace(&path), Some(&path));
                    let color = self.settings.commands.force_color;
                    self.command_runs.start(&path, name, line, env, color, ui.ctx());
                }
            }
        }
    }

    /// Comandi in corso nella status bar: nome (cliccando si apre il repository) e «Annulla».
    pub(crate) fn command_status(&mut self, ui: &mut egui::Ui, theme: &Theme) {
        let mut open = None;
        for run in self.command_runs.running() {
            ui.spinner();
            let text = RichText::new(tr().tools_status_running(&run.name))
                .color(theme.ui.text)
                .small();
            let label = ui
                .scope(|ui| {
                    ui.set_max_width((ui.available_width() * 0.3).max(80.0));
                    ui.add(egui::Button::new(text).frame(false).truncate())
                })
                .inner;
            if label.on_hover_text(run.repo.display().to_string()).clicked() {
                open = Some(run.repo.clone());
            }
            if ui.small_button(tr().cancel()).clicked() {
                run.cancel.cancel();
            }
            ui.separator();
        }
        if let Some(path) = open {
            if let Some(run) = self.command_runs.find_mut(&path) {
                run.visible = true;
            }
            self.open_recent(&path, ui.ctx());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Parser, line_spans};

    fn text(line: &str) -> String {
        line_spans(&mut Parser::default(), line)
            .into_iter()
            .map(|s| s.text)
            .collect()
    }

    #[test]
    fn lines_keep_the_last_rewrite_and_drop_codes() {
        assert_eq!(text("10%\r50%\r100%"), "100%");
        assert_eq!(text("ok\r"), "ok");
        assert_eq!(text("\u{1b}[1;32mBUILD SUCCESS\u{1b}[0m"), "BUILD SUCCESS");
    }

    #[test]
    fn a_color_set_in_a_rewritten_part_still_applies() {
        let spans = line_spans(&mut Parser::default(), "\u{1b}[32m10%\r100%");
        assert_eq!(spans[0].style.fg, Some(2));
    }
}
