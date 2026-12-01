//! Dashboard di un workspace: una riga per repo con branch, divergenza, modifiche, ultimo commit e fetch.
//!
//! Le righe si riempiono appena il loro stato è pronto (letture in parallelo sul JobRunner): le prime compaiono
//! subito anche con decine di repo. Ogni repo ha il suo watcher: un cambiamento aggiorna solo quella riga.
//! I watcher esistono solo per il workspace aperto (chiudendo la dashboard si fermano).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use egui::{RichText, Sense};
use egui_extras::{Column, TableBuilder};
use harmonia_git::{DIVERGENCE_CAP, GitBackend};
use harmonia_theme::Theme;
use harmonia_workspace::model::same_path;
use harmonia_workspace::ops::{RepoSnapshot, snapshot_op};
use harmonia_workspace::{Bulk, ItemState, JobRunner, Outcome, RepoEntry, Workspace, WorkspaceId};

use crate::repo_watch::RepoWatch;
use crate::task::Task;

/// Repo letti insieme per la dashboard. Misurato in M6 (60 repo × 3.000 file, Windows, 16 core): 4 → 0,90 s,
/// 8 → 1,08 s, 16 → 1,27 s. Lo status di ogni repo è dominato dalle chiamate al filesystem, che oltre poche letture
/// contemporanee si rallentano a vicenda; con 4 le prime righe arrivano dopo ~60 ms invece di ~350.
const SNAPSHOT_PARALLELISM: usize = 4;

#[derive(Debug)]
struct Row {
    entry: RepoEntry,
    result: Option<Outcome<RepoSnapshot>>,
    loading: bool,
}

#[derive(Debug)]
struct PendingLoad {
    bulk: Bulk<RepoSnapshot>,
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

#[derive(Debug, Default)]
struct Filter {
    text: String,
    dirty: bool,
    behind: bool,
    ahead: bool,
    problems: bool,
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
    filter: Filter,
    sort: (SortKey, bool),
    /// Repo selezionati (Ctrl/Maiusc+clic): le operazioni di massa agiscono su questi, o su tutti se vuota.
    selection: Vec<PathBuf>,
    /// Ultima riga cliccata senza Maiusc (inizio degli intervalli).
    anchor: Option<PathBuf>,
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
            filter: Filter::default(),
            sort: (SortKey::Name, true),
            selection: Vec::new(),
            anchor: None,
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
        let new: Vec<RepoEntry> = ws
            .repos
            .iter()
            .filter(|e| !self.rows.iter().any(|r| same_path(&r.entry.path, &e.path)))
            .cloned()
            .collect();
        for entry in &new {
            self.rows.push(Row {
                entry: entry.clone(),
                result: None,
                loading: true,
            });
        }
        // Alias, tag e URL possono essere cambiati.
        for row in &mut self.rows {
            if let Some(e) = ws.repos.iter().find(|e| same_path(&e.path, &row.entry.path)) {
                row.entry = e.clone();
            }
        }
        if !new.is_empty() {
            self.load(new, ctx);
        }
    }

    fn load(&mut self, entries: Vec<RepoEntry>, ctx: &egui::Context) {
        for row in &mut self.rows {
            if entries.iter().any(|e| same_path(&e.path, &row.entry.path)) {
                row.loading = true;
            }
        }
        let n = entries.len();
        let ctx = ctx.clone();
        let bulk = Bulk::start_limited(
            &self.runner,
            "Stato",
            entries,
            false,
            snapshot_op(Arc::clone(&self.backend)),
            Arc::new(move || ctx.request_repaint()),
            SNAPSHOT_PARALLELISM,
        );
        self.pending.push(PendingLoad {
            bulk,
            applied: vec![false; n],
        });
    }

