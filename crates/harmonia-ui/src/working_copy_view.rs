//! Working copy: file in stage e non, diff con stage/unstage/scarta di blocchi e righe, casella di commit.
//!
//! Ogni scrittura è un job esclusivo sul JobRunner (mai due scritture insieme sullo stesso repo). Le operazioni
//! distruttive (scartare modifiche, cancellare file non tracciati) chiedono conferma dicendo cosa si perde.

use harmonia_i18n::tr;
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use egui::text::{LayoutJob, TextFormat};
use egui::{Color32, FontId, RichText, Sense, Stroke, vec2};
use harmonia_core::conflict::{Choice, Segment, conflict_count, parse as parse_conflicts};
use harmonia_core::diff::{DiffContent, DiffRow, LineKind};
use harmonia_core::patch::{Direction, FilePatch, HunkSelection};
use harmonia_core::repo::{
    Change, CommitOptions, FileStatus, GitPath, Head, PatchTarget, RepoHandle, RepoStatus,
};
use harmonia_git::{GitBackend, GitError};
use harmonia_theme::Theme;
use harmonia_workspace::JobRunner;

use crate::detail_view::pane_note;
use crate::task::Task;
use crate::text_menu::TextMenuExt;

/// Patch del file selezionato con quello che serve a mostrarla (diff con le parole cambiate, posizione di ogni
/// riga nella patch), calcolati una volta nel thread di caricamento invece che a ogni frame.
#[derive(Debug)]
struct LoadedPatch {
    patch: FilePatch,
    diff: harmonia_core::diff::FileDiff,
    positions: Vec<Option<(usize, usize)>>,
}

impl LoadedPatch {
    fn new(patch: FilePatch, path: GitPath) -> Self {
        let diff = patch.to_file_diff(path);
        let positions = patch.row_positions();
        Self {
            patch,
            diff,
            positions,
        }
    }
}

impl std::ops::Deref for LoadedPatch {
    type Target = FilePatch;

    fn deref(&self) -> &FilePatch {
        &self.patch
    }
}

/// File mostrato nel diff: quale lato (in stage / non in stage).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Selected {
    path: GitPath,
    staged: bool,
    untracked: bool,
    /// In conflitto: invece del diff si mostra la vista di risoluzione.
    conflicted: bool,
}

/// File in conflitto aperto nella vista di risoluzione.
#[derive(Debug)]
struct ConflictState {
    /// Blocchi letti dal file, o il motivo per cui non è stato possibile (binario, marcatori non validi).
    segments: Result<Vec<Segment>, String>,
    choices: Vec<Option<Choice>>,
}

/// Scrittura in corso o appena terminata.
#[derive(Debug)]
struct WriteJob {
    label: String,
    slot: Arc<Mutex<Option<Result<String, String>>>>,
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
    /// Commit chiesto da scorciatoia: eseguito al prossimo frame se possibile.
    commit_requested: bool,
    backend: Arc<dyn GitBackend>,
    runner: Arc<JobRunner>,
    repo: RepoHandle,
    selected: Option<Selected>,
    /// File scelti con Ctrl/Maiusc+clic o Maiusc+frecce, tutti nella stessa lista (`marked_staged`). Vuoto: solo
    /// `selected`. Stage, unstage e scarta della lista agiscono su questi quando sono più di uno.
    marked: Vec<GitPath>,
    marked_staged: bool,
    /// Inizio degli intervalli (Maiusc+clic, Maiusc+frecce).
    file_anchor: Option<GitPath>,
    /// Selezione spostata dalla tastiera: la riga va portata in vista.
    scroll_to_selected: bool,
    patch: Option<Result<Arc<LoadedPatch>, String>>,
    patch_task: Option<(Selected, Task<Result<LoadedPatch, String>>)>,
    conflict: Option<ConflictState>,
    conflict_task: Option<(Selected, Task<Result<String, String>>)>,
    /// Richiesta di aprire history o blame di un file (la gestisce la vista del repo).
    pub file_request: Option<(GitPath, crate::file_view::FileTab)>,
    /// Richiesta di aprire l'editor del `.gitignore` con queste regole da aggiungere (la gestisce la vista del repo).
    pub ignore_request: Option<Vec<String>>,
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
    /// Opzioni con cui è stata letta la patch mostrata.
    diff_options: harmonia_core::diff::DiffOptions,
}

