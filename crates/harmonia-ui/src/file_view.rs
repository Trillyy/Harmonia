//! History e blame di un file. Tutto il lavoro git gira in background; le liste sono virtualizzate.

use harmonia_i18n::tr;
use std::sync::Arc;

use egui::{FontId, RichText, Sense, vec2};
use harmonia_core::Oid;
use harmonia_core::diff::FileDiff;
use harmonia_core::repo::{BlameLine, Cancel, FileCommit, GitPath, RepoHandle};
use harmonia_git::GitBackend;
use harmonia_theme::Theme;

use crate::detail_view::Highlights;
use crate::list_nav;
use crate::task::Task;

/// Commit mostrati al massimo nella history di un file.
const HISTORY_LIMIT: usize = 5000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileTab {
    History,
    Blame,
}

/// Richiesta di aprire un file: percorso, commit in cui guardarlo (`None` = HEAD) e scheda.
#[derive(Debug, Clone)]
pub struct FileRequest {
    pub path: GitPath,
    pub at: Option<Oid>,
    pub tab: FileTab,
}

type DiffResult = Result<FileDiff, String>;
type HistoryResult = Result<Arc<Vec<FileCommit>>, String>;

/// Blame con quello che serve a disegnarlo, calcolato una volta sola nel thread di lettura.
#[derive(Debug)]
struct Blame {
    lines: Vec<BlameLine>,
    /// Gruppi di righe consecutive dello stesso commit, a fondi alterni: la riga è in un gruppo dispari.
    shaded: Vec<bool>,
}

impl Blame {
    fn new(lines: Vec<BlameLine>) -> Self {
        let mut on = false;
        let shaded = lines
            .iter()
            .enumerate()
            .map(|(i, l)| {
                on ^= i > 0 && lines[i - 1].commit != l.commit;
                on
            })
            .collect();
        Self { lines, shaded }
    }
}

#[derive(Debug)]
pub struct FileView {
    backend: Arc<dyn GitBackend>,
    repo: RepoHandle,
    pub path: GitPath,
    /// Commit da cui si è aperto il file (`None` = HEAD): il blame è di quella versione, e la history comprende i
    /// suoi antenati anche se non sono raggiungibili da HEAD.
    at: Option<Oid>,
    pub tab: FileTab,
    history: Option<HistoryResult>,
    history_task: Option<Task<HistoryResult>>,
    /// Commit scelto: l'id e non la posizione, che cambia quando la history si rilegge.
    selected: Option<Oid>,
    /// Righe in vista nell'ultimo frame (navigazione con le frecce).
    view: list_nav::View,
    diff: Option<Result<Arc<FileDiff>, String>>,
    diff_task: Option<(Oid, Task<DiffResult>)>,
    highlights: Highlights,
    /// Tema di sintassi di `highlights`: se l'app ne usa un altro i colori vanno ricalcolati.
    highlights_theme: String,
    highlight_task: Option<(Oid, Task<Highlights>)>,
    blame: Option<Result<Blame, String>>,
    blame_task: Option<Task<Result<Blame, String>>>,
    /// Il repository è cambiato dopo la lettura: history e blame si rileggono quando la loro scheda è in vista
    /// (intanto restano quelli vecchi).
    history_stale: bool,
    blame_stale: bool,
    cancel: Cancel,
    diff_options: harmonia_core::diff::DiffOptions,
    /// Commit di cui l'utente ha chiesto il diff nonostante la dimensione del file.
    show_large: Option<Oid>,
}

impl Drop for FileView {
    fn drop(&mut self) {
        // Un blame lungo su un file enorme non deve continuare se la vista viene chiusa.
        self.cancel.cancel();
    }
}

impl FileView {
    pub fn new(backend: Arc<dyn GitBackend>, repo: RepoHandle, request: FileRequest) -> Self {
        let FileRequest { path, at, tab } = request;
        Self {
            backend,
            repo,
            path,
            at,
            tab,
            history: None,
            history_task: None,
            selected: None,
            view: list_nav::View::default(),
            diff: None,
            diff_task: None,
            highlights: (None, None),
            highlights_theme: String::new(),
            highlight_task: None,
            blame: None,
            blame_task: None,
            history_stale: false,
            blame_stale: false,
            cancel: Cancel::default(),
            diff_options: crate::prefs::get().diff_options(),
            show_large: None,
        }
    }

    /// Nome breve per la scheda.
    pub fn title(&self) -> String {
        self.path.file_name().into_owned()
    }

    /// I riferimenti sono cambiati (commit, checkout, fetch…): history e blame vanno riletti.
    pub fn reload(&mut self) {
        self.history_stale = true;
        // La versione di un commit non cambia più.
        self.blame_stale = self.at.is_none();
    }

