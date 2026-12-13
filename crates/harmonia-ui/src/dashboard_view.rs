//! Dashboard di un workspace: una riga per repo con branch, divergenza, modifiche, ultimo commit e fetch.
//!
//! Le righe si riempiono appena il loro stato è pronto (letture in parallelo sul JobRunner): le prime compaiono
//! subito anche con decine di repo. Ogni repo ha il suo watcher: un cambiamento aggiorna solo quella riga.
//! I watcher esistono solo per il workspace aperto (chiudendo la dashboard si fermano).

use harmonia_i18n::tr;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use egui::{Align, Align2, FontId, Layout, Rect, RichText, Sense, Stroke, UiBuilder, pos2, vec2};
use harmonia_core::repo::{Cancel, Progress};
use harmonia_git::GitBackend;
use harmonia_theme::Theme;
use harmonia_workspace::bulk::RepoOp;
use harmonia_workspace::coordinated;
use harmonia_workspace::model::same_path;
use harmonia_workspace::ops::{RepoSnapshot, snapshot_op};
use harmonia_workspace::{Bulk, ItemState, JobRunner, Outcome, RepoEntry, Workspace, WorkspaceId};

use crate::repo_watch::RepoWatch;
use crate::task::Task;
use crate::text_menu::TextMenuExt;

/// Repo letti insieme per la dashboard. Misurato in M6 (60 repo × 3.000 file, Windows, 16 core): 4 → 0,90 s,
/// 8 → 1,08 s, 16 → 1,27 s. Lo status di ogni repo è dominato dalle chiamate al filesystem, che oltre poche letture
/// contemporanee si rallentano a vicenda; con 4 le prime righe arrivano dopo ~60 ms invece di ~350.
const SNAPSHOT_PARALLELISM: usize = 4;

#[derive(Debug)]
struct Row {
    entry: RepoEntry,
    result: Option<Outcome<RepoSnapshot>>,
    loading: bool,
    /// Ultima lettura chiesta e ultima applicata: più letture dello stesso repo possono finire in un altro ordine.
    requested: u64,
    applied: u64,
    /// Nome, branch e tag in minuscolo: il testo su cui lavora il filtro.
    key: String,
    /// Nome in minuscolo, per l'ordinamento.
    name_lower: String,
    /// Ha un URL ma la cartella non c'è o è vuota (da clonare). Si controlla in background, insieme allo stato.
    missing: bool,
}

impl Row {
    fn new(entry: RepoEntry) -> Self {
        let mut row = Self {
            entry,
            result: None,
            loading: true,
            requested: 0,
            applied: 0,
            key: String::new(),
            name_lower: String::new(),
            missing: false,
        };
        row.update_keys();
        row
    }

    /// Ricalcola i testi per filtro e ordinamento (dopo un cambio di entry o di stato).
    fn update_keys(&mut self) {
        let branch = snapshot(self).map(RepoSnapshot::branch).unwrap_or_default();
        self.name_lower = self.entry.name().to_lowercase();
        self.key = format!("{} {} {}", self.name_lower, branch, self.entry.tags.join(" ")).to_lowercase();
    }
}

/// Ciò che si legge dal disco per una riga.
#[derive(Debug, Clone)]
struct Loaded {
    result: Outcome<RepoSnapshot>,
    missing: bool,
}

fn load_op(backend: Arc<dyn GitBackend>) -> Arc<RepoOp<Loaded>> {
    let snapshot = snapshot_op(backend);
    Arc::new(
        move |entry: &RepoEntry, cancel: &Cancel, progress: &mut dyn FnMut(Progress)| {
            Outcome::Ok(Loaded {
                result: snapshot(entry, cancel, progress),
                missing: entry.url.is_some() && coordinated::can_clone_into(&entry.path),
            })
        },
    )
}

#[derive(Debug)]
struct PendingLoad {
    /// Numero progressivo della lettura ([`Row::requested`]).
    number: u64,
    bulk: Bulk<Loaded>,
    applied: Vec<bool>,
}

/// Schede della dashboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DashTab {
    Repos,
    Search,
    Timeline,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SortKey {
    Name,
    Branch,
    Sync,
    Changes,
    LastCommit,
    LastFetch,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct Filter {
    text: String,
}

/// Azione richiesta dalla dashboard all'app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DashboardAction {
    OpenRepo(RepoEntry),
    /// Clonare i repo con URL che non sono sul disco.
    CloneMissing,
    /// Aprire un commit (dalla ricerca o dalla timeline).
    OpenCommit(RepoEntry, harmonia_core::Oid),
}

#[derive(Debug)]
pub struct DashboardView {
    pub workspace: WorkspaceId,
    backend: Arc<dyn GitBackend>,
    runner: Arc<JobRunner>,
    rows: Vec<Row>,
    pending: Vec<PendingLoad>,
    /// Letture avviate finora.
    loads: u64,
    filter: Filter,
    sort: (SortKey, bool),
    /// Righe visibili nell'ordine scelto, ricalcolate solo quando cambiano dati, filtro o ordinamento.
    order: Vec<usize>,
    /// Filtro e ordinamento con cui è stato calcolato `order`; `None`: da ricalcolare.
    order_for: Option<(Filter, (SortKey, bool))>,
    /// Repo selezionati (Ctrl/Maiusc+clic): le operazioni di massa agiscono su questi, o su quelli visibili se vuota.
    selection: Vec<PathBuf>,
    /// Ultima riga cliccata senza Maiusc (inizio degli intervalli).
    anchor: Option<PathBuf>,
    view: crate::list_nav::View,
    watch_starting: Vec<(PathBuf, Task<RepoWatch>)>,
    watches: HashMap<PathBuf, RepoWatch>,
    load_started: Instant,
    /// Tempo per avere lo stato di tutti i repo (budget PLAN.md §4.5: 50 repo < 1 s).
    full_load: Option<Duration>,
    tab: DashTab,
    search: crate::search_view::SearchView,
}

