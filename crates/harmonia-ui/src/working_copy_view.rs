//! Working copy: file in stage e non, diff con stage/unstage/scarta di blocchi e righe, casella di commit.
//!
//! Ogni scrittura è un job esclusivo sul JobRunner (mai due scritture insieme sullo stesso repo). Le operazioni
//! distruttive (scartare modifiche, cancellare file non tracciati) chiedono conferma dicendo cosa si perde.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use egui::text::{LayoutJob, TextFormat};
use egui::{Color32, FontId, RichText, Sense, Stroke, vec2};
use harmonia_core::diff::{DiffContent, DiffRow, LineKind};
use harmonia_core::patch::{Direction, FilePatch, HunkSelection};
use harmonia_core::repo::{
    Change, CommitOptions, FileStatus, GitPath, Head, PatchTarget, RepoHandle, RepoStatus,
};
use harmonia_git::{GitBackend, GitError};
use harmonia_theme::Theme;
use harmonia_workspace::JobRunner;

use crate::task::Task;

/// File mostrato nel diff: quale lato (in stage / non in stage).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Selected {
    path: GitPath,
    staged: bool,
    untracked: bool,
}

/// Scrittura in corso o appena terminata.
#[derive(Debug)]
struct WriteJob {
    label: String,
    slot: Arc<Mutex<Option<Result<(), String>>>>,
    /// Dopo il successo va ricaricata anche la history (nuovi commit, branch).
    refs_changed: bool,
}

/// Richiesta di conferma per un'operazione distruttiva.
#[derive(Debug)]
enum Confirm {
    DiscardFiles {
        tracked: Vec<GitPath>,
        untracked: Vec<GitPath>,
    },
    DiscardPatch {
        path: GitPath,
        patch: Vec<u8>,
        lines: usize,
    },
}

/// Cosa chiedere alla vista del repo dopo un'operazione.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct AfterWrite {
    pub refresh_status: bool,
    pub reload_history: bool,
}

#[derive(Debug)]
pub struct WorkingCopyView {
    backend: Arc<dyn GitBackend>,
    runner: Arc<JobRunner>,
    repo: RepoHandle,
    selected: Option<Selected>,
    patch: Option<Result<Arc<FilePatch>, String>>,
    patch_task: Option<(Selected, Task<Result<FilePatch, String>>)>,
    /// Righe scelte: (blocco, riga) in `FilePatch::hunks`.
    lines: BTreeSet<(usize, usize)>,
    anchor: Option<(usize, usize)>,
    subject: String,
    body: String,
    amend: bool,
    signoff: bool,
    amend_task: Option<Task<Result<String, String>>>,
    job: Option<WriteJob>,
    message: Option<(String, bool)>,
    confirm: Option<Confirm>,
}

impl WorkingCopyView {
    pub fn new(backend: Arc<dyn GitBackend>, runner: Arc<JobRunner>, repo: RepoHandle) -> Self {
        Self {
            backend,
            runner,
            repo,
            selected: None,
            patch: None,
            patch_task: None,
            lines: BTreeSet::new(),
            anchor: None,
            subject: String::new(),
            body: String::new(),
            amend: false,
            signoff: false,
            amend_task: None,
            job: None,
            message: None,
            confirm: None,
        }
    }

    /// Ultimo esito (testo, errore?) di una scrittura.
    pub fn last_message(&self) -> Option<(&str, bool)> {
        if let Some(job) = &self.job {
            return Some((job.label.as_str(), false));
        }
        self.message.as_ref().map(|(t, e)| (t.as_str(), *e))
    }

    pub fn is_busy(&self) -> bool {
        self.job.is_some()
    }

    fn select(&mut self, sel: Selected, ctx: &egui::Context) {
        let (backend, repo, s) = (Arc::clone(&self.backend), self.repo.clone(), sel.clone());
        let task = Task::spawn("working-patch", ctx, move || {
            backend
                .working_patch(&repo, &s.path, s.staged, s.untracked)
                .map_err(|e| e.to_string())
        });
        if self.selected.as_ref() != Some(&sel) {
            self.lines.clear();
            self.anchor = None;
            self.patch = None;
        }
        self.selected = Some(sel.clone());
        self.patch_task = Some((sel, task));
    }

