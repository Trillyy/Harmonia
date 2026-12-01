//! Repository aperto: apertura, status e riferimenti caricati in background; sidebar e riepilogo.
//!
//! Sequenza: `open` (pochi ms) → in parallelo history (streaming) e status + refs. Nessuna I/O sul thread UI.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::{CollapsingHeader, RichText};
use harmonia_core::repo::{Change, Divergence, FileStatus, Head, InProgress, Refs, RepoHandle, RepoStatus};
use harmonia_git::{DIVERGENCE_CAP, GitBackend};
use harmonia_theme::Theme;
use harmonia_workspace::JobRunner;

use crate::detail_view::DetailView;
use crate::history_view::HistoryView;
use crate::repo_watch::{self, RepoWatch};
use crate::task::Task;
use crate::working_copy_view::WorkingCopyView;

#[derive(Debug)]
struct RepoInfo {
    status: RepoStatus,
    refs: Refs,
    elapsed: Duration,
}

type InfoResult = Result<RepoInfo, String>;

/// Vista dell'area centrale di un repo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    History,
    WorkingCopy,
}

/// Finestre per le operazioni sui branch.
#[derive(Debug, Clone)]
enum BranchDialog {
    New {
        name: String,
        start: Option<String>,
        checkout: bool,
    },
    Rename {
        old: String,
        new: String,
    },
    Delete {
        name: String,
        force: bool,
    },
}

/// Dati per la finestra di push.
#[derive(Debug, Clone, Default)]
pub struct PushInfo {
    pub branch: Option<String>,
    pub upstream: Option<String>,
    pub ahead: u32,
    pub behind: u32,
    /// Remote su cui impostare l'upstream se manca (`origin` se esiste, altrimenti il primo).
    pub remote: Option<String>,
}

#[derive(Debug)]
struct OpenRepo {
    handle: RepoHandle,
    history: HistoryView,
    detail: DetailView,
    working: WorkingCopyView,
    mode: Mode,
    branch_dialog: Option<BranchDialog>,
    info: Option<RepoInfo>,
    info_error: Option<String>,
    refreshing: Option<Task<InfoResult>>,
    /// Una richiesta di refresh è arrivata mentre un altro era in corso: va ripetuto a fine lettura.
    refresh_again: bool,
    /// Il watcher si avvia in background (su Linux l'aggiunta ricorsiva delle watch può richiedere tempo).
    watch_starting: Option<Task<RepoWatch>>,
    watch: Option<RepoWatch>,
}

#[derive(Debug)]
enum State {
    Opening(Task<Result<RepoHandle, String>>),
    Failed(String),
    Open(Box<OpenRepo>),
}

#[derive(Debug)]
pub struct RepoView {
    path: PathBuf,
    backend: Arc<dyn GitBackend>,
    runner: Arc<JobRunner>,
    state: State,
}

fn load_info(backend: &dyn GitBackend, repo: &RepoHandle) -> InfoResult {
    let started = Instant::now();
    let status = backend.status(repo).map_err(|e| e.to_string())?;
    let refs = backend.refs(repo).map_err(|e| e.to_string())?;
    let elapsed = started.elapsed();
    tracing::info!(repo = %repo.display_name(), ?elapsed, files = status.files.len(), "status e riferimenti");
    Ok(RepoInfo {
        status,
        refs,
        elapsed,
    })
}

fn spawn_info(backend: &Arc<dyn GitBackend>, handle: &RepoHandle, ctx: &egui::Context) -> Task<InfoResult> {
    let (backend, handle) = (Arc::clone(backend), handle.clone());
    Task::spawn("repo-status", ctx, move || load_info(backend.as_ref(), &handle))
}

impl RepoView {
    pub fn open(
        path: &Path,
        backend: Arc<dyn GitBackend>,
        runner: Arc<JobRunner>,
        ctx: &egui::Context,
    ) -> Self {
        let task = {
            let (backend, path) = (Arc::clone(&backend), path.to_path_buf());
            Task::spawn("repo-open", ctx, move || {
                backend.open(&path).map_err(|e| e.to_string())
            })
        };
        Self {
            path: path.to_path_buf(),
            backend,
            runner,
            state: State::Opening(task),
        }
    }