impl DashboardView {
    pub fn new(
        ws: &Workspace,
        backend: Arc<dyn GitBackend>,
        runner: Arc<JobRunner>,
        ctx: &egui::Context,
    ) -> Self {
        let search = crate::search_view::SearchView::new(Arc::clone(&backend), Arc::clone(&runner));
        let mut view = Self {
            workspace: ws.id.clone(),
            backend,
            runner,
            rows: Vec::new(),
            pending: Vec::new(),
            loads: 0,
            filter: Filter::default(),
            sort: (SortKey::Name, true),
            order: Vec::new(),
            order_for: None,
            selection: Vec::new(),
            anchor: None,
            view: crate::list_nav::View::default(),
            watch_starting: Vec::new(),
            watches: HashMap::new(),
            load_started: Instant::now(),
            full_load: None,
            tab: DashTab::Repos,
            search,
        };
        view.sync(ws, ctx);
        view
    }

    /// Allinea le righe ai repo del workspace (aggiunte/rimozioni), caricando lo stato di quelli nuovi.
    pub fn sync(&mut self, ws: &Workspace, ctx: &egui::Context) {
        self.search.set_entries(ws.repos.clone(), ctx);
        self.rows.retain(|r| ws.contains(&r.entry.path));
        self.watches.retain(|p, _| ws.contains(p));
        // Anche quelli ancora in avvio: altrimenti il watcher di un repo appena tolto si installerebbe lo stesso.
        self.watch_starting.retain(|(p, _)| ws.contains(p));
        let new: Vec<RepoEntry> = ws
            .repos
            .iter()
            .filter(|e| !self.rows.iter().any(|r| same_path(&r.entry.path, &e.path)))
            .cloned()
            .collect();
        for entry in &new {
            self.rows.push(Row::new(entry.clone()));
        }
        let mut to_load = new;
        // Alias, tag e URL possono essere cambiati.
        for row in &mut self.rows {
            if let Some(e) = ws.repos.iter().find(|e| same_path(&e.path, &row.entry.path))
                && *e != row.entry
            {
                // Con un altro URL cambia anche se il repo è da clonare.
                if e.url != row.entry.url {
                    to_load.push(e.clone());
                }
                row.entry = e.clone();
                row.update_keys();
            }
        }
        self.order_for = None;
        if !to_load.is_empty() {
            self.load(to_load, ctx);
        }
    }

    fn load(&mut self, entries: Vec<RepoEntry>, ctx: &egui::Context) {
        self.loads += 1;
        for row in &mut self.rows {
            if entries.iter().any(|e| same_path(&e.path, &row.entry.path)) {
                row.loading = true;
                row.requested = self.loads;
            }
        }
        let n = entries.len();
        let ctx = ctx.clone();
        let bulk = Bulk::start_limited(
            &self.runner,
            tr().dash_status_label(),
            entries,
            false,
            load_op(Arc::clone(&self.backend)),
            Arc::new(move || ctx.request_repaint()),
            SNAPSHOT_PARALLELISM,
        );
        self.pending.push(PendingLoad {
            number: self.loads,
            bulk,
            applied: vec![false; n],
        });
    }

    pub fn refresh_all(&mut self, ctx: &egui::Context) {
        self.load_started = Instant::now();
        self.full_load = None;
        let entries = self.rows.iter().map(|r| r.entry.clone()).collect();
        self.load(entries, ctx);
        self.search.reload_timeline();
    }

    pub fn refresh_repo(&mut self, path: &Path, ctx: &egui::Context) {
        if let Some(row) = self.rows.iter().find(|r| same_path(&r.entry.path, path)) {
            let entry = row.entry.clone();
            self.load(vec![entry], ctx);
        }
    }

    fn is_selected(&self, path: &Path) -> bool {
        self.selection.iter().any(|p| same_path(p, path))
    }

    /// Scheda Ricerca (`true`) o Timeline (`false`).
    pub fn show_tab(&mut self, search: bool) {
        self.tab = if search {
            DashTab::Search
        } else {
            DashTab::Timeline
        };
        if search {
            self.search.focus_query();
        }
    }

    /// Apre la scheda indicata all'avvio (sviluppo e verifiche).
    pub fn start_view(&mut self, view: &str) {
        if let Some(text) = view.strip_prefix("search:") {
            self.tab = DashTab::Search;
            self.search.set_query(text);
        } else if view == "timeline" {
            self.tab = DashTab::Timeline;
        }
    }

    /// Stato letto di un repo (per le anteprime delle operazioni di massa).
    pub fn snapshot_of(&self, path: &Path) -> Option<&RepoSnapshot> {
        self.rows
            .iter()
            .find(|r| same_path(&r.entry.path, path))
            .and_then(snapshot)
    }

    /// Parole del filtro in minuscolo.
    fn filter_words(&self) -> Vec<String> {
        let text = self.filter.text.to_lowercase();
        text.split_whitespace().map(str::to_owned).collect()
    }