    pub fn refresh_all(&mut self, ctx: &egui::Context) {
        self.load_started = Instant::now();
        self.full_load = None;
        let entries = self.rows.iter().map(|r| r.entry.clone()).collect();
        self.load(entries, ctx);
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

    /// Repo su cui agiscono le operazioni di massa con una descrizione dell'ambito.
    /// Scheda Ricerca (`true`) o Timeline (`false`).
    pub fn show_tab(&mut self, search: bool) {
        self.tab = if search {
            DashTab::Search
        } else {
            DashTab::Timeline
        };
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

    pub fn targets(&self) -> (Vec<RepoEntry>, String) {
        let selected: Vec<&Row> = self
            .rows
            .iter()
            .filter(|r| self.is_selected(&r.entry.path))
            .collect();
        let (rows, scope) = if selected.is_empty() {
            (
                self.rows.iter().collect::<Vec<_>>(),
                format!("Su tutti i {} repo del workspace", self.rows.len()),
            )
        } else {
            let n = selected.len();
            (
                selected,
                format!(
                    "Su {}",
                    crate::dashboard_view::plural(n, "repo selezionato", "repo selezionati")
                ),
            )
        };
        (rows.into_iter().map(|r| r.entry.clone()).collect(), scope)
    }

    /// Repo con URL ma assenti dal disco.
    pub fn missing_count(&self) -> usize {
        self.rows
            .iter()
            .filter(|r| r.entry.url.is_some() && !r.entry.path.exists())
            .count()
    }

    pub fn missing_entries(&self) -> Vec<RepoEntry> {
        self.rows
            .iter()
            .filter(|r| r.entry.url.is_some() && !r.entry.path.exists())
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

    pub fn entries(&self) -> Vec<RepoEntry> {
        self.rows.iter().map(|r| r.entry.clone()).collect()
    }

    pub fn poll(&mut self, ctx: &egui::Context) {
        let mut arrived: Vec<(PathBuf, Outcome<RepoSnapshot>)> = Vec::new();
        for p in &mut self.pending {
            p.bulk.with(|s| {
                for (i, item) in s.items.iter().enumerate() {
                    if let (ItemState::Done(o), false) = (&item.state, p.applied[i]) {
                        p.applied[i] = true;
                        arrived.push((item.repo.path.clone(), o.clone()));
                    }
                }
            });
        }
        self.pending.retain(|p| !p.applied.iter().all(|a| *a));
        for (path, outcome) in arrived {
            let Some(row) = self.rows.iter_mut().find(|r| same_path(&r.entry.path, &path)) else {
                continue;
            };
            row.loading = false;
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
        let mut text = format!(
            "{} repo · {dirty} con modifiche · {behind} indietro",
            self.rows.len()
        );
        if loading > 0 {
            text.push_str(&format!(" · lettura di {loading}…"));
        } else if let Some(d) = self.full_load {
            text.push_str(&format!(" · stato in {} ms", d.as_millis()));
        }
        text
    }

    fn passes(&self, row: &Row) -> bool {
        let f = &self.filter;
        let text = f.text.trim().to_lowercase();
        if !text.is_empty() {
            let branch = snapshot(row).map(RepoSnapshot::branch).unwrap_or_default();
            let haystack =
                format!("{} {} {}", row.entry.name(), branch, row.entry.tags.join(" ")).to_lowercase();
            if !haystack.contains(&text) {
                return false;
            }
        }
        let snap = snapshot(row);
        let d = snap.and_then(divergence).unwrap_or_default();
        (!f.dirty || snap.is_some_and(|s| s.status.is_dirty()))
            && (!f.behind || d.behind > 0)
            && (!f.ahead || d.ahead > 0)
            && (!f.problems || has_problem(row))
    }

    fn ordered(&self) -> Vec<usize> {
        let mut idx: Vec<usize> = (0..self.rows.len())
            .filter(|&i| self.passes(&self.rows[i]))
            .collect();
        let (key, asc) = self.sort;
        idx.sort_by(|&a, &b| {
            let (ra, rb) = (&self.rows[a], &self.rows[b]);
            let (sa, sb) = (snapshot(ra), snapshot(rb));
            let ord = match key {
                SortKey::Name => ra
                    .entry
                    .name()
                    .to_lowercase()
                    .cmp(&rb.entry.name().to_lowercase()),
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
        ui.horizontal(|ui| {
            ui.heading(RichText::new(ws_name).color(theme.ui.text_strong));
            ui.label(RichText::new(self.summary()).color(muted).small());
        });
        ui.horizontal(|ui| {
            ui.selectable_value(
                &mut self.tab,
                DashTab::Repos,
                crate::icons::label(crate::icons::Icon::List, "Repo"),
            );
            ui.selectable_value(
                &mut self.tab,
                DashTab::Search,
                crate::icons::label(crate::icons::Icon::Search, "Ricerca"),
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
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.filter.text)
                    .hint_text("Filtra per nome, branch, tag")
                    .desired_width(220.0),
            );
            ui.checkbox(&mut self.filter.dirty, "Con modifiche");
            ui.checkbox(&mut self.filter.behind, "Indietro");
            ui.checkbox(&mut self.filter.ahead, "Avanti");
            ui.checkbox(&mut self.filter.problems, "Problemi");
            ui.separator();
            columns_menu(ui);
        });
        ui.horizontal(|ui| {
            let n = self.selection.len();
            let text = if n == 0 {
                "Nessuna selezione: le operazioni di massa agiscono su tutto il workspace".to_owned()
            } else {
                crate::dashboard_view::plural(n, "repo selezionato", "repo selezionati")
            };
            ui.label(RichText::new(text).small().color(muted));
            if ui
                .small_button("Tutti")
                .on_hover_text("Seleziona i repo visibili (filtri applicati)")
                .clicked()
            {
                let order = self.ordered();
                self.selection = order.iter().map(|&i| self.rows[i].entry.path.clone()).collect();
            }
            if n > 0 && ui.small_button("Nessuno").clicked() {
                self.selection.clear();
            }
            let missing = self.missing_count();
            if missing > 0 && ui.small_button(format!("Clona i mancanti ({missing})")).clicked() {
                action = Some(DashboardAction::CloneMissing);
            }
            ui.label(
                RichText::new(
                    "Ctrl+clic e Maiusc+clic per selezionare più repo; doppio clic per aprirne uno",
                )
                .small()
                .color(muted),
            );
        });
        ui.add_space(4.0);

        if self.rows.is_empty() {
            ui.label(
                RichText::new("Nessun repository: aggiungili dal menu del workspace nella barra laterale.")
                    .color(muted),
            );
            return None;
        }
        let order = self.ordered();
        let mut clicked: Option<(usize, egui::Modifiers)> = None;
        let row_h = ui.spacing().interact_size.y + 2.0;
        let header = |ui: &mut egui::Ui, label: &str, key: SortKey, sort: &mut (SortKey, bool)| {
            let arrow = if sort.0 == key {
                if sort.1 { " ^" } else { " v" }
            } else {
                ""
            };
            let text = RichText::new(format!("{label}{arrow}"))
                .small()
                .strong()
                .color(muted);
            if ui.add(egui::Button::new(text).frame(false)).clicked() {
                *sort = if sort.0 == key {
                    (key, !sort.1)
                } else {
                    (key, true)
                };
            }
        };
        let mut sort = self.sort;
        let ctx = ui.ctx().clone();
        let cols: Vec<Col> = Col::ALL
            .iter()
            .copied()
            .filter(|c| *c == Col::Repo || !crate::layout::hidden(&ctx, c.key()))
            .collect();
        // Area figlia: la tabella disegna i separatori di colonna fino al fondo del suo contenitore, che altrimenti
        // includerebbe anche il pannello del report sotto.
        let size = ui.available_size();
        let mut widths = vec![0.0_f32; cols.len()];
        ui.allocate_ui(size, |ui| {
            let mut table = TableBuilder::new(ui)
                // L'id cambia con il workspace e con le colonne visibili: le larghezze iniziali sono quelle salvate.
                .id_salt(("dashboard", crate::layout::salt(&ctx, "dashboard"), &cols))
                .striped(true)
                .resizable(true)
                .sense(Sense::click())
                .cell_layout(egui::Layout::left_to_right(egui::Align::Center));
            for (i, c) in cols.iter().enumerate() {
                let column = if i + 1 == cols.len() {
                    Column::remainder()
                } else {
                    let w = crate::layout::size(&ctx, &c.size_key()).unwrap_or(c.default_width());
                    Column::initial(w)
                };
                table = table.column(column.at_least(c.min_width()).clip(c.clip()));
            }
            table
                .header(row_h, |mut h| {
                    for (i, c) in cols.iter().enumerate() {
                        h.col(|ui| {
                            widths[i] = ui.max_rect().width();
                            header(ui, c.title(), c.sort(), &mut sort);
                        });
                    }
                })
                .body(|body| {
                    body.rows(row_h, order.len(), |mut table_row| {
                        let row = &self.rows[order[table_row.index()]];
                        table_row.set_selected(self.is_selected(&row.entry.path));
                        let snap = snapshot(row);
                        for c in &cols {
                            table_row.col(|ui| cell(ui, theme, *c, row, snap));
                        }
                        let response = table_row.response();
                        if response.clicked() {
                            clicked = Some((table_row.index(), response.ctx.input(|i| i.modifiers)));
                        }
                        if response.double_clicked() {
                            action = Some(DashboardAction::OpenRepo(row.entry.clone()));
                        }
                    });
                });
        });
        // Larghezze delle colonne (non l'ultima, che occupa lo spazio rimasto).
        for (c, w) in cols.iter().zip(&widths).take(cols.len().saturating_sub(1)) {
            crate::layout::remember(&ctx, &c.size_key(), *w);
        }
        self.sort = sort;
        if let Some((position, modifiers)) = clicked {
            self.click(&order, position, modifiers);
        }
        action
    }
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
            Self::Repo => "REPO",
            Self::Branch => "BRANCH",
            Self::Sync => "SYNC",
            Self::Status => "STATO",
            Self::LastFetch => "ULTIMO FETCH",
            Self::LastCommit => "ULTIMO COMMIT",
        }
    }

    /// Nome nel menu "Colonne".
    fn label(self) -> &'static str {
        match self {
            Self::Repo => "Repo",
            Self::Branch => "Branch",
            Self::Sync => "Avanti/indietro",
            Self::Status => "Stato",
            Self::LastFetch => "Ultimo fetch",
            Self::LastCommit => "Ultimo commit",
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

    fn clip(self) -> bool {
        !matches!(self, Self::Sync | Self::LastFetch)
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
            let text = snap.map_or(String::new(), |s| s.last_fetch.map_or("mai".into(), ago_system));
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

/// Menu per mostrare o nascondere le colonne (ricordato per workspace).
fn columns_menu(ui: &mut egui::Ui) {
    let ctx = ui.ctx().clone();
    ui.menu_button("Colonne", |ui| {
        for c in Col::ALL.iter().copied().filter(|c| *c != Col::Repo) {
            let mut shown = !crate::layout::hidden(&ctx, c.key());
            if ui.checkbox(&mut shown, c.label()).changed() {
                crate::layout::set_hidden(&ctx, c.key(), !shown);
            }
        }
    });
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

fn has_problem(row: &Row) -> bool {
    match &row.result {
        Some(Outcome::Failed(_) | Outcome::Skipped(_)) => true,
        Some(Outcome::Ok(s)) => s.status.conflicts() > 0 || s.status.in_progress.is_some(),
        None => false,
    }
}

fn count(n: u32) -> String {
    if n >= DIVERGENCE_CAP {
        format!("{n}+")
    } else {
        n.to_string()
    }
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
                .on_hover_text("nessun upstream");
        }
        Some(u) => match u.divergence {
            None => {
                ui.label(RichText::new("?").color(theme.ui.text_muted))
                    .on_hover_text(format!("{} non trovato", u.name));
            }
            Some(d) if d.ahead == 0 && d.behind == 0 => {
                ui.label(RichText::new("=").color(theme.status.ok))
                    .on_hover_text(format!("allineato con {}", u.name));
            }
            Some(d) => {
                if d.ahead > 0 {
                    ui.label(mono(
                        format!("{}{}", crate::icons::Icon::Ahead.text(), count(d.ahead)),
                        theme.status.ahead,
                    ));
                }
                if d.behind > 0 {
                    ui.label(mono(
                        format!("{}{}", crate::icons::Icon::Behind.text(), count(d.behind)),
                        theme.status.behind,
                    ));
                }
            }
        },
    }
}

fn status_cell(ui: &mut egui::Ui, theme: &Theme, row: &Row) {
    match &row.result {
        None => {
            ui.label(RichText::new("lettura…").color(theme.ui.text_muted));
        }
        Some(Outcome::Skipped(why)) => {
            ui.label(RichText::new(why).color(theme.ui.warning));
        }
        Some(Outcome::Failed(e)) => {
            ui.label(RichText::new("errore").color(theme.ui.error))
                .on_hover_text(e);
        }
        Some(Outcome::Ok(s)) => {
            let conflicts = s.status.conflicts();
            if let Some(op) = s.status.in_progress {
                ui.label(RichText::new(format!("{op:?}").to_lowercase()).color(theme.status.conflict));
            }
            if conflicts > 0 {
                ui.label(
                    RichText::new(plural(conflicts, "conflitto", "conflitti")).color(theme.status.conflict),
                );
            } else if s.status.is_dirty() {
                ui.label(
                    RichText::new(plural(s.status.files.len(), "modifica", "modifiche"))
                        .color(theme.status.dirty),
                );
            } else {
                ui.label(RichText::new("pulito").color(theme.status.ok));
            }
        }
    }
    if row.loading && row.result.is_some() {
        ui.spinner();
    }
}

/// Tempo trascorso in forma breve ("3 min fa", "2 g fa"); oltre un mese la data.
fn ago(seconds: i64, unix: i64) -> String {
    match seconds {
        s if s < 60 => "adesso".into(),
        s if s < 3600 => format!("{} min fa", s / 60),
        s if s < 86_400 => format!("{} h fa", s / 3600),
        s if s < 30 * 86_400 => format!("{} g fa", s / 86_400),
        _ => crate::history_view::format_date(unix).chars().take(10).collect(),
    }
}

fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

fn ago_unix(time: i64) -> String {
    ago(now_unix() - time, time)
}

fn ago_system(t: SystemTime) -> String {
    let unix = t
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX));
    ago_unix(unix)
}

pub(crate) fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}