    /// Ritira i risultati dei lavori in background. Da chiamare a ogni frame (costa un lock non conteso).
    pub fn poll(&mut self, ctx: &egui::Context) {
        match &mut self.state {
            State::Opening(task) => match task.take() {
                Some(Ok(handle)) => {
                    let history = HistoryView::open(Arc::clone(&self.backend), handle.clone(), ctx);
                    let detail = DetailView::new(Arc::clone(&self.backend), handle.clone());
                    let working = WorkingCopyView::new(
                        Arc::clone(&self.backend),
                        Arc::clone(&self.runner),
                        handle.clone(),
                    );
                    let mut open = OpenRepo {
                        handle,
                        history,
                        detail,
                        working,
                        mode: start_mode(),
                        branch_dialog: None,
                        info: None,
                        info_error: None,
                        refreshing: None,
                        refresh_again: false,
                        watch_starting: None,
                        watch: None,
                    };
                    open.refreshing = Some(spawn_info(&self.backend, &open.handle, ctx));
                    let (backend, repo, ctx2) = (Arc::clone(&self.backend), open.handle.clone(), ctx.clone());
                    open.watch_starting = Some(Task::spawn("repo-watch", ctx, move || {
                        RepoWatch::start(backend, repo, &ctx2)
                    }));
                    self.state = State::Open(Box::new(open));
                }
                Some(Err(e)) => self.state = State::Failed(e),
                None => {}
            },
            State::Open(open) => {
                if let Some(watch) = open.watch_starting.as_ref().and_then(Task::take) {
                    open.watch_starting = None;
                    open.watch = Some(watch);
                }
                let requested = open.watch.as_ref().map_or(0, RepoWatch::take);
                if requested & repo_watch::FULL != 0 {
                    tracing::debug!("riferimenti cambiati: ricarico la history");
                    open.history = HistoryView::open(Arc::clone(&self.backend), open.handle.clone(), ctx);
                }
                if requested != 0 {
                    open.refresh_again = true;
                }
                if let Some(id) = open.history.selected_commit() {
                    open.detail.select_commit(id, ctx);
                }
                open.detail.poll(ctx);
                let after = open.working.poll();
                if after.reload_history {
                    open.history = HistoryView::open(Arc::clone(&self.backend), open.handle.clone(), ctx);
                }
                if after.refresh_status {
                    open.refresh_again = true;
                }
                if let Some(result) = open.refreshing.as_ref().and_then(Task::take) {
                    open.refreshing = None;
                    match result {
                        Ok(info) => {
                            open.working.reload(&info.status, ctx);
                            open.info = Some(info);
                            open.info_error = None;
                        }
                        Err(e) => open.info_error = Some(e),
                    }
                }
                if open.refresh_again && open.refreshing.is_none() {
                    open.refresh_again = false;
                    open.refreshing = Some(spawn_info(&self.backend, &open.handle, ctx));
                }
            }
            State::Failed(_) => {}
        }
    }

    /// Rilegge status e riferimenti (la history resta quella caricata).
    pub fn refresh(&mut self, ctx: &egui::Context) {
        if let State::Open(open) = &mut self.state {
            open.refresh_again = true;
            ctx.request_repaint();
        }
    }

    /// Ricarica la history (nuovi commit o branch).
    pub fn reload_history(&mut self, ctx: &egui::Context) {
        if let State::Open(open) = &mut self.state {
            open.history = HistoryView::open(Arc::clone(&self.backend), open.handle.clone(), ctx);
        }
    }

    /// Branch corrente, upstream e divergenza per la finestra di push.
    pub fn push_info(&self) -> Option<PushInfo> {
        let State::Open(open) = &self.state else {
            return None;
        };
        let info = open.info.as_ref()?;
        let s = &info.status;
        let remote = info
            .refs
            .remotes
            .iter()
            .find(|r| r.name == "origin")
            .or_else(|| info.refs.remotes.first())
            .map(|r| r.name.clone());
        let d = s.upstream.as_ref().and_then(|u| u.divergence).unwrap_or_default();
        Some(PushInfo {
            branch: s.head.branch_name().map(str::to_owned),
            upstream: s.upstream.as_ref().map(|u| u.name.clone()),
            ahead: d.ahead,
            behind: d.behind,
            remote,
        })
    }