    pub fn repo_count(&self) -> usize {
        self.rows.len()
    }

    /// Perché un'operazione di massa non avrebbe repo su cui agire, se è così.
    pub fn no_targets(&self) -> Option<&'static str> {
        if self.rows.is_empty() {
            return Some(tr().dash_empty());
        }
        let words = self.filter_words();
        (!self.rows.iter().any(|r| Self::passes(r, &words))).then(|| tr().dash_no_match())
    }

    /// Repo su cui agiscono le operazioni di massa con una descrizione dell'ambito: quelli selezionati o, senza
    /// selezione, quelli visibili (tutti, se non c'è un filtro).
    pub fn targets(&self) -> (Vec<RepoEntry>, String) {
        let selected: Vec<&Row> = self
            .rows
            .iter()
            .filter(|r| self.is_selected(&r.entry.path))
            .collect();
        let (rows, scope) = if selected.is_empty() {
            let words = self.filter_words();
            let visible: Vec<&Row> = self.rows.iter().filter(|r| Self::passes(r, &words)).collect();
            let scope = if visible.len() == self.rows.len() {
                tr().dash_scope_all(visible.len())
            } else {
                tr().dash_scope_filtered(visible.len())
            };
            (visible, scope)
        } else {
            let n = selected.len();
            (selected, tr().dash_scope_selected(n))
        };
        (rows.into_iter().map(|r| r.entry.clone()).collect(), scope)
    }

    /// Repo con URL ma assenti dal disco.
    pub fn missing_count(&self) -> usize {
        self.rows.iter().filter(|r| r.missing).count()
    }

    pub fn missing_entries(&self) -> Vec<RepoEntry> {
        self.rows
            .iter()
            .filter(|r| r.missing)
            .map(|r| r.entry.clone())
            .collect()
    }

    fn click(&mut self, order: &[usize], position: usize, modifiers: egui::Modifiers) {
        let path = self.rows[order[position]].entry.path.clone();
        if modifiers.shift
            && let Some(anchor) = self
                .anchor
                .as_ref()
                .and_then(|a| order.iter().position(|&i| same_path(&self.rows[i].entry.path, a)))
        {
            let (a, b) = if anchor <= position {
                (anchor, position)
            } else {
                (position, anchor)
            };
            // Come nella working copy: l'intervallo sostituisce la scelta, con Ctrl si aggiunge.
            if !modifiers.command {
                self.selection.clear();
            }
            for &i in &order[a..=b] {
                let p = self.rows[i].entry.path.clone();
                if !self.is_selected(&p) {
                    self.selection.push(p);
                }
            }
            return;
        }
        if modifiers.command {
            if self.is_selected(&path) {
                self.selection.retain(|p| !same_path(p, &path));
            } else {
                self.selection.push(path.clone());
            }
        } else {
            self.selection = vec![path.clone()];
        }
        self.anchor = Some(path);
    }

    pub fn remote_names(&self) -> Vec<String> {
        let mut names: std::collections::BTreeSet<&str> = std::collections::BTreeSet::new();
        for row in &self.rows {
            if let Some(s) = snapshot(row) {
                names.extend(s.names.remotes.iter().map(String::as_str));
            }
        }
        names.into_iter().map(str::to_owned).collect()
    }

    pub fn poll(&mut self, ctx: &egui::Context) {
        let mut arrived: Vec<(u64, PathBuf, Outcome<Loaded>)> = Vec::new();
        for p in &mut self.pending {
            p.bulk.with(|s| {
                for (i, item) in s.items.iter().enumerate() {
                    if let (ItemState::Done(o), false) = (&item.state, p.applied[i]) {
                        p.applied[i] = true;
                        arrived.push((p.number, item.repo.path.clone(), o.clone()));
                    }
                }
            });
        }
        self.pending.retain(|p| !p.applied.iter().all(|a| *a));
        for (number, path, outcome) in arrived {
            let Some(row) = self.rows.iter_mut().find(|r| same_path(&r.entry.path, &path)) else {
                continue;
            };
            // Una lettura più vecchia di quella già mostrata non la sostituisce.
            if number < row.applied {
                continue;
            }
            row.applied = number;
            row.loading = number < row.requested;
            let outcome = match outcome {
                Outcome::Ok(loaded) => {
                    row.missing = loaded.missing;
                    loaded.result
                }
                Outcome::Skipped(why) => Outcome::Skipped(why),
                Outcome::Failed(error) => Outcome::Failed(error),
            };
            if let Outcome::Ok(snap) = &outcome
                && !self.watches.contains_key(&path)
                && !self.watch_starting.iter().any(|(p, _)| p == &path)
            {
                let (backend, handle, ctx2) = (Arc::clone(&self.backend), snap.handle.clone(), ctx.clone());
                let task = Task::spawn("repo-watch", ctx, move || {
                    RepoWatch::start(backend, handle, &ctx2)
                });
                self.watch_starting.push((path.clone(), task));
            }
            row.result = Some(outcome);
            row.update_keys();
            self.order_for = None;
        }
        if self.full_load.is_none() && !self.rows.is_empty() && self.rows.iter().all(|r| !r.loading) {
            let elapsed = self.load_started.elapsed();
            tracing::info!(repos = self.rows.len(), ?elapsed, "dashboard caricata");
            self.full_load = Some(elapsed);
        }

        let mut started = Vec::new();
        self.watch_starting.retain(|(path, task)| match task.take() {
            Some(watch) => {
                started.push((path.clone(), watch));
                false
            }
            None => true,
        });
        self.watches.extend(started);
        let changed: Vec<(PathBuf, u8)> = self
            .watches
            .iter()
            .map(|(p, w)| (p.clone(), w.take()))
            .filter(|(_, flags)| *flags != 0)
            .collect();
        for (path, flags) in changed {
            self.refresh_repo(&path, ctx);
            // Ref cambiati (commit, fetch, branch): l'indice di ricerca di quel repo va ricostruito.
            if flags & crate::repo_watch::FULL != 0 {
                self.search.invalidate(&path, ctx);
            }
        }
        self.search.poll(ctx);
    }

    /// Riepilogo per la status bar.
    pub fn summary(&self) -> String {
        let snaps: Vec<&RepoSnapshot> = self
            .rows
            .iter()
            .filter_map(|r| match &r.result {
                Some(Outcome::Ok(s)) => Some(s),
                _ => None,
            })
            .collect();
        let dirty = snaps.iter().filter(|s| s.status.is_dirty()).count();
        let behind = snaps
            .iter()
            .filter(|s| divergence(s).is_some_and(|d| d.behind > 0))
            .count();
        let loading = self.rows.iter().filter(|r| r.loading).count();
        let mut text = tr().dash_summary(self.rows.len(), dirty, behind);
        if loading > 0 {
            text.push_str(&tr().dash_summary_loading(loading));
        } else if let Some(d) = self.full_load.filter(|_| crate::prefs::get().show_metrics) {
            text.push_str(&tr().dash_summary_time(d.as_millis()));
        }
        text
    }

    /// La riga passa il filtro? `words`: parole del filtro in minuscolo, tutte richieste.
    fn passes(row: &Row, words: &[String]) -> bool {
        words.iter().all(|w| row.key.contains(w.as_str()))
    }

    /// Seleziona tutti i repo visibili (filtro applicato).
    fn select_all(&mut self) {
        self.refresh_order();
        self.selection = self
            .order
            .iter()
            .map(|&i| self.rows[i].entry.path.clone())
            .collect();
    }

    /// Ricalcola `order` se dati, filtro o ordinamento sono cambiati dall'ultima volta.
    fn refresh_order(&mut self) {
        if self
            .order_for
            .as_ref()
            .is_some_and(|(f, s)| *f == self.filter && *s == self.sort)
        {
            return;
        }
        self.order = self.ordered();
        self.order_for = Some((self.filter.clone(), self.sort));
        // I repo nascosti dal filtro escono dalla selezione: le operazioni di massa agiscono solo su quelli visibili.
        let rows = &self.rows;
        let order = &self.order;
        self.selection
            .retain(|p| order.iter().any(|&i| same_path(&rows[i].entry.path, p)));
    }

    fn ordered(&self) -> Vec<usize> {
        let words = self.filter_words();
        let mut idx: Vec<usize> = (0..self.rows.len())
            .filter(|&i| Self::passes(&self.rows[i], &words))
            .collect();
        let (key, asc) = self.sort;
        idx.sort_by(|&a, &b| {
            let (ra, rb) = (&self.rows[a], &self.rows[b]);
            let (sa, sb) = (snapshot(ra), snapshot(rb));
            let ord = match key {
                SortKey::Name => ra.name_lower.cmp(&rb.name_lower),
                SortKey::Branch => sa.map(RepoSnapshot::branch).cmp(&sb.map(RepoSnapshot::branch)),
                SortKey::Sync => {
                    let k = |s: Option<&RepoSnapshot>| s.and_then(divergence).map(|d| (d.behind, d.ahead));
                    k(sa).cmp(&k(sb))
                }
                SortKey::Changes => {
                    let k =
                        |s: Option<&RepoSnapshot>| s.map(|s| (s.status.conflicts(), s.status.files.len()));
                    k(sa).cmp(&k(sb))
                }
                SortKey::LastCommit => {
                    let k = |s: Option<&RepoSnapshot>| s.and_then(|s| s.head_commit.as_ref().map(|c| c.time));
                    k(sa).cmp(&k(sb))
                }
                SortKey::LastFetch => sa.and_then(|s| s.last_fetch).cmp(&sb.and_then(|s| s.last_fetch)),
            };
            if asc { ord } else { ord.reverse() }
        });
        idx
    }

    pub fn show(&mut self, ui: &mut egui::Ui, theme: &Theme, ws_name: &str) -> Option<DashboardAction> {
        let muted = theme.ui.text_muted;
        let mut action = None;
        // Il riepilogo (repo, modifiche, da aggiornare) è nella barra di stato.
        ui.add(egui::Label::new(RichText::new(ws_name).heading().color(theme.ui.text_strong)).truncate());
        crate::layout::wrapped(ui, |ui| {
            ui.selectable_value(
                &mut self.tab,
                DashTab::Repos,
                crate::icons::label(crate::icons::Icon::List, "Repo"),
            );
            ui.selectable_value(
                &mut self.tab,
                DashTab::Search,
                crate::icons::label(crate::icons::Icon::Search, tr().dash_tab_search()),
            );
            ui.selectable_value(
                &mut self.tab,
                DashTab::Timeline,
                crate::icons::label(crate::icons::Icon::Timeline, "Timeline"),
            );
        });
        ui.add_space(4.0);
        match self.tab {
            DashTab::Repos => {}
            DashTab::Search => {
                return self
                    .search
                    .show_search(ui, theme)
                    .map(|(e, id)| DashboardAction::OpenCommit(e, id));
            }
            DashTab::Timeline => {
                return self
                    .search
                    .show_timeline(ui, theme)
                    .map(|(e, id)| DashboardAction::OpenCommit(e, id));
            }
        }
        // Una sola riga: filtri a sinistra, selezione a destra (a capo solo se la finestra è stretta).
        crate::layout::wrapped(ui, |ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.filter.text)
                    .hint_text(tr().dash_filter_hint())
                    .desired_width(200.0),
            )
            .text_menu()
            .on_hover_text(tr().dash_filter_help());
            ui.separator();
            let n = self.selection.len();
            let (text, help) = if n == 0 {
                let scope = if self.filter.text.trim().is_empty() {
                    tr().dash_no_selection()
                } else {
                    tr().dash_no_selection_filtered()
                };
                (
                    tr().dash_no_selection_short().to_owned(),
                    format!("{scope}\n{}", tr().dash_selection_help()),
                )
            } else {
                (tr().n_selected_repos(n), tr().dash_selection_help().to_owned())
            };
            ui.label(RichText::new(text).small().color(muted))
                .on_hover_text(help);
            if ui
                .small_button(tr().dash_select_all())
                .on_hover_text(tr().dash_select_all_hint())
                .clicked()
            {
                self.select_all();
            }
            if n > 0 && ui.small_button(tr().dash_select_none()).clicked() {
                self.selection.clear();
            }
            let missing = self.missing_count();
            if missing > 0 && ui.small_button(tr().dash_clone_missing(missing)).clicked() {
                action = Some(DashboardAction::CloneMissing);
            }
        });
        ui.add_space(4.0);
        // Ctrl+A (Cmd+A su macOS): tutti i repo visibili. Solo senza un campo di testo attivo, dove Ctrl+A
        // seleziona il testo.
        if ui.memory(|m| m.focused().is_none() && m.top_modal_layer().is_none())
            && !egui::Popup::is_any_open(ui.ctx())
            && ui
                .ctx()
                .input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::A))
        {
            self.select_all();
        }

        if self.rows.is_empty() {
            ui.label(RichText::new(tr().dash_empty()).color(muted));
            return None;
        }
        self.refresh_order();
        if self.order.is_empty() {
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(tr().dash_no_match()).color(muted));
                if ui.small_button(tr().dash_clear_filters()).clicked() {
                    self.filter = Filter::default();
                }
            });
            return action;
        }
        let order = std::mem::take(&mut self.order);
        let sort = self.sort;
        let (clicked, open) = self.list(ui, theme, &order);
        if let Some(entry) = open {
            action = Some(DashboardAction::OpenRepo(entry));
        }
        if let Some((position, modifiers)) = clicked {
            self.click(&order, position, modifiers);
        }
        self.order = order;
        if self.sort != sort {
            // Ordinamento cambiato dall'intestazione: la lista si rifà al prossimo frame.
            ui.ctx().request_repaint();
        }
        action
    }

    /// Lista dei repo, disegnata come le liste di commit (history, ricerca, timeline): stessa intestazione con
    /// colonne ridimensionabili, stesse righe senza strisce, evidenza al passaggio e sulla selezione.
    /// Restituisce il clic (posizione in `order`, modificatori) e il repo da aprire (doppio clic).
    fn list(
        &mut self,
        ui: &mut egui::Ui,
        theme: &Theme,
        order: &[usize],
    ) -> (Option<(usize, egui::Modifiers)>, Option<RepoEntry>) {
        let ctx = ui.ctx().clone();
        let cols: Vec<Col> = Col::ALL
            .iter()
            .copied()
            .filter(|c| *c == Col::Repo || !crate::layout::hidden(&ctx, c.key()))
            .collect();
        let row_h = (theme.typography.size * theme.typography.line_height + 8.0).round();
        let mut clicked = None;
        let mut open = None;
        let mut scroll_to = None;
        // Frecce: come un clic sulla riga vicina all'ultima scelta.
        if let Some(step) = crate::list_nav::arrow(ui) {
            let current = self
                .anchor
                .as_ref()
                .filter(|a| self.is_selected(a))
                .and_then(|a| order.iter().position(|&i| same_path(&self.rows[i].entry.path, a)));
            if let Some(i) = step.target(current, self.view, row_h, order.len()) {
                clicked = Some((i, egui::Modifiers::NONE));
                scroll_to = self.view.offset_to_show(i, row_h);
            }
        }
        ui.push_id(("dashboard-repos", self.workspace.0.clone()), |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            list_header(ui, theme, &cols, &mut self.sort);
            let height = ui.available_height().max(200.0);
            let mut area = egui::ScrollArea::vertical();
            if let Some(offset) = scroll_to {
                area = area.vertical_scroll_offset(offset);
            }
            let output = area.max_height(height).auto_shrink([false, true]).show_rows(
                ui,
                row_h,
                order.len(),
                |ui, range| {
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
                    // `contains_pointer` e non `hovered`: le etichette delle celle (con i loro tooltip) stanno sopra.
                    let pointer_row = response
                        .contains_pointer()
                        .then(|| ctx.pointer_hover_pos())
                        .flatten()
                        .map(|p| {
                            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                            let offset = ((p.y - rect.top()) / row_h) as usize;
                            (range.start + offset).min(order.len().saturating_sub(1))
                        });
                    if response.clicked() {
                        clicked = pointer_row.map(|i| (i, ctx.input(|inp| inp.modifiers)));
                    }
                    if response.double_clicked()
                        && let Some(i) = pointer_row
                    {
                        open = Some(self.rows[order[i]].entry.clone());
                    }
                    for i in range.clone() {
                        let fill = if self.is_selected(&self.rows[order[i]].entry.path) {
                            theme.ui.selection_bg
                        } else if Some(i) == pointer_row {
                            theme.ui.surface_hover_bg
                        } else {
                            continue;
                        };
                        painter.rect_filled(row_rect(i), 0.0, fill);
                    }

                    let placed = place(&ctx, &cols, rect.left() + 8.0, rect.right() - 8.0);
                    for i in range.clone() {
                        let row = &self.rows[order[i]];
                        let snap = snapshot(row);
                        let r = row_rect(i);
                        for &(col, x, w) in &placed {
                            let cell_rect = Rect::from_x_y_ranges(x..=x + w - 8.0, r.y_range());
                            let mut cell_ui = ui.new_child(
                                UiBuilder::new()
                                    .id_salt((i, col.key()))
                                    .max_rect(cell_rect)
                                    .layout(Layout::left_to_right(Align::Center)),
                            );
                            cell_ui.set_clip_rect(cell_rect.intersect(ui.clip_rect()));
                            // Le etichette non devono prendere i clic, che vanno alla riga.
                            cell_ui.style_mut().interaction.selectable_labels = false;
                            cell_ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
                            cell(&mut cell_ui, theme, col, row, snap);
                        }
                    }
                },
            );
            self.view = crate::list_nav::View::of(&output);
        });
        (clicked, open)
    }
}