impl WorkingCopyView {
    pub fn new(backend: Arc<dyn GitBackend>, runner: Arc<JobRunner>, repo: RepoHandle) -> Self {
        Self {
            backend,
            runner,
            repo,
            selected: None,
            marked: Vec::new(),
            marked_staged: false,
            file_anchor: None,
            scroll_to_selected: false,
            patch: None,
            patch_task: None,
            conflict: None,
            conflict_task: None,
            file_request: None,
            ignore_request: None,
            lines: BTreeSet::new(),
            anchor: None,
            subject: String::new(),
            body: String::new(),
            amend: false,
            commit_requested: false,
            signoff: crate::prefs::get().signoff,
            diff_options: crate::prefs::get().diff_options(),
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

    /// Commit da scorciatoia (stesse condizioni del pulsante).
    pub fn request_commit(&mut self) {
        self.commit_requested = true;
    }

    pub fn is_busy(&self) -> bool {
        self.job.is_some()
    }

    fn select(&mut self, sel: Selected, ctx: &egui::Context) {
        if sel.conflicted {
            // Il file con i marcatori si legge in background (nessuna I/O sul thread UI).
            let full = self
                .repo
                .work_dir
                .clone()
                .unwrap_or_default()
                .join(sel.path.display().as_ref());
            let task = Task::spawn("conflict-read", ctx, move || {
                let bytes = std::fs::read(&full).map_err(|e| e.to_string())?;
                String::from_utf8(bytes).map_err(|_| tr().wc_binary_or_not_utf8().to_owned())
            });
            if self.selected.as_ref() != Some(&sel) {
                self.conflict = None;
            }
            self.selected = Some(sel.clone());
            self.patch = None;
            self.conflict_task = Some((sel, task));
            return;
        }
        let (backend, repo, s) = (Arc::clone(&self.backend), self.repo.clone(), sel.clone());
        self.diff_options = crate::prefs::get().diff_options();
        let options = self.diff_options;
        let task = Task::spawn("working-patch", ctx, move || {
            backend
                .working_patch_with(&repo, &s.path, s.staged, s.untracked, &options)
                .map(|patch| LoadedPatch::new(patch, s.path.clone()))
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

    /// Opzioni del diff cambiate nelle impostazioni: si rilegge il file selezionato.
    pub fn check_options(&mut self, ctx: &egui::Context) {
        if crate::prefs::get().diff_options() != self.diff_options
            && let Some(sel) = self.selected.clone()
            && !sel.conflicted
        {
            self.select(sel, ctx);
        }
    }

    /// Ricarica il diff del file selezionato (dopo una scrittura o un cambiamento esterno).
    pub fn reload(&mut self, status: &RepoStatus, ctx: &egui::Context) {
        let Some(sel) = self.selected.clone() else { return };
        // Il file potrebbe essere passato all'altro lato o sparito.
        let file = status.files.iter().find(|f| f.path == sel.path);
        let still_there = file.is_some_and(|f| {
            if sel.conflicted {
                f.conflicted
            } else if sel.staged {
                f.staged.is_some()
            } else {
                f.unstaged.is_some()
            }
        });
        if still_there {
            // Un conflitto già aperto non va riletto: si perderebbero le scelte fatte.
            if !(sel.conflicted && self.conflict.is_some()) {
                self.select(sel, ctx);
            }
        } else if let Some(f) = file {
            let staged = f.staged.is_some();
            let untracked = matches!(f.unstaged, Some(Change::Untracked));
            self.select(
                Selected {
                    path: sel.path,
                    staged,
                    untracked,
                    conflicted: f.conflicted,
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
        self.submit_msg(label, refs_changed, ctx, move |b, r| {
            work(b, r).map(|()| tr().wc_done().to_owned())
        });
    }

    /// Come [`Self::submit`], con un messaggio di esito scelto dall'operazione (es. "conflitti da risolvere").
    pub fn submit_msg(
        &mut self,
        label: impl Into<String>,
        refs_changed: bool,
        ctx: &egui::Context,
        work: impl FnOnce(&dyn GitBackend, &RepoHandle) -> Result<String, GitError> + Send + 'static,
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
        if let Some((sel, task)) = &self.conflict_task
            && let Some(result) = task.take()
        {
            if Some(sel) == self.selected.as_ref() {
                let segments = result.and_then(|text| parse_conflicts(&text).map_err(|e| e.to_string()));
                let n = segments.as_ref().map_or(0, |s| conflict_count(s));
                self.conflict = Some(ConflictState {
                    segments,
                    choices: vec![None; n],
                });
            }
            self.conflict_task = None;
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
                Ok(text) => {
                    after.reload_history = job.refs_changed;
                    self.message = Some((format!("{}: {text}", job.label), false));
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
        // Aprendo la working copy si mostra subito un file: prima i conflitti, poi le modifiche non in stage, poi le altre.
        if self.selected.is_none() {
            let first = status
                .files
                .iter()
                .find(|f| f.conflicted)
                .or_else(|| status.files.iter().find(|f| f.unstaged.is_some()))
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
                        conflicted: !staged && f.conflicted,
                    },
                    &ctx,
                );
            }
        }
        let wc_files_panel = crate::layout::left(ui.ctx(), "wc_files", 340.0)
            .resizable(true)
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
        crate::layout::remember_width(ui.ctx(), "wc_files", &wc_files_panel);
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
        // File scelti passati all'altra lista o spariti (dopo uno stage, un commit...).
        let side = if self.marked_staged { &staged } else { &unstaged };
        self.marked.retain(|p| side.iter().any(|f| &f.path == p));
        // Nessuna scelta (apertura, file spostato da una scrittura): vale il file mostrato.
        if self.marked.is_empty()
            && let Some(sel) = &self.selected
        {
            self.marked = vec![sel.path.clone()];
            self.marked_staged = sel.staged;
            self.file_anchor = Some(sel.path.clone());
        }
        self.keyboard(ui, &staged, &unstaged, ctx);
        let marked_staged = self.marked_files(true, &staged);
        let marked_unstaged = self.marked_files(false, &unstaged);
        let scroll = std::mem::take(&mut self.scroll_to_selected);

        egui::ScrollArea::vertical()
            .id_salt("wc_lists")
            .auto_shrink(false)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(tr().wc_staged_header(staged.len()))
                            .small()
                            .strong()
                            .color(muted),
                    )
                    .on_hover_text(format!(
                        "{}\n\n{}",
                        tr().help_staged(),
                        tr().wc_files_help()
                    ));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let (label, files) = match &marked_staged {
                            Some(m) => (tr().wc_unstage_selected(m.len()), m.clone()),
                            None => (tr().wc_unstage_all().to_owned(), staged.clone()),
                        };
                        if ui
                            .add_enabled(!busy && !files.is_empty(), egui::Button::new(label).small())
                            .clicked()
                        {
                            let paths: Vec<GitPath> = files.iter().map(|f| f.path.clone()).collect();
                            self.submit("Unstage", false, ctx, move |b, r| b.unstage(r, &paths));
                        }
                    });
                });
                for f in &staged {
                    if let Some(action) = self.file_row(ui, theme, f, true, busy, scroll) {
                        self.handle_row(action, f, &staged, ctx);
                    }
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(tr().wc_unstaged_header(unstaged.len()))
                            .small()
                            .strong()
                            .color(muted),
                    )
                    .on_hover_text(format!(
                        "{}\n\n{}",
                        tr().help_unstaged(),
                        tr().wc_files_help()
                    ));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let (stage_label, discard_label, files) = match &marked_unstaged {
                            Some(m) => (
                                tr().wc_stage_selected(m.len()),
                                tr().wc_discard_selected(m.len()),
                                m.clone(),
                            ),
                            None => (
                                tr().wc_stage_all().to_owned(),
                                tr().wc_discard_menu().to_owned(),
                                unstaged.clone(),
                            ),
                        };
                        if ui
                            .add_enabled(
                                !busy && !files.is_empty(),
                                egui::Button::new(discard_label).small(),
                            )
                            .clicked()
                        {
                            self.confirm = Some(discard_files(files.iter().copied()));
                        }
                        if ui
                            .add_enabled(!busy && !files.is_empty(), egui::Button::new(stage_label).small())
                            .clicked()
                        {
                            let paths: Vec<GitPath> = files.iter().map(|f| f.path.clone()).collect();
                            self.submit("Stage", false, ctx, move |b, r| b.stage(r, &paths));
                        }
                    });
                });
                for f in &unstaged {
                    if let Some(action) = self.file_row(ui, theme, f, false, busy, scroll) {
                        self.handle_row(action, f, &unstaged, ctx);
                    }
                }
                if status.files.is_empty() {
                    ui.label(RichText::new(tr().wc_no_changes()).color(muted));
                }
            });
    }

    /// File scelti di una lista, se sono più di uno (altrimenti i bottoni della lista agiscono su tutti).
    fn marked_files<'a>(&self, staged: bool, list: &[&'a FileStatus]) -> Option<Vec<&'a FileStatus>> {
        (self.marked_staged == staged && self.marked.len() > 1).then(|| {
            list.iter()
                .filter(|f| self.marked.contains(&f.path))
                .copied()
                .collect()
        })
    }

    fn is_marked(&self, path: &GitPath, staged: bool) -> bool {
        self.marked_staged == staged && self.marked.contains(path)
    }

    /// Mostra il diff del file e ne fa la sola scelta (clic semplice, frecce).
    fn select_file(&mut self, f: &FileStatus, staged: bool, ctx: &egui::Context) {
        self.marked = vec![f.path.clone()];
        self.marked_staged = staged;
        self.file_anchor = Some(f.path.clone());
        self.show_file(f, staged, ctx);
    }

    /// Mostra il diff del file senza cambiare i file scelti.
    fn show_file(&mut self, f: &FileStatus, staged: bool, ctx: &egui::Context) {
        let untracked = !staged && matches!(f.unstaged, Some(Change::Untracked));
        self.select(
            Selected {
                path: f.path.clone(),
                staged,
                untracked,
                conflicted: !staged && f.conflicted,
            },
            ctx,
        );
    }

    /// Sceglie i file da `anchor` a `to` (posizioni in `list`) e mostra il diff di `to`.
    fn select_range(
        &mut self,
        list: &[&FileStatus],
        staged: bool,
        anchor: usize,
        to: usize,
        ctx: &egui::Context,
    ) {
        let (a, b) = (anchor.min(to), anchor.max(to));
        self.marked = list[a..=b].iter().map(|f| f.path.clone()).collect();
        self.marked_staged = staged;
        self.show_file(list[to], staged, ctx);
    }

    /// Clic su un file: semplice, Ctrl (aggiunge o toglie) o Maiusc (intervallo dall'ultimo clic).
    fn click_file(
        &mut self,
        f: &FileStatus,
        staged: bool,
        modifiers: egui::Modifiers,
        list: &[&FileStatus],
        ctx: &egui::Context,
    ) {
        let same_side = self.marked_staged == staged && !self.marked.is_empty();
        if modifiers.shift
            && same_side
            && let Some(anchor) = self
                .file_anchor
                .as_ref()
                .and_then(|a| list.iter().position(|x| &x.path == a))
            && let Some(to) = list.iter().position(|x| x.path == f.path)
        {
            self.select_range(list, staged, anchor, to, ctx);
        } else if modifiers.command && same_side {
            self.file_anchor = Some(f.path.clone());
            if let Some(i) = self.marked.iter().position(|p| p == &f.path) {
                if self.marked.len() == 1 {
                    return;
                }
                self.marked.remove(i);
                // Tolto il file mostrato: si mostra l'ultimo rimasto.
                let showing = self.selected.as_ref().is_some_and(|s| s.path == f.path);
                if showing
                    && let Some(other) = self
                        .marked
                        .last()
                        .and_then(|p| list.iter().find(|x| &x.path == p))
                {
                    self.show_file(other, staged, ctx);
                }
            } else {
                self.marked.push(f.path.clone());
                self.show_file(f, staged, ctx);
            }
        } else {
            self.select_file(f, staged, ctx);
        }
    }

    /// Tastiera sulla lista dei file (senza un campo di testo attivo): frecce, Maiusc+frecce, Ctrl+A, Esc.
    fn keyboard(
        &mut self,
        ui: &egui::Ui,
        staged: &[&FileStatus],
        unstaged: &[&FileStatus],
        ctx: &egui::Context,
    ) {
        use egui::{Key, Modifiers};
        if ui.memory(|m| m.focused().is_some()) || self.confirm.is_some() {
            return;
        }
        let Some(sel) = self.selected.clone() else { return };
        let list = if sel.staged { staged } else { unstaged };
        let Some(pos) = list.iter().position(|f| f.path == sel.path) else {
            return;
        };
        let (up, down, ext_up, ext_down, all, esc) = ui.input_mut(|i| {
            (
                i.consume_key(Modifiers::NONE, Key::ArrowUp),
                i.consume_key(Modifiers::NONE, Key::ArrowDown),
                i.consume_key(Modifiers::SHIFT, Key::ArrowUp),
                i.consume_key(Modifiers::SHIFT, Key::ArrowDown),
                i.consume_key(Modifiers::COMMAND, Key::A),
                i.consume_key(Modifiers::NONE, Key::Escape),
            )
        });
        if up || down {
            // Le due liste si percorrono come una sola: prima i file in stage, poi gli altri.
            let flat: Vec<(&FileStatus, bool)> = staged
                .iter()
                .map(|f| (*f, true))
                .chain(unstaged.iter().map(|f| (*f, false)))
                .collect();
            let here = if sel.staged { pos } else { staged.len() + pos };
            let next = if up {
                here.checked_sub(1)
            } else {
                Some(here + 1).filter(|&n| n < flat.len())
            };
            if let Some((f, side)) = next.map(|n| flat[n]) {
                self.select_file(f, side, ctx);
                self.scroll_to_selected = true;
            }
        } else if ext_up || ext_down {
            let to = if ext_up {
                pos.saturating_sub(1)
            } else {
                (pos + 1).min(list.len() - 1)
            };
            let anchor = self
                .file_anchor
                .as_ref()
                .filter(|_| self.marked_staged == sel.staged)
                .and_then(|a| list.iter().position(|f| &f.path == a))
                .unwrap_or(pos);
            self.file_anchor = Some(list[anchor].path.clone());
            self.select_range(list, sel.staged, anchor, to, ctx);
            self.scroll_to_selected = true;
        } else if all {
            self.marked = list.iter().map(|f| f.path.clone()).collect();
            self.marked_staged = sel.staged;
        } else if esc {
            self.marked = vec![sel.path.clone()];
            self.marked_staged = sel.staged;
            self.file_anchor = Some(sel.path);
        }
    }

    fn handle_row(&mut self, action: RowAction, f: &FileStatus, list: &[&FileStatus], ctx: &egui::Context) {
        let path = f.path.clone();
        // Bottone o menu su un file tra quelli scelti: l'azione vale per tutti.
        let side = matches!(action, RowAction::Unstage);
        let group: Vec<&FileStatus> = match action {
            RowAction::Stage | RowAction::Unstage | RowAction::Discard
                if self.is_marked(&path, side) && self.marked.len() > 1 =>
            {
                list.iter()
                    .filter(|x| self.marked.contains(&x.path))
                    .copied()
                    .collect()
            }
            _ => vec![f],
        };
        let paths: Vec<GitPath> = group.iter().map(|x| x.path.clone()).collect();
        match action {
            RowAction::Select { staged, modifiers } => self.click_file(f, staged, modifiers, list, ctx),
            RowAction::Stage => self.submit("Stage", false, ctx, move |b, r| b.stage(r, &paths)),
            RowAction::Unstage => self.submit("Unstage", false, ctx, move |b, r| b.unstage(r, &paths)),
            RowAction::Discard => self.confirm = Some(discard_files(group.into_iter())),
            RowAction::History => self.file_request = Some((path, crate::file_view::FileTab::History)),
            RowAction::Blame => self.file_request = Some((path, crate::file_view::FileTab::Blame)),
            RowAction::Ignore(rules) => self.ignore_request = Some(rules),
        }
    }

    fn file_row(
        &self,
        ui: &mut egui::Ui,
        theme: &Theme,
        f: &FileStatus,
        staged: bool,
        busy: bool,
        scroll: bool,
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
        let showing = self
            .selected
            .as_ref()
            .is_some_and(|s| s.path == f.path && s.staged == staged);
        let is_selected = showing || self.is_marked(&f.path, staged);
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
            if scroll && showing {
                response.scroll_to_me(None);
            }
            if response.clicked() {
                let modifiers = ui.input(|i| i.modifiers);
                action = Some(RowAction::Select { staged, modifiers });
            }
            response.context_menu(|ui| {
                if ui
                    .button(crate::icons::label(
                        crate::icons::Icon::History,
                        tr().detail_file_history(),
                    ))
                    .clicked()
                {
                    action = Some(RowAction::History);
                    ui.close();
                }
                if ui
                    .button(crate::icons::label(crate::icons::Icon::Blame, "Blame"))
                    .clicked()
                {
                    action = Some(RowAction::Blame);
                    ui.close();
                }
                ui.separator();
                crate::file_menu::items(ui, self.repo.work_dir.as_deref(), &f.path);
                if !staged && matches!(f.unstaged, Some(Change::Untracked)) {
                    ui.separator();
                    ui.menu_button(tr().wc_ignore_menu(), |ui| {
                        for (label, rule) in crate::gitignore::suggestions(&f.path) {
                            if ui.button(label).on_hover_text(&rule).clicked() {
                                action = Some(RowAction::Ignore(vec![rule]));
                                ui.close();
                            }
                        }
                        ui.separator();
                        if ui.button(tr().menu_edit_gitignore()).clicked() {
                            action = Some(RowAction::Ignore(Vec::new()));
                            ui.close();
                        }
                    });
                }
                if !staged {
                    ui.separator();
                    if ui.button(tr().wc_discard_changes()).clicked() {
                        action = Some(RowAction::Discard);
                        ui.close();
                    }
                }
            });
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
                .hint_text(tr().wc_subject_hint())
                .desired_width(f32::INFINITY),
        )
        .text_menu();
        let len = self.subject.chars().count();
        if len > crate::prefs::get().subject_limit {
            ui.label(
                RichText::new(tr().wc_subject_too_long(len))
                    .small()
                    .color(theme.ui.warning),
            );
        }
        ui.add(
            egui::TextEdit::multiline(&mut self.body)
                .hint_text(tr().wc_body_hint())
                .desired_rows(3)
                .desired_width(f32::INFINITY),
        )
        .text_menu();
        ui.horizontal(|ui| {
            if ui
                .checkbox(&mut self.amend, "Amend")
                .on_hover_text(tr().help_amend())
                .changed()
                && self.amend
            {
                self.load_amend_message(&status.head, ctx);
            }
            ui.checkbox(&mut self.signoff, "Sign-off")
                .on_hover_text(tr().help_signoff());
        });
        let can_commit = !self.is_busy()
            && !self.subject.trim().is_empty()
            && (staged > 0 || self.amend)
            && status.conflicts() == 0;
        ui.horizontal(|ui| {
            let label = if self.amend { "Amend commit" } else { "Commit" };
            let requested = std::mem::take(&mut self.commit_requested);
            if ui.add_enabled(can_commit, egui::Button::new(label)).clicked() || (requested && can_commit) {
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
                tr().wc_resolve_conflicts_first().to_owned()
            } else {
                tr().n_staged_files(staged)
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
            pane_note(ui, RichText::new(tr().wc_select_file()).color(muted));
            return;
        };
        if sel.conflicted {
            self.conflict_panel(ui, theme, &sel, ctx);
            return;
        }
        let patch = match &self.patch {
            None => {
                pane_note(ui, RichText::new(tr().detail_computing_diff()).color(muted));
                return;
            }
            Some(Err(e)) => {
                pane_note(ui, RichText::new(e.as_str()).color(theme.ui.error));
                return;
            }
            Some(Ok(p)) => Arc::clone(p),
        };
        let busy = self.is_busy();
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            let side = if sel.staged {
                tr().wc_staged()
            } else {
                tr().wc_unstaged()
            };
            ui.label(
                RichText::new(sel.path.display())
                    .strong()
                    .color(theme.ui.text_strong),
            );
            ui.label(RichText::new(side).small().color(muted));
            if !self.lines.is_empty() {
                ui.separator();
                ui.label(RichText::new(tr().wc_chosen_lines(self.lines.len())).small());
                let selection = self.line_selection();
                if sel.staged {
                    if ui
                        .add_enabled(!busy, egui::Button::new(tr().wc_unstage_lines()))
                        .clicked()
                    {
                        self.apply(&patch, &selection, PatchTarget::Unstage, ctx);
                    }
                } else {
                    if ui
                        .add_enabled(!busy, egui::Button::new(tr().wc_stage_lines()))
                        .clicked()
                    {
                        self.apply(&patch, &selection, PatchTarget::Stage, ctx);
                    }
                    if !sel.untracked
                        && ui
                            .add_enabled(!busy, egui::Button::new(tr().wc_discard_lines()))
                            .clicked()
                    {
                        self.ask_discard(&patch, &selection, &sel.path);
                    }
                }
                if ui.button(tr().wc_deselect()).clicked() {
                    self.lines.clear();
                }
            }
        });
        if patch.binary {
            pane_note(ui, RichText::new(tr().wc_whole_file_only()).color(muted));
            return;
        }
        if patch.hunks.is_empty() {
            pane_note(ui, RichText::new(tr().wc_no_content_diff()).color(muted));
            return;
        }
        if self.diff_options.ignore_whitespace {
            // La patch senza spazi non corrisponde al file: niente staging per blocchi o righe.
            ui.label(
                RichText::new(tr().wc_whitespace_whole_file())
                    .small()
                    .color(muted),
            );
        } else {
            ui.label(RichText::new(tr().wc_line_help()).small().color(muted));
        }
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
            self.message = Some((tr().wc_empty_selection().into(), true));
            return;
        };
        let label = match target {
            PatchTarget::Stage => "Stage",
            PatchTarget::Unstage => "Unstage",
            PatchTarget::Discard => tr().wc_discard(),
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
        patch: &LoadedPatch,
        sel: &Selected,
        busy: bool,
        ctx: &egui::Context,
    ) {
        let DiffContent::Text { rows, .. } = &patch.diff.content else {
            return;
        };
        let positions = &patch.positions;
        let muted = theme.ui.text_muted;
        let font = FontId::monospace(theme.typography.size);
        let row_h = (theme.typography.size * theme.typography.line_height + 4.0).round();
        let num_w = ui.fonts_mut(|f| f.glyph_width(&font, '0')) * 5.0;
        let gutter = num_w * 2.0 + 40.0;
        let mut clicked: Option<((usize, usize), bool)> = None;
        let mut hunk_action: Option<(usize, PatchTarget)> = None;
        let partial = !self.diff_options.ignore_whitespace;

        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            egui::ScrollArea::both()
                .id_salt("wc_diff")
                .auto_shrink(false)
                .show_rows(ui, row_h, rows.len(), |ui, range| {
                    // Righe visibili impaginate prima: tutte larghe quanto la più lunga, così lo sfondo arriva
                    // fino in fondo anche scorrendo in orizzontale.
                    let galleys: Vec<Option<Arc<egui::Galley>>> = range
                        .clone()
                        .map(|i| match &rows[i] {
                            DiffRow::Line(line) => Some(ui.fonts_mut(|f| {
                                f.layout_job(crate::detail_view::line_job(
                                    &line.text,
                                    None,
                                    &crate::detail_view::WordChanges::of(line, theme),
                                    theme.ui.text,
                                    &font,
                                ))
                            })),
                            DiffRow::Hunk(_) => None,
                        })
                        .collect();
                    let widest = galleys.iter().flatten().map(|g| g.size().x).fold(0.0, f32::max);
                    let width = (gutter + 8.0 + widest).max(ui.available_width());
                    let first = range.start;
                    for i in range {
                        match (&rows[i], positions.get(i).copied().flatten()) {
                            (DiffRow::Hunk(header), _) => {
                                let hunk = positions[i + 1..].iter().flatten().next().map_or(0, |(h, _)| *h);
                                ui.horizontal(|ui| {
                                    ui.set_min_height(row_h);
                                    ui.label(RichText::new(header).monospace().color(muted));
                                    ui.add_space(12.0);
                                    if !partial {
                                    } else if sel.staged {
                                        if ui
                                            .add_enabled(
                                                !busy,
                                                egui::Button::new(tr().wc_unstage_hunk()).small(),
                                            )
                                            .clicked()
                                        {
                                            hunk_action = Some((hunk, PatchTarget::Unstage));
                                        }
                                    } else {
                                        if ui
                                            .add_enabled(
                                                !busy,
                                                egui::Button::new(tr().wc_stage_hunk()).small(),
                                            )
                                            .clicked()
                                        {
                                            hunk_action = Some((hunk, PatchTarget::Stage));
                                        }
                                        if !sel.untracked
                                            && ui
                                                .add_enabled(
                                                    !busy,
                                                    egui::Button::new(tr().wc_discard_hunk()).small(),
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
                                let Some(galley) = galleys[i - first].clone() else {
                                    continue;
                                };
                                let sense = if line.kind == LineKind::Context || !partial {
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
            ui.heading(tr().confirm());
            match confirm {
                Confirm::DiscardFiles { tracked, untracked } => {
                    if !tracked.is_empty() {
                        ui.label(tr().wc_discard_tracked(tracked.len()));
                        list(ui, tracked);
                    }
                    if !untracked.is_empty() {
                        ui.label(tr().wc_discard_untracked(untracked.len()));
                        list(ui, untracked);
                    }
                }
                Confirm::DiscardPatch { path, lines, .. } => {
                    ui.label(tr().wc_discard_patch(*lines, path.display()));
                }
            }
            ui.label(RichText::new(tr().wc_cannot_undo()).strong());
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button(tr().wc_discard()).clicked() {
                    decision = Some(true);
                }
                if ui.button(tr().cancel()).clicked() {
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
                self.submit(tr().wc_discard(), false, ctx, move |b, r| {
                    b.discard(r, &tracked)?;
                    b.remove_untracked(r, &untracked)
                });
            }
            Confirm::DiscardPatch { patch, .. } => {
                self.lines.clear();
                self.submit(tr().wc_discard(), false, ctx, move |b, r| {
                    b.apply_patch(r, patch, PatchTarget::Discard)
                });
            }
        }
    }
}

#[derive(Debug, Clone)]
enum RowAction {
    Select {
        staged: bool,
        modifiers: egui::Modifiers,
    },
    Stage,
    Unstage,
    Discard,
    History,
    Blame,
    /// Apre l'editor del `.gitignore` con queste regole da aggiungere (anche nessuna).
    Ignore(Vec<String>),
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

/// Risoluzione dei conflitti di un file.
impl WorkingCopyView {
    fn conflict_panel(&mut self, ui: &mut egui::Ui, theme: &Theme, sel: &Selected, ctx: &egui::Context) {
        let muted = theme.ui.text_muted;
        let busy = self.is_busy();
        let path = sel.path.clone();
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            ui.label(RichText::new(path.display()).strong().color(theme.ui.text_strong));
            ui.label(
                RichText::new(tr().conflict_in_conflict())
                    .small()
                    .color(theme.status.conflict),
            );
        });
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            if ui
                .add_enabled(!busy, egui::Button::new(tr().conflict_all_ours()))
                .on_hover_text(tr().conflict_all_ours_hint())
                .clicked()
            {
                let p = path.clone();
                self.submit(tr().conflict_use_ours(), false, ctx, move |b, r| {
                    b.take_side(r, &[p], true)
                });
            }
            if ui
                .add_enabled(!busy, egui::Button::new(tr().conflict_all_theirs()))
                .on_hover_text(tr().conflict_all_theirs_hint())
                .clicked()
            {
                let p = path.clone();
                self.submit(tr().conflict_use_theirs(), false, ctx, move |b, r| {
                    b.take_side(r, &[p], false)
                });
            }
            if ui
                .add_enabled(!busy, egui::Button::new(tr().conflict_open_tool()))
                .on_hover_text(tr().conflict_open_tool_hint())
                .clicked()
            {
                let p = path.clone();
                self.submit("Merge tool", false, ctx, move |b, r| {
                    b.mergetool(r, &p, &harmonia_core::repo::Cancel::default())
                });
            }
            if ui
                .add_enabled(!busy, egui::Button::new(tr().conflict_mark_resolved()))
                .on_hover_text(tr().conflict_mark_resolved_hint())
                .clicked()
            {
                let (p, full) = (path.clone(), self.full_path(&path));
                self.submit(tr().conflict_mark_resolved(), false, ctx, move |b, r| {
                    let text = std::fs::read_to_string(&full).unwrap_or_default();
                    if harmonia_core::conflict::has_markers(&text) {
                        return Err(GitError::Command(tr().conflict_markers_left().into()));
                    }
                    b.stage(r, &[p])
                });
            }
        });
        ui.separator();

        let Some(state) = &mut self.conflict else {
            pane_note(ui, RichText::new(tr().conflict_reading()).color(muted));
            return;
        };
        let segments = match &state.segments {
            Ok(s) => s.clone(),
            Err(e) => {
                ui.label(RichText::new(tr().conflict_by_hunk_unavailable(e)).color(theme.ui.warning));
                ui.label(RichText::new(tr().conflict_use_buttons()).color(muted));
                return;
            }
        };
        let total = state.choices.len();
        let chosen = state.choices.iter().filter(|c| c.is_some()).count();
        let mut save = false;
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            ui.label(tr().conflict_progress(chosen, total));
            if ui
                .add_enabled(
                    !busy && chosen == total && total > 0,
                    egui::Button::new(tr().conflict_save_resolved()),
                )
                .clicked()
            {
                save = true;
            }
        });
        let font = FontId::monospace(theme.typography.size);
        let mut block = 0;
        egui::ScrollArea::vertical()
            .id_salt("conflict")
            .auto_shrink(false)
            .show(ui, |ui| {
                for segment in &segments {
                    match segment {
                        Segment::Common(text) => common_text(ui, theme, text, &font),
                        Segment::Conflict(c) => {
                            let i = block;
                            block += 1;
                            let choice = &mut state.choices[i];
                            let border = if choice.is_some() {
                                theme.status.ok
                            } else {
                                theme.status.conflict
                            };
                            egui::Frame::new()
                                .stroke(Stroke::new(1.0, border))
                                .corner_radius(4)
                                .inner_margin(egui::Margin::same(6))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.label(RichText::new(tr().conflict_number(i + 1)).strong());
                                        ui.selectable_value(choice, Some(Choice::Ours), tr().conflict_ours())
                                            .on_hover_text(tr().conflict_all_ours_hint());
                                        ui.selectable_value(
                                            choice,
                                            Some(Choice::Theirs),
                                            tr().conflict_theirs(),
                                        )
                                        .on_hover_text(tr().conflict_all_theirs_hint());
                                        ui.selectable_value(
                                            choice,
                                            Some(Choice::OursThenTheirs),
                                            tr().conflict_ours_then_theirs(),
                                        );
                                        ui.selectable_value(
                                            choice,
                                            Some(Choice::TheirsThenOurs),
                                            tr().conflict_theirs_then_ours(),
                                        );
                                    });
                                    let ours_active = matches!(
                                        choice,
                                        Some(Choice::Ours | Choice::OursThenTheirs | Choice::TheirsThenOurs)
                                    );
                                    let theirs_active = matches!(
                                        choice,
                                        Some(
                                            Choice::Theirs | Choice::OursThenTheirs | Choice::TheirsThenOurs
                                        )
                                    );
                                    conflict_side(
                                        ui,
                                        theme,
                                        &font,
                                        (
                                            &tr().conflict_ours_label(&c.ours_label),
                                            tr().conflict_all_ours_hint(),
                                        ),
                                        &c.ours,
                                        ours_active,
                                        theme.refs.local_branch,
                                    );
                                    if let Some(base) = &c.base {
                                        conflict_side(
                                            ui,
                                            theme,
                                            &font,
                                            (tr().conflict_base(), tr().help_base()),
                                            base,
                                            false,
                                            muted,
                                        );
                                    }
                                    conflict_side(
                                        ui,
                                        theme,
                                        &font,
                                        (
                                            &tr().conflict_theirs_label(&c.theirs_label),
                                            tr().conflict_all_theirs_hint(),
                                        ),
                                        &c.theirs,
                                        theirs_active,
                                        theme.refs.remote_branch,
                                    );
                                });
                        }
                    }
                }
            });
        if save && let Some(text) = harmonia_core::conflict::resolve(&segments, &state.choices) {
            let (p, full) = (path.clone(), self.full_path(&path));
            self.submit(tr().conflict_resolved_label(), false, ctx, move |b, r| {
                std::fs::write(&full, text).map_err(|e| GitError::Command(e.to_string()))?;
                b.stage(r, &[p])
            });
            self.conflict = None;
        }
    }

    fn full_path(&self, path: &GitPath) -> std::path::PathBuf {
        self.repo
            .work_dir
            .clone()
            .unwrap_or_default()
            .join(path.display().as_ref())
    }
}