    /// Ricarica il diff del file selezionato (dopo una scrittura o un cambiamento esterno).
    pub fn reload(&mut self, status: &RepoStatus, ctx: &egui::Context) {
        let Some(sel) = self.selected.clone() else { return };
        // Il file potrebbe essere passato all'altro lato o sparito.
        let file = status.files.iter().find(|f| f.path == sel.path);
        let still_there = file.is_some_and(|f| {
            if sel.staged {
                f.staged.is_some()
            } else {
                f.unstaged.is_some()
            }
        });
        if still_there {
            self.select(sel, ctx);
        } else if let Some(f) = file {
            let staged = f.staged.is_some();
            let untracked = matches!(f.unstaged, Some(Change::Untracked));
            self.select(
                Selected {
                    path: sel.path,
                    staged,
                    untracked,
                },
                ctx,
            );
        } else {
            self.selected = None;
            self.patch = None;
            self.lines.clear();
        }
    }

    /// Accoda una scrittura come job esclusivo sul repo; l'esito compare nella vista e nella status bar.
    pub fn submit(
        &mut self,
        label: impl Into<String>,
        refs_changed: bool,
        ctx: &egui::Context,
        work: impl FnOnce(&dyn GitBackend, &RepoHandle) -> Result<(), GitError> + Send + 'static,
    ) {
        let slot = Arc::new(Mutex::new(None));
        let (backend, repo, out, ctx) = (
            Arc::clone(&self.backend),
            self.repo.clone(),
            Arc::clone(&slot),
            ctx.clone(),
        );
        self.runner.submit(self.repo.git_dir.clone(), true, move || {
            let result = work(backend.as_ref(), &repo).map_err(|e| e.to_string());
            *out.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(result);
            ctx.request_repaint();
        });
        self.message = None;
        self.job = Some(WriteJob {
            label: label.into(),
            slot,
            refs_changed,
        });
    }

    /// Ritira i risultati; restituisce cosa la vista del repo deve aggiornare.
    pub fn poll(&mut self) -> AfterWrite {
        if let Some((sel, task)) = &self.patch_task
            && let Some(result) = task.take()
        {
            if Some(sel) == self.selected.as_ref() {
                self.patch = Some(result.map(Arc::new));
                // Le righe scelte valgono per il diff precedente.
                self.lines.retain(|(h, l)| {
                    self.patch
                        .as_ref()
                        .and_then(|p| p.as_ref().ok())
                        .is_some_and(|p| {
                            p.hunks.get(*h).is_some_and(|hunk| {
                                hunk.lines.get(*l).is_some_and(|x| x.kind != LineKind::Context)
                            })
                        })
                });
            }
            self.patch_task = None;
        }
        if let Some(result) = self.amend_task.as_ref().and_then(Task::take) {
            self.amend_task = None;
            match result {
                Ok(message) if self.amend => {
                    let (subject, body) = message.split_once('\n').unwrap_or((&message, ""));
                    self.subject = subject.trim().to_owned();
                    self.body = body.trim().to_owned();
                }
                Ok(_) => {}
                Err(e) => self.message = Some((e, true)),
            }
        }
        let mut after = AfterWrite::default();
        let finished = self.job.as_ref().and_then(|j| {
            j.slot
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .take()
        });
        if let (Some(result), Some(job)) = (finished, self.job.take()) {
            after.refresh_status = true;
            match result {
                Ok(()) => {
                    after.reload_history = job.refs_changed;
                    self.message = Some((format!("{}: fatto", job.label), false));
                }
                Err(e) => self.message = Some((format!("{}: {e}", job.label), true)),
            }
        }
        after
    }