    /// Percorso con cui il repo è stato aperto.
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn history_mut(&mut self) -> Option<&mut HistoryView> {
        match &mut self.state {
            State::Open(open) => Some(&mut open.history),
            _ => None,
        }
    }

    pub fn show_center(&mut self, ui: &mut egui::Ui, theme: &Theme) {
        match &mut self.state {
            State::Opening(_) => {
                ui.label(
                    RichText::new(format!("Apertura di {}…", self.path.display())).color(theme.ui.text_muted),
                );
            }
            State::Failed(e) => {
                ui.label(RichText::new(e.as_str()).color(theme.ui.error));
            }
            State::Open(open) => {
                let changes = open.info.as_ref().map_or(0, |i| i.status.files.len());
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut open.mode, Mode::History, "History");
                    ui.selectable_value(
                        &mut open.mode,
                        Mode::WorkingCopy,
                        format!("Working copy  {changes}"),
                    );
                });
                ui.add_space(4.0);
                if open.mode == Mode::WorkingCopy {
                    match &open.info {
                        Some(info) => open.working.show(ui, theme, &info.status),
                        None => {
                            ui.label(RichText::new("Lettura dello stato…").color(theme.ui.text_muted));
                        }
                    }
                    return;
                }
                if open.history.selected_commit().is_some() {
                    let height = ui.available_height();
                    egui::Panel::bottom("commit_detail")
                        .resizable(true)
                        .default_size(height * 0.5)
                        .size_range(120.0..=height * 0.85)
                        .frame(egui::Frame::new().fill(theme.ui.window_bg))
                        .show(ui, |ui| {
                            // Il contenuto (pannelli annidati) non chiede altezza: senza questo il pannello si
                            // restringe al minimo invece di mantenere la dimensione scelta.
                            ui.set_min_height(ui.available_height());
                            open.detail.show(ui, theme);
                        });
                }
                open.history.show(ui, theme);
            }
        }
    }

    /// Parte sinistra della status bar.
    pub fn status_bar(&self, ui: &mut egui::Ui, theme: &Theme) {
        let muted = theme.ui.text_muted;
        let State::Open(open) = &self.state else { return };
        if let Some(info) = &open.info {
            let s = &info.status;
            let branch = match &s.head {
                Head::Branch { name, .. } | Head::Unborn { name } => name.clone(),
                Head::Detached(id) => format!("HEAD staccato su {}", id.short(8)),
            };
            ui.label(RichText::new(branch).color(theme.refs.head).small().strong());
            if let Some(d) = s.upstream.as_ref().and_then(|u| u.divergence) {
                divergence_labels(ui, theme, d, true);
            }
            if let Some(op) = s.in_progress {
                ui.label(
                    RichText::new(format!("{} in corso", in_progress_label(op)))
                        .color(theme.status.conflict)
                        .small(),
                );
            }
            let n = s.files.len();
            let files = if n == 0 {
                "pulito".to_owned()
            } else {
                crate::dashboard_view::plural(n, "modifica", "modifiche")
            };
            let color = if n == 0 {
                theme.status.ok
            } else {
                theme.status.dirty
            };
            ui.label(RichText::new(files).color(color).small());
            ui.label(
                RichText::new(format!("status {} ms", info.elapsed.as_millis()))
                    .color(muted)
                    .small(),
            );
            ui.separator();
        }
        if let Some(e) = &open.info_error {
            ui.label(RichText::new(e.as_str()).color(theme.ui.error).small());
            ui.separator();
        }
        if let Some((text, error)) = open.working.last_message() {
            let color = if error { theme.ui.error } else { theme.status.ok };
            ui.label(RichText::new(first_line(text)).color(color).small())
                .on_hover_text(text);
            ui.separator();
        }
        ui.label(RichText::new(open.history.status()).color(muted).small());
    }

    pub fn sidebar(&mut self, ui: &mut egui::Ui, theme: &Theme) {
        let muted = theme.ui.text_muted;
        let State::Open(open) = &mut self.state else {
            if let State::Failed(_) = self.state {
                ui.label(RichText::new("Repository non disponibile").color(muted));
            }
            return;
        };
        ui.label(
            RichText::new(open.handle.display_name())
                .strong()
                .color(theme.ui.text_strong),
        );
        let Some(info) = &open.info else {
            ui.label(RichText::new("Lettura dello stato…").color(muted).small());
            return;
        };

        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            let files = &info.status.files;
            let wc = CollapsingHeader::new(section_title("WORKING COPY", files.len(), theme))
                .id_salt("wc")
                .default_open(true)
                .show(ui, |ui| {
                    if files.is_empty() {
                        ui.label(RichText::new("Nessuna modifica").color(muted).small());
                    }
                    let mut open_wc = false;
                    for f in files {
                        open_wc |= file_row(ui, f, theme);
                    }
                    open_wc
                });
            if wc.body_returned == Some(true) {
                open.mode = Mode::WorkingCopy;
            }

            let refs = &info.refs;
            let busy = open.working.is_busy();
            let mut dialog: Option<BranchDialog> = None;
            let mut checkout: Option<String> = None;
            ui.horizontal(|ui| {
                ui.label(section_title("BRANCHES", refs.local.len(), theme));
                if ui
                    .add_enabled(!busy, egui::Button::new("+").small())
                    .on_hover_text("Nuovo branch da HEAD")
                    .clicked()
                {
                    dialog = Some(BranchDialog::New {
                        name: String::new(),
                        start: None,
                        checkout: true,
                    });
                }
            });
            CollapsingHeader::new(RichText::new("locali").small().color(muted))
                .id_salt("branches")
                .default_open(true)
                .show(ui, |ui| {
                    for b in &refs.local {
                        let row = ui.horizontal(|ui| {
                            let text = RichText::new(&b.name);
                            let text = if b.is_head {
                                text.strong().color(theme.refs.head)
                            } else {
                                text.color(theme.ui.text)
                            };
                            ui.label(text).on_hover_text(b.upstream.as_ref().map_or_else(
                                || "nessun upstream".to_owned(),
                                |u| format!("upstream: {}", u.name),
                            ));
                            if let Some(d) = b.upstream.as_ref().and_then(|u| u.divergence) {
                                divergence_labels(ui, theme, d, false);
                            }
                        });
                        let response = row.response.interact(egui::Sense::click());
                        if response.double_clicked() && !b.is_head && !busy {
                            checkout = Some(b.name.clone());
                        }
                        response.context_menu(|ui| {
                            if ui
                                .add_enabled(!b.is_head && !busy, egui::Button::new("Checkout"))
                                .clicked()
                            {
                                checkout = Some(b.name.clone());
                                ui.close();
                            }
                            if ui
                                .add_enabled(!busy, egui::Button::new("Nuovo branch da qui…"))
                                .clicked()
                            {
                                dialog = Some(BranchDialog::New {
                                    name: String::new(),
                                    start: Some(b.name.clone()),
                                    checkout: true,
                                });
                                ui.close();
                            }
                            if ui.add_enabled(!busy, egui::Button::new("Rinomina…")).clicked() {
                                dialog = Some(BranchDialog::Rename {
                                    old: b.name.clone(),
                                    new: b.name.clone(),
                                });
                                ui.close();
                            }
                            if ui
                                .add_enabled(!b.is_head && !busy, egui::Button::new("Elimina…"))
                                .clicked()
                            {
                                dialog = Some(BranchDialog::Delete {
                                    name: b.name.clone(),
                                    force: false,
                                });
                                ui.close();
                            }
                        });
                    }
                });
            if let Some(name) = checkout {
                let label = format!("Checkout di {name}");
                open.working
                    .submit(label, true, ui.ctx(), move |b, r| b.checkout(r, &name));
            }
            if dialog.is_some() {
                open.branch_dialog = dialog;
            }

            CollapsingHeader::new(section_title("REMOTES", refs.remotes.len(), theme))
                .id_salt("remotes")
                .default_open(refs.remote.len() <= 30)
                .show(ui, |ui| {
                    for remote in &refs.remotes {
                        let branches: Vec<_> =
                            refs.remote.iter().filter(|b| b.remote == remote.name).collect();
                        let header = CollapsingHeader::new(
                            RichText::new(&remote.name).color(theme.refs.remote_branch),
                        )
                        .id_salt(("remote", &remote.name))
                        .default_open(branches.len() <= 30)
                        .show(ui, |ui| {
                            for b in branches {
                                ui.label(RichText::new(&b.name).color(theme.ui.text));
                            }
                        });
                        if let Some(url) = &remote.fetch_url {
                            header.header_response.on_hover_text(url);
                        }
                    }
                });

            CollapsingHeader::new(section_title("TAGS", refs.tags.len(), theme))
                .id_salt("tags")
                .default_open(refs.tags.len() <= 30)
                .show(ui, |ui| {
                    for t in &refs.tags {
                        ui.label(RichText::new(&t.name).color(theme.refs.tag));
                    }
                });

            CollapsingHeader::new(section_title("STASH", refs.stashes.len(), theme))
                .id_salt("stash")
                .default_open(true)
                .show(ui, |ui| {
                    for s in &refs.stashes {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format!("{{{}}}", s.index))
                                    .monospace()
                                    .color(theme.refs.stash),
                            );
                            ui.add(
                                egui::Label::new(RichText::new(&s.message).color(theme.ui.text)).truncate(),
                            )
                            .on_hover_text(format!("stash@{{{}}}: {}", s.index, s.message));
                        });
                    }
                });
        });
        branch_dialog(open, ui.ctx());
    }
}