/// Larghezza massima di una colonna ridimensionata a mano.
const COL_MAX_WIDTH: f32 = 600.0;

/// Posiziona le colonne da sinistra a destra tra `left` e `right`: (colonna, x di inizio, larghezza). L'ultima
/// occupa lo spazio rimasto. Se non ci stanno tutte (finestra stretta, zoom alto) si stringono e poi si
/// nascondono le meno importanti ([`crate::layout::fit_columns`]).
fn place(ctx: &egui::Context, cols: &[Col], left: f32, right: f32) -> Vec<(Col, f32, f32)> {
    let fit: Vec<_> = cols
        .iter()
        .enumerate()
        .map(|(i, &c)| crate::layout::FitColumn {
            // L'ultima prende lo spazio rimasto: le basta il suo minimo.
            want: if i + 1 == cols.len() {
                c.min_width()
            } else {
                crate::layout::size(ctx, &c.size_key())
                    .unwrap_or_else(|| c.default_width())
                    .clamp(c.min_width(), COL_MAX_WIDTH)
            },
            floor: c.floor(),
            priority: c.priority(),
        })
        .collect();
    let kept: Vec<(Col, f32)> = cols
        .iter()
        .zip(crate::layout::fit_columns(&fit, right - left))
        .filter_map(|(&c, w)| w.map(|w| (c, w)))
        .collect();
    let mut x = left;
    kept.iter()
        .enumerate()
        .map(|(i, &(c, w))| {
            let w = if i + 1 == kept.len() {
                (right - x).max(w)
            } else {
                w
            };
            let out = (c, x, w);
            x += w;
            out
        })
        .collect()
}

