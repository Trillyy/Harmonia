//! Ricerca cross-repo e timeline unificata di un workspace (soluzione ibrida, PLAN.md §4.5).
//!
//! L'indice si costruisce in background alla prima apertura della ricerca; mentre cresce, la ricerca lavora sulla
//! parte pronta e si ripete quando arrivano altri repo. La ricerca vera e propria gira su un thread a parte.

use harmonia_i18n::tr;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::{Align2, FontId, Rect, RichText, Sense, pos2, vec2};
use harmonia_core::Oid;
use harmonia_core::repo::{Cancel, CommitSummary};
use harmonia_git::GitBackend;
use harmonia_theme::Theme;
use harmonia_workspace::model::same_path;
use harmonia_workspace::search::{self, Query, RepoIndex, Results};
use harmonia_workspace::{Bulk, ItemState, JobRunner, Outcome, RepoEntry};

use crate::history_view::{Column, header, place};
use crate::list_nav;
use crate::task::Task;
use crate::text_menu::TextMenuExt;

const MAX_HITS: usize = 1000;
const MAX_BODY_HITS_PER_REPO: usize = 200;
const TIMELINE_PER_REPO: usize = 2000;
/// Pausa di digitazione prima di cercare.
const DEBOUNCE: Duration = Duration::from_millis(200);
/// Pausa più lunga prima di cercare nel corpo: lancia git su ogni repo.
const BODY_DEBOUNCE: Duration = Duration::from_millis(600);
/// Giorni mostrati dalla timeline all'apertura (fino a oggi).
const TIMELINE_DEFAULT_DAYS: i64 = 7;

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

/// Repo che non si sono potuti leggere, con l'errore.
type Failures = BTreeMap<PathBuf, String>;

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
    /// Letture in corso, con il loro numero progressivo.
    indexing: Vec<(u64, Pending<Arc<RepoIndex>>)>,
    /// Letture avviate finora, e quella da cui viene l'esito mostrato di ogni repo: più letture dello stesso repo
    /// possono finire in un altro ordine, e una vecchia non deve sostituire quella nuova.
    index_runs: u64,
    index_applied: HashMap<PathBuf, u64>,
    index_failures: Failures,
    index_started: Option<Instant>,
    query: String,
    /// Il cursore va messo nel campo di ricerca al prossimo frame.
    focus_query: bool,
    edited: Option<Instant>,
    searched: Option<String>,
    /// La ricerca va ripetuta: l'indice è cresciuto.
    stale: bool,
    /// Ricerca in corso e il suo annullamento (un nuovo testo la interrompe invece di aspettarla).
    search_task: Option<(Task<Option<Results>>, Cancel)>,
    hits: Vec<Row>,
    /// Risultati in tutto (`hits` tiene solo i più recenti).
    hits_total: usize,
    /// Check "Cerca anche nel corpo": la ricerca con git parte da sola dopo una pausa di digitazione.
    body_enabled: bool,
    /// Testo cambiato, da cercare nel corpo dopo [`BODY_DEBOUNCE`].
    body_edited: Option<Instant>,
    body: Option<(String, Pending<Vec<CommitSummary>>)>,
    body_hits: Vec<Row>,
    /// L'ultimo clic è stato nei risultati del corpo: le frecce valgono per quella lista.
    body_active: bool,
    body_failures: Failures,
    /// Repo con più risultati di [`MAX_BODY_HITS_PER_REPO`].
    body_capped: usize,
    /// Intervallo della timeline: giorni dal 1970 nell'ora locale, estremi inclusi.
    timeline_from: i64,
    timeline_to: i64,
    /// Oggi, quando l'intervallo è stato aggiornato l'ultima volta: con l'app aperta da ieri la fine segue il giorno
    /// nuovo.
    timeline_today: i64,
    timeline: Option<Pending<Vec<CommitSummary>>>,
    timeline_rows: Vec<Row>,
    timeline_failures: Failures,
    /// Repo con più commit di [`TIMELINE_PER_REPO`] nell'intervallo.
    timeline_capped: usize,
    timeline_loaded: bool,
}