    /// Avvia la lettura della scheda in vista, se manca o è vecchia.
    fn ensure_loaded(&mut self, ctx: &egui::Context) {
        let (backend, repo, path) = (Arc::clone(&self.backend), self.repo.clone(), self.path.clone());
        let at = self.at;
        match self.tab {
            FileTab::History
                if (self.history.is_none() || self.history_stale) && self.history_task.is_none() =>
            {
                self.history_stale = false;
                self.history_task = Some(Task::spawn("file-history", ctx, move || {
                    backend
                        .file_history(&repo, &path, at.as_ref(), HISTORY_LIMIT)
                        .map(Arc::new)
                        .map_err(|e| e.to_string())
                }));
            }
            FileTab::Blame if (self.blame.is_none() || self.blame_stale) && self.blame_task.is_none() => {
                self.blame_stale = false;
                let cancel = self.cancel.clone();
                self.blame_task = Some(Task::spawn("blame", ctx, move || {
                    backend
                        .blame(&repo, &path, at.as_ref(), &cancel)
                        .map(Blame::new)
                        .map_err(|e| e.to_string())
                }));
            }
            _ => {}
        }
    }

    pub fn poll(&mut self, ctx: &egui::Context) {
        let options = crate::prefs::get().diff_options();
        if options != self.diff_options {
            self.diff_options = options;
            if let Some(id) = self.selected {
                self.select_commit(id, ctx);
            }
        }
        if let Some(r) = self.history_task.as_ref().and_then(Task::take) {
            self.history_task = None;
            let kept = self
                .selected
                .is_some_and(|id| r.as_ref().is_ok_and(|h| h.iter().any(|fc| fc.commit.id == id)));
            if !kept {
                // Commit non più nella history (amend, rebase): niente diff di una riga che non c'è.
                self.selected = None;
                self.diff = None;
            }
            self.history = Some(r);
        }
        if let Some(r) = self.blame_task.as_ref().and_then(Task::take) {
            self.blame_task = None;
            self.blame = Some(r);
        }
        if let Some((id, task)) = &self.diff_task
            && let Some(r) = task.take()
        {
            let current = Some(*id) == self.selected;
            self.diff_task = None;
            if current {
                self.diff = Some(r.map(Arc::new));
                self.start_highlight(ctx);
            }
        }
        if let Some((id, task)) = &self.highlight_task
            && let Some(h) = task.take()
        {
            if Some(*id) == self.selected {
                self.highlights = h;
            }
            self.highlight_task = None;
        }
        // Tema cambiato con un diff aperto (un lavoro alla volta, come nel dettaglio dei commit).
        if self.highlight_task.is_none()
            && matches!(self.diff, Some(Ok(_)))
            && harmonia_theme::current(ctx).diff.syntax_theme != self.highlights_theme
        {
            self.start_highlight(ctx);
        }
    }

    /// Colora i due lati del diff mostrato, in background.
    fn start_highlight(&mut self, ctx: &egui::Context) {
        let (Some(id), Some(Ok(diff))) = (self.selected, &self.diff) else {
            return;
        };
        self.highlights_theme
            .clone_from(&harmonia_theme::current(ctx).diff.syntax_theme);
        let (diff, syntax_theme) = (Arc::clone(diff), self.highlights_theme.clone());
        let task = Task::spawn("highlight", ctx, move || {
            let path = diff.path.display();
            let side = |text: &Option<Arc<str>>| {
                harmonia_syntax::highlight(text.as_deref()?, &path, &syntax_theme).map(Arc::new)
            };
            (side(&diff.old_text), side(&diff.new_text))
        });
        self.highlight_task = Some((id, task));
    }

    fn select_commit(&mut self, id: Oid, ctx: &egui::Context) {
        let Some(Ok(history)) = &self.history else { return };
        let Some(fc) = history.iter().find(|fc| fc.commit.id == id).cloned() else {
            return;
        };
        self.selected = Some(id);
        self.diff = None;
        self.highlights = (None, None);
        self.highlight_task = None;
        let (backend, repo) = (Arc::clone(&self.backend), self.repo.clone());
        let options = harmonia_core::diff::DiffOptions {
            ignore_size_limit: self.show_large == Some(id),
            ..self.diff_options
        };
        let task = Task::spawn("file-commit-diff", ctx, move || {
            let detail = backend.commit(&repo, &fc.commit.id).map_err(|e| e.to_string())?;
            let change = detail
                .files
                .iter()
                .find(|f| f.path == fc.path)
                .ok_or_else(|| tr().file_not_in_commit().to_owned())?;
            backend
                .file_diff_with(&repo, change, &options)
                .map_err(|e| e.to_string())
        });
        self.diff_task = Some((id, task));
    }

