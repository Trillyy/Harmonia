//! Ricerca cross-repo e timeline unificata di un workspace (soluzione ibrida, PLAN.md §4.5).
//!
//! L'indice si costruisce in background alla prima apertura della ricerca; mentre cresce, la ricerca lavora sulla
//! parte pronta e si ripete quando arrivano altri repo. La ricerca vera e propria gira su un thread a parte.

use harmonia_i18n::tr;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use egui::{Align2, FontId, Rect, RichText, Sense, pos2, vec2};
use harmonia_core::Oid;
use harmonia_core::repo::CommitSummary;
use harmonia_git::GitBackend;
use harmonia_theme::Theme;
use harmonia_workspace::model::same_path;
use harmonia_workspace::search::{self, Hit, Query, RepoIndex};
use harmonia_workspace::{Bulk, ItemState, JobRunner, Outcome, RepoEntry};

use crate::history_view::{Column, header, place};
use crate::task::Task;
use crate::text_menu::TextMenuExt;

const MAX_HITS: usize = 1000;
const MAX_BODY_HITS_PER_REPO: usize = 200;
const TIMELINE_PER_REPO: usize = 2000;
/// Pausa di digitazione prima di cercare.
const DEBOUNCE: Duration = Duration::from_millis(200);

#[derive(Debug)]
struct Pending<T> {
    bulk: Bulk<T>,
    applied: Vec<bool>,
}