/// Commit da aprire (repo + id).
pub type OpenCommit = (RepoEntry, Oid);

impl SearchView {
    pub fn new(backend: Arc<dyn GitBackend>, runner: Arc<JobRunner>) -> Self {
        let today = crate::date_picker::today();
        Self {
            backend,
            runner,
            entries: Vec::new(),
            indices: HashMap::new(),
            indexing: Vec::new(),
            index_runs: 0,
            index_applied: HashMap::new(),
            index_failures: Failures::new(),
            index_started: None,
            query: String::new(),
            focus_query: false,
            edited: None,
            searched: None,
            stale: false,
            search_task: None,
            hits: Vec::new(),
            hits_total: 0,
            body_enabled: false,
            body_edited: None,
            body: None,
            body_hits: Vec::new(),
            body_active: false,
            body_failures: Failures::new(),
            body_capped: 0,
            timeline_from: today - TIMELINE_DEFAULT_DAYS,
            timeline_to: today,
            timeline_today: today,
            timeline: None,
            timeline_rows: Vec::new(),
            timeline_failures: Failures::new(),
            timeline_capped: 0,
            timeline_loaded: false,
        }
    }

    /// Aggiorna l'elenco dei repo del workspace (aggiunte e rimozioni).
    pub fn set_entries(&mut self, entries: Vec<RepoEntry>, ctx: &egui::Context) {
        let kept = |p: &Path| entries.iter().any(|e| same_path(&e.path, p));
        if !self.entries.iter().all(|e| kept(&e.path)) {
            // Repo tolti: i loro commit non devono restare tra i risultati.
            self.stale = true;
            self.body_hits.retain(|r| kept(&r.repo.path));
            self.body_failures.retain(|p, _| kept(p));
            self.index_failures.retain(|p, _| kept(p));
        }
        self.indices.retain(|p, _| kept(p));
        let added: Vec<RepoEntry> = entries
            .iter()
            .filter(|e| !self.entries.iter().any(|old| same_path(&old.path, &e.path)))
            .cloned()
            .collect();
        if !added.is_empty() || self.entries.len() != entries.len() {
            self.timeline_loaded = false; // repo aggiunti o tolti: si rilegge quando la si guarda
        }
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
        self.index_runs += 1;
        self.indexing.push((self.index_runs, Pending::new(bulk, n)));
    }

    /// La timeline si rilegge la prossima volta che è in vista.
    pub fn reload_timeline(&mut self) {
        self.timeline_loaded = false;
    }

    /// I ref di un repo sono cambiati: la timeline va riletta e il suo indice ricostruito (solo se la ricerca è già
    /// stata usata).
    pub fn invalidate(&mut self, path: &Path, ctx: &egui::Context) {
        self.reload_timeline();
        if self.index_started.is_none() {
            return;
        }
        if let Some(entry) = self.entries.iter().find(|e| same_path(&e.path, path)).cloned() {
            self.start_indexing(vec![entry], ctx);
        }
    }

    fn ensure_index(&mut self, ctx: &egui::Context) {
        if self.index_started.is_none() {
            self.index_started = Some(Instant::now());
            self.start_indexing(self.entries.clone(), ctx);
        }
    }