/// Intestazione della lista dei repo, come quella delle liste di commit: clic sul titolo per ordinare, separatori
/// da trascinare per la larghezza della colonna a sinistra (doppio clic: larghezza iniziale), tasto destro per
/// scegliere le colonne visibili.
fn list_header(ui: &mut egui::Ui, theme: &Theme, cols: &[Col], sort: &mut (SortKey, bool)) {
    let ctx = ui.ctx().clone();
    let height = (theme.typography.size * 1.9).round();
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
    let painter = ui.painter_at(rect);
    let (muted, cy) = (theme.ui.text_muted, rect.center().y);
    let font = FontId::proportional((theme.typography.size * 0.9).round());
    painter.hline(
        rect.x_range(),
        rect.bottom() - 0.5,
        Stroke::new(1.0, theme.ui.border),
    );
    let placed = place(&ctx, cols, rect.left() + 8.0, rect.right() - 8.0);
    let last = placed.len().saturating_sub(1);
    for (i, &(col, x, w)) in placed.iter().enumerate() {
        let title_rect = Rect::from_x_y_ranges(x..=x + w - 8.0, rect.y_range());
        let title = ui.interact(
            title_rect,
            ui.scope_id().with(("dash_sort", col.key())),
            Sense::click(),
        );
        let active = sort.0 == col.sort();
        let arrow = active.then_some(if sort.1 {
            crate::icons::Icon::Ahead
        } else {
            crate::icons::Icon::Behind
        });
        let color = if title.hovered() || active {
            theme.ui.text
        } else {
            muted
        };
        let clipped = painter.with_clip_rect(title_rect);
        let title_text = clipped.text(pos2(x, cy), Align2::LEFT_CENTER, col.title(), font.clone(), color);
        if let Some(arrow) = arrow {
            let icon_font = FontId::new(font.size, crate::icons::family());
            let space = clipped
                .layout_no_wrap(" ".to_owned(), font.clone(), color)
                .size()
                .x;
            let glyph = arrow.rich().text().to_owned();
            clipped.text(
                pos2(title_text.right() + space, cy),
                Align2::LEFT_CENTER,
                glyph,
                icon_font,
                color,
            );
        }
        if title.clicked() {
            *sort = if active {
                (sort.0, !sort.1)
            } else {
                (col.sort(), true)
            };
        }
        title.context_menu(columns_menu_items);
        if i == last {
            continue;
        }

        let edge = x + w - 6.0;
        let handle = Rect::from_center_size(pos2(edge, cy), vec2(9.0, rect.height()));
        let drag = ui
            .interact(
                handle,
                ui.scope_id().with(("dash_col", col.key())),
                Sense::click_and_drag(),
            )
            .on_hover_text(tr().hist_col_resize());
        let hot = drag.hovered() || drag.dragged();
        let line = if hot { theme.ui.accent } else { theme.ui.border };
        painter.vline(edge, rect.y_range().shrink(6.0), Stroke::new(1.0, line));
        if hot {
            ctx.set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        }
        if drag.double_clicked() {
            crate::layout::remember(&ctx, &col.size_key(), col.default_width());
        } else if drag.dragged()
            && let Some(pointer) = drag.interact_pointer_pos()
        {
            // Dal puntatore e non dal delta: il layout arrotonda e ignorerebbe i movimenti piccoli.
            let width = (pointer.x + 6.0 - x).clamp(col.min_width(), COL_MAX_WIDTH);
            crate::layout::remember(&ctx, &col.size_key(), width);
        }
    }
    response.context_menu(columns_menu_items);
}