/// Vista iniziale: History, oppure Working copy con `HARMONIA_START_VIEW=working-copy` (sviluppo e verifiche).
fn start_mode() -> Mode {
    match std::env::var("HARMONIA_START_VIEW").as_deref() {
        Ok("working-copy") => Mode::WorkingCopy,
        _ => Mode::History,
    }
}

fn first_line(text: &str) -> &str {
    text.lines().next().unwrap_or(text)
}

/// Nome di branch o tag accettabile per git (`git check-ref-format`, regole principali).
pub(crate) fn valid_branch_name(name: &str) -> bool {
    let n = name.trim();
    !n.is_empty()
        && !n.starts_with('-')
        && !n.ends_with('/')
        && !n.ends_with(".lock")
        && !n.contains("..")
        && !n.chars().any(|c| c.is_whitespace() || "~^:?*[\\".contains(c))
}

fn branch_dialog(open: &mut OpenRepo, ctx: &egui::Context) {
    let Some(dialog) = &mut open.branch_dialog else {
        return;
    };
    let mut close = false;
    let mut submit: Option<BranchDialog> = None;
    let modal = egui::Modal::new(egui::Id::unique("branch-dialog")).show(ctx, |ui| {
        ui.set_width(420.0);
        match dialog {
            BranchDialog::New {
                name,
                start,
                checkout,
            } => {
                ui.heading("Nuovo branch");
                ui.label(format!("Da: {}", start.as_deref().unwrap_or("HEAD")));
                ui.add(
                    egui::TextEdit::singleline(name)
                        .hint_text("feature/JIRA-123")
                        .desired_width(400.0),
                );
                ui.checkbox(checkout, "Passa al nuovo branch");
                let ok = valid_branch_name(name);
                if !name.is_empty() && !ok {
                    ui.label(RichText::new("Nome non valido per git (spazi, `..`, `~^:?*[\\`…)").small());
                }
                ui.horizontal(|ui| {
                    if ui.add_enabled(ok, egui::Button::new("Crea")).clicked() {
                        submit = Some(dialog.clone());
                        close = true;
                    }
                    if ui.button("Annulla").clicked() {
                        close = true;
                    }
                });
            }
            BranchDialog::Rename { old, new } => {
                ui.heading(format!("Rinomina {old}"));
                ui.add(egui::TextEdit::singleline(new).desired_width(400.0));
                let ok = valid_branch_name(new) && new.trim() != old.as_str();
                ui.horizontal(|ui| {
                    if ui.add_enabled(ok, egui::Button::new("Rinomina")).clicked() {
                        submit = Some(dialog.clone());
                        close = true;
                    }
                    if ui.button("Annulla").clicked() {
                        close = true;
                    }
                });
            }
            BranchDialog::Delete { name, force } => {
                ui.heading(format!("Elimina {name}"));
                ui.label("Il branch locale viene eliminato; quello remoto non viene toccato.");
                ui.checkbox(force, "Elimina anche se non è unito (-D)");
                if *force {
                    ui.label(
                        RichText::new(
                            "I commit che esistono solo su questo branch non saranno più raggiungibili \
                         (restano recuperabili per un po' dal reflog).",
                        )
                        .strong(),
                    );
                }
                ui.horizontal(|ui| {
                    if ui.button("Elimina").clicked() {
                        submit = Some(dialog.clone());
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
    if close {
        open.branch_dialog = None;
    }
    let Some(action) = submit else { return };
    match action {
        BranchDialog::New {
            name,
            start,
            checkout,
        } => {
            let name = name.trim().to_owned();
            open.working
                .submit(format!("Nuovo branch {name}"), true, ctx, move |b, r| {
                    b.create_branch(r, &name, start.as_deref(), checkout)
                });
        }
        BranchDialog::Rename { old, new } => {
            let new = new.trim().to_owned();
            open.working
                .submit(format!("Rinomina {old}"), true, ctx, move |b, r| {
                    b.rename_branch(r, &old, &new)
                });
        }
        BranchDialog::Delete { name, force } => {
            open.working
                .submit(format!("Elimina {name}"), true, ctx, move |b, r| {
                    b.delete_branch(r, &name, force)
                });
        }
    }
}

fn section_title(name: &str, count: usize, theme: &Theme) -> RichText {
    RichText::new(format!("{name}  {count}"))
        .small()
        .strong()
        .color(theme.ui.text_muted)
}

fn count_text(n: u32) -> String {
    if n >= DIVERGENCE_CAP {
        format!("{n}+")
    } else {
        n.to_string()
    }
}

fn divergence_labels(ui: &mut egui::Ui, theme: &Theme, d: Divergence, small: bool) {
    let mut put = |text: String, color| {
        // Monospace: i font integrati hanno le frecce solo nella famiglia monospace (icone SVG in M5b).
        let t = RichText::new(text)
            .family(egui::FontFamily::Monospace)
            .color(color);
        // `.small()` riporterebbe il testo al font proporzionale: si riduce solo la dimensione.
        ui.label(if small {
            t.size(theme.typography.size * 0.8)
        } else {
            t
        });
    };
    if d.ahead > 0 {
        put(format!("↑{}", count_text(d.ahead)), theme.status.ahead);
    }
    if d.behind > 0 {
        put(format!("↓{}", count_text(d.behind)), theme.status.behind);
    }
}

fn in_progress_label(op: InProgress) -> &'static str {
    match op {
        InProgress::Merge => "merge",
        InProgress::Rebase => "rebase",
        InProgress::CherryPick => "cherry-pick",
        InProgress::Revert => "revert",
        InProgress::Bisect => "bisect",
        InProgress::ApplyMailbox => "am",
    }
}

/// Riga di un file: lettere staged/non staged stile `git status --short`, nome, path completo nel tooltip.
/// Restituisce `true` se cliccata (apre la working copy).
fn file_row(ui: &mut egui::Ui, f: &FileStatus, theme: &Theme) -> bool {
    let color = |c: &Change| match c {
        Change::Added | Change::Renamed { .. } | Change::Copied { .. } => theme.status.ok,
        Change::Deleted => theme.diff.colors.removed_fg,
        Change::Modified | Change::TypeChange => theme.status.dirty,
        Change::Untracked => theme.ui.text_muted,
    };
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        if f.conflicted {
            ui.label(RichText::new("!!").monospace().color(theme.status.conflict));
        } else {
            for c in [&f.staged, &f.unstaged] {
                match c {
                    Some(c) => ui.label(RichText::new(c.letter().to_string()).monospace().color(color(c))),
                    None => ui.label(RichText::new(" ").monospace()),
                };
            }
        }
        ui.add_space(4.0);
        let mut tip = f.path.display().into_owned();
        if let Some(Change::Renamed { from } | Change::Copied { from }) = &f.staged {
            tip = format!("{} → {tip}", from.display());
        }
        ui.add(
            egui::Label::new(RichText::new(f.path.file_name()).color(theme.ui.text))
                .sense(egui::Sense::click()),
        )
        .on_hover_text(tip)
        .clicked()
    })
    .inner
}