    pub fn poll(&mut self, ctx: &egui::Context) {
        let mut grew = false;
        for (run, p) in &mut self.indexing {
            for (entry, outcome) in p.drain() {
                // Repo tolto nel frattempo, o esito più vecchio di quello già applicato.
                if !self.entries.iter().any(|e| same_path(&e.path, &entry.path))
                    || self.index_applied.get(&entry.path).is_some_and(|n| n > run)
                {
                    continue;
                }
                self.index_applied.insert(entry.path.clone(), *run);
                match outcome {
                    Outcome::Ok(index) => {
                        self.index_failures.remove(&entry.path);
                        self.indices.insert(entry.path.clone(), index);
                        grew = true;
                    }
                    Outcome::Failed(e) => {
                        self.index_failures.insert(entry.path.clone(), e);
                    }
                    Outcome::Skipped(_) => {}
                }
            }
        }
        self.indexing.retain(|(_, p)| !p.finished());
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

        // Ricerca dopo una pausa di digitazione (interrompendo quella in corso, ormai vecchia), o di nuovo se
        // l'indice è cresciuto e non c'è già una ricerca in corso.
        let due = self.edited.is_some_and(|t| t.elapsed() >= DEBOUNCE);
        let grown = self.stale && self.searched.is_some() && self.search_task.is_none();
        if due || grown {
            self.edited = None;
            self.stale = false;
            if let Some((_, cancel)) = self.search_task.take() {
                cancel.cancel();
            }
            match Query::new(&self.query) {
                None => {
                    self.hits.clear();
                    self.hits_total = 0;
                    self.searched = None;
                }
                Some(q) => {
                    let indices: Vec<Arc<RepoIndex>> = self.indices.values().cloned().collect();
                    self.searched = Some(self.query.trim().to_owned());
                    let cancel = Cancel::default();
                    let flag = cancel.clone();
                    let task = Task::spawn("search", ctx, move || {
                        search::search_cancellable(&indices, &q, MAX_HITS, &flag)
                    });
                    self.search_task = Some((task, cancel));
                }
            }
        } else if self.edited.is_some() {
            ctx.request_repaint_after(DEBOUNCE);
        }
        if let Some(results) = self.search_task.as_ref().and_then(|(t, _)| t.take()) {
            self.search_task = None;
            if let Some(results) = results {
                self.hits_total = results.total;
                self.hits = results
                    .hits
                    .into_iter()
                    .map(|h| Row {
                        repo: h.repo,
                        commit: h.commit,
                    })
                    .collect();
            }
        }

        if self.body_enabled && self.body_edited.is_some_and(|t| t.elapsed() >= BODY_DEBOUNCE) {
            self.body_edited = None;
            self.start_body_search(ctx);
        } else if self.body_edited.is_some() {
            ctx.request_repaint_after(BODY_DEBOUNCE);
        }
        if let Some((_, pending)) = &mut self.body {
            let mut grew = false;
            for (repo, outcome) in pending.drain() {
                match outcome {
                    Outcome::Ok(commits) => {
                        grew |= !commits.is_empty();
                        self.body_capped += usize::from(commits.len() > MAX_BODY_HITS_PER_REPO);
                        self.body_hits
                            .extend(
                                commits
                                    .into_iter()
                                    .take(MAX_BODY_HITS_PER_REPO)
                                    .map(|commit| Row {
                                        repo: repo.clone(),
                                        commit,
                                    }),
                            );
                    }
                    Outcome::Failed(e) => {
                        self.body_failures.insert(repo.path.clone(), e);
                    }
                    Outcome::Skipped(_) => {}
                }
            }
            // Solo quando arriva qualcosa: la ricerca resta qui anche finita, e `poll` gira a ogni frame.
            if grew {
                self.body_hits.sort_by_key(|r| std::cmp::Reverse(r.commit.time));
            }
        }
        if let Some(pending) = &mut self.timeline {
            let mut grew = false;
            for (repo, outcome) in pending.drain() {
                match outcome {
                    Outcome::Ok(commits) => {
                        grew |= !commits.is_empty();
                        self.timeline_capped += usize::from(commits.len() > TIMELINE_PER_REPO);
                        self.timeline_rows
                            .extend(commits.into_iter().take(TIMELINE_PER_REPO).map(|commit| Row {
                                repo: repo.clone(),
                                commit,
                            }));
                    }
                    Outcome::Failed(e) => {
                        self.timeline_failures.insert(repo.path.clone(), e);
                    }
                    Outcome::Skipped(_) => {}
                }
            }
            if grew {
                self.timeline_rows
                    .sort_by_key(|r| std::cmp::Reverse(r.commit.time));
            }
            if pending.finished() {
                self.timeline = None;
            }
        }
    }