/// Colonne della tabella dei repo. `Repo` è sempre visibile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Col {
    Repo,
    Branch,
    Sync,
    Status,
    LastFetch,
    LastCommit,
}

impl Col {
    const ALL: [Self; 6] = [
        Self::Repo,
        Self::Branch,
        Self::Sync,
        Self::Status,
        Self::LastFetch,
        Self::LastCommit,
    ];

    /// Nome nel file delle impostazioni.
    fn key(self) -> &'static str {
        match self {
            Self::Repo => "repo",
            Self::Branch => "branch",
            Self::Sync => "sync",
            Self::Status => "status",
            Self::LastFetch => "last_fetch",
            Self::LastCommit => "last_commit",
        }
    }

    fn size_key(self) -> String {
        format!("column.{}", self.key())
    }

    fn title(self) -> &'static str {
        match self {
            Self::Repo => "Repo",
            Self::Branch => "Branch",
            Self::Sync => "Sync",
            Self::Status => tr().dash_status_label(),
            Self::LastFetch => tr().dash_menu_last_fetch(),
            Self::LastCommit => tr().dash_menu_last_commit(),
        }
    }

    /// Nome nel menu delle colonne.
    fn label(self) -> &'static str {
        match self {
            Self::Repo => "Repo",
            Self::Branch => "Branch",
            Self::Sync => tr().dash_menu_sync(),
            Self::Status => tr().dash_status_label(),
            Self::LastFetch => tr().dash_menu_last_fetch(),
            Self::LastCommit => tr().dash_menu_last_commit(),
        }
    }

    fn sort(self) -> SortKey {
        match self {
            Self::Repo => SortKey::Name,
            Self::Branch => SortKey::Branch,
            Self::Sync => SortKey::Sync,
            Self::Status => SortKey::Changes,
            Self::LastFetch => SortKey::LastFetch,
            Self::LastCommit => SortKey::LastCommit,
        }
    }

    fn default_width(self) -> f32 {
        match self {
            Self::Repo => 200.0,
            Self::Branch => 150.0,
            Self::Sync => 80.0,
            Self::Status => 140.0,
            Self::LastFetch => 110.0,
            Self::LastCommit => 300.0,
        }
    }

    /// Sotto questa larghezza, nelle finestre strette, la colonna si nasconde invece di stringersi ancora.
    fn floor(self) -> f32 {
        match self {
            Self::Repo => 100.0,
            Self::Branch => 80.0,
            Self::Sync => 50.0,
            Self::Status => 80.0,
            Self::LastFetch => 70.0,
            Self::LastCommit => 140.0,
        }
    }

    /// Ordine in cui si nascondono quando la lista è stretta (prima il più basso). `Repo` resta sempre.
    fn priority(self) -> u8 {
        match self {
            Self::LastFetch => 0,
            Self::LastCommit => 1,
            Self::Sync => 2,
            Self::Branch => 3,
            Self::Status => 4,
            Self::Repo => 5,
        }
    }

    fn min_width(self) -> f32 {
        match self {
            Self::Repo => 100.0,
            Self::Branch => 80.0,
            Self::Sync => 60.0,
            Self::Status => 90.0,
            Self::LastFetch => 70.0,
            Self::LastCommit => 200.0,
        }
    }
}