impl<T: Clone + Send + 'static> Pending<T> {
    fn new(bulk: Bulk<T>, n: usize) -> Self {
        Self {
            bulk,
            applied: vec![false; n],
        }
    }

    /// Esiti arrivati e non ancora ritirati.
    fn drain(&mut self) -> Vec<(RepoEntry, Outcome<T>)> {
        let applied = &mut self.applied;
        self.bulk.with(|s| {
            s.items
                .iter()
                .enumerate()
                .filter_map(|(i, item)| match (&item.state, applied[i]) {
                    (ItemState::Done(o), false) => {
                        applied[i] = true;
                        Some((item.repo.clone(), o.clone()))
                    }
                    _ => None,
                })
                .collect()
        })
    }

    fn finished(&self) -> bool {
        self.applied.iter().all(|a| *a)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Window {
    Day,
    Week,
    Month,
}

impl Window {
    fn seconds(self) -> i64 {
        match self {
            Self::Day => 86_400,
            Self::Week => 7 * 86_400,
            Self::Month => 30 * 86_400,
        }
    }
}

/// Riga di risultati (ricerca, corpo o timeline).
#[derive(Debug, Clone)]
struct Row {
    repo: RepoEntry,
    commit: CommitSummary,
}

#[derive(Debug)]
pub struct SearchView {
    backend: Arc<dyn GitBackend>,
    runner: Arc<JobRunner>,
    entries: Vec<RepoEntry>,
    indices: HashMap<PathBuf, Arc<RepoIndex>>,
    indexing: Vec<Pending<Arc<RepoIndex>>>,
    index_errors: usize,
    index_started: Option<Instant>,
    query: String,
    edited: Option<Instant>,
    searched: Option<String>,
    /// La ricerca va ripetuta: l'indice è cresciuto.
    stale: bool,
    search_task: Option<Task<Vec<Hit>>>,
    hits: Vec<Row>,
    body: Option<(String, Pending<Vec<CommitSummary>>)>,
    body_hits: Vec<Row>,
    window: Window,
    timeline: Option<Pending<Vec<CommitSummary>>>,
    timeline_rows: Vec<Row>,
    timeline_loaded: bool,
}

/// Commit da aprire (repo + id).
pub type OpenCommit = (RepoEntry, Oid);

impl SearchView {
    pub fn new(backend: Arc<dyn GitBackend>, runner: Arc<JobRunner>) -> Self {
        Self {
            backend,
            runner,
            entries: Vec::new(),
            indices: HashMap::new(),
            indexing: Vec::new(),
            index_errors: 0,
            index_started: None,
            query: String::new(),
            edited: None,
            searched: None,
            stale: false,
            search_task: None,
            hits: Vec::new(),
            body: None,
            body_hits: Vec::new(),
            window: Window::Day,
            timeline: None,
            timeline_rows: Vec::new(),
            timeline_loaded: false,
        }
    }

    /// Aggiorna l'elenco dei repo del workspace (aggiunte e rimozioni).
    pub fn set_entries(&mut self, entries: Vec<RepoEntry>, ctx: &egui::Context) {
        self.indices
            .retain(|p, _| entries.iter().any(|e| same_path(&e.path, p)));
        let added: Vec<RepoEntry> = entries
            .iter()
            .filter(|e| !self.entries.iter().any(|old| same_path(&old.path, &e.path)))
            .cloned()
            .collect();
        self.entries = entries;
        if self.index_started.is_some() && !added.is_empty() {
            self.start_indexing(added, ctx);
        }
    }

    fn start_indexing(&mut self, repos: Vec<RepoEntry>, ctx: &egui::Context) {
        let n = repos.len();
        let ctx = ctx.clone();
        let op = search::index_op(Arc::clone(&self.backend));
        let bulk = Bulk::start(
            &self.runner,
            tr().search_index_label(),
            repos,
            false,
            op,
            Arc::new(move || ctx.request_repaint()),
        );
        self.indexing.push(Pending::new(bulk, n));
    }

    /// I ref di un repo sono cambiati: il suo indice va ricostruito (solo se la ricerca è già stata usata).
    pub fn invalidate(&mut self, path: &Path, ctx: &egui::Context) {
        if self.index_started.is_none() {
            return;
        }
        if let Some(entry) = self.entries.iter().find(|e| same_path(&e.path, path)).cloned() {
            self.start_indexing(vec![entry], ctx);
        }
        self.timeline_loaded = false;
    }

    fn ensure_index(&mut self, ctx: &egui::Context) {
        if self.index_started.is_none() {
            self.index_started = Some(Instant::now());
            self.start_indexing(self.entries.clone(), ctx);
        }
    }

    pub fn poll(&mut self, ctx: &egui::Context) {
        let mut grew = false;
        for p in &mut self.indexing {
            for (entry, outcome) in p.drain() {
                match outcome {
                    Outcome::Ok(index) => {
                        self.indices.insert(entry.path.clone(), index);
                        grew = true;
                    }
                    Outcome::Failed(_) => self.index_errors += 1,
                    Outcome::Skipped(_) => {}
                }
            }
        }
        self.indexing.retain(|p| !p.finished());
        if grew {
            self.stale = true;
        }
        if self.indexing.is_empty()
            && let Some(started) = self.index_started
            && grew
        {
            let commits: usize = self.indices.values().map(|i| i.len()).sum();
            let mb = self.indices.values().map(|i| i.heap_bytes()).sum::<usize>() / (1024 * 1024);
            tracing::info!(repos = self.indices.len(), commits, mb, elapsed = ?started.elapsed(), "indice di ricerca pronto");
        }

        // Ricerca dopo una pausa di digitazione, o di nuovo se l'indice è cresciuto.
        let due = self.edited.is_some_and(|t| t.elapsed() >= DEBOUNCE);
        if self.search_task.is_none() && (due || (self.stale && self.searched.is_some())) {
            self.edited = None;
            self.stale = false;
            match Query::new(&self.query) {
                None => {
                    self.hits.clear();
                    self.searched = None;
                }
                Some(q) => {
                    let indices: Vec<Arc<RepoIndex>> = self.indices.values().cloned().collect();
                    self.searched = Some(self.query.trim().to_owned());
                    self.search_task = Some(Task::spawn("search", ctx, move || {
                        search::search(&indices, &q, MAX_HITS)
                    }));
                }
            }
        } else if self.edited.is_some() {
            ctx.request_repaint_after(DEBOUNCE);
        }
        if let Some(hits) = self.search_task.as_ref().and_then(Task::take) {
            self.search_task = None;
            self.hits = hits
                .into_iter()
                .map(|h| Row {
                    repo: h.repo,
                    commit: h.commit,
                })
                .collect();
        }

        if let Some((_, pending)) = &mut self.body {
            for (repo, outcome) in pending.drain() {
                if let Outcome::Ok(commits) = outcome {
                    self.body_hits.extend(commits.into_iter().map(|commit| Row {
                        repo: repo.clone(),
                        commit,
                    }));
                }
            }
            self.body_hits.sort_by_key(|r| std::cmp::Reverse(r.commit.time));
        }
        if let Some(pending) = &mut self.timeline {
            for (repo, outcome) in pending.drain() {
                if let Outcome::Ok(commits) = outcome {
                    self.timeline_rows.extend(commits.into_iter().map(|commit| Row {
                        repo: repo.clone(),
                        commit,
                    }));
                }
            }
            self.timeline_rows
                .sort_by_key(|r| std::cmp::Reverse(r.commit.time));
            if pending.finished() {
                self.timeline = None;
            }
        }
    }

    fn start_body_search(&mut self, ctx: &egui::Context) {
        let text = self.query.trim().to_owned();
        if text.is_empty() {
            return;
        }
        self.body_hits.clear();
        let ctx = ctx.clone();
        let op = search::grep_op(Arc::clone(&self.backend), text.clone(), MAX_BODY_HITS_PER_REPO);
        let n = self.entries.len();
        let bulk = Bulk::start(
            &self.runner,
            tr().search_label(),
            self.entries.clone(),
            false,
            op,
            Arc::new(move || ctx.request_repaint()),
        );
        self.body = Some((text, Pending::new(bulk, n)));
    }

    fn start_timeline(&mut self, ctx: &egui::Context) {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0));
        let since = now - self.window.seconds();
        self.timeline_rows.clear();
        self.timeline_loaded = true;
        let ctx = ctx.clone();
        let op = search::timeline_op(Arc::clone(&self.backend), since, TIMELINE_PER_REPO);
        let n = self.entries.len();
        let bulk = Bulk::start(
            &self.runner,
            "Timeline",
            self.entries.clone(),
            false,
            op,
            Arc::new(move || ctx.request_repaint()),
        );
        self.timeline = Some(Pending::new(bulk, n));
    }

    /// Imposta il testo da cercare (sviluppo/verifiche: `HARMONIA_START_VIEW=search:<testo>`).
    pub fn set_query(&mut self, text: &str) {
        self.query = text.to_owned();
        self.edited = Some(Instant::now());
    }

    /// Scheda "Ricerca". Restituisce un commit da aprire (doppio clic).
    pub fn show_search(&mut self, ui: &mut egui::Ui, theme: &Theme) -> Option<OpenCommit> {
        let ctx = ui.ctx().clone();
        self.ensure_index(&ctx);
        let muted = theme.ui.text_muted;
        ui.horizontal(|ui| {
            let edit = ui
                .add(
                    egui::TextEdit::singleline(&mut self.query)
                        .hint_text(tr().search_hint())
                        .desired_width(360.0),
                )
                .text_menu();
            if edit.changed() {
                self.edited = Some(Instant::now());
                self.body = None;
                self.body_hits.clear();
            }
            let can_body = !self.query.trim().is_empty()
                && self.body.as_ref().is_none_or(|(t, _)| t != self.query.trim());
            if ui
                .add_enabled(can_body, egui::Button::new(tr().search_body()))
                .on_hover_text(tr().search_body_hint())
                .clicked()
            {
                self.start_body_search(&ctx);
            }
        });
        let indexed = self.indices.len();
        let commits: usize = self.indices.values().map(|i| i.len()).sum();
        let mut status = tr().search_status(indexed, self.entries.len(), commits);
        if !self.indexing.is_empty() {
            status.push_str(tr().search_indexing());
        }
        if self.index_errors > 0 {
            status.push_str(&tr().search_not_indexed(self.index_errors));
        }
        ui.horizontal(|ui| {
            if !self.indexing.is_empty() || self.search_task.is_some() {
                ui.spinner();
            }
            ui.label(RichText::new(status).small().color(muted));
        });
        if let Some(text) = &self.searched {
            ui.label(
                RichText::new(tr().search_results_for(
                    self.hits.len(),
                    text,
                    if self.hits.len() >= MAX_HITS {
                        tr().search_most_recent()
                    } else {
                        ""
                    },
                ))
                .strong(),
            );
        }
        let mut open = results_table(ui, theme, "search-hits", &self.hits);
        if let Some((text, pending)) = &self.body {
            ui.separator();
            let running = !pending.finished();
            ui.horizontal(|ui| {
                if running {
                    ui.spinner();
                }
                ui.label(RichText::new(tr().search_body_results(text, self.body_hits.len())).strong());
            });
            open = open.or(results_table(ui, theme, "body-hits", &self.body_hits));
        }
        open
    }

    /// Scheda "Timeline".
    pub fn show_timeline(&mut self, ui: &mut egui::Ui, theme: &Theme) -> Option<OpenCommit> {
        let ctx = ui.ctx().clone();
        let before = self.window;
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.window, Window::Day, tr().timeline_day());
            ui.selectable_value(&mut self.window, Window::Week, tr().timeline_week());
            ui.selectable_value(&mut self.window, Window::Month, tr().timeline_month());
            if ui.button(tr().refresh()).clicked() {
                self.timeline_loaded = false;
            }
            if self.timeline.is_some() {
                ui.spinner();
            }
            ui.label(
                RichText::new(tr().timeline_summary(self.timeline_rows.len()))
                    .small()
                    .color(theme.ui.text_muted),
            );
        });
        if before != self.window || !self.timeline_loaded {
            self.start_timeline(&ctx);
        }
        results_table(ui, theme, "timeline", &self.timeline_rows)
    }
}