/// Una delle versioni di un blocco in conflitto; evidenziata se entra nel risultato.
fn conflict_side(
    ui: &mut egui::Ui,
    theme: &Theme,
    font: &FontId,
    (label, help): (&str, &str),
    text: &str,
    active: bool,
    color: Color32,
) {
    ui.label(RichText::new(label).small().color(color))
        .on_hover_text(help);
    let fill = if active {
        theme.ui.selection_bg
    } else {
        theme.ui.code_bg
    };
    egui::Frame::new()
        .fill(fill)
        .inner_margin(egui::Margin::same(4))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let shown = text.trim_end_matches(['\n', '\r']);
            let shown = if shown.is_empty() {
                tr().conflict_empty()
            } else {
                shown
            };
            ui.label(RichText::new(shown).font(font.clone()).color(theme.ui.text));
        });
}

/// Testo comune tra i conflitti: le parti lunghe sono accorciate (prime e ultime righe).
fn common_text(ui: &mut egui::Ui, theme: &Theme, text: &str, font: &FontId) {
    const KEEP: usize = 3;
    let lines: Vec<&str> = text.lines().collect();
    let shown = if lines.len() > KEEP * 2 + 1 {
        let hidden = lines.len() - KEEP * 2;
        format!(
            "{}
{}
{}",
            lines[..KEEP].join(
                "
"
            ),
            tr().conflict_hidden_lines(hidden),
            lines[lines.len() - KEEP..].join(
                "
"
            )
        )
    } else {
        lines.join("\n")
    };
    if !shown.is_empty() {
        ui.label(RichText::new(shown).font(font.clone()).color(theme.ui.text_muted));
    }
}