fn cell(ui: &mut egui::Ui, theme: &Theme, col: Col, row: &Row, snap: Option<&RepoSnapshot>) {
    let muted = theme.ui.text_muted;
    match col {
        Col::Repo => {
            ui.label(RichText::new(row.entry.name()).color(theme.ui.text_strong))
                .on_hover_text(row.entry.path.display().to_string());
            for tag in &row.entry.tags {
                ui.label(RichText::new(tag).small().color(muted));
            }
        }
        Col::Branch => {
            if let Some(s) = snap {
                ui.label(RichText::new(s.branch()).color(theme.refs.head));
            }
        }
        Col::Sync => sync_cell(ui, theme, snap),
        Col::Status => status_cell(ui, theme, row),
        Col::LastFetch => {
            let text = snap.map_or(String::new(), |s| {
                s.last_fetch.map_or(tr().dash_never().into(), ago_system)
            });
            ui.label(RichText::new(text).color(muted));
        }
        Col::LastCommit => {
            if let Some(c) = snap.and_then(|s| s.head_commit.as_ref()) {
                ui.label(RichText::new(ago_unix(c.time)).color(muted));
                ui.label(RichText::new(&c.summary).color(theme.ui.text))
                    .on_hover_text(format!("{} — {}", c.author, c.id.short(10)));
            }
        }
    }
}