    pub fn show(&mut self, ui: &mut egui::Ui, theme: &Theme) {
        let ctx = ui.ctx().clone();
        ui.horizontal(|ui| {
            // Un percorso lungo si accorcia: le schede devono restare raggiungibili.
            crate::layout::truncated_label(
                ui,
                RichText::new(self.path.display())
                    .strong()
                    .color(theme.ui.text_strong),
                150.0,
            );
            ui.selectable_value(&mut self.tab, FileTab::History, "History");
            ui.selectable_value(&mut self.tab, FileTab::Blame, "Blame");
            if self.tab == FileTab::Blame
                && let Some(at) = &self.at
            {
                ui.label(
                    RichText::new(tr().file_blame_at(&at.short(8)))
                        .small()
                        .color(theme.ui.text_muted),
                );
            }
        });
        self.ensure_loaded(&ctx);
        ui.add_space(4.0);
        match self.tab {
            FileTab::History => self.history_view(ui, theme, &ctx),
            FileTab::Blame => self.blame_view(ui, theme),
        }
    }

    fn history_view(&mut self, ui: &mut egui::Ui, theme: &Theme, ctx: &egui::Context) {
        let muted = theme.ui.text_muted;
        let history = match &self.history {
            None => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(RichText::new(tr().file_loading_history()).color(muted));
                });
                return;
            }
            Some(Err(e)) => {
                ui.label(RichText::new(e.as_str()).color(theme.ui.error));
                return;
            }
            Some(Ok(h)) => Arc::clone(h),
        };
        let mut clicked = None;
        let file_history_list_panel = crate::layout::left(ui, "file_history_list", 380.0)
            .resizable(true)
            .size_range(crate::layout::side_range(ui.available_width(), 200.0, 700.0, 0.5))
            .frame(
                egui::Frame::new()
                    .fill(theme.ui.panel_bg)
                    .inner_margin(egui::Margin::same(6)),
            )
            .show(ui, |ui| {
                let count = if history.len() >= HISTORY_LIMIT {
                    tr().file_history_capped(history.len())
                } else {
                    tr().n_commits(history.len())
                };
                ui.label(RichText::new(count).small().color(muted));
                let (pad_x, pad_y, gap) = (8.0, 5.0, 2.0);
                let body_h = ui.text_style_height(&egui::TextStyle::Body);
                let small_h = ui.text_style_height(&egui::TextStyle::Small);
                let row_h = (body_h + gap + small_h + pad_y * 2.0).round();
                let mut area = egui::ScrollArea::vertical().id_salt(("file_history", &self.path));
                let pitch = row_h + ui.spacing().item_spacing.y;
                if let Some(step) = list_nav::arrow(ui) {
                    let current = history.iter().position(|fc| Some(fc.commit.id) == self.selected);
                    if let Some(i) = step.target(current, self.view, pitch, history.len())
                        && Some(i) != current
                    {
                        clicked = Some(history[i].commit.id);
                        if let Some(offset) = self.view.offset_to_show(i, pitch) {
                            area = area.vertical_scroll_offset(offset);
                        }
                    }
                }
                let output = area
                    .auto_shrink(false)
                    .show_rows(ui, row_h, history.len(), |ui, range| {
                        for i in range {
                            let fc = &history[i];
                            let c = &fc.commit;
                            let selected = self.selected == Some(c.id);
                            let (rect, response) = ui
                                .allocate_exact_size(vec2(ui.available_width(), row_h), egui::Sense::click());
                            if ui.is_rect_visible(rect) {
                                if selected {
                                    ui.painter()
                                        .rect_filled(rect, theme.shape.radius, theme.ui.selection_bg);
                                } else if response.hovered() {
                                    ui.painter().rect_filled(
                                        rect,
                                        theme.shape.radius,
                                        theme.ui.surface_hover_bg,
                                    );
                                }
                                let inner = rect.shrink2(vec2(pad_x, pad_y));
                                let wrap = Some(egui::TextWrapMode::Truncate);
                                let title_color = if selected {
                                    theme.ui.text_strong
                                } else {
                                    theme.ui.text
                                };
                                let title =
                                    egui::WidgetText::from(RichText::new(&c.summary).color(title_color))
                                        .into_galley(ui, wrap, inner.width(), egui::TextStyle::Body);
                                let meta = format!(
                                    "{} · {} · {}",
                                    c.id.short(8),
                                    c.author,
                                    tr().format_date_time(c.time)
                                );
                                let meta = egui::WidgetText::from(RichText::new(meta).small().color(muted))
                                    .into_galley(ui, wrap, inner.width(), egui::TextStyle::Small);
                                ui.painter().galley(inner.left_top(), title, title_color);
                                ui.painter()
                                    .galley(inner.left_top() + vec2(0.0, body_h + gap), meta, muted);
                            }
                            let mut tip = c.summary.clone();
                            if fc.path != self.path {
                                tip.push_str(&tr().file_path_in_commit(fc.path.display()));
                            }
                            if response.on_hover_text(tip).clicked() {
                                clicked = Some(c.id);
                            }
                        }
                    });
                self.view = list_nav::View::of(&output);
            });
        crate::layout::remember_width(ui.ctx(), "file_history_list", &file_history_list_panel);
        if let Some(id) = clicked {
            self.show_large = None;
            self.select_commit(id, ctx);
        }
        let show_large = egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(theme.ui.window_bg))
            .show(ui, |ui| match &self.diff {
                None if self.selected.is_some() => {
                    crate::detail_view::pane_note(ui, RichText::new(tr().file_computing_diff()).color(muted));
                    false
                }
                None => {
                    crate::detail_view::pane_note(ui, RichText::new(tr().file_select_commit()).color(muted));
                    false
                }
                Some(Err(e)) => {
                    crate::detail_view::pane_note(ui, RichText::new(e.as_str()).color(theme.ui.warning));
                    false
                }
                Some(Ok(diff)) => {
                    crate::detail_view::diff_view(ui, theme, self.selected, diff, &self.highlights)
                }
            })
            .inner;
        if show_large && let Some(id) = self.selected {
            self.show_large = Some(id);
            self.select_commit(id, ctx);
        }
    }

    fn blame_view(&mut self, ui: &mut egui::Ui, theme: &Theme) {
        let muted = theme.ui.text_muted;
        let Blame { lines, shaded } = match &self.blame {
            None => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(RichText::new(tr().file_computing_blame()).color(muted));
                });
                return;
            }
            Some(Err(e)) => {
                ui.label(RichText::new(e.as_str()).color(theme.ui.error));
                return;
            }
            Some(Ok(b)) => b,
        };
        let font = FontId::monospace(theme.typography.size);
        let row_h = (theme.typography.size * theme.typography.line_height + 2.0).round();
        let char_w = ui.fonts_mut(|f| f.glyph_width(&font, '0'));
        let meta_w = char_w * 42.0;
        let num_w = char_w * 6.0;
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            egui::ScrollArea::both()
                .id_salt(("blame", &self.path))
                .auto_shrink(false)
                .show_rows(ui, row_h, lines.len(), |ui, range| {
                    let min_w = ui.available_width();
                    for i in range {
                        let l = &lines[i];
                        let first_of_group = i == 0 || lines[i - 1].commit != l.commit;
                        let text = crate::detail_view::cut_line(&l.text).replace('\t', "    ");
                        let galley = ui.fonts_mut(|f| f.layout_no_wrap(text, font.clone(), theme.ui.text));
                        let width = (meta_w + num_w + 16.0 + galley.size().x).max(min_w);
                        let (rect, response) = ui.allocate_exact_size(vec2(width, row_h), Sense::hover());
                        let painter = ui.painter_at(rect);
                        if shaded[i] {
                            painter.rect_filled(rect, 0.0, theme.ui.code_bg);
                        }
                        let cy = rect.center().y;
                        if first_of_group {
                            let author: String = l.author.chars().take(16).collect();
                            let date = tr().format_date(l.time);
                            let meta = format!("{}  {author:<16}  {date}", l.commit.short(8));
                            painter.text(
                                egui::pos2(rect.left() + 4.0, cy),
                                egui::Align2::LEFT_CENTER,
                                meta,
                                font.clone(),
                                muted,
                            );
                        }
                        painter.text(
                            egui::pos2(rect.left() + meta_w + num_w, cy),
                            egui::Align2::RIGHT_CENTER,
                            (i + 1).to_string(),
                            font.clone(),
                            muted,
                        );
                        painter.galley(
                            egui::pos2(rect.left() + meta_w + num_w + 12.0, cy - galley.size().y / 2.0),
                            galley,
                            theme.ui.text,
                        );
                        if response.hovered() {
                            response.on_hover_text(format!(
                                "{}\n{} · {}\n{}",
                                l.summary,
                                l.author,
                                tr().format_date_time(l.time),
                                l.commit
                            ));
                        }
                    }
                });
        });
    }
}