    fn load_amend_message(&mut self, head: &Head, ctx: &egui::Context) {
        let target = match head {
            Head::Branch { target, .. } | Head::Detached(target) => *target,
            Head::Unborn { .. } => return,
        };
        let (backend, repo) = (Arc::clone(&self.backend), self.repo.clone());
        self.amend_task = Some(Task::spawn("amend-message", ctx, move || {
            backend.commit_message(&repo, &target).map_err(|e| e.to_string())
        }));
    }

    pub fn show(&mut self, ui: &mut egui::Ui, theme: &Theme, status: &RepoStatus) {
        let ctx = ui.ctx().clone();
        // Aprendo la working copy si mostra subito il primo file (prima quelli non in stage).
        if self.selected.is_none() {
            let first = status
                .files
                .iter()
                .find(|f| f.unstaged.is_some())
                .map(|f| (f, false));
            let first = first.or_else(|| {
                status
                    .files
                    .iter()
                    .find(|f| f.staged.is_some())
                    .map(|f| (f, true))
            });
            if let Some((f, staged)) = first {
                let untracked = !staged && matches!(f.unstaged, Some(Change::Untracked));
                self.select(
                    Selected {
                        path: f.path.clone(),
                        staged,
                        untracked,
                    },
                    &ctx,
                );
            }
        }
        egui::Panel::left("wc_files")
            .resizable(true)
            .default_size(340.0)
            .size_range(240.0..=640.0)
            .frame(
                egui::Frame::new()
                    .fill(theme.ui.panel_bg)
                    .inner_margin(egui::Margin::same(8)),
            )
            .show(ui, |ui| {
                self.commit_box(ui, theme, status, &ctx);
                ui.separator();
                self.file_lists(ui, theme, status, &ctx);
            });
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(theme.ui.window_bg))
            .show(ui, |ui| self.diff_panel(ui, theme, &ctx));
        self.confirm_dialog(&ctx);
    }

    fn file_lists(&mut self, ui: &mut egui::Ui, theme: &Theme, status: &RepoStatus, ctx: &egui::Context) {
        let muted = theme.ui.text_muted;
        let busy = self.is_busy();
        let staged: Vec<&FileStatus> = status.files.iter().filter(|f| f.staged.is_some()).collect();
        let unstaged: Vec<&FileStatus> = status
            .files
            .iter()
            .filter(|f| f.unstaged.is_some() || f.conflicted)
            .collect();

        egui::ScrollArea::vertical()
            .id_salt("wc_lists")
            .auto_shrink(false)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("IN STAGE  {}", staged.len()))
                            .small()
                            .strong()
                            .color(muted),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add_enabled(
                                !busy && !staged.is_empty(),
                                egui::Button::new("Unstage tutto").small(),
                            )
                            .clicked()
                        {
                            let paths: Vec<GitPath> = staged.iter().map(|f| f.path.clone()).collect();
                            self.submit("Unstage", false, ctx, move |b, r| b.unstage(r, &paths));
                        }
                    });
                });
                for f in &staged {
                    if let Some(action) = self.file_row(ui, theme, f, true, busy) {
                        self.handle_row(action, f, ctx);
                    }
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("NON IN STAGE  {}", unstaged.len()))
                            .small()
                            .strong()
                            .color(muted),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add_enabled(
                                !busy && !unstaged.is_empty(),
                                egui::Button::new("Scarta…").small(),
                            )
                            .clicked()
                        {
                            self.confirm = Some(discard_files(unstaged.iter().copied()));
                        }
                        if ui
                            .add_enabled(
                                !busy && !unstaged.is_empty(),
                                egui::Button::new("Stage tutto").small(),
                            )
                            .clicked()
                        {
                            let paths: Vec<GitPath> = unstaged.iter().map(|f| f.path.clone()).collect();
                            self.submit("Stage", false, ctx, move |b, r| b.stage(r, &paths));
                        }
                    });
                });
                for f in &unstaged {
                    if let Some(action) = self.file_row(ui, theme, f, false, busy) {
                        self.handle_row(action, f, ctx);
                    }
                }
                if status.files.is_empty() {
                    ui.label(RichText::new("Nessuna modifica nella working copy").color(muted));
                }
            });
    }

    fn handle_row(&mut self, action: RowAction, f: &FileStatus, ctx: &egui::Context) {
        let path = f.path.clone();
        match action {
            RowAction::Select { staged } => {
                let untracked = !staged && matches!(f.unstaged, Some(Change::Untracked));
                self.select(
                    Selected {
                        path,
                        staged,
                        untracked,
                    },
                    ctx,
                );
            }
            RowAction::Stage => self.submit("Stage", false, ctx, move |b, r| b.stage(r, &[path])),
            RowAction::Unstage => self.submit("Unstage", false, ctx, move |b, r| b.unstage(r, &[path])),
            RowAction::Discard => self.confirm = Some(discard_files(std::iter::once(f))),
        }
    }

    fn file_row(
        &self,
        ui: &mut egui::Ui,
        theme: &Theme,
        f: &FileStatus,
        staged: bool,
        busy: bool,
    ) -> Option<RowAction> {
        let change = if staged {
            f.staged.as_ref()
        } else {
            f.unstaged.as_ref()
        };
        let (letter, color) = if f.conflicted && !staged {
            ("!!".to_owned(), theme.status.conflict)
        } else {
            let c = change?;
            let color = match c {
                Change::Added | Change::Renamed { .. } | Change::Copied { .. } => theme.status.ok,
                Change::Deleted => theme.diff.colors.removed_fg,
                Change::Modified | Change::TypeChange => theme.status.dirty,
                Change::Untracked => theme.ui.text_muted,
            };
            (c.letter().to_string(), color)
        };
        let is_selected = self
            .selected
            .as_ref()
            .is_some_and(|s| s.path == f.path && s.staged == staged);
        let mut action = None;
        ui.horizontal(|ui| {
            let (button, hint) = if staged {
                ("−", "Unstage")
            } else {
                ("+", "Stage")
            };
            if ui
                .add_enabled(
                    !busy,
                    egui::Button::new(RichText::new(button).monospace()).small(),
                )
                .on_hover_text(hint)
                .clicked()
            {
                action = Some(if staged {
                    RowAction::Unstage
                } else {
                    RowAction::Stage
                });
            }
            ui.label(RichText::new(letter).monospace().color(color));
            let mut job = LayoutJob::default();
            job.append(
                &f.path.file_name(),
                0.0,
                TextFormat::simple(FontId::proportional(theme.typography.size), theme.ui.text),
            );
            let dir = f.path.display();
            if let Some((parent, _)) = dir.rsplit_once('/') {
                job.append(
                    &format!("  {parent}"),
                    0.0,
                    TextFormat::simple(
                        FontId::proportional(theme.typography.size * 0.85),
                        theme.ui.text_muted,
                    ),
                );
            }
            let response = ui
                .add(egui::Button::selectable(is_selected, job).truncate())
                .on_hover_text(f.path.display());
            if response.clicked() {
                action = Some(RowAction::Select { staged });
            }
            if !staged {
                response.context_menu(|ui| {
                    if ui.button("Scarta modifiche…").clicked() {
                        action = Some(RowAction::Discard);
                        ui.close();
                    }
                });
            }
        });
        action
    }

    fn commit_box(&mut self, ui: &mut egui::Ui, theme: &Theme, status: &RepoStatus, ctx: &egui::Context) {
        let staged = status.files.iter().filter(|f| f.staged.is_some()).count();
        ui.label(
            RichText::new("COMMIT")
                .small()
                .strong()
                .color(theme.ui.text_muted),
        );
        ui.add(
            egui::TextEdit::singleline(&mut self.subject)
                .hint_text("Oggetto (riga di riepilogo)")
                .desired_width(f32::INFINITY),
        );
        let len = self.subject.chars().count();
        if len > 72 {
            ui.label(
                RichText::new(format!("Oggetto lungo {len} caratteri: meglio restare sotto 72"))
                    .small()
                    .color(theme.ui.warning),
            );
        }
        ui.add(
            egui::TextEdit::multiline(&mut self.body)
                .hint_text("Descrizione (facoltativa)")
                .desired_rows(3)
                .desired_width(f32::INFINITY),
        );
        ui.horizontal(|ui| {
            if ui
                .checkbox(&mut self.amend, "Amend")
                .on_hover_text("Sostituisce l'ultimo commit")
                .changed()
                && self.amend
            {
                self.load_amend_message(&status.head, ctx);
            }
            ui.checkbox(&mut self.signoff, "Sign-off");
        });
        let can_commit = !self.is_busy()
            && !self.subject.trim().is_empty()
            && (staged > 0 || self.amend)
            && status.conflicts() == 0;
        ui.horizontal(|ui| {
            let label = if self.amend { "Amend commit" } else { "Commit" };
            if ui.add_enabled(can_commit, egui::Button::new(label)).clicked() {
                let message = if self.body.trim().is_empty() {
                    self.subject.trim().to_owned()
                } else {
                    format!("{}\n\n{}", self.subject.trim(), self.body.trim())
                };
                let options = CommitOptions {
                    amend: self.amend,
                    signoff: self.signoff,
                };
                self.submit(label, true, ctx, move |b, r| {
                    b.create_commit(r, &message, options)
                });
                self.subject.clear();
                self.body.clear();
                self.amend = false;
            }
            let note = if status.conflicts() > 0 {
                "risolvi prima i conflitti".to_owned()
            } else {
                crate::dashboard_view::plural(staged, "file in stage", "file in stage")
            };
            ui.label(RichText::new(note).small().color(theme.ui.text_muted));
        });
        if let Some(job) = &self.job {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(
                    RichText::new(format!("{}…", job.label))
                        .small()
                        .color(theme.ui.text_muted),
                );
            });
        }
        if let Some((text, error)) = &self.message {
            let color = if *error { theme.ui.error } else { theme.status.ok };
            ui.add(egui::Label::new(RichText::new(text).small().color(color)).wrap());
        }
    }

    fn diff_panel(&mut self, ui: &mut egui::Ui, theme: &Theme, ctx: &egui::Context) {
        let muted = theme.ui.text_muted;
        let Some(sel) = self.selected.clone() else {
            ui.label(RichText::new("Seleziona un file per vederne le modifiche").color(muted));
            return;
        };
        let patch = match &self.patch {
            None => {
                ui.label(RichText::new("Calcolo del diff…").color(muted));
                return;
            }
            Some(Err(e)) => {
                ui.label(RichText::new(e.as_str()).color(theme.ui.error));
                return;
            }
            Some(Ok(p)) => Arc::clone(p),
        };
        let busy = self.is_busy();
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            let side = if sel.staged { "in stage" } else { "non in stage" };
            ui.label(
                RichText::new(sel.path.display())
                    .strong()
                    .color(theme.ui.text_strong),
            );
            ui.label(RichText::new(side).small().color(muted));
            if !self.lines.is_empty() {
                ui.separator();
                ui.label(
                    RichText::new(crate::dashboard_view::plural(
                        self.lines.len(),
                        "riga scelta",
                        "righe scelte",
                    ))
                    .small(),
                );
                let selection = self.line_selection();
                if sel.staged {
                    if ui
                        .add_enabled(!busy, egui::Button::new("Unstage righe"))
                        .clicked()
                    {
                        self.apply(&patch, &selection, PatchTarget::Unstage, ctx);
                    }
                } else {
                    if ui.add_enabled(!busy, egui::Button::new("Stage righe")).clicked() {
                        self.apply(&patch, &selection, PatchTarget::Stage, ctx);
                    }
                    if !sel.untracked
                        && ui
                            .add_enabled(!busy, egui::Button::new("Scarta righe…"))
                            .clicked()
                    {
                        self.ask_discard(&patch, &selection, &sel.path);
                    }
                }
                if ui.button("Deseleziona").clicked() {
                    self.lines.clear();
                }
            }
        });
        if patch.binary {
            ui.label(
                RichText::new("File binario, troppo grande o cartella: si gestisce solo per intero")
                    .color(muted),
            );
            return;
        }
        if patch.hunks.is_empty() {
            ui.label(RichText::new("Nessuna differenza di contenuto (solo modalità)").color(muted));
            return;
        }
        ui.label(
            RichText::new("Clic su una riga per sceglierla, Maiusc+clic per un intervallo")
                .small()
                .color(muted),
        );
        self.patch_rows(ui, theme, &patch, &sel, busy, ctx);
    }

    fn line_selection(&self) -> Vec<(usize, HunkSelection)> {
        let mut by_hunk: std::collections::BTreeMap<usize, BTreeSet<usize>> =
            std::collections::BTreeMap::new();
        for (h, l) in &self.lines {
            by_hunk.entry(*h).or_default().insert(*l);
        }
        by_hunk
            .into_iter()
            .map(|(h, set)| (h, HunkSelection::Lines(set)))
            .collect()
    }

    fn apply(
        &mut self,
        patch: &FilePatch,
        selection: &[(usize, HunkSelection)],
        target: PatchTarget,
        ctx: &egui::Context,
    ) {
        let direction = if target == PatchTarget::Stage {
            Direction::Forward
        } else {
            Direction::Reverse
        };
        let Some(bytes) = patch.select(selection, direction) else {
            self.message = Some(("Nessuna modifica nella selezione".into(), true));
            return;
        };
        let label = match target {
            PatchTarget::Stage => "Stage",
            PatchTarget::Unstage => "Unstage",
            PatchTarget::Discard => "Scarta",
        };
        self.lines.clear();
        self.submit(label, false, ctx, move |b, r| b.apply_patch(r, bytes, target));
    }

    fn ask_discard(&mut self, patch: &FilePatch, selection: &[(usize, HunkSelection)], path: &GitPath) {
        let Some(bytes) = patch.select(selection, Direction::Reverse) else {
            return;
        };
        let lines = selection
            .iter()
            .map(|(h, s)| match s {
                HunkSelection::All => patch.hunks[*h]
                    .lines
                    .iter()
                    .filter(|l| l.kind != LineKind::Context)
                    .count(),
                HunkSelection::Lines(set) => set.len(),
            })
            .sum();
        self.confirm = Some(Confirm::DiscardPatch {
            path: path.clone(),
            patch: bytes,
            lines,
        });
    }

    fn patch_rows(
        &mut self,
        ui: &mut egui::Ui,
        theme: &Theme,
        patch: &FilePatch,
        sel: &Selected,
        busy: bool,
        ctx: &egui::Context,
    ) {
        let file_diff = patch.to_file_diff(sel.path.clone());
        let DiffContent::Text { rows, .. } = &file_diff.content else {
            return;
        };
        let positions = patch.row_positions();
        let muted = theme.ui.text_muted;
        let font = FontId::monospace(theme.typography.size);
        let row_h = (theme.typography.size * theme.typography.line_height + 4.0).round();
        let num_w = ui.fonts_mut(|f| f.glyph_width(&font, '0')) * 5.0;
        let gutter = num_w * 2.0 + 40.0;
        let mut clicked: Option<((usize, usize), bool)> = None;
        let mut hunk_action: Option<(usize, PatchTarget)> = None;

        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            egui::ScrollArea::both()
                .id_salt("wc_diff")
                .auto_shrink(false)
                .show_rows(ui, row_h, rows.len(), |ui, range| {
                    let min_w = ui.available_width();
                    for i in range {
                        match (&rows[i], positions.get(i).copied().flatten()) {
                            (DiffRow::Hunk(header), _) => {
                                let hunk = positions[i + 1..].iter().flatten().next().map_or(0, |(h, _)| *h);
                                ui.horizontal(|ui| {
                                    ui.set_min_height(row_h);
                                    ui.label(RichText::new(header).monospace().color(muted));
                                    ui.add_space(12.0);
                                    if sel.staged {
                                        if ui
                                            .add_enabled(!busy, egui::Button::new("Unstage blocco").small())
                                            .clicked()
                                        {
                                            hunk_action = Some((hunk, PatchTarget::Unstage));
                                        }
                                    } else {
                                        if ui
                                            .add_enabled(!busy, egui::Button::new("Stage blocco").small())
                                            .clicked()
                                        {
                                            hunk_action = Some((hunk, PatchTarget::Stage));
                                        }
                                        if !sel.untracked
                                            && ui
                                                .add_enabled(
                                                    !busy,
                                                    egui::Button::new("Scarta blocco…").small(),
                                                )
                                                .clicked()
                                        {
                                            hunk_action = Some((hunk, PatchTarget::Discard));
                                        }
                                    }
                                });
                            }
                            (DiffRow::Line(line), Some(pos)) => {
                                let chosen = self.lines.contains(&pos);
                                let (bg, sign) = match line.kind {
                                    LineKind::Added => (theme.diff.colors.added_bg, '+'),
                                    LineKind::Removed => (theme.diff.colors.removed_bg, '-'),
                                    LineKind::Context => (Color32::TRANSPARENT, ' '),
                                };
                                let mut job = LayoutJob::default();
                                job.append(
                                    &line.text.replace('\t', "    "),
                                    0.0,
                                    TextFormat::simple(font.clone(), theme.ui.text),
                                );
                                let galley = ui.fonts_mut(|f| f.layout_job(job));
                                let width = (gutter + 8.0 + galley.size().x).max(min_w);
                                let sense = if line.kind == LineKind::Context {
                                    Sense::hover()
                                } else {
                                    Sense::click()
                                };
                                let (rect, response) = ui.allocate_exact_size(vec2(width, row_h), sense);
                                let painter = ui.painter_at(rect);
                                painter.rect_filled(rect, 0.0, bg);
                                if chosen {
                                    painter.rect_filled(rect, 0.0, theme.ui.selection_bg);
                                    painter.vline(
                                        rect.left() + 1.5,
                                        rect.y_range(),
                                        Stroke::new(3.0, theme.ui.accent),
                                    );
                                } else if response.hovered() {
                                    painter.rect_stroke(
                                        rect,
                                        0.0,
                                        Stroke::new(1.0, theme.ui.border),
                                        egui::StrokeKind::Inside,
                                    );
                                }
                                let cy = rect.center().y;
                                let num = |n: Option<u32>| n.map(|n| n.to_string()).unwrap_or_default();
                                painter.text(
                                    egui::pos2(rect.left() + num_w + 6.0, cy),
                                    egui::Align2::RIGHT_CENTER,
                                    num(line.old_no),
                                    font.clone(),
                                    muted,
                                );
                                painter.text(
                                    egui::pos2(rect.left() + num_w * 2.0 + 14.0, cy),
                                    egui::Align2::RIGHT_CENTER,
                                    num(line.new_no),
                                    font.clone(),
                                    muted,
                                );
                                let sign_color = match sign {
                                    '+' => theme.diff.colors.added_fg,
                                    '-' => theme.diff.colors.removed_fg,
                                    _ => muted,
                                };
                                painter.text(
                                    egui::pos2(rect.left() + gutter - 12.0, cy),
                                    egui::Align2::CENTER_CENTER,
                                    sign,
                                    font.clone(),
                                    sign_color,
                                );
                                painter.galley(
                                    egui::pos2(rect.left() + gutter, cy - galley.size().y / 2.0),
                                    galley,
                                    theme.ui.text,
                                );
                                if response.clicked() {
                                    clicked = Some((pos, ui.input(|i| i.modifiers.shift)));
                                }
                            }
                            (DiffRow::Line(_), None) => {}
                        }
                    }
                });
        });

        if let Some((pos, shift)) = clicked {
            self.toggle_line(patch, pos, shift);
        }
        if let Some((hunk, target)) = hunk_action {
            let selection = [(hunk, HunkSelection::All)];
            if target == PatchTarget::Discard {
                self.ask_discard(patch, &selection, &sel.path);
            } else {
                self.apply(patch, &selection, target, ctx);
            }
        }
    }

    fn toggle_line(&mut self, patch: &FilePatch, pos: (usize, usize), shift: bool) {
        match (shift, self.anchor) {
            (true, Some(anchor)) => {
                let (a, b) = if anchor <= pos {
                    (anchor, pos)
                } else {
                    (pos, anchor)
                };
                for (h, hunk) in patch.hunks.iter().enumerate() {
                    for (l, line) in hunk.lines.iter().enumerate() {
                        if (h, l) >= a && (h, l) <= b && line.kind != LineKind::Context {
                            self.lines.insert((h, l));
                        }
                    }
                }
            }
            _ => {
                if !self.lines.remove(&pos) {
                    self.lines.insert(pos);
                }
                self.anchor = Some(pos);
            }
        }
    }

    fn confirm_dialog(&mut self, ctx: &egui::Context) {
        let Some(confirm) = &self.confirm else { return };
        let mut decision: Option<bool> = None;
        let modal = egui::Modal::new(egui::Id::unique("wc-confirm")).show(ctx, |ui| {
            ui.set_width(460.0);
            ui.heading("Conferma");
            match confirm {
                Confirm::DiscardFiles { tracked, untracked } => {
                    if !tracked.is_empty() {
                        ui.label(format!(
                            "Le modifiche non in stage di {} verranno perse:",
                            crate::dashboard_view::plural(tracked.len(), "file", "file")
                        ));
                        list(ui, tracked);
                    }
                    if !untracked.is_empty() {
                        ui.label(format!(
                            "{} non tracciati verranno CANCELLATI dal disco:",
                            crate::dashboard_view::plural(untracked.len(), "elemento", "elementi")
                        ));
                        list(ui, untracked);
                    }
                }
                Confirm::DiscardPatch { path, lines, .. } => {
                    ui.label(format!(
                        "{} di {} verranno riportate allo stato in stage.",
                        crate::dashboard_view::plural(*lines, "riga modificata", "righe modificate"),
                        path.display()
                    ));
                }
            }
            ui.label(RichText::new("L'operazione non si può annullare.").strong());
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button("Scarta").clicked() {
                    decision = Some(true);
                }
                if ui.button("Annulla").clicked() {
                    decision = Some(false);
                }
            });
        });
        if modal.should_close() {
            decision = Some(false);
        }
        let Some(go) = decision else { return };
        let Some(confirm) = self.confirm.take() else {
            return;
        };
        if !go {
            return;
        }
        match confirm {
            Confirm::DiscardFiles { tracked, untracked } => {
                self.submit("Scarta", false, ctx, move |b, r| {
                    b.discard(r, &tracked)?;
                    b.remove_untracked(r, &untracked)
                });
            }
            Confirm::DiscardPatch { patch, .. } => {
                self.lines.clear();
                self.submit("Scarta", false, ctx, move |b, r| {
                    b.apply_patch(r, patch, PatchTarget::Discard)
                });
            }
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum RowAction {
    Select { staged: bool },
    Stage,
    Unstage,
    Discard,
}

/// Separa i file da riportare allo stato dell'index da quelli non tracciati da cancellare.
fn discard_files<'a>(files: impl Iterator<Item = &'a FileStatus>) -> Confirm {
    let (mut tracked, mut untracked) = (Vec::new(), Vec::new());
    for f in files {
        match f.unstaged {
            Some(Change::Untracked) => untracked.push(f.path.clone()),
            Some(_) => tracked.push(f.path.clone()),
            None => {}
        }
    }
    Confirm::DiscardFiles { tracked, untracked }
}

fn list(ui: &mut egui::Ui, paths: &[GitPath]) {
    egui::ScrollArea::vertical()
        .id_salt(paths.len())
        .max_height(160.0)
        .show(ui, |ui| {
            for p in paths {
                ui.label(RichText::new(p.display()).monospace());
            }
        });
}