/// Voci per mostrare o nascondere le colonne (tasto destro sull'intestazione; ricordate per workspace).
fn columns_menu_items(ui: &mut egui::Ui) {
    let ctx = ui.ctx().clone();
    for c in Col::ALL.iter().copied().filter(|c| *c != Col::Repo) {
        let mut shown = !crate::layout::hidden(&ctx, c.key());
        if ui.checkbox(&mut shown, c.label()).changed() {
            crate::layout::set_hidden(&ctx, c.key(), !shown);
        }
    }
}

fn snapshot(row: &Row) -> Option<&RepoSnapshot> {
    match &row.result {
        Some(Outcome::Ok(s)) => Some(s),
        _ => None,
    }
}

fn divergence(s: &RepoSnapshot) -> Option<harmonia_core::repo::Divergence> {
    s.status.upstream.as_ref().and_then(|u| u.divergence)
}

fn sync_cell(ui: &mut egui::Ui, theme: &Theme, snap: Option<&RepoSnapshot>) {
    let Some(s) = snap else { return };
    let mono = |text: String, color| {
        RichText::new(text)
            .family(egui::FontFamily::Monospace)
            .color(color)
    };
    match s.status.upstream.as_ref() {
        None => {
            ui.label(RichText::new("—").color(theme.ui.text_muted))
                .on_hover_text(format!(
                    "{}\n\n{}",
                    tr().dash_no_upstream(),
                    tr().help_no_upstream()
                ));
        }
        Some(u) => match u.divergence {
            None => {
                ui.label(RichText::new("?").color(theme.ui.text_muted))
                    .on_hover_text(tr().dash_upstream_not_found(&u.name));
            }
            Some(d) if d.ahead == 0 && d.behind == 0 => {
                ui.label(RichText::new("=").color(theme.status.ok))
                    .on_hover_text(tr().dash_in_sync_with(&u.name));
            }
            Some(d) => {
                if d.ahead > 0 {
                    ui.label(crate::icons::text(
                        ui.style(),
                        crate::icons::Icon::Ahead,
                        mono(crate::repo_view::count_text(d.ahead), theme.status.ahead),
                    ))
                    .on_hover_text(tr().help_divergence());
                }
                if d.behind > 0 {
                    ui.label(crate::icons::text(
                        ui.style(),
                        crate::icons::Icon::Behind,
                        mono(crate::repo_view::count_text(d.behind), theme.status.behind),
                    ))
                    .on_hover_text(tr().help_divergence());
                }
            }
        },
    }
}

fn status_cell(ui: &mut egui::Ui, theme: &Theme, row: &Row) {
    match &row.result {
        None => {
            ui.label(RichText::new(tr().dash_loading()).color(theme.ui.text_muted));
        }
        Some(Outcome::Skipped(why)) => {
            ui.label(RichText::new(why).color(theme.ui.warning));
        }
        Some(Outcome::Failed(e)) => {
            ui.label(RichText::new(tr().dash_error()).color(theme.ui.error))
                .on_hover_text(e);
        }
        Some(Outcome::Ok(s)) => {
            let conflicts = s.status.conflicts();
            if let Some(op) = s.status.in_progress {
                ui.label(RichText::new(crate::repo_view::in_progress_label(op)).color(theme.status.conflict));
            }
            if conflicts > 0 {
                ui.label(RichText::new(tr().n_conflicts(conflicts)).color(theme.status.conflict));
            } else if s.status.is_dirty() {
                ui.label(RichText::new(tr().n_changes(s.status.files.len())).color(theme.status.dirty));
            } else {
                ui.label(RichText::new(tr().dash_clean()).color(theme.status.ok));
            }
        }
    }
    if row.loading && row.result.is_some() {
        ui.spinner();
    }
}

/// Tempo trascorso in forma breve ("3 min fa", "2 g fa"); oltre un mese la data.
fn ago(seconds: i64, unix: i64) -> String {
    if crate::prefs::get().absolute_dates {
        return tr().format_date_time(unix);
    }
    match seconds {
        s if s < 60 => tr().ago_now().into(),
        s if s < 3600 => tr().ago_minutes(s / 60),
        s if s < 86_400 => tr().ago_hours(s / 3600),
        s if s < 30 * 86_400 => tr().ago_days(s / 86_400),
        _ => tr().format_date(unix),
    }
}

pub(crate) fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

pub(crate) fn ago_unix(time: i64) -> String {
    ago(now_unix() - time, time)
}

fn ago_system(t: SystemTime) -> String {
    let unix = t
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX));
    ago_unix(unix)
}