/// Lista di commit di più repo, disegnata come la history di un repo (stesse righe, intestazione e colonne
/// configurabili, senza grafo). Clic: seleziona; doppio clic: restituisce il commit da aprire.
fn results_table(ui: &mut egui::Ui, theme: &Theme, id: &str, rows: &[Row]) -> Option<OpenCommit> {
    if rows.is_empty() {
        return None;
    }
    let mut open = None;
    let row_h = (theme.typography.size * theme.typography.line_height + 8.0).round();
    let font = FontId::proportional(theme.typography.size);
    let mono = FontId::monospace(theme.typography.size);
    let columns = Column::visible(ui.ctx(), &Column::WORKSPACE);
    ui.push_id(id, |ui| {
        let selected_id = ui.scope_id().with("selected");
        let mut selected: Option<usize> = ui.data(|d| d.get_temp(selected_id));
        ui.spacing_mut().item_spacing.y = 0.0;
        header(ui, theme, &Column::WORKSPACE, &columns);
        let height = ui.available_height().max(200.0);
        egui::ScrollArea::vertical()
            .max_height(height)
            .auto_shrink([false, true])
            .show_rows(ui, row_h, rows.len(), |ui, range| {
                let width = ui.available_width();
                #[allow(clippy::cast_precision_loss)]
                let size = vec2(width, row_h * range.len() as f32);
                let (rect, response) = ui.allocate_exact_size(size, Sense::click());
                let painter = ui.painter_at(rect);
                let row_rect = |i: usize| {
                    #[allow(clippy::cast_precision_loss)]
                    let top = rect.top() + (i - range.start) as f32 * row_h;
                    Rect::from_min_size(pos2(rect.left(), top), vec2(width, row_h))
                };
                let pointer_row = response.hover_pos().map(|p| {
                    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                    let offset = ((p.y - rect.top()) / row_h) as usize;
                    (range.start + offset).min(rows.len() - 1)
                });
                if response.clicked() {
                    selected = pointer_row;
                }
                if response.double_clicked()
                    && let Some(r) = pointer_row.map(|i| &rows[i])
                {
                    open = Some((r.repo.clone(), r.commit.id));
                }
                response.on_hover_text(tr().open_commit_hint());
                for i in range.clone() {
                    let fill = if Some(i) == selected {
                        theme.ui.selection_bg
                    } else if Some(i) == pointer_row {
                        theme.ui.surface_hover_bg
                    } else {
                        continue;
                    };
                    painter.rect_filled(row_rect(i), 0.0, fill);
                }

                let placed = place(&columns, rect.right() - 8.0);
                let message_end = placed.first().map_or(rect.right() - 8.0, |(_, x, _)| x - 12.0);
                let muted = theme.ui.text_muted;
                for i in range.clone() {
                    let row = &rows[i];
                    let r = row_rect(i);
                    let cy = r.center().y;
                    painter
                        .with_clip_rect(Rect::from_x_y_ranges(
                            rect.left() + 8.0..=message_end,
                            r.y_range(),
                        ))
                        .text(
                            pos2(rect.left() + 8.0, cy),
                            Align2::LEFT_CENTER,
                            &row.commit.summary,
                            font.clone(),
                            theme.ui.text,
                        );
                    for &(column, x, w) in &placed {
                        let (text, font, color) = match column {
                            Column::Repo => (row.repo.name(), &font, theme.ui.text_strong),
                            Column::Author => (row.commit.author.clone(), &font, muted),
                            Column::Date => (tr().format_date_time(row.commit.time), &font, muted),
                            Column::Sha => (row.commit.id.short(8), &mono, muted),
                        };
                        painter
                            .with_clip_rect(Rect::from_x_y_ranges(x..=x + w - 8.0, r.y_range()))
                            .text(pos2(x, cy), Align2::LEFT_CENTER, text, font.clone(), color);
                    }
                }
            });
        ui.data_mut(|d| d.insert_temp(selected_id, selected));
    });
    open
}