    /// Ferma la ricerca nel corpo in corso (i processi git vengono chiusi) e ne toglie i risultati.
    fn stop_body_search(&mut self) {
        if let Some((_, pending)) = self.body.take() {
            pending.bulk.cancel();
        }
        self.body_hits.clear();
        self.body_failures.clear();
        self.body_capped = 0;
    }

    /// Ricerca nel corpo dei messaggi con git, sui repo che passano `repo:`.
    fn start_body_search(&mut self, ctx: &egui::Context) {
        self.stop_body_search();
        let Some(query) = Query::new(&self.query) else {
            return;
        };
        // Solo filtri (author:, sha:...) senza parole: nel corpo non c'è niente da cercare.
        let Some((words, authors)) = query.body_terms() else {
            return;
        };
        let entries: Vec<RepoEntry> = self
            .entries
            .iter()
            .filter(|e| query.matches_repo(e))
            .cloned()
            .collect();
        let ctx = ctx.clone();
        // Uno in più del limite, per sapere se ce ne sono altri.
        let limit = MAX_BODY_HITS_PER_REPO + 1;
        let op = search::grep_op(Arc::clone(&self.backend), words, authors, limit);
        let n = entries.len();
        let bulk = Bulk::start(
            &self.runner,
            tr().search_label(),
            entries,
            false,
            op,
            Arc::new(move || ctx.request_repaint()),
        );
        self.body = Some((self.query.trim().to_owned(), Pending::new(bulk, n)));
    }

    fn start_timeline(&mut self, ctx: &egui::Context) {
        if let Some(old) = self.timeline.take() {
            old.bulk.cancel();
        }
        let since = harmonia_i18n::local_day_start(self.timeline_from);
        let until = harmonia_i18n::local_day_start(self.timeline_to + 1) - 1;
        self.timeline_rows.clear();
        self.timeline_failures.clear();
        self.timeline_capped = 0;
        self.timeline_loaded = true;
        let ctx = ctx.clone();
        let op = search::timeline_op(Arc::clone(&self.backend), since, until, TIMELINE_PER_REPO + 1);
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

    /// Mette il cursore nel campo di ricerca (scorciatoia, menu).
    pub fn focus_query(&mut self) {
        self.focus_query = true;
    }

    /// Scheda "Ricerca". Restituisce un commit da aprire (doppio clic).
    pub fn show_search(&mut self, ui: &mut egui::Ui, theme: &Theme) -> Option<OpenCommit> {
        let ctx = ui.ctx().clone();
        self.ensure_index(&ctx);
        let muted = theme.ui.text_muted;
        ui.horizontal_wrapped(|ui| {
            let edit = ui
                .add(
                    egui::TextEdit::singleline(&mut self.query)
                        .hint_text(tr().search_hint())
                        .desired_width(360.0),
                )
                .text_menu()
                .on_hover_text(tr().search_syntax_help());
            if std::mem::take(&mut self.focus_query) {
                edit.request_focus();
            }
            if edit.changed() {
                self.edited = Some(Instant::now());
                self.stop_body_search();
                if self.body_enabled {
                    self.body_edited = Some(Instant::now());
                }
            }
            if ui
                .checkbox(&mut self.body_enabled, tr().search_body())
                .on_hover_text(tr().search_body_hint())
                .changed()
            {
                self.body_edited = None;
                if self.body_enabled {
                    self.start_body_search(&ctx);
                } else {
                    self.stop_body_search();
                }
            }
        });
        let indexed = self.indices.len();
        let commits: usize = self.indices.values().map(|i| i.len()).sum();
        let mut status = tr().search_status(indexed, self.entries.len(), commits);
        if !self.indexing.is_empty() {
            status.push_str(tr().search_indexing());
        }
        ui.horizontal(|ui| {
            if !self.indexing.is_empty() || self.search_task.is_some() {
                ui.spinner();
            }
            ui.label(RichText::new(status).small().color(muted));
            failures_note(ui, theme, &self.index_failures);
        });
        if let Some(text) = &self.searched {
            ui.label(
                RichText::new(tr().search_results_for(
                    self.hits_total,
                    text,
                    &if self.hits_total > self.hits.len() {
                        tr().search_most_recent(self.hits.len())
                    } else {
                        String::new()
                    },
                ))
                .strong(),
            );
        }
        // Con la ricerca nel corpo le liste sono due: la prima non deve spingere l'altra fuori dalla finestra.
        let share = if self.body.is_some() { 0.5 } else { 1.0 };
        let body_keys =
            self.body.is_some() && !self.body_hits.is_empty() && (self.body_active || self.hits.is_empty());
        let hits = results_table(ui, theme, "search-hits", &self.hits, share, !body_keys);
        if hits.clicked {
            self.body_active = false;
        }
        let mut open = hits.open;
        if let Some((text, pending)) = &self.body {
            ui.separator();
            let running = !pending.finished();
            ui.horizontal(|ui| {
                if running {
                    ui.spinner();
                }
                ui.label(RichText::new(tr().search_body_results(text, self.body_hits.len())).strong());
                capped_note(ui, theme, self.body_capped, MAX_BODY_HITS_PER_REPO);
                failures_note(ui, theme, &self.body_failures);
            });
            let hits = results_table(ui, theme, "body-hits", &self.body_hits, 1.0, body_keys);
            if hits.clicked {
                self.body_active = true;
            }
            open = open.or(hits.open);
        }
        open
    }

    /// Passata la mezzanotte, un intervallo che arrivava a oggi arriva al giorno nuovo (e l'inizio scorre con lui, se è
    /// quello proposto all'apertura). `true` se è cambiato.
    fn follow_today(&mut self) -> bool {
        let today = crate::date_picker::today();
        let before = std::mem::replace(&mut self.timeline_today, today);
        if today == before || self.timeline_to != before {
            return false;
        }
        if self.timeline_from == before - TIMELINE_DEFAULT_DAYS {
            self.timeline_from = today - TIMELINE_DEFAULT_DAYS;
        }
        self.timeline_to = today;
        true
    }

    /// Scheda "Timeline".
    pub fn show_timeline(&mut self, ui: &mut egui::Ui, theme: &Theme) -> Option<OpenCommit> {
        let ctx = ui.ctx().clone();
        let mut changed = self.follow_today();
        ui.horizontal_wrapped(|ui| {
            ui.label(tr().timeline_from());
            if crate::date_picker::date_picker(ui, theme, "timeline-from", &mut self.timeline_from) {
                changed = true;
                self.timeline_to = self.timeline_to.max(self.timeline_from);
            }
            ui.label(tr().timeline_to());
            if crate::date_picker::date_picker(ui, theme, "timeline-to", &mut self.timeline_to) {
                changed = true;
                self.timeline_from = self.timeline_from.min(self.timeline_to);
            }
            if self.timeline.is_some() {
                ui.spinner();
            }
            ui.label(
                RichText::new(tr().timeline_summary(self.timeline_rows.len()))
                    .small()
                    .color(theme.ui.text_muted),
            );
            capped_note(ui, theme, self.timeline_capped, TIMELINE_PER_REPO);
            failures_note(ui, theme, &self.timeline_failures);
        });
        if changed || !self.timeline_loaded {
            self.start_timeline(&ctx);
        }
        results_table(ui, theme, "timeline", &self.timeline_rows, 1.0, true).open
    }
}

/// Di quanti repo si vedono solo i commit più recenti, per il limite `limit`.
fn capped_note(ui: &mut egui::Ui, theme: &Theme, repos: usize, limit: usize) {
    if repos > 0 {
        ui.label(
            RichText::new(tr().search_capped(repos, limit))
                .small()
                .color(theme.ui.warning),
        );
    }
}

/// Quanti repo non si sono potuti leggere; quali e perché al passaggio del mouse.
fn failures_note(ui: &mut egui::Ui, theme: &Theme, failures: &Failures) {
    if failures.is_empty() {
        return;
    }
    ui.label(
        RichText::new(tr().search_unreadable(failures.len()))
            .small()
            .color(theme.ui.warning),
    )
    .on_hover_ui(|ui| {
        for (path, error) in failures {
            ui.label(RichText::new(path.display().to_string()).strong());
            ui.label(error);
        }
    });
}

/// Cosa si è fatto in una lista di risultati.
#[derive(Default)]
struct TableOutcome {
    clicked: bool,
    open: Option<OpenCommit>,
}

/// Lista di commit di più repo, disegnata come la history di un repo (stesse righe, intestazione e colonne
/// configurabili, senza grafo), alta al più `share` dello spazio rimasto. Clic o frecce (se `keys`): seleziona; doppio
/// clic: restituisce il commit da aprire.
fn results_table(
    ui: &mut egui::Ui,
    theme: &Theme,
    id: &str,
    rows: &[Row],
    share: f32,
    keys: bool,
) -> TableOutcome {
    let mut out = TableOutcome::default();
    if rows.is_empty() {
        return out;
    }
    let row_h = (theme.typography.size * theme.typography.line_height + 8.0).round();
    let font = FontId::proportional(theme.typography.size);
    let mono = FontId::monospace(theme.typography.size);
    let columns = Column::visible(ui.ctx(), &Column::WORKSPACE, ui.available_width());
    ui.push_id(id, |ui| {
        let selected_id = ui.scope_id().with("selected");
        // Il commit e non la posizione: i risultati arrivano un repo alla volta e le righe si spostano.
        let mut selected: Option<(PathBuf, Oid)> = ui.data(|d| d.get_temp(selected_id));
        let view_id = ui.scope_id().with("view");
        let view: list_nav::View = ui.data(|d| d.get_temp(view_id)).unwrap_or_default();
        let is_selected = |selected: &Option<(PathBuf, Oid)>, r: &Row| {
            selected
                .as_ref()
                .is_some_and(|(path, id)| *id == r.commit.id && *path == r.repo.path)
        };
        let mut scroll_to = None;
        if keys && let Some(step) = list_nav::arrow(ui) {
            let current = rows.iter().position(|r| is_selected(&selected, r));
            if let Some(i) = step.target(current, view, row_h, rows.len()) {
                selected = Some((rows[i].repo.path.clone(), rows[i].commit.id));
                scroll_to = view.offset_to_show(i, row_h);
            }
        }
        let height = (ui.available_height() * share).max(row_h * 5.0);
        ui.spacing_mut().item_spacing.y = 0.0;
        header(ui, theme, &Column::WORKSPACE, &columns);
        let mut area = egui::ScrollArea::vertical();
        if let Some(offset) = scroll_to {
            area = area.vertical_scroll_offset(offset);
        }
        let output = area
            .max_height((height - ui.min_rect().height()).max(row_h))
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
                    out.clicked = true;
                    selected = pointer_row.map(|i| (rows[i].repo.path.clone(), rows[i].commit.id));
                }
                if response.double_clicked()
                    && let Some(r) = pointer_row.map(|i| &rows[i])
                {
                    out.open = Some((r.repo.clone(), r.commit.id));
                }
                response.on_hover_text(tr().open_commit_hint());
                for i in range.clone() {
                    let fill = if is_selected(&selected, &rows[i]) {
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
        ui.data_mut(|d| {
            d.insert_temp(selected_id, selected);
            d.insert_temp(view_id, list_nav::View::of(&output));
        });
    });
    out
}
